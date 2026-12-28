// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::{LOBBY_SESSION_HOST_XUID, active_client, lobby_session};
use game_data::{Memory, MemoryExt};
use netauth::addrbook::{AdrCheck, AdrKey, check_source};
use netauth::geometry::e0_keys;
use netauth::limits::JOIN_HINT_MS;
use netauth_engine::adr::adr_key;
use netauth_engine::queue::NETADR_LEN;

use netauth_engine::engine::Engine;

use super::dedicated::is_game_server_id;
use crate::net::info::is_individual_xuid;

pub trait DgGame {
    fn table_owner(&self, adr: &AdrKey) -> Option<u64>;
    fn is_member_or_host(&self, xuid: u64) -> bool;
}

pub struct GameTables<'m, M: Memory> {
    pub mem: &'m M,
    pub sessions: [usize; 2],
    pub pool: usize,
}

pub const TABLE_ROWS: usize = 2 * (1 + lobby_session::MEMBER_SLOTS);

impl<M: Memory> GameTables<'_, M> {
    fn walk_ids(&self, mut f: impl FnMut(usize, u64, usize) -> bool) -> bool {
        for &s in &self.sessions {
            if s == 0 {
                continue;
            }
            let host = self
                .mem
                .u64(s.wrapping_add(LOBBY_SESSION_HOST_XUID))
                .unwrap_or(0);
            if host != 0 && f(s, host, 0) {
                return true;
            }
            for i in 0..lobby_session::MEMBER_SLOTS {
                let slot = s
                    .wrapping_add(lobby_session::MEMBERS)
                    .wrapping_add(i.wrapping_mul(lobby_session::MEMBER_STRIDE));
                let xuid = self.mem.u64(slot).unwrap_or(0);
                let member = self
                    .mem
                    .ptr(slot.wrapping_add(lobby_session::MEMBER_PTR))
                    .unwrap_or(0);
                if xuid == 0 || member == 0 {
                    continue;
                }
                if f(s, xuid, member) {
                    return true;
                }
            }
        }
        false
    }

    pub fn has_identity(&self, xuid: u64) -> bool {
        xuid != 0 && self.walk_ids(|_, x, _| x == xuid)
    }

    fn host(&self, session: usize) -> u64 {
        if session == 0 {
            return 0;
        }
        let at = session.wrapping_add(LOBBY_SESSION_HOST_XUID);
        self.mem.u64(at).unwrap_or(0)
    }

    pub fn hosts(&self) -> [u64; 2] {
        self.sessions.map(|s| self.host(s))
    }

    /// The host of each session when it is not one of `locals`; 0 for none.
    pub fn remote_hosts(&self, locals: &[u64]) -> [u64; 2] {
        self.sessions
            .map(|s| self.host(s))
            .map(|h| if locals.contains(&h) { 0 } else { h })
    }

    /// Whether `xuid` is in a session one of `locals` hosts.
    pub fn is_guest(&self, locals: &[u64], xuid: u64) -> bool {
        xuid != 0
            && self.walk_ids(|s, x, member| {
                let host = self.host(s);
                member != 0 && x == xuid && host != 0 && locals.contains(&host)
            })
    }

    pub fn snapshot(&self) -> TableSnapshot {
        let mut snap = TableSnapshot::default();
        let mut n = 0usize;
        self.walk_ids(|s, x, member| {
            let adr = if member == 0 {
                self.adr_at(s.wrapping_add(lobby_session::HOST_ADR))
            } else {
                self.member_adr(s, member)
            };
            if let Some(row) = snap.rows.get_mut(n) {
                *row = Some((x, adr));
                n = n.saturating_add(1);
            }
            false
        });
        snap
    }

    fn member_adr(&self, session: usize, member: usize) -> Option<AdrKey> {
        if !active_client::is_record(self.pool, member) {
            return None;
        }
        let lt = self
            .mem
            .u32(session.checked_add(lobby_session::LOBBY_TYPE)?)
            .ok()?;
        let view = member.checked_add(lobby_session::member_view(lt)?)?;
        if self.mem.u8(view).ok()? == 0 {
            return None;
        }
        self.adr_at(view.checked_add(lobby_session::VIEW_NETADR)?)
    }

    fn adr_at(&self, at: usize) -> Option<AdrKey> {
        let mut raw = [0u8; NETADR_LEN];
        self.mem.read(at, &mut raw).ok()?;
        adr_key(&raw)
    }
}

#[derive(Clone, Copy)]
pub struct TableSnapshot {
    rows: [Option<(u64, Option<AdrKey>)>; TABLE_ROWS],
}

impl Default for TableSnapshot {
    fn default() -> Self {
        Self {
            rows: [None; TABLE_ROWS],
        }
    }
}

impl TableSnapshot {
    #[cfg(test)]
    pub fn from_rows(rows: &[(u64, Option<AdrKey>)]) -> Self {
        let mut s = Self::default();
        for (slot, r) in s.rows.iter_mut().zip(rows) {
            *slot = Some(*r);
        }
        s
    }

    pub fn players(&self) -> impl Iterator<Item = u64> + '_ {
        self.rows
            .iter()
            .flatten()
            .map(|(x, _)| *x)
            .filter(|x| *x != 0 && !is_game_server_id(*x))
    }

    pub fn player_at(&self, adr: &AdrKey) -> bool {
        self.rows
            .iter()
            .flatten()
            .any(|(x, a)| a.as_ref() == Some(adr) && !is_game_server_id(*x))
    }
}

impl DgGame for TableSnapshot {
    fn table_owner(&self, adr: &AdrKey) -> Option<u64> {
        let mut owner = None;
        for (x, a) in self.rows.iter().flatten() {
            if a.as_ref() == Some(adr) {
                match owner {
                    None => owner = Some(*x),
                    Some(o) if o != *x => return None,
                    Some(_) => {}
                }
            }
        }
        owner
    }

    fn is_member_or_host(&self, xuid: u64) -> bool {
        xuid != 0 && self.rows.iter().flatten().any(|(x, _)| *x == xuid)
    }
}

pub const ASKED_MAX: usize = 8;
/// An info request from the target or a retry may arrive before its answer.
pub const ANSWER_ADMITS: u8 = 4;

struct HintState {
    asked: [Option<Asked>; ASKED_MAX],
    answers: [Option<Answer>; ASKED_MAX],
}

#[derive(Clone, Copy)]
struct Asked {
    target: u64,
    at_ms: u64,
    /// Packets the friends gate may still let through from this target.
    admits_left: u8,
}

#[derive(Clone, Copy)]
struct Answer {
    sender: u64,
    hosts: LobbyHosts,
    asked_ms: u64,
    at_ms: u64,
    adr: Option<AdrKey>,
}

impl Answer {
    fn names(&self, key: u64) -> bool {
        key != 0 && (self.sender == key || self.hosts.contains(&key))
    }

    /// A guest already in our lobby may still have named the host of the next.
    fn over(&self, joined: impl Fn(u64) -> bool) -> bool {
        joined(self.sender) && self.hosts.iter().all(|h| *h == 0 || joined(*h))
    }
}

pub type LobbyHosts = [u64; game_data::layout::info_response::LOBBIES];

pub struct JoinHint {
    inner: std::sync::Mutex<HintState>,
}

impl JoinHint {
    pub const fn new() -> Self {
        Self {
            inner: std::sync::Mutex::new(HintState {
                asked: [None; ASKED_MAX],
                answers: [None; ASKED_MAX],
            }),
        }
    }

    fn state(&self) -> Option<std::sync::MutexGuard<'_, HintState>> {
        netauth_engine::locks::tolerate(self.inner.try_lock())
    }

    pub fn note_request(&self, target: u64, now_ms: u64) {
        if target == 0 {
            return;
        }
        if let Some(mut s) = self.state() {
            let asked = Asked {
                target,
                at_ms: now_ms,
                admits_left: ANSWER_ADMITS,
            };
            put_for(&mut s.asked, asked, |a| (a.target, a.at_ms));
        }
    }

    /// Whether an info request to `target` is still owed its answer; true for a few packets per
    /// request.
    pub fn admit_answer(&self, target: u64, now_ms: u64) -> bool {
        let Some(mut s) = self.state() else {
            return false;
        };
        s.asked
            .iter_mut()
            .flatten()
            .find(|a| a.target == target && a.admits_left > 0 && fresh(a.at_ms, now_ms))
            .is_some_and(|a| {
                a.admits_left = a.admits_left.saturating_sub(1);
                target != 0
            })
    }

    /// Whether `target` was asked, answered, or was named as a host by one who answered, lately.
    /// Spends nothing; `None` while busy.
    pub fn expects(&self, target: u64, now_ms: u64) -> Option<bool> {
        let s = self.state()?;
        let asked = |a: &Asked| a.target == target && fresh(a.at_ms, now_ms);
        let named = |a: &Answer| a.names(target) && fresh(a.at_ms, now_ms);
        Some(
            target != 0
                && (s.asked.iter().flatten().any(asked) || s.answers.iter().flatten().any(named)),
        )
    }

    pub fn note_response(&self, sender: u64, hosts: LobbyHosts, now_ms: u64) {
        let Some(mut s) = self.state() else {
            return;
        };
        let Some(asked_ms) = s
            .asked
            .iter_mut()
            .find(|a| a.is_some_and(|a| a.target == sender && fresh(a.at_ms, now_ms)))
            .and_then(Option::take)
            .map(|a| a.at_ms)
        else {
            return;
        };
        let answer = Answer {
            sender,
            hosts: hosts.map(|h| if is_individual_xuid(h) { h } else { 0 }),
            asked_ms,
            at_ms: now_ms,
            adr: None,
        };
        put_for(&mut s.answers, answer, |a| (a.sender, a.asked_ms));
    }

    pub fn resolve(
        &self,
        adr: &AdrKey,
        key: u64,
        now_ms: u64,
        joined: impl Fn(u64) -> bool,
    ) -> Option<u64> {
        let mut s = self.state()?;
        for a in &mut s.answers {
            if a.is_some_and(|a| !fresh(a.at_ms, now_ms) || a.over(&joined)) {
                *a = None;
            }
        }
        let live = || s.answers.iter().flatten();
        if live().any(|a| a.names(key)) {
            return Some(key).filter(|k| !joined(*k));
        }
        if is_individual_xuid(key) {
            return None;
        }
        if let Some(a) = live().find(|a| a.adr.as_ref() == Some(adr)) {
            return Some(a.sender);
        }
        let last = latest(&mut s.answers, now_ms)?;
        if last.adr.is_some() {
            return None;
        }
        last.adr = Some(*adr);
        Some(last.sender)
    }

    pub fn target(&self, key: u64, now_ms: u64) -> Option<u64> {
        let mut s = self.state()?;
        let mut live = s
            .answers
            .iter()
            .flatten()
            .filter(|a| fresh(a.at_ms, now_ms));
        if live.any(|a| a.names(key)) {
            return Some(key);
        }
        if is_individual_xuid(key) {
            return None;
        }
        latest(&mut s.answers, now_ms).map(|a| a.sender)
    }

    pub fn clear(&self) {
        if let Some(mut s) = self.state() {
            s.answers = [None; ASKED_MAX];
            s.asked = [None; ASKED_MAX];
        }
    }
}

fn latest(answers: &mut [Option<Answer>], now_ms: u64) -> Option<&mut Answer> {
    answers
        .iter_mut()
        .flatten()
        .filter(|a| fresh(a.at_ms, now_ms))
        .max_by_key(|a| (a.asked_ms, core::cmp::Reverse(a.at_ms)))
}

fn put_for<T: Copy>(all: &mut [Option<T>], v: T, of: impl Fn(&T) -> (u64, u64)) {
    let peer = of(&v).0;
    let at = all
        .iter()
        .position(|e| e.is_some_and(|e| of(&e).0 == peer))
        .or_else(|| {
            all.iter()
                .enumerate()
                .min_by_key(|(_, e)| e.map(|e| of(&e).1))
                .map(|(i, _)| i)
        });
    if let Some(e) = at.and_then(|i| all.get_mut(i)) {
        *e = Some(v);
    }
}

fn fresh(at_ms: u64, now_ms: u64) -> bool {
    now_ms.saturating_sub(at_ms) <= JOIN_HINT_MS
}

impl Default for JoinHint {
    fn default() -> Self {
        Self::new()
    }
}

pub static JOIN_HINT: JoinHint = JoinHint::new();

pub use game_data::layout::instant_message::LOBBY_MESSAGE as LOBBY_IM_TYPE;
pub use game_data::netproto::msg_type::{
    INFO_REQUEST as MSG_TYPE_INFO_REQUEST, JOIN_MEMBER_INFO as MSG_TYPE_JOIN_MEMBER_INFO,
    JOIN_PARTY as MSG_TYPE_JOIN_LOBBY,
};

std::thread_local! {
    static WRITING: core::cell::Cell<i32> = const { core::cell::Cell::new(-1) };
    static SENDING_INFO_REQUEST: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

pub fn sending_info_request() -> bool {
    SENDING_INFO_REQUEST.try_with(|s| s.get()).unwrap_or(false)
}

pub fn on_lobby_msg_write(msg_type: i32) {
    let _ = WRITING.try_with(|w| w.set(msg_type & 0xFF));
}

/// Consumes the thread's record, so a multi-recipient request marks only its first target:
/// that can leave a hint unset, never set a wrong one.
pub fn on_p2p_lobby_im(target: u64, im_type: u8, hint: &JoinHint, now_ms: u64) {
    let was = WRITING.try_with(|w| w.replace(-1)).unwrap_or(-1);
    let info_request = im_type == LOBBY_IM_TYPE && was == MSG_TYPE_INFO_REQUEST;
    let _ = SENDING_INFO_REQUEST.try_with(|s| s.set(info_request));
    if info_request {
        hint.note_request(target, now_ms);
    }
}

pub fn take_join_lobby_write() -> bool {
    take_write(MSG_TYPE_JOIN_LOBBY)
}

pub fn take_join_member_info_write() -> bool {
    take_write(MSG_TYPE_JOIN_MEMBER_INFO)
}

fn take_write(msg_type: i32) -> bool {
    WRITING
        .try_with(|w| {
            let is = w.get() == msg_type;
            if is {
                w.set(-1);
            }
            is
        })
        .unwrap_or(false)
}

pub fn reset_writing() {
    let _ = WRITING.try_with(|w| w.set(-1));
    let _ = SENDING_INFO_REQUEST.try_with(|s| s.set(false));
}

#[cfg(windows)]
fn tick_ms() -> u64 {
    crate::net::live::now_ms()
}

#[cfg(not(windows))]
fn tick_ms() -> u64 {
    0
}

pub fn on_lobby_msg_write_live(msg_type: i32) {
    if super::mode() != super::AuthMode::Ready {
        reset_writing();
        return;
    }
    on_lobby_msg_write(msg_type);
}

pub fn on_p2p_lobby_im_live(target: u64, im_type: u8) {
    if super::mode() == super::AuthMode::Ready {
        on_p2p_lobby_im(target, im_type, &JOIN_HINT, tick_ms());
    } else {
        reset_writing();
    }
}

pub fn admit_answer_live(target: u64) -> bool {
    super::mode() == super::AuthMode::Ready && JOIN_HINT.admit_answer(target, tick_ms())
}

pub fn note_info_response_live(sender: u64, hosts: LobbyHosts) {
    if super::mode() == super::AuthMode::Ready {
        JOIN_HINT.note_response(sender, hosts, tick_ms());
    }
}

pub fn known_xuid(e: &Engine, is_member: impl Fn(u64) -> bool, xuid: u64) -> bool {
    if xuid == 0 {
        return false;
    }
    let in_table = e.sessions.try_read().is_some_and(|t| t.has_peer(xuid));
    in_table || is_member(xuid) || e.driver.try_lock().is_some_and(|d| d.initiating(xuid))
}

/// Refused (`None`) unless: a fragment's destination key, known or named by the join hint, nobody
/// else holds the address for (a quiet book entry holds nothing); else tables then book, agreeing;
/// else the join hint for its one address. Locks are only tried, one at a time.
pub fn resolve_dest(
    payload: &[u8],
    adr: &AdrKey,
    e: &Engine,
    g: &impl DgGame,
    hint: &JoinHint,
    now_ms: u64,
) -> Option<u64> {
    let table = g.table_owner(adr);
    let e0 = e0_keys(payload);
    if let Some(k) = e0
        && (known_xuid(e, |x| g.is_member_or_host(x), k.dest_key)
            || hint.target(k.dest_key, now_ms) == Some(k.dest_key))
    {
        let agrees = table.is_none_or(|x| x == k.dest_key)
            && e.addr.try_lock().is_none_or(|a| {
                check_source(&a, None, adr, k.dest_key, now_ms) != AdrCheck::Conflict
            });
        return agrees.then_some(k.dest_key);
    }
    let booked = e.addr.try_lock().and_then(|a| a.owner(adr).xuid());
    match (table, booked) {
        (Some(t), Some(b)) => (t == b).then_some(t),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => hint.resolve(adr, e0?.dest_key, now_ms, |s| g.is_member_or_host(s)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::layout::netadr;
    use game_data::memory::fake::FakeMemory;
    use netauth::addrbook::{Owner, Source, VERIFIED_FRESH_MS};

    const M: u64 = 0x0110_0001_0000_0001;
    const H: u64 = 0x0110_0001_0000_0002;
    const O: u64 = 0x0110_0001_0000_0099;
    const T0: u64 = 1_000_000;
    const JOIN: u64 = 0x0186_0000_0000_0042;

    use netauth_engine::test_engine;

    pub(crate) fn raw(ip: u32, port: u16, ty: u32) -> [u8; NETADR_LEN] {
        let mut a = [0u8; NETADR_LEN];
        a[..4].copy_from_slice(&ip.to_be_bytes());
        a[4..6].copy_from_slice(&port.to_le_bytes());
        a[8..12].copy_from_slice(&ty.to_le_bytes());
        a
    }

    fn key(ip: u32, port: u16) -> AdrKey {
        adr_key(&raw(ip, port, netadr::TYPE_IP)).unwrap()
    }

    #[derive(Default)]
    pub(crate) struct Table(pub Vec<(u64, Option<AdrKey>)>);

    impl DgGame for Table {
        fn table_owner(&self, adr: &AdrKey) -> Option<u64> {
            self.0
                .iter()
                .find(|(_, a)| a.as_ref() == Some(adr))
                .map(|r| r.0)
        }
        fn is_member_or_host(&self, xuid: u64) -> bool {
            self.0.iter().any(|r| r.0 == xuid)
        }
    }

    fn e0(dest: u64, src: u64) -> Vec<u8> {
        let mut p = vec![0xE0];
        p.extend_from_slice(&dest.to_le_bytes());
        p.extend_from_slice(&src.to_le_bytes());
        p.extend_from_slice(&[0x40, 1, 0, 1, 0, 0, 0, 0, 1, 3, 0, 9, 9, 9]);
        p
    }

    proptest::proptest! {
        #[test]
        fn one_endpoint_key_for_every_caller(
            a in proptest::prelude::any::<[u8; NETADR_LEN]>(),
            b in proptest::prelude::any::<[u8; NETADR_LEN]>(),
            ty in 0u32..6,
            same_ip: bool,
            same_port: bool,
        ) {
            let (mut a, mut b) = (a, b);
            a[8..12].copy_from_slice(&ty.to_le_bytes());
            b[8..12].copy_from_slice(&ty.to_le_bytes());
            if same_ip { b[..4].copy_from_slice(&a[..4]); }
            if same_port { b[4..6].copy_from_slice(&a[4..6]); }
            let network = ty == netadr::TYPE_IP || ty == netadr::TYPE_DEMONWARE;
            let set = |r: &[u8; NETADR_LEN]| r[..4] != [0; 4];
            proptest::prop_assert_eq!(adr_key(&a).is_some(), network && set(&a));
            if let (Some(ka), Some(kb)) = (adr_key(&a), adr_key(&b)) {
                let port_matters = ty == netadr::TYPE_IP;
                let same = a[..4] == b[..4] && (!port_matters || a[4..6] == b[4..6]);
                proptest::prop_assert_eq!(ka == kb, same);
                let mut book = netauth::addrbook::AddrBook::new();
                book.learn(ka, M, Source::Fragmenter, T0);
                proptest::prop_assert_eq!(
                    book.owner(&kb) == Owner::Xuid(M, Source::Fragmenter),
                    same
                );
            }
        }
    }

    #[test]
    fn an_owed_answer_is_admitted_a_few_times_within_the_window() {
        const HOST: u64 = 0x0110_0001_0000_0007;
        let hint = JoinHint::new();
        assert!(!hint.admit_answer(HOST, 0));
        hint.note_request(HOST, 100);
        assert!(!hint.admit_answer(HOST + 1, 100));
        assert!(!hint.admit_answer(0, 100));
        for _ in 0..ANSWER_ADMITS {
            assert!(hint.admit_answer(HOST, 100 + JOIN_HINT_MS));
        }
        assert!(!hint.admit_answer(HOST, 100), "a few packets a request");
        hint.note_response(HOST, [0; 2], 200);
        assert!(
            hint.target(HOST, 200).is_some(),
            "the admitted answer still sets the hint"
        );

        hint.note_request(HOST, 300);
        assert!(!hint.admit_answer(HOST, 301 + JOIN_HINT_MS), "window over");
        hint.note_request(HOST, 400);
        hint.clear();
        assert!(!hint.admit_answer(HOST, 400));
    }

    #[test]
    fn a_player_asked_or_named_is_expected_and_asking_spends_nothing() {
        const HOST: u64 = 0x0110_0001_0000_0007;
        let hint = JoinHint::new();
        assert_eq!(hint.expects(HOST, 0), Some(false));
        assert_eq!(hint.expects(0, 0), Some(false));
        hint.note_request(O, 100);
        for _ in 0..=ANSWER_ADMITS {
            assert_eq!(hint.expects(O, 100 + JOIN_HINT_MS), Some(true));
        }
        assert!(hint.admit_answer(O, 100), "no count was spent");
        assert_eq!(hint.expects(O, 101 + JOIN_HINT_MS), Some(false));
        hint.note_response(O, [HOST, 0], 200);
        for x in [O, HOST] {
            assert_eq!(hint.expects(x, 200), Some(true), "{x:#x}");
        }
        assert_eq!(hint.expects(M, 200), Some(false));
        assert_eq!(hint.expects(0, 200), Some(false));
        assert_eq!(hint.expects(HOST, 201 + JOIN_HINT_MS), Some(false));
        let held = hint.inner.lock().unwrap();
        assert_eq!(hint.expects(O, 200), None, "busy");
        drop(held);
    }

    #[test]
    fn adr_key_identifies_network_endpoints_only() {
        let ip = adr_key(&raw(0x0A00_0001, 3074, netadr::TYPE_IP)).unwrap();
        assert_eq!(ip.kind, netadr::TYPE_IP);
        assert_eq!(&ip.bytes[..6], &raw(0x0A00_0001, 3074, 3)[..6]);
        assert_eq!(&ip.bytes[6..], &[0; 6]);
        assert_ne!(Some(ip), adr_key(&raw(0x0A00_0001, 3075, netadr::TYPE_IP)));
        let mut noisy = raw(0x0A00_0001, 3074, netadr::TYPE_IP);
        noisy[6] = 0x55;
        noisy[12..].fill(0xAA);
        assert_eq!(adr_key(&noisy), Some(ip));
        let dw = adr_key(&raw(0x0A00_0001, 1, netadr::TYPE_DEMONWARE)).unwrap();
        assert_eq!(
            adr_key(&raw(0x0A00_0001, 2, netadr::TYPE_DEMONWARE)),
            Some(dw)
        );
        assert_ne!(dw, ip);
        for ty in [0, 1, netadr::TYPE_LOOPBACK, 5, u32::MAX] {
            assert_eq!(adr_key(&raw(0x0A00_0001, 3074, ty)), None);
        }
        assert_eq!(adr_key(&raw(0, 3074, netadr::TYPE_IP)), None);
    }

    #[test]
    fn e0_dest_key_resolves_known_xuid_only() {
        let e = test_engine!();
        let hint = JoinHint::new();
        let g = Table(vec![(H, None)]);
        assert_eq!(
            resolve_dest(&e0(H, M), &key(1, 1), e, &g, &hint, T0),
            Some(H)
        );
        assert_eq!(resolve_dest(&e0(O, M), &key(1, 1), e, &g, &hint, T0), None);
        let mut plain = e0(H, M);
        plain[0] = 0xFF;
        assert_eq!(resolve_dest(&plain, &key(1, 1), e, &g, &hint, T0), None);
        assert!(!known_xuid(e, |_| false, O));
    }

    #[test]
    fn addrbook_resolves_oob() {
        let e = test_engine!();
        e.addr.try_lock().unwrap().learn_verified(key(7, 7), M, T0);
        let oob = b"\xFF\xFF\xFF\xFFgetstatus";
        assert_eq!(
            resolve_dest(oob, &key(7, 7), e, &Table::default(), &JoinHint::new(), T0),
            Some(M)
        );
        assert_eq!(
            resolve_dest(oob, &key(7, 8), e, &Table::default(), &JoinHint::new(), T0),
            None
        );
    }

    #[test]
    fn member_table_resolves() {
        let e = test_engine!();
        let g = Table(vec![(M, Some(key(9, 9))), (H, None)]);
        let oob = b"\xFF\xFF\xFF\xFFloadoutChanged";
        assert_eq!(
            resolve_dest(oob, &key(9, 9), e, &g, &JoinHint::new(), T0),
            Some(M)
        );
        e.addr.try_lock().unwrap().learn_verified(key(9, 9), M, T0);
        assert_eq!(
            resolve_dest(oob, &key(9, 9), e, &g, &JoinHint::new(), T0),
            Some(M)
        );
    }

    #[test]
    fn table_and_book_disagreeing_is_refused() {
        let e = test_engine!();
        let g = Table(vec![(M, Some(key(9, 9)))]);
        e.addr.try_lock().unwrap().learn_verified(key(9, 9), O, T0);
        let oob = b"\xFF\xFF\xFF\xFFloadoutChanged";
        assert_eq!(
            resolve_dest(oob, &key(9, 9), e, &g, &JoinHint::new(), T0),
            None
        );
        assert_eq!(
            resolve_dest(oob, &key(9, 9), e, &Table::default(), &JoinHint::new(), T0),
            Some(O)
        );
    }

    #[test]
    fn a_quiet_holder_does_not_refuse_a_known_key() {
        let e = test_engine!();
        let hint = JoinHint::new();
        let g = Table(vec![(H, None)]);
        e.addr.try_lock().unwrap().learn_verified(key(6, 6), O, T0);
        let at = |now| resolve_dest(&e0(H, M), &key(6, 6), e, &g, &hint, now);
        assert_eq!(at(T0 + VERIFIED_FRESH_MS - 1), None);
        assert_eq!(at(T0 + VERIFIED_FRESH_MS), Some(H));
    }

    #[test]
    fn a_named_hosts_join_is_never_sealed_for_the_address_holder() {
        let e = test_engine!();
        let hint = JoinHint::new();
        hint.note_request(M, T0);
        hint.note_response(M, [H, 0], T0);
        e.addr.try_lock().unwrap().learn_verified(key(6, 6), O, T0);
        let quiet = T0 + VERIFIED_FRESH_MS;
        let at = |k, g: &Table, now| resolve_dest(&e0(k, M), &key(6, 6), e, g, &hint, now);
        let none = Table::default();
        assert_eq!(at(H, &none, quiet - 1), None);
        assert_eq!(at(H, &none, quiet), Some(H));
        assert_eq!(at(H, &Table(vec![(O, Some(key(6, 6)))]), quiet), None);
        assert_eq!(at(JOIN, &none, quiet), Some(O));
    }

    #[test]
    fn dest_key_must_agree_with_the_address() {
        let e = test_engine!();
        let hint = JoinHint::new();
        let g = Table(vec![(H, None), (M, Some(key(5, 5)))]);
        assert_eq!(resolve_dest(&e0(H, O), &key(5, 5), e, &g, &hint, T0), None);
        assert_eq!(
            resolve_dest(&e0(M, O), &key(5, 5), e, &g, &hint, T0),
            Some(M)
        );
        let g = Table(vec![(H, None)]);
        e.addr
            .try_lock()
            .unwrap()
            .learn(key(6, 6), O, Source::Fragmenter, T0);
        assert_eq!(resolve_dest(&e0(H, M), &key(6, 6), e, &g, &hint, T0), None);
        assert_eq!(
            resolve_dest(&e0(H, M), &key(7, 7), e, &g, &hint, T0),
            Some(H)
        );
    }

    fn solicited(hint: &JoinHint, sender: u64, now: u64) {
        hint.note_request(sender, now);
        hint.note_response(sender, [0; 2], now);
    }

    #[test]
    fn join_phase_resolves_to_info_response_sender() {
        let e = test_engine!();
        let hint = JoinHint::new();
        let g = Table::default();
        let join = e0(JOIN, M);
        assert_eq!(resolve_dest(&join, &key(3, 3), e, &g, &hint, T0), None);
        solicited(&hint, H, T0);
        assert_eq!(resolve_dest(&join, &key(3, 3), e, &g, &hint, T0), Some(H));
        assert_eq!(
            resolve_dest(&join, &key(3, 3), e, &g, &hint, T0 + JOIN_HINT_MS),
            Some(H)
        );
        assert_eq!(
            resolve_dest(b"\xFF\xFF\xFF\xFFping", &key(3, 3), e, &g, &hint, T0),
            None
        );
        assert_eq!(
            resolve_dest(&join, &key(3, 3), e, &g, &hint, T0 + JOIN_HINT_MS + 1),
            None
        );
    }

    #[test]
    fn unsolicited_info_response_sets_no_hint() {
        let h = JoinHint::new();
        h.note_response(O, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
        h.note_request(H, T0);
        h.note_response(O, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
        h.note_response(H, [0; 2], T0 + JOIN_HINT_MS + 1);
        assert_eq!(h.target(JOIN, T0 + JOIN_HINT_MS + 1), None);
        h.note_request(H, T0 + 100);
        h.note_response(H, [0; 2], T0 + 100);
        assert_eq!(h.target(JOIN, T0 + 100), Some(H));
        h.clear();
        h.note_request(H, T0);
        h.note_response(H, [0; 2], T0);
        h.clear();
        h.note_response(H, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
    }

    #[test]
    fn first_matching_hint_is_kept() {
        let h = JoinHint::new();
        h.note_request(H, T0);
        h.note_request(O, T0);
        h.note_response(H, [0; 2], T0);
        h.note_response(O, [0; 2], T0 + 1);
        assert_eq!(h.target(JOIN, T0 + 1), Some(H));
    }

    #[test]
    fn the_next_join_gets_its_own_hint() {
        let h = JoinHint::new();
        solicited(&h, H, T0);
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0 + 10, |_| false), Some(H));
        solicited(&h, O, T0 + 5_000);
        assert_eq!(h.target(JOIN, T0 + 5_000), Some(O));
        assert_eq!(h.resolve(&key(4, 4), JOIN, T0 + 5_010, |_| false), Some(O));
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0 + 5_020, |_| false), Some(H));
        assert_eq!(h.resolve(&key(5, 5), JOIN, T0 + 5_020, |_| false), None);
        let late = T0 + JOIN_HINT_MS + 1;
        assert_eq!(h.resolve(&key(3, 3), JOIN, late, |_| false), None);
        assert_eq!(h.resolve(&key(4, 4), JOIN, late, |_| false), Some(O));
        h.clear();
        assert_eq!(h.resolve(&key(4, 4), JOIN, late, |_| false), None);
    }

    #[test]
    fn a_late_answer_cannot_take_a_join_over() {
        for early in [false, true] {
            let h = JoinHint::new();
            h.note_request(O, T0);
            h.note_request(H, T0 + 1_000);
            if early {
                h.note_response(O, [0; 2], T0 + 1_010);
            }
            h.note_response(H, [0; 2], T0 + 1_020);
            h.note_response(O, [0; 2], T0 + 1_030);
            assert_eq!(h.target(JOIN, T0 + 1_030), Some(H), "early {early}");
            assert_eq!(h.resolve(&key(3, 3), JOIN, T0 + 1_040, |_| false), Some(H));
            h.note_response(O, [0; 2], T0 + 1_050);
            assert_eq!(h.resolve(&key(3, 3), JOIN, T0 + 1_060, |_| false), Some(H));
        }
    }

    #[test]
    fn hint_bound_to_the_join_address_and_cleared() {
        let h = JoinHint::new();
        solicited(&h, H, T0);
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0, |_| false), Some(H));
        assert_eq!(h.resolve(&key(4, 4), JOIN, T0, |_| false), None);
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0, |_| false), Some(H));
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0, |x| x == H), None);
        assert_eq!(h.target(JOIN, T0), None);
        solicited(&h, H, T0);
        h.clear();
        assert_eq!(h.resolve(&key(3, 3), JOIN, T0, |_| false), None);
        solicited(&h, O, T0 + 5);
        assert_eq!(h.resolve(&key(4, 4), JOIN, T0 + 5, |_| false), Some(O));
    }

    #[test]
    fn a_join_goes_to_the_host_its_key_names() {
        for order in [[H, O], [O, H]] {
            let h = JoinHint::new();
            h.note_request(order[0], T0);
            h.note_request(order[1], T0 + 50);
            h.note_response(H, [H, 0], T0 + 100);
            h.note_response(O, [0, O], T0 + 120);
            assert_eq!(h.target(H, T0 + 130), Some(H));
            assert_eq!(h.resolve(&key(3, 3), H, T0 + 140, |_| false), Some(H));
            h.note_request(H, T0 + 5_000);
            h.note_response(H, [H, 0], T0 + 5_100);
            assert_eq!(h.target(H, T0 + 5_110), Some(H));
            assert_eq!(h.resolve(&key(3, 3), H, T0 + 5_120, |_| false), Some(H));
            assert_eq!(h.resolve(&key(3, 3), O, T0 + 5_130, |_| false), Some(O));
            assert_eq!(h.resolve(&key(3, 3), O, T0 + 5_140, |x| x == O), None);
            let late = T0 + 5_100 + JOIN_HINT_MS + 1;
            assert_eq!(h.target(H, late), None);
        }
    }

    #[test]
    fn a_guests_answer_leads_to_its_host() {
        let h = JoinHint::new();
        h.note_request(M, T0);
        h.note_response(M, [M, H], T0 + 10);
        assert_eq!(h.target(H, T0 + 20), Some(H));
        assert_eq!(h.resolve(&key(3, 3), H, T0 + 20, |x| x == M), Some(H));
        h.clear();
        h.note_request(M, T0);
        h.note_response(M, [JOIN, 0], T0);
        assert_eq!(h.target(JOIN, T0), Some(M));
    }

    #[test]
    fn an_unsolicited_answer_names_no_host() {
        let h = JoinHint::new();
        h.note_response(O, [H, O], T0);
        solicited(&h, M, T0);
        assert_eq!(h.target(H, T0), None);
        assert_eq!(h.resolve(&key(3, 3), H, T0, |_| false), None);
    }

    const SESSION0: usize = 0x10_0000;
    const SESSION1: usize = 0x20_0000;
    const POOL: usize = 0x400_0000;
    const MEMBER: usize = POOL + 2 * active_client::STRIDE;

    fn tables() -> FakeMemory {
        let mut m = FakeMemory::new();
        for s in [SESSION0, SESSION1] {
            m.map(s, &vec![0u8; 0x460]);
        }
        m.write(SESSION1 + lobby_session::LOBBY_TYPE, &1u32.to_le_bytes());
        m.map(MEMBER, &vec![0u8; 0x540]);
        m.write(SESSION0 + LOBBY_SESSION_HOST_XUID, &H.to_le_bytes());
        m.write(
            SESSION0 + lobby_session::HOST_ADR,
            &raw(0x0A00_0002, 3074, netadr::TYPE_IP),
        );
        let slot = SESSION1 + lobby_session::MEMBERS + 3 * lobby_session::MEMBER_STRIDE;
        m.write(slot, &M.to_le_bytes());
        m.write(slot + lobby_session::MEMBER_PTR, &MEMBER.to_le_bytes());
        let view = MEMBER + lobby_session::member_view(1).unwrap();
        m.write(view, &[1]);
        m.write(
            view + lobby_session::VIEW_NETADR,
            &raw(0x0A00_0001, 3074, netadr::TYPE_IP),
        );
        m
    }

    fn gt(m: &FakeMemory, sessions: [usize; 2]) -> GameTables<'_, FakeMemory> {
        GameTables {
            mem: m,
            sessions,
            pool: POOL,
        }
    }

    #[test]
    fn game_tables_read_hosts_and_member_views() {
        let m = tables();
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0002, 3074)), Some(H));
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3074)), Some(M));
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3075)), None);
        assert!(g.has_identity(M) && g.has_identity(H));
        assert!(!g.has_identity(O) && !g.has_identity(0));
        let s = g.snapshot();
        assert_eq!(s.table_owner(&key(0x0A00_0001, 3074)), Some(M));
        assert!(s.is_member_or_host(H) && !s.is_member_or_host(O));

        let mut m = tables();
        m.write(MEMBER + lobby_session::member_view(1).unwrap(), &[0]);
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3074)), None);
        assert!(g.has_identity(M));

        let m = tables();
        assert!(!gt(&m, [0, 0]).has_identity(H));
        let mut m = FakeMemory::new();
        m.map(SESSION1, &vec![0u8; 0x460]);
        let slot = SESSION1 + lobby_session::MEMBERS;
        m.write(slot, &M.to_le_bytes());
        m.write(slot + 8, &0xDEAD_0000usize.to_le_bytes());
        let g = gt(&m, [0, SESSION1]);
        assert!(g.has_identity(M));
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3074)), None);
    }

    #[test]
    fn hosts_and_guests_are_told_apart_by_session() {
        let m = tables();
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.remote_hosts(&[M, 0]), [H, 0]);
        assert_eq!(g.remote_hosts(&[H, 0]), [0, 0], "we host");
        assert_eq!(gt(&m, [0, 0]).remote_hosts(&[M]), [0, 0]);
        assert!(!g.is_guest(&[H], M), "a member of a session without a host");

        let mut m = tables();
        m.write(SESSION1 + LOBBY_SESSION_HOST_XUID, &H.to_le_bytes());
        let g = gt(&m, [SESSION0, SESSION1]);
        assert!(g.is_guest(&[0, H], M));
        assert!(!g.is_guest(&[O, 0], M), "someone else hosts");
        assert!(!g.is_guest(&[H], O) && !g.is_guest(&[H], 0));
        assert!(!g.is_guest(&[H], H), "the host is no guest");
    }

    #[test]
    fn member_view_follows_the_session_lobby_type() {
        let mut m = tables();
        m.write(SESSION1 + lobby_session::LOBBY_TYPE, &0u32.to_le_bytes());
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3074)), None);
        let v0 = MEMBER + lobby_session::member_view(0).unwrap();
        m.write(v0, &[1]);
        m.write(
            v0 + lobby_session::VIEW_NETADR,
            &raw(0x0A00_0009, 3074, netadr::TYPE_IP),
        );
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0009, 3074)), Some(M));
        m.write(SESSION1 + lobby_session::LOBBY_TYPE, &7u32.to_le_bytes());
        assert_eq!(
            gt(&m, [SESSION0, SESSION1])
                .snapshot()
                .table_owner(&key(0x0A00_0009, 3074)),
            None
        );
    }

    struct Counting<'a>(&'a FakeMemory, core::cell::Cell<(usize, usize)>);

    impl Memory for Counting<'_> {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            let (n, rec) = self.1.get();
            let in_pool = addr >= POOL;
            self.1.set((n + 1, rec + usize::from(in_pool)));
            self.0.read(addr, out)
        }
    }

    #[test]
    fn identity_walk_reads_no_member_record_and_snapshot_reads_once() {
        let m = tables();
        let c = Counting(&m, core::cell::Cell::new((0, 0)));
        let g = GameTables {
            mem: &c,
            sessions: [SESSION0, SESSION1],
            pool: POOL,
        };
        assert!(g.has_identity(M));
        assert_eq!(c.1.get().1, 0);
        c.1.set((0, 0));
        let s = g.snapshot();
        let (reads, records) = c.1.get();
        assert_eq!(records, 2, "flag and address of the one member view");
        for _ in 0..100 {
            assert_eq!(s.table_owner(&key(0x0A00_0001, 3074)), Some(M));
            assert!(s.is_member_or_host(H));
        }
        assert_eq!(c.1.get().0, reads);
    }

    #[test]
    fn ambiguous_table_address_is_owned_by_nobody() {
        let mut m = tables();
        m.write(
            SESSION0 + lobby_session::HOST_ADR,
            &raw(0x0A00_0001, 3074, netadr::TYPE_IP),
        );
        let g = gt(&m, [SESSION0, SESSION1]);
        assert_eq!(g.snapshot().table_owner(&key(0x0A00_0001, 3074)), None);
        assert!(g.has_identity(M) && g.has_identity(H));
        let mut m = tables();
        m.write(SESSION0 + LOBBY_SESSION_HOST_XUID, &M.to_le_bytes());
        m.write(
            SESSION0 + lobby_session::HOST_ADR,
            &raw(0x0A00_0001, 3074, netadr::TYPE_IP),
        );
        assert_eq!(
            gt(&m, [SESSION0, SESSION1])
                .snapshot()
                .table_owner(&key(0x0A00_0001, 3074)),
            Some(M)
        );
    }

    #[test]
    fn info_request_send_marks_target_asked() {
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(H, 0x66, &h, T0);
        h.note_response(H, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
        h.note_response(O, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), Some(O));
        let h = JoinHint::new();
        on_lobby_msg_write(0x01);
        on_p2p_lobby_im(H, LOBBY_IM_TYPE, &h, T0);
        h.note_response(H, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
    }

    #[test]
    fn join_lobby_write_is_taken_once_by_the_fragment_send() {
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_JOIN_LOBBY);
        assert!(take_join_lobby_write());
        assert!(!take_join_lobby_write());
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        assert!(!take_join_lobby_write());
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        assert!(sending_info_request());
    }

    #[test]
    fn only_the_info_request_send_is_flagged() {
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        assert!(sending_info_request());
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        assert!(!sending_info_request(), "one send per write");
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(O, 0x66, &h, T0);
        assert!(!sending_info_request());
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        reset_writing();
        assert!(!sending_info_request());
    }

    #[test]
    fn stale_info_request_record_never_marks() {
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(H, LOBBY_IM_TYPE, &h, T0);
        on_p2p_lobby_im(O, LOBBY_IM_TYPE, &h, T0);
        h.note_response(O, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
        h.note_response(H, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), Some(H));
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        on_p2p_lobby_im(M, 0x66, &h, T0);
        on_p2p_lobby_im(M, LOBBY_IM_TYPE, &h, T0);
        h.note_response(M, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
        let h = JoinHint::new();
        on_lobby_msg_write(MSG_TYPE_INFO_REQUEST);
        reset_writing();
        on_p2p_lobby_im(M, LOBBY_IM_TYPE, &h, T0);
        h.note_response(M, [0; 2], T0);
        assert_eq!(h.target(JOIN, T0), None);
    }
}
