// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering, fence};

use game_data::layout::netadr;
use netauth::addrbook::{AddrBook, AdrKey};
use netauth_engine::adr::{NETADR_LEN, adr_key};
use netauth_engine::event::{Event, Nick};

use crate::hooks::Hook;
use crate::net::steam_id::is_game_server_id;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Record {
    Set,
    RefusedSettingOff,
    RefusedKnownPeer,
    RefusedAddress,
    RefusedBusy,
    Unavailable,
}

pub const INITIATION_SET: [&str; 1] = [CONNECT_HOOK_NAME];

pub const CONNECT_HOOK_NAME: &str = "hkLobbyJoinSource_IP";

pub const PENDING_MS: u64 = 30 * 1000;

pub const LOBBY_MS: u64 = 10 * 60 * 1000;

pub const CONNECT_TEXT_MAX: usize = 64;
const _: () = assert!(CONNECT_TEXT_MAX >= game_data::caps::CONNECT_ADDRESS_BUF);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ClientConn {
    pub connected_or_connecting: bool,
    pub target: Option<AdrKey>,
}

impl ClientConn {
    fn is_at(&self, rec: (u64, u64)) -> bool {
        self.connected_or_connecting && self.target.is_some_and(|t| pack(&t) == rec)
    }
}

pub const MSG_UNAVAILABLE: &str = "auth: dedicated-server exemption unavailable (local connect hooks not installed); behaves as off";

const WRITE_TRIES: u32 = 64;
const READ_TRIES: u32 = 4;

pub struct Dedicated {
    enabled: AtomicBool,
    available: AtomicBool,
    epoch: AtomicU64,
    seq: AtomicU64,
    w0: AtomicU64,
    w1: AtomicU64,
    rec_epoch: AtomicU64,
    set_ms: AtomicU64,
    old0: AtomicU64,
    old1: AtomicU64,
    old_epoch: AtomicU64,
    seen_epoch: AtomicU64,
    bound_id: AtomicU64,
    bound_epoch: AtomicU64,
    binding: AtomicBool,
    joined_epoch: AtomicU64,
    joined_ms: AtomicU64,
    used_epoch: AtomicU64,
}

fn tell(e: Event) {
    super::story::record(Nick::UNKNOWN, e);
}

#[derive(Clone, Copy)]
struct Live {
    w: (u64, u64),
    epoch: u64,
    set_ms: u64,
    old: (u64, u64),
}

fn pack(a: &AdrKey) -> (u64, u64) {
    let [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11] = a.bytes;
    (
        u64::from(a.kind) | (u64::from(u32::from_le_bytes([b0, b1, b2, b3])) << 32),
        u64::from_le_bytes([b4, b5, b6, b7, b8, b9, b10, b11]),
    )
}

/// The packed `target`, or zeros for none; no key packs to zeros.
fn old_words(target: Option<&AdrKey>) -> (u64, u64) {
    target.map_or((0, 0), pack)
}

/// Whether a record for `rec` also covers `other`: a Demonware record covers every address with its
/// IPv4, an IP record its own endpoint and its IPv4's Demonware key.
pub fn covers(rec: &AdrKey, other: &AdrKey) -> bool {
    covers_packed(pack(rec), other)
}

fn covers_packed(rec: (u64, u64), other: &AdrKey) -> bool {
    let o = pack(other);
    let ipv4 = other.kind == netadr::TYPE_IP || other.kind == netadr::TYPE_DEMONWARE;
    let same_ip = ipv4 && rec.0 >> 32 == o.0 >> 32;
    match u32::try_from(rec.0 & u64::from(u32::MAX)).unwrap_or(0) {
        netadr::TYPE_DEMONWARE => same_ip,
        _ => rec == o || (same_ip && other.kind == netadr::TYPE_DEMONWARE),
    }
}

pub fn book_covers(book: &AddrBook, adr: &AdrKey) -> bool {
    book.any_adr(|k| covers(adr, k))
}

fn eligible(a: &AdrKey) -> bool {
    let [b0, b1, b2, b3, ..] = a.bytes;
    (a.kind == netadr::TYPE_IP || a.kind == netadr::TYPE_DEMONWARE)
        && [b0, b1, b2, b3] != [0; 4]
        && b0 != 127
}

impl Dedicated {
    pub const fn new() -> Self {
        Self {
            enabled: AtomicBool::new(false),
            available: AtomicBool::new(false),
            epoch: AtomicU64::new(1),
            seq: AtomicU64::new(0),
            w0: AtomicU64::new(0),
            w1: AtomicU64::new(0),
            rec_epoch: AtomicU64::new(0),
            set_ms: AtomicU64::new(0),
            old0: AtomicU64::new(0),
            old1: AtomicU64::new(0),
            old_epoch: AtomicU64::new(0),
            seen_epoch: AtomicU64::new(0),
            bound_id: AtomicU64::new(0),
            bound_epoch: AtomicU64::new(0),
            binding: AtomicBool::new(false),
            joined_epoch: AtomicU64::new(0),
            joined_ms: AtomicU64::new(0),
            used_epoch: AtomicU64::new(0),
        }
    }

    fn note_used(&self, epoch: u64) {
        if super::story::enabled() && self.used_epoch.swap(epoch, Ordering::Relaxed) != epoch {
            tell(Event::ExemptUsed);
        }
    }

    /// The first info request after a local connect decides for the whole record: a game server
    /// binds its ID, or closes the binding if known as a player; a player's ID ends the record.
    pub fn im_send_exempt(
        &self,
        target: u64,
        info_request: bool,
        known: impl Fn(u64) -> bool,
    ) -> bool {
        if !self.active() {
            return false;
        }
        let Some(rec) = self.live_rec() else {
            return false;
        };
        let qualifies = is_game_server_id(target) && !known(target);
        if self.bound_epoch.load(Ordering::SeqCst) != rec.epoch {
            if !info_request {
                return false;
            }
            if self
                .binding
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                if self.bound_epoch.load(Ordering::SeqCst) < rec.epoch {
                    if is_game_server_id(target) {
                        self.bound_id
                            .store(if qualifies { target } else { 0 }, Ordering::SeqCst);
                        self.bound_epoch.store(rec.epoch, Ordering::SeqCst);
                    } else {
                        self.clear_epoch(rec.epoch);
                    }
                }
                self.binding.store(false, Ordering::SeqCst);
            }
        }
        let exempt = qualifies
            && self.bound_epoch.load(Ordering::SeqCst) == rec.epoch
            && self.bound_id.load(Ordering::SeqCst) == target
            && self.live_rec().is_some_and(|r| r.epoch == rec.epoch);
        if exempt {
            self.note_used(rec.epoch);
        }
        exempt
    }

    /// A JoinLobby to the recorded endpoint moves the record to its lobby stage; anywhere else
    /// ends it.
    pub fn on_join_lobby_send(&self, dest: Option<&AdrKey>, now_ms: u64) {
        let Some(rec) = self.live_rec() else {
            return;
        };
        if dest.is_some_and(|d| pack(d) == rec.w) {
            self.joined_ms.store(now_ms, Ordering::SeqCst);
            self.joined_epoch.fetch_max(rec.epoch, Ordering::SeqCst);
        } else {
            self.clear_epoch(rec.epoch);
        }
    }

    /// Until the client connection reaches the recorded address only an info response is accepted.
    pub fn im_recv_exempt(&self, sender: u64, known: impl Fn(u64) -> bool) -> Option<ReadScope> {
        if !self.active() || !is_game_server_id(sender) || known(sender) {
            return None;
        }
        let rec = self.live_rec()?;
        let bound = !self.binding.load(Ordering::SeqCst)
            && self.bound_epoch.load(Ordering::SeqCst) == rec.epoch
            && self.bound_id.load(Ordering::SeqCst) == sender;
        if !bound {
            return None;
        }
        self.note_used(rec.epoch);
        Some(if self.seen_epoch.load(Ordering::SeqCst) == rec.epoch {
            ReadScope::Any
        } else {
            ReadScope::InfoResponseOnly
        })
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::SeqCst);
        if !on {
            self.clear();
        }
    }

    pub fn install(&self, initiation: &[&str], is_live: impl Fn(&str) -> bool) -> bool {
        let ok = !initiation.is_empty() && initiation.iter().all(|n| is_live(n));
        self.available.store(ok, Ordering::SeqCst);
        if !ok {
            self.clear();
        }
        ok
    }

    pub fn clear(&self) {
        self.end_record();
    }

    /// Returns the new epoch.
    fn end_record(&self) -> u64 {
        let was = self.maybe_live();
        let e = self.epoch.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
        if was {
            tell(Event::ExemptEnded);
        }
        e
    }

    fn clear_epoch(&self, e: u64) {
        if self
            .epoch
            .compare_exchange(e, e.wrapping_add(1), Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
            && self.rec_epoch.load(Ordering::Relaxed) == e
        {
            tell(Event::ExemptEnded);
        }
    }

    /// Asks `known_peer` before the record is published and again after; either `true` refuses it.
    pub fn on_local_connect(
        &self,
        adr: &AdrKey,
        known_peer: impl Fn(&AdrKey) -> bool,
        old: Option<ClientConn>,
        now_ms: u64,
    ) -> Record {
        let e = self.end_record();
        if !self.available.load(Ordering::SeqCst) {
            return Record::Unavailable;
        }
        if !self.enabled.load(Ordering::SeqCst) {
            return Record::RefusedSettingOff;
        }
        if !eligible(adr) {
            return Record::RefusedAddress;
        }
        if known_peer(adr) {
            return Record::RefusedKnownPeer;
        }
        let Some(s) = self.write_lock() else {
            return Record::RefusedBusy;
        };
        let (w0, w1) = pack(adr);
        self.w0.store(w0, Ordering::Relaxed);
        self.w1.store(w1, Ordering::Relaxed);
        self.rec_epoch.store(e, Ordering::Relaxed);
        self.set_ms.store(now_ms, Ordering::Relaxed);
        let old = old.filter(|c| c.connected_or_connecting);
        let (o0, o1) = old_words(old.and_then(|c| c.target).as_ref());
        self.old0.store(o0, Ordering::Relaxed);
        self.old1.store(o1, Ordering::Relaxed);
        self.old_epoch
            .store(if old.is_some() { e } else { 0 }, Ordering::Relaxed);
        self.seq.store(s.wrapping_add(2), Ordering::Release);
        tell(Event::ExemptArmed);
        if known_peer(adr) {
            self.clear_epoch(e);
            return Record::RefusedKnownPeer;
        }
        Record::Set
    }

    pub fn on_connect_text(
        &self,
        text: &[u8],
        known_peer: impl Fn(&AdrKey) -> bool,
        old: Option<ClientConn>,
        now_ms: u64,
    ) -> Record {
        match parse_connect_text(text) {
            Some(k) => self.on_local_connect(&k, known_peer, old, now_ms),
            None => {
                self.clear();
                Record::RefusedAddress
            }
        }
    }

    fn write_lock(&self) -> Option<u64> {
        for _ in 0..WRITE_TRIES {
            let s = self.seq.load(Ordering::Acquire);
            if s & 1 == 0
                && self
                    .seq
                    .compare_exchange(s, s | 1, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                return Some(s);
            }
            core::hint::spin_loop();
        }
        None
    }

    fn live_rec(&self) -> Option<Live> {
        let cur = self.epoch.load(Ordering::SeqCst);
        for _ in 0..READ_TRIES {
            let s = self.seq.load(Ordering::Acquire);
            if s & 1 == 1 {
                core::hint::spin_loop();
                continue;
            }
            let (w0, w1, e, set_ms) = (
                self.w0.load(Ordering::Relaxed),
                self.w1.load(Ordering::Relaxed),
                self.rec_epoch.load(Ordering::Relaxed),
                self.set_ms.load(Ordering::Relaxed),
            );
            let old = (
                self.old0.load(Ordering::Relaxed),
                self.old1.load(Ordering::Relaxed),
            );
            fence(Ordering::Acquire);
            if self.seq.load(Ordering::Relaxed) != s {
                continue;
            }
            return (e != 0 && e == cur).then_some(Live {
                w: (w0, w1),
                epoch: e,
                set_ms,
                old,
            });
        }
        None
    }

    fn maybe_live(&self) -> bool {
        self.rec_epoch.load(Ordering::Relaxed) == self.epoch.load(Ordering::Relaxed)
    }

    pub fn active(&self) -> bool {
        self.enabled.load(Ordering::SeqCst) && self.available.load(Ordering::SeqCst)
    }

    pub fn has_record(&self) -> bool {
        self.active() && self.live_rec().is_some()
    }

    pub fn is_exempt(&self, adr: &AdrKey) -> bool {
        if !(self.active() && eligible(adr)) {
            return false;
        }
        match self.live_rec() {
            Some(rec) if rec.w == pack(adr) => {
                self.note_used(rec.epoch);
                true
            }
            _ => false,
        }
    }

    pub fn exempt_unless_owned(&self, adr: &AdrKey, by_player: bool) -> bool {
        if by_player {
            self.forget_if_peer(adr);
            return false;
        }
        self.is_exempt(adr)
    }

    /// Reaching the recorded address marks the record. Another endpoint ends it; no connection ends
    /// it only once marked. The connection from before the connect is ignored until seen gone.
    fn note_client_state(
        &self,
        rec: &Live,
        target: Option<&AdrKey>,
        connected_or_connecting: bool,
    ) {
        if self.old_epoch.load(Ordering::SeqCst) == rec.epoch {
            if connected_or_connecting && old_words(target) == rec.old {
                return;
            }
            let _ =
                self.old_epoch
                    .compare_exchange(rec.epoch, 0, Ordering::SeqCst, Ordering::SeqCst);
        }
        if connected_or_connecting && target.is_some_and(|t| pack(t) == rec.w) {
            self.seen_epoch.fetch_max(rec.epoch, Ordering::SeqCst);
            return;
        }
        if connected_or_connecting || self.seen_epoch.load(Ordering::SeqCst) == rec.epoch {
            self.clear_epoch(rec.epoch);
        }
    }

    fn expire_record(&self, rec: &Live, there: bool, now_ms: u64) {
        if self.seen_epoch.load(Ordering::SeqCst) == rec.epoch {
            return;
        }
        let (since, limit) = if self.joined_epoch.load(Ordering::SeqCst) == rec.epoch {
            (self.joined_ms.load(Ordering::SeqCst), LOBBY_MS)
        } else {
            (rec.set_ms, PENDING_MS)
        };
        if now_ms.saturating_sub(since) < limit {
            return;
        }
        if there {
            self.seen_epoch.fetch_max(rec.epoch, Ordering::SeqCst);
        } else {
            self.clear_epoch(rec.epoch);
        }
    }

    #[cfg(test)]
    pub fn on_client_state(&self, target: Option<&AdrKey>, connected_or_connecting: bool) {
        if let Some(rec) = self.live_rec() {
            self.note_client_state(&rec, target, connected_or_connecting);
        }
    }

    #[cfg(test)]
    pub fn expire(&self, there: bool, now_ms: u64) {
        if let Some(rec) = self.live_rec() {
            self.expire_record(&rec, there, now_ms);
        }
    }

    /// Applies one reading of the client's connection to the record that was live before it.
    pub fn observe(&self, read: impl FnOnce() -> Option<(ClientConn, u64)>) {
        if !self.maybe_live() {
            return;
        }
        let Some(rec) = self.live_rec() else {
            return;
        };
        match read() {
            Some((c, now_ms)) => {
                self.note_client_state(&rec, c.target.as_ref(), c.connected_or_connecting);
                self.expire_record(&rec, c.is_at(rec.w), now_ms);
            }
            None => self.clear_epoch(rec.epoch),
        }
    }

    pub fn forget_if_peer(&self, adr: &AdrKey) {
        if let Some(rec) = self.live_rec().filter(|r| covers_packed(r.w, adr)) {
            self.clear_epoch(rec.epoch);
        }
    }
}

impl Default for Dedicated {
    fn default() -> Self {
        Self::new()
    }
}

/// Accepts only the canonical `a.b.c.d[:port]` form, never octal, hex or short forms. The key is a
/// Demonware address (the IPv4 alone).
pub fn parse_connect_text(text: &[u8]) -> Option<AdrKey> {
    fn decimal(s: &[u8], max: u32) -> Option<u32> {
        let ok = !s.is_empty() && s.len() <= 5 && s.iter().all(u8::is_ascii_digit);
        if !ok || (s.len() > 1 && s.first() == Some(&b'0')) {
            return None;
        }
        let v = s.iter().try_fold(0u32, |v, d| {
            v.checked_mul(10)?
                .checked_add(u32::from(d.wrapping_sub(b'0')))
        })?;
        (v <= max).then_some(v)
    }
    let mut halves = text.splitn(2, |&b| b == b':');
    let host = halves.next()?;
    if let Some(p) = halves.next() {
        decimal(p, u32::from(u16::MAX))?;
    }
    let mut ip = [0u8; 4];
    let mut parts = host.split(|&b| b == b'.');
    for o in &mut ip {
        *o = u8::try_from(decimal(parts.next()?, 255)?).ok()?;
    }
    if parts.next().is_some() || ip == [255; 4] {
        return None;
    }
    let mut raw = [0u8; NETADR_LEN];
    *raw.first_chunk_mut::<4>()? = ip;
    *raw.get_mut(netadr::TYPE..)?.first_chunk_mut::<4>()? = netadr::TYPE_DEMONWARE.to_le_bytes();
    adr_key(&raw)
}

pub static DEDICATED: Dedicated = Dedicated::new();

static READING: AtomicBool = AtomicBool::new(false);

fn poll() {
    #[cfg(windows)]
    if READING.load(Ordering::Acquire) {
        DEDICATED.observe(sys::read_client);
    }
}

pub fn set_enabled(on: bool) {
    DEDICATED.set_enabled(on);
}

pub fn install(is_live: impl Fn(&str) -> bool) -> bool {
    let ok = DEDICATED.install(&INITIATION_SET, is_live);
    READING.store(ok, Ordering::Release);
    ok
}

pub fn on_connect_text(
    text: &[u8],
    known_peer: impl Fn(&AdrKey) -> bool,
    old: Option<ClientConn>,
    now_ms: u64,
) -> Record {
    DEDICATED.on_connect_text(text, known_peer, old, now_ms)
}

pub fn on_join_lobby_send(dest: &[u8; NETADR_LEN], now_ms: u64) {
    DEDICATED.on_join_lobby_send(adr_key(dest).as_ref(), now_ms);
}

pub fn forget_if_peer(adr: &AdrKey) {
    DEDICATED.forget_if_peer(adr);
}

pub fn active() -> bool {
    DEDICATED.active()
}

pub fn has_record() -> bool {
    DEDICATED.has_record()
}

pub fn exempt(adr: &AdrKey) -> bool {
    poll();
    DEDICATED.is_exempt(adr)
}

/// [`exempt`] for a raw game `netadr`. Reads no client state while the setting is off.
pub fn exempt_raw(adr: &[u8; NETADR_LEN]) -> bool {
    active() && adr_key(adr).is_some_and(|k| exempt(&k))
}

pub fn exempt_unless_owned(adr: &AdrKey, by_player: bool) -> bool {
    poll();
    DEDICATED.exempt_unless_owned(adr, by_player)
}

pub fn im_send_exempt(target: u64, known: impl Fn(u64) -> bool) -> bool {
    if !DEDICATED.active() {
        return false;
    }
    poll();
    let info_request = crate::net::auth::resolve::sending_info_request();
    DEDICATED.im_send_exempt(target, info_request, known)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadScope {
    Any,
    InfoResponseOnly,
}

std::thread_local! {
    static INFO_RESPONSE_ONLY: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

fn recv_scope(sender: u64, known: impl Fn(u64) -> bool) -> Option<ReadScope> {
    if !DEDICATED.active() {
        return None;
    }
    poll();
    DEDICATED.im_recv_exempt(sender, known)
}

/// Whether `sender` is the game server the live record bound. Sets no read scope.
pub fn im_bound_server(sender: u64, known: impl Fn(u64) -> bool) -> bool {
    recv_scope(sender, known).is_some()
}

pub fn im_recv_exempt(sender: u64, known: impl Fn(u64) -> bool) -> bool {
    let scope = recv_scope(sender, known);
    let only = scope == Some(ReadScope::InfoResponseOnly);
    let _ = INFO_RESPONSE_ONLY.try_with(|c| c.set(only));
    scope.is_some()
}

/// Every read of the dispatched message sees the same scope; [`DispatchScope`] ends it.
pub fn read_allowed(msg_type: i32) -> bool {
    let only = INFO_RESPONSE_ONLY.try_with(|c| c.get()).unwrap_or(false);
    !only || msg_type == game_data::netproto::msg_type::INFO_RESPONSE
}

#[cfg(test)]
pub fn mark_info_response_only() {
    INFO_RESPONSE_ONLY.set(true);
}

pub fn end_read_scope() {
    let _ = INFO_RESPONSE_ONLY.try_with(|c| c.set(false));
}

pub struct DispatchScope(bool);

impl DispatchScope {
    pub fn new() -> Self {
        Self(
            INFO_RESPONSE_ONLY
                .try_with(|c| c.replace(false))
                .unwrap_or(false),
        )
    }
}

impl Default for DispatchScope {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for DispatchScope {
    fn drop(&mut self) {
        let outer = self.0;
        let _ = INFO_RESPONSE_ONLY.try_with(|c| c.set(outer));
    }
}

pub fn client_conn(state: i32, server: &[u8; NETADR_LEN]) -> ClientConn {
    use game_data::layout::client_connection as cc;
    ClientConn {
        connected_or_connecting: (cc::CONNECTING..=cc::ACTIVE).contains(&state),
        target: adr_key(server),
    }
}

pub fn c_text_from(
    byte_at: Option<impl FnMut(usize) -> u8>,
    buf: &mut [u8; CONNECT_TEXT_MAX],
) -> Option<&[u8]> {
    let mut byte_at = byte_at?;
    for (i, slot) in buf.iter_mut().enumerate() {
        let b = byte_at(i);
        if b == 0 {
            return buf.get(..i);
        }
        *slot = b;
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ConnRead {
    Probe { at: usize, conns: usize },
    Direct { at: usize },
}

/// `None` when the server address would wrap. `Direct` only for a non-null array already probed.
pub fn decide_conn_read(probed: usize, conns: usize) -> Option<ConnRead> {
    use game_data::layout::client_connection as cc;
    let at = conns.checked_add(cc::SERVER_ADR)?;
    Some(if conns != 0 && probed == conns {
        ConnRead::Direct { at }
    } else {
        ConnRead::Probe { at, conns }
    })
}

pub type ConnectWorkerFn = unsafe extern "system" fn(*const core::ffi::c_char);

pub static CONNECT_WORKER: Hook<ConnectWorkerFn> =
    Hook::new(CONNECT_HOOK_NAME, game_data::addr::LOBBY_JOIN_SOURCE_IP).protective();

#[cfg(windows)]
pub use sys::hk_lobby_join_source_ip;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::mem::{DirectMemory, ProbedMemory};
    use core::ptr::NonNull;
    use core::sync::atomic::AtomicUsize;
    use game_data::{Memory, MemoryExt, addr};

    use crate::net::live::now_ms;

    pub unsafe extern "system" fn hk_lobby_join_source_ip(address: *const core::ffi::c_char) {
        let src = NonNull::new(address.cast_mut().cast::<u8>())
            .or_else(|| crate::hooks::game_ptr(addr::CONNECT_ADDRESS_STRING).map(NonNull::cast));
        let byte_at = src.map(|p| {
            move |i: usize| {
                // SAFETY: a NUL-terminated game string, never read past its terminator.
                unsafe { p.add(i).read() }
            }
        });
        let mut buf = [0u8; CONNECT_TEXT_MAX];
        let text = c_text_from(byte_at, &mut buf).unwrap_or_default();
        let old = read_client().map(|(c, _)| c);
        let r = on_connect_text(text, book_knows, old, now_ms());
        logging::log!(logging::Level::Info, "auth: dedicated local connect: {r:?}");
        if let Some(f) = CONNECT_WORKER.original() {
            // SAFETY: the trampoline, with the argument the game passed.
            unsafe { f(address) }
        }
    }

    fn book_knows(k: &AdrKey) -> bool {
        crate::net::auth::ENGINE
            .addr
            .try_read_bounded(netauth::limits::LOCK_TRY_MAX)
            .is_none_or(|a| book_covers(&a, k))
    }

    static CONNS: AtomicUsize = AtomicUsize::new(0);

    pub fn read_client() -> Option<(ClientConn, u64)> {
        let state_at = crate::hooks::game_ptr(addr::CL_CONNECTION_STATE)?.as_ptr() as usize;
        let ptr_at = crate::hooks::game_ptr(addr::CL_CONNECTIONS_PTR)?.as_ptr() as usize;
        // SAFETY: both are globals inside the mapped game image.
        let image = unsafe { DirectMemory::trusting() };
        let state = image.i32(state_at).ok()?;
        let conns = image.ptr(ptr_at).ok()?;
        let mut raw = [0u8; NETADR_LEN];
        match decide_conn_read(CONNS.load(Ordering::Acquire), conns)? {
            ConnRead::Probe { at, conns } => {
                ProbedMemory.read(at, &mut raw).ok()?;
                CONNS.store(conns, Ordering::Release);
            }
            ConnRead::Direct { at } => {
                // SAFETY: probed readable at this address before; the game never frees the array.
                unsafe { DirectMemory::trusting() }
                    .read(at, &mut raw)
                    .ok()?;
            }
        }
        Some((client_conn(state, &raw), now_ms()))
    }
}

#[cfg(test)]
mod tests {
    use netauth_engine::class::PeerAuthClass;
    use netauth_engine::engine::{Engine, OpenFail};

    use super::*;
    use crate::net::auth::testkit::{dw_raw, steam_id, test_env};
    use crate::net::steam_id::{ACCOUNT_ANON_GAME_SERVER, ACCOUNT_GAME_SERVER};
    use proptest::prelude::*;

    const HOST: u32 = 0x0A00_0005;
    const PEER: u64 = 0x0110_0001_0000_0002;
    const LOCAL: u64 = 0x0110_0001_0000_0001;

    fn ip(addr: u32, port: u16) -> AdrKey {
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&addr.to_be_bytes());
        bytes[4..6].copy_from_slice(&port.to_le_bytes());
        AdrKey {
            kind: netadr::TYPE_IP,
            bytes,
        }
    }

    fn host() -> AdrKey {
        ip(HOST, 27017)
    }

    fn dw(addr: u32) -> AdrKey {
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&addr.to_be_bytes());
        AdrKey {
            kind: netadr::TYPE_DEMONWARE,
            bytes,
        }
    }

    fn at(target: Option<AdrKey>, connected: bool) -> ClientConn {
        ClientConn {
            connected_or_connecting: connected,
            target,
        }
    }

    #[test]
    fn player_account_type_refused_for_instant_messages() {
        let d = armed();
        assert!(!d.im_send_exempt(PEER, true, |_| false));
        assert!(d.im_recv_exempt(PEER, |_| false).is_none());
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        assert!(!d.im_send_exempt(gs, true, |_| false));
        let d = armed();
        assert!(!d.im_send_exempt(PEER, false, |_| false));
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(!d.im_send_exempt(PEER, false, |_| false));
    }

    #[test]
    fn game_server_type_accepted_only_while_armed_and_bound() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let other = steam_id(ACCOUNT_ANON_GAME_SERVER, 8);
        let d = ready();
        assert!(!d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        let d = armed();
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_some());
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(!d.im_send_exempt(other, true, |_| false));
        assert!(d.im_recv_exempt(other, |_| false).is_none());
        assert_eq!(d.on_local_connect(&host(), nobody, None, 2), Record::Set);
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(d.im_send_exempt(other, true, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(d.im_recv_exempt(other, |_| false).is_some());
    }

    #[test]
    fn instant_message_exemption_ends_on_disconnect_and_toggle_off() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        d.observe(|| Some((at(Some(host()), true), 10)));
        assert!(d.im_recv_exempt(gs, |_| false).is_some());
        d.observe(|| Some((at(Some(host()), false), 20)));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(!d.im_send_exempt(gs, true, |_| false));

        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        d.set_enabled(false);
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(!d.im_send_exempt(gs, true, |_| false));
        d.set_enabled(true);
        assert!(
            d.im_recv_exempt(gs, |_| false).is_none(),
            "no silent re-arm"
        );

        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(!d.install(&[], |_| true));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
    }

    #[test]
    fn known_player_refused_even_with_a_game_server_type() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(!d.im_send_exempt(gs, true, |x| x == gs));
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_recv_exempt(gs, |x| x == gs).is_none());
        assert!(!d.im_send_exempt(gs, true, |x| x == gs));
    }

    #[test]
    fn a_record_that_ends_during_the_send_exempts_nothing() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        for bound in [false, true] {
            let d = armed();
            if bound {
                assert!(d.im_send_exempt(gs, true, |_| false));
            }
            let ended = |_: u64| {
                d.clear();
                false
            };
            assert!(!d.im_send_exempt(gs, true, ended), "bound: {bound}");
        }
    }

    #[test]
    fn non_info_request_im_never_binds() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(!d.im_send_exempt(gs, false, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_send_exempt(gs, false, |_| false));
    }

    #[test]
    fn bound_id_never_rebinds_in_epoch() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let other = steam_id(ACCOUNT_ANON_GAME_SERVER, 8);
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        for info_request in [true, false] {
            assert!(!d.im_send_exempt(other, info_request, |_| false));
        }
        assert!(d.im_recv_exempt(other, |_| false).is_none());
        assert!(d.im_recv_exempt(gs, |_| false).is_some());
        d.observe(|| Some((at(None, false), 5)));
        assert!(!d.im_send_exempt(other, true, |_| false));
    }

    #[test]
    fn pending_record_accepts_only_info_response() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert_eq!(
            d.im_recv_exempt(gs, |_| false),
            Some(ReadScope::InfoResponseOnly)
        );
        d.observe(|| Some((at(Some(host()), true), 10)));
        assert_eq!(d.im_recv_exempt(gs, |_| false), Some(ReadScope::Any));
        let scope = DispatchScope::new();
        mark_info_response_only();
        for _ in 0..2 {
            assert!(!read_allowed(game_data::netproto::msg_type::JOIN_PARTY));
            assert!(read_allowed(game_data::netproto::msg_type::INFO_RESPONSE));
        }
        drop(scope);
        assert!(read_allowed(7));
    }

    #[test]
    fn dispatch_scope_clears_the_mark_on_return() {
        {
            let _s = DispatchScope::new();
            mark_info_response_only();
        }
        assert!(read_allowed(game_data::netproto::msg_type::JOIN_PARTY));
        let outer = DispatchScope::new();
        mark_info_response_only();
        {
            let _inner = DispatchScope::new();
            assert!(read_allowed(7));
        }
        assert!(!read_allowed(7));
        drop(outer);
        assert!(read_allowed(7));
    }

    #[test]
    fn another_join_ends_the_record_and_its_binding() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        d.on_join_lobby_send(Some(&host()), 5);
        assert!(d.is_exempt(&host()));
        assert!(d.im_recv_exempt(gs, |_| false).is_some());
        for dest in [Some(ip(0x0A00_0006, 27017)), Some(ip(HOST, 1)), None] {
            let d = armed();
            assert!(d.im_send_exempt(gs, true, |_| false));
            d.on_join_lobby_send(dest.as_ref(), 5);
            assert!(!d.is_exempt(&host()));
            assert!(d.im_recv_exempt(gs, |_| false).is_none());
            assert!(!d.im_send_exempt(gs, true, |_| false));
        }
    }

    #[test]
    fn first_info_request_decides_the_binding() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(!d.im_send_exempt(PEER, true, |_| false));
        assert!(!d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        let d = armed();
        assert!(!d.im_send_exempt(gs, true, |x| x == gs));
        assert!(!d.im_send_exempt(steam_id(ACCOUNT_GAME_SERVER, 8), true, |_| false));
        assert_eq!(d.on_local_connect(&host(), nobody, None, 2), Record::Set);
        assert!(d.im_send_exempt(gs, true, |_| false));
    }

    #[test]
    fn a_first_info_request_to_a_player_ends_the_record() {
        for is_known in [false, true] {
            let d = armed();
            assert!(!d.im_send_exempt(PEER, false, |_| is_known));
            assert!(d.is_exempt(&host()), "no info request, no verdict");
            assert!(!d.im_send_exempt(PEER, true, |_| is_known));
            assert!(!d.is_exempt(&host()));
            d.on_join_lobby_send(Some(&host()), 5);
            assert!(!d.is_exempt(&host()), "its JoinLobby revives nothing");
        }
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(!d.im_send_exempt(PEER, true, |_| false));
        assert!(d.is_exempt(&host()));
    }

    #[test]
    fn a_first_info_request_to_a_known_game_server_closes_the_binding_only() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let other = steam_id(ACCOUNT_ANON_GAME_SERVER, 8);
        let d = armed();
        assert!(!d.im_send_exempt(gs, true, |_| true));
        assert!(d.is_exempt(&host()));
        for id in [gs, other, PEER, 0] {
            assert!(!d.im_send_exempt(id, true, |_| false), "{id:#x}");
            assert!(d.im_recv_exempt(id, |_| false).is_none(), "{id:#x}");
        }
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(None, false), 1 + PENDING_MS)));
        assert!(!d.is_exempt(&host()), "the limits still run");
    }

    #[test]
    fn a_reading_from_before_a_connect_leaves_the_new_record_alone() {
        let other = ip(0x0A00_0006, 27017);
        let at_old = || Some((at(Some(host()), true), 2 + PENDING_MS));
        let reached =
            |d: &Dedicated| d.seen_epoch.load(Ordering::SeqCst) == d.epoch.load(Ordering::SeqCst);
        let d = armed();
        d.observe(|| {
            assert_eq!(d.on_local_connect(&other, nobody, None, 2), Record::Set);
            at_old()
        });
        assert!(d.is_exempt(&other), "not ended by the old server");

        let d = armed();
        d.observe(|| {
            assert_eq!(d.on_local_connect(&host(), nobody, None, 2), Record::Set);
            at_old()
        });
        assert!(!reached(&d), "the client has not arrived yet");
        d.observe(|| Some((at(None, false), 3)));
        assert!(d.is_exempt(&host()));

        let d = armed();
        d.observe(|| {
            assert_eq!(d.on_local_connect(&other, nobody, None, 2), Record::Set);
            d.observe(|| Some((at(Some(other), true), 3)));
            at_old()
        });
        assert!(reached(&d) && d.is_exempt(&other));
    }

    #[test]
    fn a_late_info_request_leaves_the_server_bound_since() {
        let gs1 = steam_id(ACCOUNT_GAME_SERVER, 7);
        let gs2 = steam_id(ACCOUNT_GAME_SERVER, 8);
        let d = armed();
        assert!(!d.im_send_exempt(gs1, true, |_| {
            assert_eq!(d.on_local_connect(&host(), nobody, None, 2), Record::Set);
            assert!(d.im_send_exempt(gs2, true, |_| false));
            false
        }));
        assert!(d.im_send_exempt(gs2, false, |_| false));
    }

    #[test]
    fn a_record_being_written_exempts_nobody() {
        let d = armed();
        let other = ip(0x0A00_0006, 27017);
        let s = d.write_lock().unwrap();
        assert!(!d.is_exempt(&host()));
        assert_eq!(
            d.on_local_connect(&other, nobody, None, 2),
            Record::RefusedBusy
        );
        d.seq.store(s, Ordering::Release);
        assert!(!d.is_exempt(&host()) && !d.is_exempt(&other));
    }

    #[test]
    fn pending_window_is_short_until_the_own_join() {
        let d = armed();
        d.observe(|| Some((at(None, false), PENDING_MS)));
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(None, false), 1 + PENDING_MS)));
        assert!(!d.is_exempt(&host()));
        let d = armed();
        d.on_join_lobby_send(Some(&host()), 20_000);
        d.observe(|| Some((at(None, false), 20_000 + LOBBY_MS - 1)));
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(None, false), 20_000 + LOBBY_MS)));
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn console_connect_text_is_parsed_strictly() {
        assert_eq!(parse_connect_text(b"10.0.0.5:27017"), Some(dw(HOST)));
        assert_eq!(parse_connect_text(b"10.0.0.5"), Some(dw(HOST)));
        assert_eq!(parse_connect_text(b"10.0.0.5:0"), Some(dw(HOST)));
        assert_eq!(parse_connect_text(b"10.0.0.5:65535"), Some(dw(HOST)));
        assert_eq!(
            parse_connect_text(b"203.0.113.250:3074"),
            Some(dw(0xCB00_71FA))
        );
        for bad in [
            &b""[..],
            b"localhost",
            b"localhost:27017",
            b"example.com:27017",
            b"10.0.0.5:",
            b"10.0.0.5:65536",
            b"10.0.0.5:27017x",
            b"10.0.0.5:-1",
            b"10.0.0.5:2:7",
            b"10.0.0",
            b"10.0.0.5.6",
            b"10.0.0.256",
            b"010.0.0.5",
            b"0x0a.0.0.5",
            b" 10.0.0.5",
            b"10.0.0.5 ",
            b"10..0.5",
            b"255.255.255.255:27017",
            b"0.0.0.0:27017",
        ] {
            let k = parse_connect_text(bad);
            assert!(
                k.is_none() || !eligible(&k.unwrap_or(dw(0))),
                "{:?}",
                core::str::from_utf8(bad)
            );
        }
        let lo = parse_connect_text(b"127.0.0.1:27017").expect("canonical");
        assert!(!eligible(&lo));
    }

    #[test]
    fn console_connect_records_the_typed_endpoint() {
        let d = ready();
        assert_eq!(
            d.on_connect_text(b"10.0.0.5:27017", nobody, None, 1),
            Record::Set
        );
        assert!(d.is_exempt(&dw(HOST)));
        assert!(!d.is_exempt(&host()));
        assert!(!d.is_exempt(&dw(0x0A00_0006)));
        assert_eq!(
            d.on_connect_text(b"example.com:27017", nobody, None, 2),
            Record::RefusedAddress
        );
        assert!(!d.is_exempt(&dw(HOST)));
        assert_eq!(
            d.on_connect_text(b"localhost", nobody, None, 3),
            Record::RefusedAddress
        );
        assert_eq!(
            d.on_connect_text(b"10.0.0.5", |_| true, None, 4),
            Record::RefusedKnownPeer
        );
        assert!(!d.is_exempt(&dw(HOST)));
        d.set_enabled(false);
        assert_eq!(
            d.on_connect_text(b"10.0.0.5", nobody, None, 5),
            Record::RefusedSettingOff
        );
        d.set_enabled(true);
        assert!(!d.is_exempt(&dw(HOST)));
    }

    #[test]
    fn pending_record_survives_the_lobby_phase_and_expires() {
        let d = armed();
        d.observe(|| Some((at(None, false), 1_000)));
        d.observe(|| Some((at(Some(ip(0x0A00_0006, 1)), false), 2_000)));
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(None, false), 1 + PENDING_MS)));
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn reached_record_ends_when_the_connection_leaves() {
        let d = armed();
        d.observe(|| Some((at(Some(host()), true), 10)));
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(Some(host()), true), 10 + 2 * PENDING_MS)));
        assert!(d.is_exempt(&host()));
        d.observe(|| Some((at(Some(host()), false), 20 + 2 * PENDING_MS)));
        assert!(!d.is_exempt(&host()));
        let d = armed();
        d.observe(|| Some((at(Some(ip(0x0A00_0006, 27017)), true), 10)));
        assert!(!d.is_exempt(&host()));
    }

    fn armed_while_on(old: Option<AdrKey>) -> Dedicated {
        let d = ready();
        assert_eq!(
            d.on_local_connect(&host(), nobody, Some(at(old, true)), 1),
            Record::Set
        );
        d
    }

    fn reached(d: &Dedicated) -> bool {
        d.seen_epoch.load(Ordering::SeqCst) == d.epoch.load(Ordering::SeqCst)
    }

    fn old_connections() -> [Option<AdrKey>; 3] {
        [Some(ip(0x0A00_0006, 27017)), None, Some(host())]
    }

    #[test]
    fn the_connection_left_by_a_connect_neither_ends_nor_reaches_the_record() {
        for old in old_connections() {
            let d = armed_while_on(old);
            for ms in [2, 3] {
                d.observe(|| Some((at(old, true), ms)));
                assert!(d.is_exempt(&host()) && !reached(&d), "{old:?}");
            }
            d.observe(|| Some((at(old, false), 4)));
            assert!(d.is_exempt(&host()) && !reached(&d), "{old:?}");
            d.observe(|| Some((at(Some(host()), true), 5)));
            assert!(d.is_exempt(&host()) && reached(&d), "{old:?}");
            d.observe(|| Some((at(Some(host()), false), 6)));
            assert!(!d.is_exempt(&host()), "{old:?}");
        }
    }

    #[test]
    fn a_connect_that_never_leaves_another_connection_still_expires() {
        for old in [Some(ip(0x0A00_0006, 27017)), Some(ip(HOST, 1)), None] {
            let d = armed_while_on(old);
            d.observe(|| Some((at(old, true), PENDING_MS)));
            assert!(d.is_exempt(&host()), "{old:?}");
            d.observe(|| Some((at(old, true), 1 + PENDING_MS)));
            assert!(!d.is_exempt(&host()), "{old:?}");
            let d = armed_while_on(old);
            d.on_join_lobby_send(Some(&host()), 2);
            d.observe(|| Some((at(old, true), 2 + LOBBY_MS)));
            assert!(!d.is_exempt(&host()), "{old:?}");
        }
    }

    #[test]
    fn a_limit_reached_on_the_recorded_server_counts_as_reached() {
        for (join, limit) in [(false, 1 + PENDING_MS), (true, 2 + LOBBY_MS)] {
            for end in [
                at(Some(host()), false),
                at(Some(ip(0x0A00_0006, 27017)), true),
                at(None, true),
            ] {
                let d = armed_while_on(Some(host()));
                if join {
                    d.on_join_lobby_send(Some(&host()), 2);
                }
                d.observe(|| Some((at(Some(host()), true), limit - 1)));
                assert!(!reached(&d));
                for ms in [limit, 2 * limit] {
                    d.observe(|| Some((at(Some(host()), true), ms)));
                    assert!(d.is_exempt(&host()) && reached(&d));
                }
                d.observe(|| Some((end, 2 * limit + 1)));
                assert!(!d.is_exempt(&host()), "{end:?}");
            }
            let d = armed_while_on(Some(host()));
            if join {
                d.on_join_lobby_send(Some(&host()), 2);
            }
            d.observe(|| Some((at(Some(host()), false), limit)));
            assert!(!d.is_exempt(&host()));
        }
    }

    #[test]
    fn the_old_connection_is_ignored_only_until_it_is_first_gone() {
        let (old, third) = (ip(0x0A00_0006, 27017), ip(0x0A00_0007, 27017));
        let d = armed_while_on(Some(old));
        d.observe(|| Some((at(Some(old), false), 2)));
        d.observe(|| Some((at(Some(old), true), 3)));
        assert!(!d.is_exempt(&host()), "back on the old server");
        let d = armed_while_on(Some(old));
        d.observe(|| Some((at(Some(third), true), 2)));
        assert!(!d.is_exempt(&host()), "moved to a third server");
        let d = armed_while_on(Some(old));
        d.observe(|| Some((at(Some(host()), true), 2)));
        assert!(reached(&d));
        d.observe(|| Some((at(Some(old), true), 3)));
        assert!(!d.is_exempt(&host()), "left the reached server");
    }

    #[test]
    fn an_old_connection_belongs_to_its_own_connect() {
        let old = Some(ip(0x0A00_0006, 27017));
        for left in [None, Some(at(old, false))] {
            let d = armed_while_on(old);
            assert_eq!(d.on_local_connect(&host(), nobody, left, 2), Record::Set);
            d.observe(|| Some((at(old, true), 3)));
            assert!(!d.is_exempt(&host()));
        }
        let d = armed_while_on(old);
        d.observe(|| None);
        assert!(!d.is_exempt(&host()), "unreadable still ends it");
    }

    #[test]
    fn unreadable_client_state_ends_the_record() {
        let d = armed();
        d.observe(|| None);
        assert!(!d.is_exempt(&host()));
        d.observe(|| panic!("read without a record"));
    }

    #[test]
    fn a_stale_clear_leaves_a_newer_record() {
        let d = armed();
        let old = d.live_rec().expect("armed").epoch;
        let other = ip(0x0A00_0006, 27017);
        assert_eq!(d.on_local_connect(&other, nobody, None, 2), Record::Set);
        d.clear_epoch(old);
        assert!(d.is_exempt(&other));
    }

    #[test]
    fn client_conn_maps_the_state_word() {
        let raw = dw_raw(HOST.to_be_bytes());
        for (s, c) in [
            (0, false),
            (3, false),
            (4, true),
            (5, true),
            (8, true),
            (11, true),
            (12, false),
            (-1, false),
        ] {
            assert_eq!(client_conn(s, &raw), at(Some(dw(HOST)), c), "{s}");
        }
        assert_eq!(client_conn(11, &[0; NETADR_LEN]).target, None);
    }

    #[test]
    fn c_text_stops_at_the_terminator_and_refuses_what_does_not_fit() {
        fn from(s: &[u8]) -> impl FnMut(usize) -> u8 + '_ {
            move |i| {
                assert!(i < s.len(), "read past the terminator at {i}");
                s[i]
            }
        }
        let mut buf = [0xEE; CONNECT_TEXT_MAX];
        assert_eq!(
            c_text_from(Some(from(b"10.0.0.5:28960\0")), &mut buf),
            Some(&b"10.0.0.5:28960"[..])
        );
        assert_eq!(c_text_from(Some(from(b"\0")), &mut buf), Some(&b""[..]));
        let mut fits = vec![b'7'; CONNECT_TEXT_MAX];
        *fits.last_mut().unwrap() = 0;
        assert_eq!(
            c_text_from(Some(from(&fits)), &mut buf),
            Some(&fits[..CONNECT_TEXT_MAX - 1])
        );
        let long = vec![b'7'; CONNECT_TEXT_MAX];
        assert_eq!(c_text_from(Some(from(&long)), &mut buf), None);
        assert_eq!(c_text_from(None::<fn(usize) -> u8>, &mut buf), None);
    }

    #[test]
    fn conn_read_probes_a_moved_array_and_reads_a_probed_one_directly() {
        use game_data::layout::client_connection as cc;
        let conns = 0x7FF0_0000_1000usize;
        let at = conns + cc::SERVER_ADR;
        assert_eq!(
            decide_conn_read(0x7FF0_0000_2000, conns),
            Some(ConnRead::Probe { at, conns })
        );
        assert_eq!(
            decide_conn_read(conns, conns),
            Some(ConnRead::Direct { at })
        );
        let null_at = cc::SERVER_ADR;
        for probed in [0, conns, usize::MAX] {
            assert_eq!(
                decide_conn_read(probed, 0),
                Some(ConnRead::Probe {
                    at: null_at,
                    conns: 0
                }),
                "{probed:#x}"
            );
        }
        assert_eq!(decide_conn_read(0, usize::MAX), None);
        assert_eq!(decide_conn_read(usize::MAX, usize::MAX), None);
    }

    fn ready() -> Dedicated {
        let d = Dedicated::new();
        assert!(d.install(&["hkA", "hkB"], |_| true));
        d.set_enabled(true);
        d
    }

    fn nobody(_: &AdrKey) -> bool {
        false
    }

    fn armed() -> Dedicated {
        let d = ready();
        assert_eq!(d.on_local_connect(&host(), nobody, None, 1), Record::Set);
        assert!(d.is_exempt(&host()));
        d
    }

    fn receive(d: &Dedicated, e: &Engine, from: &AdrKey) -> Result<usize, OpenFail> {
        if d.is_exempt(from) {
            return Ok(64);
        }
        let mut wire = [0x41u8; 64];
        e.open_datagram(
            LOCAL,
            from,
            None,
            &mut wire,
            1_000,
            &test_env(LOCAL),
            &|_, _| true,
        )
    }

    use netauth_engine::test_engine;

    #[test]
    fn remote_claim_cannot_enable_exemption() {
        let d = ready();
        let e = test_engine!();
        for a in [host(), ip(HOST, 3074), ip(0x0A00_0006, 27017)] {
            assert!(!d.is_exempt(&a));
            assert_eq!(
                receive(&d, e, &a),
                Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession))
            );
        }
        d.on_client_state(Some(&host()), true);
        assert!(!d.is_exempt(&host()));
        assert!(
            e.open_im(PEER, 0x68, &[0u8; 40], 1_000, &test_env(LOCAL))
                .is_err(),
            "an IM still needs a session"
        );
    }

    #[test]
    fn a_record_exists_from_the_connect_until_it_ends() {
        let d = ready();
        assert!(!d.has_record());
        let ends: [fn(&Dedicated); 3] = [
            |d| d.clear(),
            |d| d.set_enabled(false),
            |d| d.forget_if_peer(&host()),
        ];
        for end in ends {
            let d = armed();
            assert!(d.has_record());
            end(&d);
            assert!(!d.has_record() && !d.is_exempt(&host()));
        }
    }

    #[test]
    fn known_peer_address_never_exempt() {
        let d = ready();
        assert_eq!(
            d.on_local_connect(&host(), |a| *a == host(), None, 1),
            Record::RefusedKnownPeer
        );
        assert!(!d.is_exempt(&host()));
        let d = armed();
        d.forget_if_peer(&ip(HOST, 1));
        assert!(d.is_exempt(&host()), "another endpoint changes nothing");
        d.forget_if_peer(&host());
        assert!(!d.is_exempt(&host()));
        let d = armed();
        assert!(!d.exempt_unless_owned(&host(), true));
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn a_peer_that_proves_the_address_during_the_connect_is_never_exempt() {
        let d = ready();
        let asked = core::cell::Cell::new(0);
        let proven_meanwhile = |_: &AdrKey| asked.replace(asked.get() + 1) > 0;
        assert_eq!(
            d.on_local_connect(&host(), proven_meanwhile, None, 1),
            Record::RefusedKnownPeer
        );
        assert_eq!(asked.get(), 2);
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn a_demonware_record_covers_its_ipv4_on_any_transport() {
        let other = 0x0A00_0006;
        for (rec, k, want) in [
            (dw(HOST), ip(HOST, 3074), true),
            (dw(HOST), ip(HOST, 27017), true),
            (dw(HOST), dw(HOST), true),
            (dw(HOST), ip(other, 3074), false),
            (dw(HOST), dw(other), false),
            (host(), host(), true),
            (host(), dw(HOST), true),
            (host(), ip(HOST, 1), false),
            (host(), dw(other), false),
        ] {
            assert_eq!(covers(&rec, &k), want, "{:?} {:?}", rec.bytes, k.bytes);
        }
    }

    #[test]
    fn a_player_known_at_the_ipv4_by_another_transport_is_never_exempt() {
        use netauth::addrbook::Source;
        let mut book = AddrBook::new();
        book.learn(ip(HOST, 3074), PEER, Source::GameTable, 1);
        let rec = parse_connect_text(b"10.0.0.5:27017").unwrap();
        assert_eq!(rec, dw(HOST));
        let d = ready();
        assert_eq!(
            d.on_local_connect(&rec, |a| book_covers(&book, a), None, 1),
            Record::RefusedKnownPeer
        );
        assert!(!d.is_exempt(&rec));
        assert!(!book_covers(&AddrBook::new(), &rec));
        let other = parse_connect_text(b"10.0.0.6").unwrap();
        assert_eq!(
            d.on_local_connect(&other, |a| book_covers(&book, a), None, 2),
            Record::Set
        );

        assert_eq!(d.on_local_connect(&dw(HOST), nobody, None, 3), Record::Set);
        d.forget_if_peer(&ip(HOST, 3074));
        assert!(
            !d.is_exempt(&dw(HOST)),
            "a peer learned at the IPv4 ends it"
        );

        let not_ipv4 = AdrKey {
            kind: netadr::TYPE_LOOPBACK,
            ..ip(HOST, 3074)
        };
        assert!(!covers(&dw(HOST), &not_ipv4) && !covers(&ip(HOST, 3074), &not_ipv4));
        assert_eq!(d.on_local_connect(&dw(HOST), nobody, None, 4), Record::Set);
        d.forget_if_peer(&not_ipv4);
        assert!(d.is_exempt(&dw(HOST)));
    }

    #[test]
    fn peer_traffic_still_requires_auth_while_on_dedicated() {
        let d = armed();
        let e = test_engine!();
        assert_eq!(receive(&d, e, &host()), Ok(64));
        for other in [
            ip(0x0A00_0006, 27017),
            ip(HOST, 27018),
            AdrKey {
                kind: netadr::TYPE_DEMONWARE,
                ..host()
            },
        ] {
            assert!(!d.is_exempt(&other));
            assert_eq!(
                receive(&d, e, &other),
                Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession))
            );
        }
        assert!(
            e.open_im(PEER, 0x68, &[0u8; 40], 1_000, &test_env(LOCAL))
                .is_err()
        );
    }

    #[test]
    fn toggle_off_mid_session_closes_exemption() {
        let d = armed();
        d.set_enabled(false);
        assert!(!d.is_exempt(&host()));
        assert_eq!(
            receive(&d, test_engine!(), &host()),
            Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession))
        );
    }

    #[test]
    fn toggle_on_again_needs_a_new_local_connect() {
        let d = armed();
        d.set_enabled(false);
        d.set_enabled(true);
        assert!(!d.is_exempt(&host()));
        assert_eq!(d.on_local_connect(&host(), nobody, None, 2), Record::Set);
        assert!(d.is_exempt(&host()));
    }

    #[test]
    fn record_cleared_on_disconnect_and_on_other_connect() {
        let d = armed();
        d.on_client_state(Some(&host()), true);
        assert!(d.is_exempt(&host()), "still connected to it");
        d.on_client_state(Some(&host()), false);
        assert!(!d.is_exempt(&host()));

        let d = armed();
        d.on_client_state(Some(&ip(0x0A00_0006, 27017)), true);
        assert!(!d.is_exempt(&host()), "the connection moved elsewhere");

        let d = armed();
        d.on_client_state(None, true);
        assert!(!d.is_exempt(&host()));

        let d = armed();
        d.clear();
        assert!(!d.is_exempt(&host()));
        d.on_client_state(Some(&host()), true);
        assert!(!d.is_exempt(&host()), "a cleared record stays cleared");

        let d = armed();
        let other = ip(0x0A00_0006, 27017);
        assert_eq!(d.on_local_connect(&other, nobody, None, 2), Record::Set);
        assert!(!d.is_exempt(&host()));
        assert!(d.is_exempt(&other));
        assert_eq!(
            d.on_local_connect(&host(), |_| true, None, 3),
            Record::RefusedKnownPeer
        );
        assert!(!d.is_exempt(&other));
    }

    #[test]
    fn missing_initiation_hook_behaves_as_off() {
        let d = Dedicated::new();
        assert!(!d.install(&[], |_| true));
        d.set_enabled(true);
        assert_eq!(
            d.on_local_connect(&host(), nobody, None, 1),
            Record::Unavailable
        );
        assert!(!d.is_exempt(&host()));
        let d = Dedicated::new();
        assert!(!d.install(&INITIATION_SET, |_| false));
        d.set_enabled(true);
        assert_eq!(
            d.on_connect_text(b"10.0.0.5:27017", nobody, None, 1),
            Record::Unavailable
        );
        assert!(!d.is_exempt(&dw(HOST)));
        let d = Dedicated::new();
        assert!(d.install(&INITIATION_SET, |n| n == CONNECT_HOOK_NAME));
        let d = Dedicated::new();
        assert!(!d.install(&["hkA", "hkB"], |n| n == "hkA"));
        d.set_enabled(true);
        assert_eq!(
            d.on_local_connect(&host(), nobody, None, 1),
            Record::Unavailable
        );
        assert!(!d.is_exempt(&host()));
        let d = armed();
        assert!(!d.install(&[], |_| true));
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn never_covers_loopback_or_unset_addresses() {
        let d = ready();
        for a in [
            ip(0x7F00_0001, 27017),
            ip(0, 27017),
            AdrKey {
                kind: netadr::TYPE_LOOPBACK,
                ..host()
            },
        ] {
            assert_eq!(
                d.on_local_connect(&a, nobody, None, 1),
                Record::RefusedAddress
            );
            assert!(!d.is_exempt(&a));
        }
    }

    #[test]
    fn concurrent_clear_and_connect_never_resurrect() {
        let d = std::sync::Arc::new(ready());
        let w = {
            let d = d.clone();
            std::thread::spawn(move || {
                for i in 0..20_000u64 {
                    let _ = d.on_local_connect(&host(), nobody, None, i);
                    let _ = d.is_exempt(&host());
                }
            })
        };
        for _ in 0..20_000 {
            d.set_enabled(false);
            assert!(d.live_rec().is_none());
            d.set_enabled(true);
        }
        w.join().unwrap();
        d.set_enabled(false);
        d.set_enabled(true);
        assert!(d.live_rec().is_none());
        assert!(!d.is_exempt(&host()));
    }

    #[test]
    fn info_request_while_another_binds_is_refused_and_writes_nothing() {
        let gs = steam_id(ACCOUNT_GAME_SERVER, 7);
        let d = armed();
        d.binding.store(true, Ordering::SeqCst);
        assert!(!d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_recv_exempt(gs, |_| false).is_none());
        assert_ne!(
            d.bound_epoch.load(Ordering::SeqCst),
            d.epoch.load(Ordering::SeqCst)
        );
        assert_eq!(d.bound_id.load(Ordering::SeqCst), 0);
        d.binding.store(false, Ordering::SeqCst);
        assert!(d.im_send_exempt(gs, true, |_| false));
        assert!(d.im_send_exempt(gs, false, |_| false));
        assert_eq!(
            d.im_recv_exempt(gs, |_| false),
            Some(ReadScope::InfoResponseOnly)
        );
    }

    #[test]
    fn racing_first_info_requests_bind_one_server_only() {
        let gs1 = steam_id(ACCOUNT_GAME_SERVER, 7);
        let gs2 = steam_id(ACCOUNT_ANON_GAME_SERVER, 8);
        for i in 0..2_000 {
            let d = armed();
            let barrier = std::sync::Barrier::new(2);
            let (r1, r2) = std::thread::scope(|s| {
                let t = s.spawn(|| {
                    barrier.wait();
                    d.im_send_exempt(gs1, true, |_| false)
                });
                barrier.wait();
                let r2 = d.im_send_exempt(gs2, true, |_| false);
                (t.join().unwrap(), r2)
            });
            assert!(!(r1 && r2), "{i}");
            let bound = d.bound_id.load(Ordering::SeqCst);
            assert!(bound == gs1 || bound == gs2, "{i}");
            assert_eq!(d.im_send_exempt(gs1, false, |_| false), bound == gs1, "{i}");
            assert_eq!(d.im_send_exempt(gs2, false, |_| false), bound == gs2, "{i}");
            assert!(!r1 || bound == gs1, "{i}");
            assert!(!r2 || bound == gs2, "{i}");
        }
    }

    const GLOBAL_TEXT: &[u8] = b"10.77.66.55:28960";

    #[test]
    fn hook_wrappers_answer_from_the_process_wide_record() {
        let g = crate::net::auth::testkit::global_dedicated();
        let key = parse_connect_text(GLOBAL_TEXT).unwrap();
        let other = adr_key(&dw_raw([10, 77, 66, 56])).unwrap();
        assert_eq!(adr_key(&dw_raw([10, 77, 66, 55])), Some(key));
        g.retry(|| {
            if !(g.arm(GLOBAL_TEXT, 1) && active() && exempt(&key)) {
                return false;
            }
            assert!(!exempt(&other));
            assert!(exempt_unless_owned(&key, false));
            assert!(!exempt_unless_owned(&other, true));
            if !exempt(&key) {
                return false;
            }
            assert!(!exempt_unless_owned(&key, true));
            assert!(!exempt(&key));
            assert!(!exempt_unless_owned(&key, false));
            true
        });
        g.retry(|| {
            if !(g.arm(GLOBAL_TEXT, 1) && exempt(&key)) {
                return false;
            }
            on_join_lobby_send(&dw_raw([10, 77, 66, 55]), 2);
            DEDICATED.expire(false, 1 + PENDING_MS);
            if !exempt(&key) {
                return false;
            }
            DEDICATED.expire(false, 2 + LOBBY_MS);
            assert!(!exempt(&key));
            true
        });
        g.retry(|| {
            if !(g.arm(GLOBAL_TEXT, 1) && exempt(&key)) {
                return false;
            }
            on_join_lobby_send(&dw_raw([10, 77, 66, 56]), 2);
            assert!(!exempt(&key));
            true
        });
        g.retry(|| {
            if !(g.arm(GLOBAL_TEXT, 1) && exempt(&key)) {
                return false;
            }
            DEDICATED.expire(false, 1 + PENDING_MS);
            assert!(
                !exempt(&key),
                "without the own JoinLobby the pending window ends it"
            );
            true
        });
        drop(g);
        assert!(!active());
    }

    proptest! {
        #[test]
        fn only_the_recorded_endpoint_is_exempt(
            other_kind in proptest::option::of(0u32..6),
            at in 0usize..12,
            flip: u8,
        ) {
            let d = armed();
            let mut a = host();
            a.kind = other_kind.unwrap_or(a.kind);
            a.bytes[at] ^= flip;
            prop_assert_eq!(d.is_exempt(&a), a == host());
        }
    }
}
