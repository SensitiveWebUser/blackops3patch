// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use netauth::addrbook::AdrKey;
use netauth_engine::adr::{NETADR_LEN, adr_key};
use netauth_engine::class::PeerAuthClass;
use netauth_engine::driver::FailKind;
use netauth_engine::engine::{Arrival, Engine, Env, HS_IM_TYPE};
use netauth_engine::prs::PrsState;
use netauth_engine::testkit::fixture::{self, Packet, Side, TestEnv};
use netauth_engine::testkit::{drain_jobs, splitmix};

use super::AuthMode;
use super::datagram::{self, Ctx, Verdict};
use super::dedicated::Dedicated;
use super::fragment;
use super::im::{self, IM_MARKER, ImOpen, LocalSet};
use super::resolve::{JoinHint, TableSnapshot};
use super::sender::{self, Sender};
use super::testkit::{DLL_GLUE, loopback};
pub(super) use netauth_engine::testkit::{T0, e0};

mod attack;
mod dedicated;
mod join;
mod stress;

pub(super) const FRAME_MS: u64 = 16;
pub(super) const LOBBY_IM: u8 = game_data::layout::instant_message::LOBBY_MESSAGE;
pub(super) const GAME_DG: u8 = 0x10;

pub(super) fn ms(t: u64) -> usize {
    (t / FRAME_MS) as usize + 2
}

pub(super) fn xuid(n: u64) -> u64 {
    0x0110_0001_0000_0000 + n
}

pub(super) fn fresh_engine() -> (&'static Engine, &'static PrsState) {
    let prs: &'static PrsState = Box::leak(Box::new(PrsState::new()));
    let e = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || -> &'static Engine { Box::leak(Box::new(Engine::new(prs))) })
        .unwrap()
        .join()
        .unwrap();
    (e, prs)
}

pub(super) const SERVER_CHANNEL: i32 = 1;

/// A fragment that carries a whole message.
pub(super) fn record(dest: u64, src: u64, text: &[u8]) -> Vec<u8> {
    let rest = netauth::limits::FRAG_HDR - netauth::limits::BUNDLE_PREFIX;
    e0(dest, src, &[&vec![0u8; rest][..], text].concat())
}

pub(super) struct Assembled {
    pub bytes: Vec<u8>,
    pub sender: Sender,
}

/// Takes delivered [`record`]s through the assembler hook, as the game's loops do, and hands each
/// message to `read` with the sender its thread then has. Returns how many were refused too.
pub(super) fn assemble<R>(
    got: &[Got],
    channel: i32,
    mut read: impl FnMut(Assembled) -> R,
) -> (Vec<R>, usize) {
    const CAP: usize = 0x1000;
    let waiting = core::cell::Cell::new(got);
    let last = core::cell::Cell::new(None::<&Got>);
    let refused = core::cell::Cell::new(0);
    let mut out = Vec::new();
    loop {
        let mut buf = vec![0u8; CAP];
        let mut m = game_data::layout::MsgT {
            data: buf.as_mut_ptr() as usize,
            maxsize: CAP as u32,
            ..Default::default()
        };
        let found = fragment::assemble_hook(
            AuthMode::Ready,
            channel,
            Some(&mut m),
            |m| {
                let Some((g, rest)) = waiting.get().split_first() else {
                    return 0;
                };
                waiting.set(rest);
                last.set(Some(g));
                let text = &g.bytes[netauth::limits::FRAG_HDR..];
                // SAFETY: the detour hands the original a live message over its larger scratch.
                unsafe {
                    core::ptr::copy_nonoverlapping(text.as_ptr(), (*m).data as *mut u8, text.len());
                    (*m).cursize = text.len() as u32;
                }
                1
            },
            // SAFETY: every message here describes `buf`, which outlives the call.
            |m| Some(unsafe { core::slice::from_raw_parts_mut(m.data as *mut u8, CAP) }),
            || last.get().map(|g| fixture::adr(g.from)),
            || Some(netauth::geometry::e0_keys(&last.get()?.bytes)?.src_id),
            || refused.set(refused.get() + 1),
        );
        if found == 0 {
            assert_eq!(sender::current(), Sender::Unknown);
            return (out, refused.get());
        }
        buf.truncate(m.cursize as usize);
        out.push(read(Assembled {
            bytes: buf,
            sender: sender::current(),
        }));
    }
}

pub(super) fn game_dg(n: usize, seed: u8) -> Vec<u8> {
    let mut p: Vec<u8> = (0..n)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed | 1)
        .collect();
    p[0] = GAME_DG;
    p
}

#[derive(Clone, Debug)]
pub(super) enum Wire {
    Im {
        from: u64,
        to: u64,
        im_type: u8,
        data: Vec<u8>,
    },
    Dg {
        src: [u8; NETADR_LEN],
        dst: [u8; NETADR_LEN],
        data: Vec<u8>,
    },
}

impl Wire {
    pub(super) fn hs_kind(&self) -> Option<u8> {
        match self {
            Wire::Im { im_type, data, .. } if *im_type == HS_IM_TYPE => data.get(1).copied(),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Got {
    pub from: u64,
    pub im_type: Option<u8>,
    pub bytes: Vec<u8>,
    pub at: u64,
}

pub(super) struct Peer {
    pub s: Side,
    pub local: u64,
    pub adr: [u8; NETADR_LEN],
    pub hint: JoinHint,
    pub table: Mutex<Vec<(u64, Option<AdrKey>)>>,
    pub patched: bool,
    pub online: AtomicBool,
    pub stalled: AtomicBool,
    pub dedicated: Option<&'static Dedicated>,
    pub got: Mutex<Vec<Got>>,
}

impl Peer {
    pub(super) fn new(local: u64) -> Self {
        Peer {
            s: Side::with_glue(fresh_engine(), local, DLL_GLUE),
            local,
            adr: fixture::adr(local),
            hint: JoinHint::new(),
            table: Mutex::new(Vec::new()),
            patched: true,
            online: AtomicBool::new(true),
            stalled: AtomicBool::new(false),
            dedicated: None,
            got: Mutex::new(Vec::new()),
        }
    }

    pub(super) fn e(&self) -> &'static Engine {
        self.s.e
    }

    pub(super) fn env(&self) -> &TestEnv {
        &self.s.env
    }

    pub(super) fn has_failed(&self) -> bool {
        !self.s.env.failed.lock().unwrap().is_empty()
    }

    pub(super) fn take_failed(&self) -> Vec<(FailKind, bool)> {
        std::mem::take(&mut *self.s.env.failed.lock().unwrap())
    }

    pub(super) fn locals(&self) -> LocalSet {
        LocalSet::new([self.local, 0])
    }

    fn snapshot(&self) -> TableSnapshot {
        TableSnapshot::from_rows(&self.table.lock().unwrap())
    }

    fn exempt(&self, g: &TableSnapshot, k: &AdrKey) -> bool {
        self.dedicated
            .is_some_and(|d| d.active() && d.exempt_unless_owned(k, g.player_at(k)))
    }

    fn with_ctx<R>(&self, now: u64, f: impl FnOnce(&Ctx<'_, TestEnv, TableSnapshot>) -> R) -> R {
        let g = self.snapshot();
        let exempt = |k: &AdrKey| self.exempt(&g, k);
        let cx = Ctx {
            e: self.s.e,
            env: &self.s.env,
            g: &g,
            hint: &self.hint,
            locals: self.locals(),
            refresh_locals: &|| None,
            now_ms: now,
            exempt: &exempt,
        };
        f(&cx)
    }

    pub(super) fn send_dg(&self, to: &[u8; NETADR_LEN], payload: &[u8], now: u64) -> u32 {
        if !self.patched {
            return u32::from(self.s.env.send_dg(0, to, payload));
        }
        self.with_ctx(now, |cx| {
            datagram::send_packet(cx, 0, to, Some(payload), || {
                u32::from(self.s.env.send_dg(0, to, payload))
            })
        })
    }

    pub(super) fn send_im(&self, to: u64, im_type: u8, data: &[u8], now: u64) -> bool {
        if !self.patched {
            return self.s.env.send_im(to, im_type, data);
        }
        im::send_p2p_instant(
            self.s.e,
            &self.s.env,
            self.local,
            &self.locals(),
            to,
            im_type,
            data,
            now,
        )
    }

    pub(super) fn tick(&self, now: u64) {
        if self.patched {
            self.with_ctx(now, |cx| {
                datagram::send_packet(cx, 0, &loopback(), None, || 1)
            });
        }
    }

    pub(super) fn recv_dg(&self, from: u64, src: &[u8; NETADR_LEN], mut data: Vec<u8>, now: u64) {
        let v = if self.patched {
            self.with_ctx(now, |cx| {
                datagram::judge_received(
                    cx,
                    &Arrival::bare(*src, 0),
                    Some(&mut data),
                    &mut datagram::RecvCall::default(),
                )
            })
        } else {
            Verdict::Accept(data.len())
        };
        if let Verdict::Accept(n) = v {
            self.got.lock().unwrap().push(Got {
                from,
                im_type: None,
                bytes: data[..n].to_vec(),
                at: now,
            });
        }
    }

    pub(super) fn recv_im(&self, sender: u64, im_type: u8, data: &[u8], now: u64) {
        let mut m = vec![IM_MARKER, im_type];
        m.extend_from_slice(data);
        let r = if self.patched {
            im::open_im(
                self.s.e,
                &self.s.env,
                self.local,
                &self.locals(),
                sender,
                &m,
                now,
            )
        } else if im_type == HS_IM_TYPE {
            ImOpen::Handshake
        } else {
            ImOpen::Deliver { len: m.len() }
        };
        if let ImOpen::Deliver { len } = r {
            self.got.lock().unwrap().push(Got {
                from: sender,
                im_type: Some(im_type),
                bytes: m[2..len].to_vec(),
                at: now,
            });
        }
    }

    pub(super) fn replay(&self, now: u64, from_of: impl Fn(&[u8; NETADR_LEN]) -> u64) {
        if !self.patched || !self.online.load(Ordering::Relaxed) {
            return;
        }
        let mut buf = vec![0u8; 0x600];
        while let Some((arr, keep)) = self.with_ctx(now, |cx| datagram::replay_held(cx, &mut buf)) {
            let lead = usize::from(arr.lead_len);
            self.got.lock().unwrap().push(Got {
                from: from_of(&arr.from),
                im_type: None,
                bytes: buf[lead..lead + keep].to_vec(),
                at: now,
            });
        }
    }

    pub(super) fn take_got(&self) -> Vec<Got> {
        std::mem::take(&mut *self.got.lock().unwrap())
    }

    pub(super) fn fires(&self) -> Vec<PeerAuthClass> {
        self.s.env.fires.lock().unwrap().clone()
    }

    pub(super) fn fired(&self, c: PeerAuthClass) -> usize {
        fixture::fired(&self.s, c)
    }

    pub(super) fn refused(&self, r: netauth_engine::refusal::Refusal) -> usize {
        fixture::refused(&self.s, r)
    }

    pub(super) fn live(&self, peer: u64) -> bool {
        self.s.live(peer).is_some()
    }

    pub(super) fn sessions(&self) -> Vec<u64> {
        let t = self.s.e.sessions.try_read().unwrap();
        let mut v: Vec<u64> = t.peers().collect();
        v.sort_unstable();
        v
    }
}

#[derive(Clone, Debug)]
pub(super) enum Tap {
    Pass,
    Drop,
    To(usize),
    Replace(Wire),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Link {
    pub p2p_ms: u64,
    pub dg_ms: u64,
    pub dg_jitter_ms: u64,
    pub dg_loss_pm: u64,
}

impl Default for Link {
    fn default() -> Self {
        Link {
            p2p_ms: 50,
            dg_ms: 50,
            dg_jitter_ms: 0,
            dg_loss_pm: 0,
        }
    }
}

struct InFlight {
    at: u64,
    seq: u64,
    from_peer: usize,
    w: Wire,
}

type TapFn = Box<dyn FnMut(&Wire, usize) -> Tap>;

pub(super) struct Net {
    pub peers: Vec<Peer>,
    pub now: u64,
    pub link: Link,
    flight: Vec<InFlight>,
    seq: u64,
    rng: u64,
    pub tap: TapFn,
    pub log: Vec<(u64, Wire)>,
}

impl Net {
    pub(super) fn new() -> Self {
        Net {
            peers: Vec::new(),
            now: T0,
            link: Link::default(),
            flight: Vec::new(),
            seq: 0,
            rng: 0x5EED_0000_0000_0001,
            tap: Box::new(|_, _| Tap::Pass),
            log: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, local: u64, pw: Option<&[u8]>) -> usize {
        let p = Peer::new(local);
        if let Some(pw) = pw {
            p.s.password(pw);
        }
        self.push(p)
    }

    /// Two peers with the same password.
    pub(super) fn two(pw: Option<&[u8]>) -> (Self, usize, usize) {
        let mut net = Self::new();
        let (a, b) = (net.add(xuid(1), pw), net.add(xuid(2), pw));
        (net, a, b)
    }

    /// As [`Net::two`], with the second connected to the first and both in one lobby.
    pub(super) fn lobby_of_two(pw: Option<&[u8]>) -> (Self, usize, usize) {
        let (mut net, a, b) = Self::two(pw);
        net.connect(b, a);
        net.lobby(&[a, b]);
        (net, a, b)
    }

    fn push(&mut self, p: Peer) -> usize {
        self.peers.push(p);
        self.peers.len() - 1
    }

    pub(super) fn add_unpatched(&mut self, local: u64) -> usize {
        let mut p = Peer::new(local);
        p.patched = false;
        self.push(p)
    }

    pub(super) fn restart(&mut self, i: usize, pw: Option<&[u8]>) {
        let old = &self.peers[i];
        let p = Peer::new(old.local);
        let seed = old.s.env.rng.load(Ordering::Relaxed);
        p.s.env.rng.store(
            seed.rotate_left(29) ^ 0xA5A5_5A5A_0F0F_F0F0,
            Ordering::Relaxed,
        );
        *p.table.lock().unwrap() = old.table.lock().unwrap().clone();
        *p.s.env.members.lock().unwrap() = old.s.env.members.lock().unwrap().clone();
        if let Some(pw) = pw {
            p.s.password(pw);
        }
        self.peers[i] = p;
    }

    pub(super) fn p(&self, i: usize) -> &Peer {
        &self.peers[i]
    }

    pub(super) fn lobby(&self, members: &[usize]) {
        for &m in members {
            let rows: Vec<(u64, Option<AdrKey>)> = members
                .iter()
                .filter(|&&o| o != m)
                .map(|&o| (self.peers[o].local, adr_key(&self.peers[o].adr)))
                .collect();
            *self.peers[m].s.env.members.lock().unwrap() = rows.iter().map(|r| r.0).collect();
            *self.peers[m].table.lock().unwrap() = rows;
        }
    }

    fn rand(&mut self) -> u64 {
        splitmix(&mut self.rng)
    }

    pub(super) fn collect(&mut self) {
        for i in 0..self.peers.len() {
            let out = self.peers[i].s.env.take_out();
            let src = self.peers[i].adr;
            for p in out {
                let w = match p {
                    Packet::Im {
                        from,
                        to,
                        im_type,
                        data,
                    } => Wire::Im {
                        from,
                        to,
                        im_type,
                        data,
                    },
                    Packet::Dg { adr, data, .. } => Wire::Dg {
                        src,
                        dst: adr,
                        data,
                    },
                };
                self.inject(i, w);
            }
        }
    }

    pub(super) fn inject(&mut self, from_peer: usize, w: Wire) {
        self.log.push((self.now, w.clone()));
        let delay = match &w {
            Wire::Im { .. } => self.link.p2p_ms,
            Wire::Dg { .. } => {
                if self.link.dg_loss_pm > 0 && self.rand() % 1000 < self.link.dg_loss_pm {
                    return;
                }
                let j = match self.link.dg_jitter_ms {
                    0 => 0,
                    j => self.rand() % (j + 1),
                };
                self.link.dg_ms + j
            }
        };
        self.seq += 1;
        self.flight.push(InFlight {
            at: self.now + delay,
            seq: self.seq,
            from_peer,
            w,
        });
    }

    fn route(&self, w: &Wire) -> Option<usize> {
        let online = |p: &Peer| p.online.load(Ordering::Relaxed);
        match w {
            Wire::Im { to, .. } => self.peers.iter().position(|p| p.local == *to && online(p)),
            Wire::Dg { dst, .. } => self.peers.iter().position(|p| p.adr == *dst && online(p)),
        }
    }

    fn deliver_due(&mut self) {
        self.flight.sort_by_key(|f| (f.at, f.seq));
        let due = self.flight.partition_point(|f| f.at <= self.now);
        let now = self.now;
        let ready: Vec<InFlight> = self.flight.drain(..due).collect();
        for mut f in ready {
            let to = match (self.tap)(&f.w, f.from_peer) {
                Tap::Drop => continue,
                Tap::To(i) => Some(i),
                Tap::Replace(w) => {
                    f.w = w;
                    self.route(&f.w)
                }
                Tap::Pass => self.route(&f.w),
            };
            let Some(to) = to else { continue };
            let p = &self.peers[to];
            let sends = p.s.env.sends.load(Ordering::Relaxed);
            match f.w {
                Wire::Im {
                    from,
                    im_type,
                    data,
                    ..
                } => {
                    p.recv_im(from, im_type, &data, now);
                }
                Wire::Dg { src, data, .. } => {
                    let from = self.local_at(&src);
                    p.replay(now, |a| self.local_at(a));
                    p.recv_dg(from, &src, data, now);
                }
            }
            assert_eq!(p.s.env.sends.load(Ordering::Relaxed), sends);
        }
        for p in &self.peers {
            p.replay(now, |a| self.local_at(a));
        }
    }

    fn local_at(&self, a: &[u8; NETADR_LEN]) -> u64 {
        self.peers
            .iter()
            .find(|q| q.adr == *a)
            .map_or(0, |q| q.local)
    }

    pub(super) fn frame(&mut self) {
        self.now += FRAME_MS;
        self.deliver_due();
        for p in &self.peers {
            if p.patched && p.online.load(Ordering::Relaxed) && !p.stalled.load(Ordering::Relaxed) {
                drain_jobs(p.s.e);
            }
        }
        for p in &self.peers {
            if p.online.load(Ordering::Relaxed) {
                p.tick(self.now);
            }
        }
        self.collect();
    }

    pub(super) fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.frame();
        }
    }

    pub(super) fn until(&mut self, max: usize, done: impl Fn(&Net) -> bool) -> usize {
        for n in 0..max {
            if done(self) {
                return n;
            }
            self.frame();
        }
        assert!(done(self), "not reached within {max} frames");
        max
    }

    pub(super) fn send_dg(&mut self, i: usize, to: &[u8; NETADR_LEN], payload: &[u8]) -> u32 {
        let r = self.peers[i].send_dg(to, payload, self.now);
        self.collect();
        r
    }

    pub(super) fn send_im(&mut self, i: usize, to: u64, im_type: u8, data: &[u8]) -> bool {
        let r = self.peers[i].send_im(to, im_type, data, self.now);
        self.collect();
        r
    }

    pub(super) fn connect(&mut self, a: usize, b: usize) {
        let to = self.peers[b].local;
        assert!(self.send_im(a, to, LOBBY_IM, b"hello"));
        let (la, lb) = (self.peers[a].local, self.peers[b].local);
        self.until(200, |n| n.peers[a].live(lb) && n.peers[b].live(la));
        self.frames(8);
        let got = self.peers[b].take_got();
        assert_eq!(got.len(), 1, "the opening message, once");
    }

    pub(super) fn hs_count(&self, kind: u8) -> usize {
        self.log
            .iter()
            .filter(|(_, w)| w.hs_kind() == Some(kind))
            .count()
    }
}
