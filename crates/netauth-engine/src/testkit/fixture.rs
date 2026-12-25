// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use game_data::layout::netadr;
use netauth::addrbook::AdrKey;
use netauth::session::{Kind, SessionState};

use crate::class::PeerAuthClass;
use crate::driver::{Ensure, FailKind};
use crate::engine::{Engine, Env, HS_IM_TYPE, Inbound, OpenFail, Quiet, Reply, Sent, Tally};
use crate::event::{Event, Nick, PacketCount};
use crate::locks::held_count;
use crate::prs::PrsState;
use crate::queue::NETADR_LEN;
use crate::refusal::Refusal;
use crate::testkit::{T0, drain_jobs, splitmix_fill};
use crate::worker::Rng;

pub const LOBBY_IM: u8 = 0x68;

#[derive(Clone, Debug)]
pub enum Packet {
    Im {
        from: u64,
        to: u64,
        im_type: u8,
        data: Vec<u8>,
    },
    Dg {
        from: u64,
        adr: [u8; NETADR_LEN],
        data: Vec<u8>,
    },
}

impl Packet {
    pub fn hs_kind(&self) -> Option<u8> {
        match self {
            Packet::Im { im_type, data, .. } if *im_type == HS_IM_TYPE => data.get(1).copied(),
            _ => None,
        }
    }
}

pub const INIT: u8 = 1;
pub const REPLY: u8 = 2;
pub const CONFIRM: u8 = 3;
pub const ACCEPT: u8 = 4;
pub const REJECT: u8 = 5;

pub const DW: u64 = 1 << 40;

fn kind_of(x: u64) -> u32 {
    if x & DW != 0 {
        netadr::TYPE_DEMONWARE
    } else {
        netadr::TYPE_IP
    }
}

pub fn adr(x: u64) -> [u8; NETADR_LEN] {
    let mut a = [0u8; NETADR_LEN];
    a[..4].copy_from_slice(&(x as u32).to_le_bytes());
    a[4..6].copy_from_slice(&3074u16.to_le_bytes());
    a[8..12].copy_from_slice(&kind_of(x).to_le_bytes());
    a
}

pub fn adr_key(x: u64) -> AdrKey {
    let a = adr(x);
    let kind = kind_of(x);
    let mut bytes = [0u8; 12];
    let n = if kind == netadr::TYPE_IP { 6 } else { 4 };
    bytes[..n].copy_from_slice(&a[..n]);
    AdrKey { kind, bytes }
}

#[derive(Clone, Copy)]
pub struct Glue {
    pub session_nick: fn(u64) -> Nick,
    pub retire: fn(u64),
    pub forget_exempt: fn(&AdrKey),
}

impl Glue {
    pub const TEST: Glue = Glue {
        session_nick,
        retire: ignore_peer,
        forget_exempt: ignore_adr,
    };
}

fn ignore_peer(_: u64) {}

fn ignore_adr(_: &AdrKey) {}

pub fn session_nick(peer: u64) -> Nick {
    static NICKS: Mutex<Vec<u64>> = Mutex::new(Vec::new());
    if peer == 0 {
        return Nick::UNKNOWN;
    }
    let mut v = NICKS.lock().unwrap_or_else(PoisonError::into_inner);
    let at = match v.iter().position(|p| *p == peer) {
        Some(at) => at,
        None => {
            v.push(peer);
            v.len() - 1
        }
    };
    Nick::from_label(u32::try_from(at + 1).unwrap_or(0))
}

pub struct TestEnv {
    pub local: u64,
    pub out: Mutex<Vec<Packet>>,
    pub rng: AtomicU64,
    pub members: Mutex<Vec<u64>>,
    pub fires: Mutex<Vec<PeerAuthClass>>,
    pub refusals: Mutex<Vec<Refusal>>,
    pub story: Mutex<Vec<(u64, Event)>>,
    pub story_lost: AtomicU32,
    pub counts: Mutex<Vec<(Nick, PacketCount)>>,
    pub failed: Mutex<Vec<(FailKind, bool)>>,
    pub sends: AtomicUsize,
    pub im_ok: AtomicBool,
    pub netsrcs: Mutex<Vec<i32>>,
    pub password_changes: AtomicUsize,
    pub got_im: Mutex<Vec<(u64, u8, Vec<u8>)>>,
    pub got_dg: Mutex<Vec<Vec<u8>>>,
    pub open_fail: Mutex<Vec<OpenFail>>,
    pub quiet: Mutex<Vec<Quiet>>,
    pub opens: AtomicUsize,
    pub rng_fails: AtomicBool,
    pub glue: Glue,
}

impl TestEnv {
    pub fn new(local: u64) -> Self {
        Self {
            local,
            out: Mutex::new(Vec::new()),
            rng: AtomicU64::new(local ^ 0x9E37_79B9_7F4A_7C15),
            members: Mutex::new(Vec::new()),
            fires: Mutex::new(Vec::new()),
            refusals: Mutex::new(Vec::new()),
            story: Mutex::new(Vec::new()),
            story_lost: AtomicU32::new(0),
            counts: Mutex::new(Vec::new()),
            failed: Mutex::new(Vec::new()),
            sends: AtomicUsize::new(0),
            im_ok: AtomicBool::new(true),
            netsrcs: Mutex::new(Vec::new()),
            password_changes: AtomicUsize::new(0),
            got_im: Mutex::new(Vec::new()),
            got_dg: Mutex::new(Vec::new()),
            open_fail: Mutex::new(Vec::new()),
            quiet: Mutex::new(Vec::new()),
            opens: AtomicUsize::new(0),
            rng_fails: AtomicBool::new(false),
            glue: Glue::TEST,
        }
    }

    pub fn take_out(&self) -> Vec<Packet> {
        std::mem::take(&mut *self.out.lock().unwrap())
    }

    pub fn started(&self, initiator: bool) -> usize {
        self.told(Event::HsStarted { initiator })
    }

    pub fn told(&self, e: Event) -> usize {
        self.story
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, x)| *x == e)
            .count()
    }

    pub fn story_of(&self, peer: u64) -> Vec<Event> {
        self.story
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| *p == peer)
            .map(|(_, e)| *e)
            .collect()
    }
}

impl Rng for TestEnv {
    fn fill(&self, out: &mut [u8]) -> bool {
        if self.rng_fails.load(Ordering::Relaxed) {
            return false;
        }
        splitmix_fill(&self.rng, out);
        true
    }
}

impl Env for TestEnv {
    fn send_im(&self, peer: u64, im_type: u8, data: &[u8]) -> bool {
        assert_eq!(held_count(), 0, "P2P send with an auth lock held");
        self.sends.fetch_add(1, Ordering::Relaxed);
        self.out.lock().unwrap().push(Packet::Im {
            from: self.local,
            to: peer,
            im_type,
            data: data.to_vec(),
        });
        self.im_ok.load(Ordering::Relaxed)
    }

    fn send_dg(&self, netsrc: i32, adr: &[u8; NETADR_LEN], data: &[u8]) -> bool {
        assert_eq!(held_count(), 0, "datagram send with an auth lock held");
        self.sends.fetch_add(1, Ordering::Relaxed);
        self.netsrcs.lock().unwrap().push(netsrc);
        self.out.lock().unwrap().push(Packet::Dg {
            from: self.local,
            adr: *adr,
            data: data.to_vec(),
        });
        true
    }

    fn is_member(&self, peer: u64) -> bool {
        self.members.lock().unwrap().contains(&peer)
    }

    fn session_nick(&self, peer: u64) -> Nick {
        (self.glue.session_nick)(peer)
    }

    fn retire(&self, peer: u64) {
        (self.glue.retire)(peer);
    }

    fn forget_exempt(&self, adr: &AdrKey) {
        (self.glue.forget_exempt)(adr);
    }

    fn fire(&self, class: PeerAuthClass, _now_ms: u64) {
        assert_eq!(held_count(), 0);
        self.fires.lock().unwrap().push(class);
    }

    fn refusal(&self, r: Refusal, _now_ms: u64) {
        assert_eq!(held_count(), 0);
        self.refusals.lock().unwrap().push(r);
    }

    fn story(&self, peer: u64, e: Event, _now_ms: u64) {
        assert_eq!(held_count(), 0, "story recorded with an auth lock held");
        self.story.lock().unwrap().push((peer, e));
    }

    fn story_lost(&self, n: u32) {
        assert_eq!(held_count(), 0);
        self.story_lost.fetch_add(n, Ordering::Relaxed);
    }

    fn count(&self, peer: Nick, c: PacketCount) {
        assert_eq!(held_count(), 0);
        self.counts.lock().unwrap().push((peer, c));
    }

    fn failed(&self, why: FailKind, join_target: bool, _now_ms: u64) {
        assert_eq!(held_count(), 0);
        self.failed.lock().unwrap().push((why, join_target));
    }

    fn password_changed(&self) {
        assert_eq!(held_count(), 0);
        self.password_changes.fetch_add(1, Ordering::Relaxed);
    }

    fn opened(&self, peer: Nick, _now_ms: u64) {
        assert_eq!(held_count(), 0);
        self.opens.fetch_add(1, Ordering::Relaxed);
        self.counts
            .lock()
            .unwrap()
            .push((peer, PacketCount::Opened));
    }
}

pub struct Side {
    pub e: &'static Engine,
    pub prs: &'static PrsState,
    pub env: TestEnv,
}

impl Side {
    pub fn new(e: (&'static Engine, &'static PrsState), local: u64) -> Self {
        Self::with_glue(e, local, Glue::TEST)
    }

    pub fn with_glue(
        (e, prs): (&'static Engine, &'static PrsState),
        local: u64,
        glue: Glue,
    ) -> Self {
        let mut env = TestEnv::new(local);
        env.glue = glue;
        Side { e, prs, env }
    }

    pub fn local(&self) -> u64 {
        self.env.local
    }

    pub fn password(&self, pw: &[u8]) -> u32 {
        self.password_at(pw, T0)
    }

    pub fn password_at(&self, pw: &[u8], now: u64) -> u32 {
        match self.prs.configure(Some(pw), now) {
            crate::prs::Configure::Set { pw_gen } | crate::prs::Configure::Cleared { pw_gen } => {
                pw_gen
            }
            other => panic!("{other:?}"),
        }
    }

    pub fn live(&self, peer: u64) -> Option<(u32, u32, Kind, u32)> {
        let t = self.e.sessions.try_read().unwrap();
        t.live_for(peer)
            .map(|(_, s)| (s.idx_local(), s.idx_peer(), s.kind(), s.pw_gen()))
    }

    pub fn state_of(&self, idx: u32) -> Option<SessionState> {
        let t = self.e.sessions.try_read().unwrap();
        t.by_index(idx).map(|(_, s)| s.state())
    }

    pub fn pending(&self) -> (usize, usize) {
        self.e.driver.try_lock().unwrap().pending()
    }

    pub fn initiating(&self, peer: u64) -> bool {
        self.e.driver.try_lock().unwrap().initiating(peer)
    }

    pub fn flush(&self, now: u64) {
        self.e.flush(self.local(), now, &self.env);
    }

    pub fn ensure(&self, peer: u64, now: u64) -> Ensure {
        self.e.ensure(self.local(), peer, now, &self.env)
    }

    pub fn send_im(&self, to: u64, data: &[u8], now: u64) -> Sent {
        self.e
            .send_im(self.local(), to, LOBBY_IM, data, now, &self.env)
    }

    pub fn send_dg(&self, to: u64, payload: &[u8], now: u64) -> Sent {
        self.e
            .send_datagram(self.local(), to, 0, &adr(to), None, payload, now, &self.env)
    }

    pub fn receive(&self, p: Packet, now: u64) {
        match p {
            Packet::Im {
                from,
                im_type,
                data,
                ..
            } if im_type == HS_IM_TYPE => {
                if let Err(f) = self
                    .e
                    .on_handshake(self.local(), from, &data, now, &self.env)
                {
                    self.env.open_fail.lock().unwrap().push(f);
                    if let OpenFail::Fire(c) = f {
                        self.env.fires.lock().unwrap().push(c);
                    }
                }
            }
            Packet::Im {
                from,
                im_type,
                data,
                ..
            } => match self.e.open_im(from, im_type, &data, now, &self.env) {
                Ok(n) => self
                    .env
                    .got_im
                    .lock()
                    .unwrap()
                    .push((from, im_type, data[..n].to_vec())),
                Err(f) => self.env.open_fail.lock().unwrap().push(f),
            },
            Packet::Dg { from, mut data, .. } => {
                self.replay_held(now);
                match self.e.open_datagram(
                    self.local(),
                    &adr_key(from),
                    None,
                    &mut data,
                    now,
                    &self.env,
                    &|_, _| true,
                ) {
                    Ok(n) => self.env.got_dg.lock().unwrap().push(data[..n].to_vec()),
                    Err(OpenFail::Quiet(q)) => self.env.quiet.lock().unwrap().push(q),
                    Err(f) => self.env.open_fail.lock().unwrap().push(f),
                }
                self.replay_held(now);
            }
        }
    }

    pub fn replay_held(&self, now: u64) {
        let mut buf = [0u8; 0x600];
        while let Some(h) = self.e.next_held(&mut buf, now, &self.env, &|_| None) {
            let (arr, n) = (h.arrival, h.len);
            let from = crate::adr::adr_key(&arr.from).unwrap();
            let lead = usize::from(arr.lead_len);
            let wire = &mut buf[lead..lead + n];
            let inb = Inbound {
                from: &from,
                reply: Reply {
                    raw: arr.from,
                    netsrc: 0,
                },
                game_owner: None,
                arrival: Some(&arr),
                replay: true,
            };
            let tally = Tally::default();
            match self.e.open_datagram_counted(
                self.local(),
                inb,
                wire,
                now,
                &self.env,
                &|_, _| true,
                &tally,
            ) {
                Ok(n) => self.env.got_dg.lock().unwrap().push(wire[..n].to_vec()),
                Err(OpenFail::Quiet(q)) => self.env.quiet.lock().unwrap().push(q),
                Err(OpenFail::LockBusy) => return,
                Err(_) => self.env.refusals.lock().unwrap().push(Refusal::HeldStale),
            }
            if !self.e.drop_held(h.id) {
                return;
            }
        }
    }
}

pub fn to_of(p: &Packet) -> u64 {
    match p {
        Packet::Im { to, .. } => *to,
        Packet::Dg { adr: a, .. } => u64::from(u32::from_le_bytes(a[..4].try_into().unwrap())),
    }
}

pub fn round(sides: &[&Side], now: u64, keep: &dyn Fn(&Packet) -> bool) -> usize {
    for s in sides {
        drain_jobs(s.e);
        s.flush(now);
    }
    deliver(sides, now, keep)
}

pub fn deliver(sides: &[&Side], now: u64, keep: &dyn Fn(&Packet) -> bool) -> usize {
    let mut moved = 0;
    for s in sides {
        for p in s.env.take_out() {
            moved += 1;
            if !keep(&p) {
                continue;
            }
            let to = to_of(&p);
            if let Some(d) = sides.iter().find(|d| d.local() as u32 == to as u32) {
                d.receive(p, now);
            }
        }
    }
    moved
}

pub fn settle(sides: &[&Side], now: u64, keep: &dyn Fn(&Packet) -> bool) {
    for _ in 0..64 {
        let moved = round(sides, now, keep);
        let idle = sides
            .iter()
            .all(|s| s.e.rings.initiator.is_empty() && s.e.rings.responder.is_empty());
        if moved == 0 && idle {
            return;
        }
    }
    panic!("the fabric did not settle");
}

pub fn all(_: &Packet) -> bool {
    true
}

pub fn established(a: &Side, b: &Side, now: u64) {
    assert_eq!(a.ensure(b.local(), now), Ensure::Started);
    settle(&[a, b], now, &all);
    assert!(a.live(b.local()).is_some() && b.live(a.local()).is_some());
}

pub fn no_alarms(s: &Side) {
    assert!(s.env.fires.lock().unwrap().is_empty());
    let open_fail = s.env.open_fail.lock().unwrap();
    assert!(
        !open_fail.iter().any(|f| matches!(f, OpenFail::Fire(_))),
        "{open_fail:?}"
    );
}

pub fn knows_adr(s: &Side, peer: u64) -> bool {
    s.e.addr.try_lock().unwrap().owner(&adr_key(peer)).xuid() == Some(peer)
}

pub fn bind(a: &Side, b: &Side, now: u64) {
    assert!(
        a.e.addr
            .try_lock()
            .unwrap()
            .learn_verified(adr_key(b.local()), b.local(), now)
    );
    assert!(
        b.e.addr
            .try_lock()
            .unwrap()
            .learn_verified(adr_key(a.local()), a.local(), now)
    );
}

pub fn prove(a: &Side, b: &Side, now: u64) {
    let got = (
        a.env.got_dg.lock().unwrap().len(),
        b.env.got_dg.lock().unwrap().len(),
    );
    assert_eq!(a.send_dg(b.local(), &[0x10; 20], now), Sent::Sent(true));
    assert_eq!(b.send_dg(a.local(), &[0x10; 20], now), Sent::Sent(true));
    settle(&[a, b], now, &all);
    assert!(knows_adr(a, b.local()) && knows_adr(b, a.local()));
    for (s, n) in [(a, got.0), (b, got.1)] {
        let mut g = s.env.got_dg.lock().unwrap();
        assert!(g.len() > n);
        assert_eq!(g.pop().unwrap(), [0x10; 20]);
    }
}

pub fn init_bytes(idx_i: u32) -> Vec<u8> {
    static BASE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let mut v = BASE
        .get_or_init(|| {
            let y = netauth::cpace::Scalar32::from_random([7u8; 32]);
            let (_, m) = netauth::handshake::initiator_start(
                1,
                2,
                1,
                netauth::cpace::Mode::NoPassword,
                b"",
                y,
            );
            let mut buf = [0u8; netauth::limits::HS_MAX];
            let n = m.encode(&mut buf);
            buf[..n].to_vec()
        })
        .clone();
    v[4..8].copy_from_slice(&idx_i.to_le_bytes());
    v
}

pub fn hint(a: &Side, peer: u64, now: u64) {
    let mut f = vec![0x10, 0, 0, 0];
    f.extend_from_slice(&0x6EEE_EEEEu32.to_le_bytes());
    f.extend_from_slice(&[1, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8]);
    let _ = a.e.open_datagram(
        a.local(),
        &adr_key(peer),
        None,
        &mut f,
        now,
        &a.env,
        &|_, _| true,
    );
}

pub struct Held {
    release: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

pub fn hold<G>(take: impl FnOnce() -> G + Send + 'static) -> Held {
    let (release, rx) = std::sync::mpsc::channel::<()>();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();
    let thread = std::thread::spawn(move || {
        let _g = take();
        ready_tx.send(()).unwrap();
        let _ = rx.recv();
    });
    ready_rx.recv().unwrap();
    Held {
        release: Some(release),
        thread: Some(thread),
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        drop(self.release.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
