// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use game_data::caps::OOB_LINE_CAP;
use game_data::layout::MsgT;
use netauth::addrbook::AdrKey;
use netauth::geometry::{
    BUNDLE_MAX_PIECES, BundleError, E0_MARKER, EntryRange, SendFrame, Transport, e0_keys,
    send_frame, split_bundle,
};
use netauth::limits::{
    BUNDLE_PREFIX, DG_RECV_MAX, DG_SEND_BUF, HOLD_SLOTS, RECV_FAILED_SOURCES,
    RECV_MAC_REJECT_GLOBAL_MAX, RECV_MAC_REJECT_MAX, RECV_RETRY_MAX,
};
use netauth_engine::adr::{adr_key, answer_netsrc};
use netauth_engine::class::PeerAuthClass;
use netauth_engine::engine::{
    Arrival, Engine, Env, Inbound, LEAD_MAX, OpenFail, Reply, Sent, Tally,
};
use netauth_engine::event::{DropWhy, Nick, PacketCount};
use netauth_engine::locks::tolerate;
use netauth_engine::queue::NETADR_LEN;
use netauth_engine::refusal::Refusal;
use netauth_engine::seal;

use super::im::LocalSet;
use super::resolve::{DgGame, JoinHint, resolve_dest};
use crate::hooks::Hook;

pub type NetSendPacketFn = unsafe extern "system" fn(i32, i32, *const u8, *const c_void) -> u32;
pub type NetGetPacketFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> u32;
pub type BundleSendFn = unsafe extern "system" fn(i32, *mut c_void, *const c_void) -> u32;

pub static NET_SEND_PACKET: Hook<NetSendPacketFn> =
    Hook::new("hkNET_SendPacket", game_data::addr::NET_SEND_PACKET).protective();

pub static NET_GET_PACKET: Hook<NetGetPacketFn> =
    Hook::new("hkNET_GetPacket", game_data::addr::NET_GET_PACKET).protective();

pub static NET_BUNDLE_SEND: Hook<BundleSendFn> =
    Hook::new("hkNET_BundleSend", game_data::addr::NET_BUNDLE_SEND).protective();

/// Both network branches consume exactly the datagram they returned and stop when none is pending,
/// so a retry after restoring the message's data pointer is safe.
fn retry_for(adr: &[u8; NETADR_LEN]) -> bool {
    seal::transport_of(adr).is_some()
}

pub struct Ctx<'a, E: Env, G: DgGame> {
    pub e: &'a Engine,
    pub env: &'a E,
    pub g: &'a G,
    pub hint: &'a JoinHint,
    pub locals: LocalSet,
    pub refresh_locals: &'a dyn Fn() -> Option<LocalSet>,
    pub now_ms: u64,
    pub exempt: &'a dyn Fn(&AdrKey) -> bool,
}

impl<E: Env, G: DgGame> Ctx<'_, E, G> {
    fn refuse(&self, r: Refusal) -> u32 {
        self.env.refusal(r, self.now_ms);
        0
    }
}

/// Loopback, non-network and exempt addresses go to `original` untouched. Otherwise the result is
/// the transport's (sent), 1 (queued behind a handshake) or 0 (refused, nothing sent).
pub fn send_packet<E: Env, G: DgGame>(
    cx: &Ctx<'_, E, G>,
    netsrc: i32,
    adr: &[u8; NETADR_LEN],
    payload: Option<&[u8]>,
    original: impl FnOnce() -> u32,
) -> u32 {
    if let Some(l) = cx.locals.identity() {
        cx.e.flush(l, cx.now_ms, cx.env);
    }
    let Some(t) = seal::transport_of(adr) else {
        return original();
    };
    let Some(key) = adr_key(adr) else {
        return cx.refuse(Refusal::DatagramUnresolved);
    };
    if (cx.exempt)(&key) {
        return original();
    }
    let Some(payload) = payload.filter(|p| !p.is_empty() && send_frame(p, t) != SendFrame::Refuse)
    else {
        return cx.refuse(Refusal::DatagramNoRoom);
    };
    let Some(local) = cx.locals.identity() else {
        return cx.refuse(Refusal::DatagramUnresolved);
    };
    let Some(peer) = resolve_dest(payload, &key, cx.e, cx.g, cx.hint, cx.now_ms) else {
        return cx.refuse(Refusal::DatagramUnresolved);
    };
    let owner = cx.g.table_owner(&key);
    match cx
        .e
        .send_datagram(local, peer, netsrc, adr, owner, payload, cx.now_ms, cx.env)
    {
        Sent::Sent(ok) => u32::from(ok),
        Sent::Queued => 1,
        Sent::Refused(_) => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Accept(usize),
    Reject { retry: bool },
    Busy,
}

#[derive(Default)]
pub struct RecvCall {
    pub macs: u32,
    fails: usize,
    failed: [Option<AdrKey>; RECV_FAILED_SOURCES],
    overflow: bool,
}

impl RecvCall {
    fn listed(&self, k: &AdrKey) -> bool {
        self.failed.iter().flatten().any(|f| f == k)
    }

    pub fn skips(&self, k: &AdrKey) -> bool {
        self.fails >= RECV_MAC_REJECT_MAX
            && (self.listed(k) || (self.overflow && self.fails >= RECV_MAC_REJECT_GLOBAL_MAX))
    }

    fn note_fail(&mut self, k: AdrKey) {
        self.fails = self.fails.saturating_add(1);
        if self.listed(&k) {
            return;
        }
        match self.failed.iter_mut().find(|f| f.is_none()) {
            Some(f) => *f = Some(k),
            None => self.overflow = true,
        }
    }
}

const OOB_MARKER: [u8; 4] = [0xFF; 4];
const STEAM_AUTH: &[u8] = b"steamauth";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Claim {
    None,
    Xuid(u64),
    Unreadable,
}

/// The identity a `steamauth` claims (its first `u64` after the command line), parsed exactly as
/// the server reads the line. Anything this parser might read differently fails closed.
fn steam_auth_claim(payload: &[u8]) -> Claim {
    let Some(rest) = payload.strip_prefix(&OOB_MARKER) else {
        return Claim::None;
    };
    let end = rest.iter().position(|&b| b == 0 || b == b'\n');
    let line_len = end.unwrap_or(rest.len());
    let stored = rest.get(..line_len.min(OOB_LINE_CAP)).unwrap_or(&[]);
    let token = stored
        .split(|&b| b <= b' ')
        .find(|t| !t.is_empty())
        .unwrap_or(&[]);
    let plain = !token.is_empty()
        && token
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_');
    if plain && !token.eq_ignore_ascii_case(STEAM_AUTH) {
        return Claim::None;
    }
    if !plain {
        let mentions = stored
            .windows(STEAM_AUTH.len())
            .any(|w| w.eq_ignore_ascii_case(STEAM_AUTH));
        return if mentions {
            Claim::Unreadable
        } else {
            Claim::None
        };
    }
    if line_len >= OOB_LINE_CAP {
        return Claim::Unreadable;
    }
    end.and_then(|e| e.checked_add(1))
        .and_then(|i| rest.get(i..))
        .and_then(|after| after.first_chunk::<8>())
        .map_or(Claim::Unreadable, |b| Claim::Xuid(u64::from_le_bytes(*b)))
}

/// A fragment's sender id must be the peer and its destination key a local player (the game drops
/// every other key, join messages included); a `steamauth` must claim the peer.
pub fn check_ids(payload: &[u8], peer: u64, locals: &LocalSet) -> bool {
    if payload.first() == Some(&E0_MARKER) {
        return e0_keys(payload).is_some_and(|k| k.src_id == peer && locals.contains(k.dest_key));
    }
    match steam_auth_claim(payload) {
        Claim::None => true,
        Claim::Xuid(x) => x == peer,
        Claim::Unreadable => false,
    }
}

pub fn judge_received<E: Env, G: DgGame>(
    cx: &Ctx<'_, E, G>,
    arrival: &Arrival,
    wire: Option<&mut [u8]>,
    call: &mut RecvCall,
) -> Verdict {
    match wire {
        Some(w) => open_received_at(cx, arrival, w, call, false),
        None => {
            cx.env.fire(PeerAuthClass::DatagramLength, cx.now_ms);
            Verdict::Reject {
                retry: retry_for(&arrival.from),
            }
        }
    }
}

/// Verifies one datagram in place, firing the class on rejection; an exempt source passes stock.
/// A `replay` is a held datagram handed back: judged as on arrival, but a refusal is only counted,
/// never fired (it was authenticated when it arrived).
fn open_received_at<E: Env, G: DgGame>(
    cx: &Ctx<'_, E, G>,
    arrival: &Arrival,
    wire: &mut [u8],
    call: &mut RecvCall,
    replay: bool,
) -> Verdict {
    super::sender::set(0);
    let from = &arrival.from;
    let retry = retry_for(from);
    let reject = |c: PeerAuthClass| {
        if replay {
            cx.env.refusal(Refusal::HeldStale, cx.now_ms);
        } else {
            cx.env.fire(c, cx.now_ms);
        }
        Verdict::Reject { retry }
    };
    if wire.len() > DG_RECV_MAX {
        return reject(PeerAuthClass::DatagramLength);
    }
    let Some(key) = adr_key(from) else {
        return reject(PeerAuthClass::DatagramNoSession);
    };
    if (cx.exempt)(&key) {
        return Verdict::Accept(wire.len());
    }
    let Some(local) = cx.locals.identity() else {
        return reject(PeerAuthClass::DatagramNoSession);
    };
    if !replay && call.skips(&key) {
        return reject(PeerAuthClass::DatagramTag);
    }
    let owner = cx.g.table_owner(&key);
    let tally = Tally::default();
    let reply = Reply {
        raw: *from,
        netsrc: answer_netsrc(arrival.netsrc()),
    };
    let held = (usize::from(arrival.lead_len) <= LEAD_MAX).then_some(arrival);
    let open = |locals: LocalSet, wire: &mut [u8]| {
        tally.who.set(Nick::UNKNOWN);
        let identity = |peer: u64, before: &[u8]| check_ids(before, peer, &locals);
        let inb = Inbound {
            from: &key,
            reply,
            game_owner: owner,
            arrival: held,
            replay,
        };
        cx.e.open_datagram_counted(local, inb, wire, cx.now_ms, cx.env, &identity, &tally)
    };
    let mut r = open(cx.locals, wire);
    if r == Err(OpenFail::Fire(PeerAuthClass::DatagramIdentity))
        && tally.macs.get() > 0
        && e0_keys(wire).is_some_and(|k| !cx.locals.contains(k.dest_key))
        && let Some(fresh) = (cx.refresh_locals)()
        && fresh != cx.locals
    {
        r = open(fresh, wire);
    }
    call.macs = call.macs.saturating_add(tally.macs.get());
    match r {
        Ok(n) => {
            cx.env.opened(tally.who.get(), cx.now_ms);
            let fragment = wire.get(..n).and_then(e0_keys);
            super::sender::set(fragment.map_or(0, |k| k.src_id));
            Verdict::Accept(n)
        }
        Err(OpenFail::Fire(c)) => {
            if replay {
                return reject(c);
            }
            if tally.macs.get() > 0 {
                call.note_fail(key);
            }
            let who = tally.who.get();
            if who != Nick::UNKNOWN {
                cx.env.count(who, PacketCount::Dropped(DropWhy::of(c)));
            }
            reject(c)
        }
        Err(OpenFail::LockBusy) => Verdict::Busy,
        Err(OpenFail::Quiet(_)) => Verdict::Reject { retry },
    }
}

/// The oldest held datagram whose source is now its peer's, written into `buf` (the game's
/// receive buffer) as the original would have and judged again like a live one: same tag, same
/// replay window. It leaves the hold only once judged: a busy lock leaves it, and those behind it,
/// for the next call. Returns how it arrived and the length the game should see.
pub fn replay_held<E: Env, G: DgGame>(
    cx: &Ctx<'_, E, G>,
    buf: &mut [u8],
) -> Option<(Arrival, usize)> {
    for _ in 0..HOLD_SLOTS {
        let h =
            cx.e.next_held(buf, cx.now_ms, cx.env, &|k| cx.g.table_owner(k))?;
        let lead = usize::from(h.arrival.lead_len);
        let wire = buf.get_mut(lead..lead.checked_add(h.len)?)?;
        let v = open_received_at(cx, &h.arrival, wire, &mut RecvCall::default(), true);
        if v == Verdict::Busy {
            return None;
        }
        let removed = cx.e.drop_held(h.id);
        if let Verdict::Accept(keep) = v {
            return Some((h.arrival, keep));
        }
        if !removed {
            return None;
        }
    }
    None
}

#[derive(Default)]
pub struct Replayer {
    seen: Option<u32>,
}

impl Replayer {
    pub fn next<E: Env, G: DgGame>(
        &mut self,
        cx: &Ctx<'_, E, G>,
        buf: &mut [u8],
    ) -> Option<(Arrival, usize)> {
        if !cx.e.holding() {
            return None;
        }
        let p = cx.e.proofs();
        if self.seen == Some(p) {
            return None;
        }
        self.seen = Some(p);
        replay_held(cx, buf)
    }
}

pub trait RecvGame {
    fn msg(&self) -> MsgT;
    fn set_data(&mut self, data: usize);
    fn set_cursize(&mut self, n: u32);
    fn set_readcount(&mut self, n: u32);
    fn set_target_local_net_id(&mut self, id: i32);
    fn source(&self) -> [u8; NETADR_LEN];
    fn set_source(&mut self, adr: &[u8; NETADR_LEN]);
    fn original(&mut self) -> u32;
    fn bytes(&mut self, addr: usize, len: usize) -> &mut [u8];
}

/// Drops a rejected datagram (restoring the message) and reads the next where the branch allows.
/// Before each read, `replay` may hand back a held datagram instead, written into the message's
/// buffer; it then returns as the original would have, with `from` and the fields it sets.
pub fn get_packet_loop(
    g: &mut impl RecvGame,
    mut judge: impl FnMut(Option<&mut [u8]>, &Arrival) -> Verdict,
    mut replay: impl FnMut(&mut [u8]) -> Option<(Arrival, usize)>,
) -> u32 {
    super::sender::set(0);
    let saved = g.msg();
    for _ in 0..RECV_RETRY_MAX {
        if saved.data != 0
            && saved.maxsize > 0
            && let Some((arr, keep)) = replay(g.bytes(saved.data, saved.maxsize as usize))
        {
            let lead = usize::from(arr.lead_len);
            let room = (saved.maxsize as usize).saturating_sub(lead);
            let keep = u32::try_from(keep.min(room)).unwrap_or(0);
            g.set_source(&arr.from);
            g.set_data(saved.data.saturating_add(lead));
            g.set_cursize(keep);
            g.set_readcount(arr.msg.readcount);
            g.set_target_local_net_id(arr.msg.target_local_net_id);
            return 1;
        }
        let r = g.original();
        if !super::original_bool(r) {
            return r;
        }
        let m = g.msg();
        let n = m.cursize as usize;
        let mut arr = Arrival {
            from: g.source(),
            lead: [0; LEAD_MAX],
            lead_len: u8::MAX,
            msg: m,
        };
        if let Some(l) = m.data.checked_sub(saved.data).filter(|l| *l <= LEAD_MAX)
            && m.data != 0
            && saved.data != 0
            && l <= saved.maxsize as usize
            && let (Some(d), Ok(len)) = (arr.lead.get_mut(..l), u8::try_from(l))
        {
            d.copy_from_slice(g.bytes(saved.data, l));
            arr.lead_len = len;
        }
        let wire = if m.data == 0 || n > DG_RECV_MAX || m.cursize > m.maxsize {
            None
        } else {
            Some(g.bytes(m.data, n))
        };
        match judge(wire, &arr) {
            Verdict::Accept(keep) => {
                g.set_cursize(u32::try_from(keep).unwrap_or(0).min(m.cursize));
                return r;
            }
            v @ (Verdict::Reject { .. } | Verdict::Busy) => {
                g.set_data(saved.data);
                g.set_cursize(saved.cursize);
                if v != (Verdict::Reject { retry: true }) {
                    return 0;
                }
            }
        }
    }
    0
}

pub fn get_packet_local_only(g: &mut impl RecvGame) -> u32 {
    get_packet_loop(
        g,
        |_, arr| {
            if seal::is_loopback(&arr.from) {
                Verdict::Accept(arr.msg.cursize as usize)
            } else {
                Verdict::Reject {
                    retry: retry_for(&arr.from),
                }
            }
        },
        |_| None,
    )
}

pub fn send_bundle(
    bundle: &[u8],
    t: Transport,
    mut send: impl FnMut(&[u8]) -> bool,
) -> Result<bool, Refusal> {
    let mut pieces = [EntryRange::default(); BUNDLE_MAX_PIECES];
    let n = split_bundle(bundle, t, &mut pieces).map_err(|e| match e {
        BundleError::Malformed => Refusal::BundleMalformed,
        BundleError::Unframeable => Refusal::DatagramNoRoom,
    })?;
    let prefix = bundle
        .get(..BUNDLE_PREFIX)
        .ok_or(Refusal::BundleMalformed)?;
    let mut buf = [0u8; DG_SEND_BUF];
    for r in pieces.get(..n).ok_or(Refusal::BundleMalformed)? {
        let body = bundle.get(r.start..r.end).ok_or(Refusal::BundleMalformed)?;
        let len = BUNDLE_PREFIX
            .checked_add(body.len())
            .ok_or(Refusal::DatagramNoRoom)?;
        let piece = buf.get_mut(..len).ok_or(Refusal::DatagramNoRoom)?;
        let (p, b) = piece.split_at_mut(BUNDLE_PREFIX);
        p.copy_from_slice(prefix);
        b.copy_from_slice(body);
        if !send(piece) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub trait BundleGame {
    fn exempt(&self, k: &AdrKey) -> bool;
    fn bytes(&self, addr: usize, len: usize) -> &[u8];
    fn pass(&self) -> u32;
    fn send_piece(&self, copy: MsgT, piece: &[u8]) -> u32;
    fn refused(&self, r: Refusal);
}

pub fn bundle(adr: &[u8; NETADR_LEN], m: MsgT, g: &impl BundleGame) -> u32 {
    let Some(t) = seal::transport_of(adr) else {
        return g.pass();
    };
    let n = m.cursize as usize;
    if adr_key(adr).is_some_and(|k| g.exempt(&k))
        || m.data == 0
        || n > DG_SEND_BUF
        || m.cursize > m.maxsize
    {
        return g.pass();
    }
    let bytes = g.bytes(m.data, n);
    if send_frame(bytes, t) != SendFrame::Refuse {
        return g.pass();
    }
    let r = send_bundle(bytes, t, |piece| {
        let Ok(len) = u32::try_from(piece.len()) else {
            return false;
        };
        let mut copy = m;
        copy.cursize = len;
        copy.maxsize = len;
        super::original_bool(g.send_piece(copy, piece))
    });
    match r {
        Ok(ok) => u32::from(ok),
        Err(refusal) => {
            g.refused(refusal);
            0
        }
    }
}

pub const LOCALS_TTL_MS: u64 = 250;

pub const LOCALS_REFRESH_MIN_MS: u64 = 50;

pub struct TtlCache<T: Copy> {
    inner: std::sync::Mutex<Option<(u64, T)>>,
}

impl<T: Copy> TtlCache<T> {
    pub const fn new() -> Self {
        Self {
            inner: std::sync::Mutex::new(None),
        }
    }

    pub fn refresh(&self, now_ms: u64, load: impl FnOnce() -> T) -> Option<T> {
        let mut g = tolerate(self.inner.try_lock())?;
        if let Some((at, _)) = *g
            && now_ms
                .checked_sub(at)
                .is_none_or(|d| d < LOCALS_REFRESH_MIN_MS)
        {
            return None;
        }
        let v = load();
        *g = Some((now_ms, v));
        Some(v)
    }

    pub fn get(&self, now_ms: u64, load: impl FnOnce() -> T) -> T {
        let Some(mut g) = tolerate(self.inner.try_lock()) else {
            return load();
        };
        match *g {
            Some((at, v)) if now_ms.checked_sub(at).is_some_and(|d| d < LOCALS_TTL_MS) => v,
            _ => {
                let v = load();
                *g = Some((now_ms, v));
                v
            }
        }
    }
}

impl<T: Copy> Default for TtlCache<T> {
    fn default() -> Self {
        Self::new()
    }
}

pub struct ImageMemory<D: game_data::Memory> {
    pub direct: D,
    pub range: Option<(usize, usize)>,
}

impl<D: game_data::Memory> game_data::Memory for ImageMemory<D> {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
        let inside = self.range.is_some_and(|(lo, hi)| {
            addr >= lo && addr.checked_add(out.len()).is_some_and(|e| e <= hi)
        });
        if inside {
            self.direct.read(addr, out)
        } else {
            Err(game_data::Unreadable { addr })
        }
    }
}

// NET-045: Forged traffic, password guessing and players posing as others.
pub unsafe extern "system" fn hk_net_send_packet(
    netsrc: i32,
    len: i32,
    data: *const u8,
    to: *const c_void,
) -> u32 {
    let Some(f) = NET_SEND_PACKET.original() else {
        return 0;
    };
    #[cfg(windows)]
    if super::mode() == super::AuthMode::Ready && !to.is_null() {
        // SAFETY: the game's own arguments, forwarded.
        return unsafe { live::send(f, netsrc, len, data, to) };
    }
    // SAFETY: the trampoline for this hook, called with the arguments the game passed.
    unsafe { f(netsrc, len, data, to) }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RecvRoute {
    Auth,
    LocalOnly,
    PassThrough,
}

#[cfg(any(windows, test))]
fn recv_route(mode: super::AuthMode, has_args: bool) -> RecvRoute {
    if !has_args {
        RecvRoute::PassThrough
    } else if mode.refuses_remote() {
        RecvRoute::LocalOnly
    } else {
        RecvRoute::Auth
    }
}

// NET-045: Forged traffic, password guessing and players posing as others.
pub unsafe extern "system" fn hk_net_get_packet(from: *mut c_void, msg: *mut c_void) -> u32 {
    let Some(f) = NET_GET_PACKET.original() else {
        return 0;
    };
    #[cfg(windows)]
    match recv_route(super::mode(), !from.is_null() && !msg.is_null()) {
        // SAFETY: the game's own arguments, forwarded.
        RecvRoute::Auth => return unsafe { live::get(f, from, msg) },
        // SAFETY: the game's own arguments, forwarded.
        RecvRoute::LocalOnly => return unsafe { live::get_local_only(f, from, msg) },
        RecvRoute::PassThrough => {}
    }
    // SAFETY: the trampoline for this hook, called with the arguments the game passed.
    unsafe { f(from, msg) }
}

// NET-045: Forged traffic, password guessing and players posing as others.
pub unsafe extern "system" fn hk_net_bundle_send(
    controller: i32,
    msg: *mut c_void,
    to: *const c_void,
) -> u32 {
    let Some(f) = NET_BUNDLE_SEND.original() else {
        return 0;
    };
    #[cfg(windows)]
    if super::mode() == super::AuthMode::Ready && !to.is_null() && !msg.is_null() {
        // SAFETY: the game's own arguments, forwarded.
        return unsafe { live::bundle(f, controller, msg, to) };
    }
    // SAFETY: the trampoline for this hook, called with the arguments the game passed.
    unsafe { f(controller, msg, to) }
}

#[cfg(windows)]
pub mod live {
    use super::*;
    use crate::hooks::game_fn;
    use crate::mem::{DirectMemory, ProbedMemory};
    use crate::net::auth::ENGINE;
    use crate::net::auth::dedicated;
    use crate::net::auth::live::LiveEnv;
    use crate::net::auth::resolve::{GameTables, JOIN_HINT, TableSnapshot};
    use crate::net::carried_member::SessionFn;

    use crate::net::live::now_ms;

    static IMAGE: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
    static POOL: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);

    /// Probes and resolves at install, so no hook ever does, least of all under an auth lock.
    pub fn warm() {
        let _ = IMAGE.get_or_init(|| {
            let base = crate::state::GAME.get()?.base;
            let ids = game_data::build_detect::report_ids(&ProbedMemory, base)?;
            Some((base, base.checked_add(ids.size_of_image as usize)?))
        });
        if let Some(p) = crate::hooks::game_ptr(game_data::addr::ACTIVE_CLIENT_POOL) {
            POOL.store(p.as_ptr() as usize, core::sync::atomic::Ordering::Release);
        }
    }

    fn image() -> Option<(usize, usize)> {
        IMAGE.get().copied().flatten()
    }

    fn table_memory() -> ImageMemory<DirectMemory> {
        ImageMemory {
            // SAFETY: reads stay inside the mapped image, which stays mapped for the process.
            direct: unsafe { DirectMemory::trusting() },
            range: image(),
        }
    }

    fn tables<'m>(mem: &'m ImageMemory<DirectMemory>) -> GameTables<'m, ImageMemory<DirectMemory>> {
        let mut sessions = [0usize; 2];
        // SAFETY: LOBBY_SESSION_GET_SESSION is `LobbySession*(i32)`.
        let get = unsafe { game_fn::<SessionFn>(game_data::addr::LOBBY_SESSION_GET_SESSION) };
        if let Some(get) = get {
            for (lt, s) in (0i32..).zip(sessions.iter_mut()) {
                // SAFETY: a pure lookup; any type is accepted.
                *s = unsafe { get(lt) } as usize;
            }
        }
        let pool = POOL.load(core::sync::atomic::Ordering::Acquire);
        GameTables {
            mem,
            sessions,
            pool,
        }
    }

    fn snapshot() -> TableSnapshot {
        tables(&table_memory()).snapshot()
    }

    std::thread_local! {
        static CURRENT: core::cell::RefCell<Option<TableSnapshot>> =
            const { core::cell::RefCell::new(None) };
    }

    struct Published(Option<TableSnapshot>);

    fn publish(snap: &TableSnapshot) -> Published {
        Published(
            CURRENT
                .try_with(|c| c.try_borrow_mut().ok().and_then(|mut c| c.replace(*snap)))
                .ok()
                .flatten(),
        )
    }

    impl Drop for Published {
        fn drop(&mut self) {
            let prev = self.0.take();
            let _ = CURRENT.try_with(|c| {
                if let Ok(mut c) = c.try_borrow_mut() {
                    *c = prev;
                }
            });
        }
    }

    pub fn is_member_or_host(xuid: u64) -> bool {
        let snap = CURRENT
            .try_with(|c| {
                c.try_borrow()
                    .ok()
                    .and_then(|s| s.map(|s| s.is_member_or_host(xuid)))
            })
            .ok()
            .flatten();
        snap.unwrap_or_else(|| tables(&table_memory()).has_identity(xuid))
    }

    /// The host of each lobby, us included; 0 for none.
    pub fn hosts() -> [u64; 2] {
        tables(&table_memory()).hosts()
    }

    pub fn remote_hosts(locals: &[u64]) -> crate::net::vouch::Hosts {
        tables(&table_memory()).remote_hosts(locals)
    }

    /// Everyone else in our lobbies, sorted.
    pub fn players(locals: &[u64]) -> Vec<u64> {
        let mut all: Vec<u64> = snapshot()
            .players()
            .filter(|x| !locals.contains(x))
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    pub fn is_guest(locals: &[u64], xuid: u64) -> bool {
        tables(&table_memory()).is_guest(locals, xuid)
    }

    static LOCALS: TtlCache<LocalSet> = TtlCache::new();

    fn locals(now: u64) -> LocalSet {
        LOCALS.get(now, || LocalSet::new(crate::net::live::local_xuids()))
    }

    fn refresh_locals() -> Option<LocalSet> {
        LOCALS.refresh(now_ms(), || LocalSet::new(crate::net::live::local_xuids()))
    }

    /// An address the game's tables give to a player is never exempt (and ends the record).
    fn exempt(g: &TableSnapshot, k: &AdrKey) -> bool {
        dedicated::active() && dedicated::exempt_unless_owned(k, g.player_at(k))
    }

    fn read_adr(p: *const c_void) -> [u8; NETADR_LEN] {
        // SAFETY: the caller's netadr, the 16 bytes every transport copies whole.
        unsafe { p.cast::<[u8; NETADR_LEN]>().read_unaligned() }
    }

    /// # Safety
    /// The game's `NET_SendPacket` arguments; `to` non-null.
    pub unsafe fn send(
        f: NetSendPacketFn,
        netsrc: i32,
        len: i32,
        data: *const u8,
        to: *const c_void,
    ) -> u32 {
        let adr = read_adr(to);
        let n = usize::try_from(len).unwrap_or(0);
        let payload = (!data.is_null() && n > 0 && n <= DG_SEND_BUF).then(|| {
            // SAFETY: the game hands the send `len` bytes at `data`.
            unsafe { core::slice::from_raw_parts(data, n) }
        });
        let now = now_ms();
        let g = snapshot();
        let _p = publish(&g);
        let cx = Ctx {
            e: &ENGINE,
            env: &LiveEnv,
            g: &g,
            hint: &JOIN_HINT,
            locals: locals(now),
            refresh_locals: &refresh_locals,
            now_ms: now,
            exempt: &|k| exempt(&g, k),
        };
        // SAFETY: the trampoline, with the game's own arguments.
        send_packet(&cx, netsrc, &adr, payload, || unsafe {
            f(netsrc, len, data, to)
        })
    }

    /// # Safety
    /// The game's `NET_GetPacket` arguments, both non-null.
    pub unsafe fn get(f: NetGetPacketFn, from: *mut c_void, msg: *mut c_void) -> u32 {
        let now = now_ms();
        let g = snapshot();
        let _p = publish(&g);
        let cx = Ctx {
            e: &ENGINE,
            env: &LiveEnv,
            g: &g,
            hint: &JOIN_HINT,
            locals: locals(now),
            refresh_locals: &refresh_locals,
            now_ms: now,
            exempt: &|k| exempt(&g, k),
        };
        let mut call = RecvCall::default();
        let mut held = Replayer::default();
        get_packet_loop(
            &mut LiveRecv { f, from, msg },
            |wire, arr| judge_received(&cx, arr, wire, &mut call),
            |buf| held.next(&cx, buf),
        )
    }

    /// # Safety
    /// As [`get`].
    pub unsafe fn get_local_only(f: NetGetPacketFn, from: *mut c_void, msg: *mut c_void) -> u32 {
        get_packet_local_only(&mut LiveRecv { f, from, msg })
    }

    /// # Safety
    /// The bundle sender's arguments, `msg` and `to` non-null.
    pub unsafe fn bundle(
        f: BundleSendFn,
        controller: i32,
        msg: *mut c_void,
        to: *const c_void,
    ) -> u32 {
        let adr = read_adr(to);
        // SAFETY: the game's msg_t.
        let m = unsafe { msg.cast::<MsgT>().read_unaligned() };
        super::bundle(
            &adr,
            m,
            &LiveBundle {
                f,
                controller,
                msg,
                to,
            },
        )
    }

    struct LiveRecv {
        f: NetGetPacketFn,
        from: *mut c_void,
        msg: *mut c_void,
    }

    impl LiveRecv {
        fn msg_ptr(&self) -> *mut MsgT {
            self.msg.cast()
        }
    }

    impl RecvGame for LiveRecv {
        fn msg(&self) -> MsgT {
            // SAFETY: the game's msg_t, valid for the hook call.
            unsafe { self.msg_ptr().read_unaligned() }
        }
        fn set_data(&mut self, data: usize) {
            // SAFETY: as above; one field the original sets.
            unsafe { core::ptr::addr_of_mut!((*self.msg_ptr()).data).write_unaligned(data) }
        }
        fn set_cursize(&mut self, n: u32) {
            // SAFETY: as above.
            unsafe { core::ptr::addr_of_mut!((*self.msg_ptr()).cursize).write_unaligned(n) }
        }
        fn set_readcount(&mut self, n: u32) {
            // SAFETY: as above.
            unsafe { core::ptr::addr_of_mut!((*self.msg_ptr()).readcount).write_unaligned(n) }
        }
        fn set_target_local_net_id(&mut self, id: i32) {
            // SAFETY: as above.
            unsafe {
                core::ptr::addr_of_mut!((*self.msg_ptr()).target_local_net_id).write_unaligned(id)
            }
        }
        fn source(&self) -> [u8; NETADR_LEN] {
            // SAFETY: the game's netadr, which the original writes whole.
            unsafe { self.from.cast::<[u8; NETADR_LEN]>().read_unaligned() }
        }
        fn set_source(&mut self, adr: &[u8; NETADR_LEN]) {
            // SAFETY: as above.
            unsafe { self.from.cast::<[u8; NETADR_LEN]>().write_unaligned(*adr) }
        }
        fn original(&mut self) -> u32 {
            // SAFETY: the trampoline, with the game's own arguments.
            unsafe { (self.f)(self.from, self.msg) }
        }
        fn bytes(&mut self, addr: usize, len: usize) -> &mut [u8] {
            // SAFETY: the core names only bytes of this message, which nothing else refers to.
            unsafe { core::slice::from_raw_parts_mut(addr as *mut u8, len) }
        }
    }

    struct LiveBundle {
        f: BundleSendFn,
        controller: i32,
        msg: *mut c_void,
        to: *const c_void,
    }

    impl BundleGame for LiveBundle {
        fn exempt(&self, k: &AdrKey) -> bool {
            exempt(&snapshot(), k)
        }
        fn bytes(&self, addr: usize, len: usize) -> &[u8] {
            // SAFETY: the bundle's `cursize` bytes at `data`, checked by the core first.
            unsafe { core::slice::from_raw_parts(addr as *const u8, len) }
        }
        fn pass(&self) -> u32 {
            // SAFETY: the trampoline, with the game's own arguments.
            unsafe { (self.f)(self.controller, self.msg, self.to) }
        }
        fn send_piece(&self, mut copy: MsgT, piece: &[u8]) -> u32 {
            copy.data = piece.as_ptr() as usize;
            // SAFETY: the trampoline with the game's args and a msg_t over the live piece.
            unsafe { (self.f)(self.controller, (&raw mut copy).cast(), self.to) }
        }
        fn refused(&self, r: Refusal) {
            super::super::diag::note_refusal(r);
        }
    }
}

#[cfg(test)]
mod tests;
