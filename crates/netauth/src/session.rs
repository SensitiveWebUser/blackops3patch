// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::addrbook::AdrKey;
use crate::handshake::{Established, Role, SessionKeys};
use crate::keys::ClassKey;
use crate::limits::{
    ANSWER_MS, COUNTER_MAX, IM_REPEAT_MS, IM_REPEATS, IM_RESENDS, MEMBER_GRACE_MS,
    OLD_SESSION_GRACE_MS, QUERY_SESSIONS_MAX, QUERY_SPARED_MAX, QUIET_MAX_MS, RECENT_AUTH_MS,
    REFRESH_GAP_MAX_MS, REKEY_AT, SESSION_EVICT_IDLE_MS, SESSION_IDLE_MS, SESSIONS_MAX,
};
use crate::mac::mac;
use crate::path::PathGate;
use crate::replay::Window;
use crate::slot::{Slot, words};

const _: () = assert!(SESSIONS_MAX <= 256);

const CLOSED_MAX: usize = SESSIONS_MAX;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Datagram = 0,
    Instant = 1,
}

impl Class {
    const fn at(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SessionState {
    Live,
    Retiring { until_ms: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Member,
    Query,
}

pub struct Session {
    peer: u64,
    idx_local: u32,
    idx_peer: u32,
    keys: SessionKeys,
    ctr: [AtomicU32; 2],
    resent: AtomicU32,
    win: [Window; 2],
    adr: Option<AdrKey>,
    pw_gen: u32,
    remember_gen: bool,
    kind: Kind,
    absent_since: Option<u64>,
    demoted_ms: Option<u64>,
    last_ms: AtomicU64,
    last_auth_ms: AtomicU64,
    authed: AtomicBool,
    joining: AtomicBool,
    unanswered_ms: AtomicU64,
    refresh_at_ms: AtomicU64,
    silent: u32,
    state: SessionState,
    generation: u32,
    label: u32,
    ims: RecentIms,
    path: PathGate,
    game_high: u32,
}

#[derive(Clone, Copy, Default)]
struct RecentIms {
    seen: [(u64, u64); IM_REPEATS],
    next: usize,
}

impl RecentIms {
    fn note(&mut self, hash: u64, now_ms: u64) {
        if let Some(s) = self.seen.get_mut(self.next % IM_REPEATS) {
            *s = (hash, now_ms);
        }
        self.next = self.next.wrapping_add(1);
    }

    fn take(&mut self, hash: u64, now_ms: u64) -> bool {
        let hit = self
            .seen
            .iter_mut()
            .find(|(h, at)| *h == hash && now_ms.saturating_sub(*at) <= IM_REPEAT_MS);
        hit.map(|s| *s = (0, 0)).is_some()
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session")
            .field("kind", &self.kind)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Session {
    pub fn peer(&self) -> u64 {
        self.peer
    }

    pub fn idx_local(&self) -> u32 {
        self.idx_local
    }

    pub fn idx_peer(&self) -> u32 {
        self.idx_peer
    }

    pub fn pw_gen(&self) -> u32 {
        self.pw_gen
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn state(&self) -> SessionState {
        self.state
    }

    pub fn label(&self) -> u32 {
        self.label
    }

    pub fn adr(&self) -> Option<AdrKey> {
        self.adr
    }

    pub fn send_key(&self, c: Class) -> &ClassKey {
        match c {
            Class::Datagram => &self.keys.dg_send,
            Class::Instant => &self.keys.im_send,
        }
    }

    pub fn recv_key(&self, c: Class) -> &ClassKey {
        match c {
            Class::Datagram => &self.keys.dg_recv,
            Class::Instant => &self.keys.im_recv,
        }
    }

    /// The next send counter for `c`, `None` for good past `COUNTER_MAX` and while retiring.
    pub fn next_counter(&self, c: Class) -> Option<u32> {
        if self.state != SessionState::Live {
            return None;
        }
        let prev = self
            .ctr
            .get(c.at())?
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                if v < COUNTER_MAX {
                    v.checked_add(1)
                } else {
                    None
                }
            })
            .ok()?;
        prev.checked_add(1)
    }

    /// For a message already sent under an earlier session; the counter itself says so.
    pub fn next_resend(&self) -> Option<u32> {
        if self.state != SessionState::Live {
            return None;
        }
        let prev = self
            .resent
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v < IM_RESENDS).then(|| v.saturating_add(1))
            })
            .ok()?;
        prev.checked_add(1)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_counters_for_test(&self, v: u32) {
        for c in &self.ctr {
            c.store(v, Ordering::Relaxed);
        }
    }

    pub fn needs_rekey(&self) -> bool {
        self.ctr
            .iter()
            .any(|c| c.load(Ordering::Relaxed) >= REKEY_AT)
    }

    pub fn replay_ok(&self, c: Class, counter: u32) -> bool {
        self.win.get(c.at()).is_some_and(|w| w.check(counter))
    }

    pub fn recent_auth(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_auth_ms.load(Ordering::Relaxed)) <= RECENT_AUTH_MS
    }

    /// Demoted within `MEMBER_GRACE_MS`, or under an old password for no longer: maybe a member
    /// slow table reads missed, or one coming back.
    fn recently_demoted(&self, now_ms: u64) -> bool {
        self.demoted_ms
            .is_some_and(|d| now_ms.saturating_sub(d) < MEMBER_GRACE_MS)
    }

    fn active(&self, now_ms: u64) -> bool {
        self.authed.load(Ordering::Relaxed) && self.recent_auth(now_ms)
    }

    pub fn note_send(&self, now_ms: u64) {
        self.last_ms.fetch_max(now_ms, Ordering::Relaxed);
        let quiet = now_ms.saturating_sub(self.last_auth_ms.load(Ordering::Relaxed));
        if self.joining.swap(false, Ordering::Relaxed) || quiet > self.quiet_ms() {
            let _ = self.unanswered_ms.compare_exchange(
                0,
                now_ms,
                Ordering::Relaxed,
                Ordering::Relaxed,
            );
        }
    }

    fn quiet_ms(&self) -> u64 {
        (RECENT_AUTH_MS << self.silent.min(8)).min(QUIET_MAX_MS)
    }

    pub fn unanswered(&self) -> bool {
        self.unanswered_ms.load(Ordering::Relaxed) != 0
    }

    pub fn answered_since(&self, at_ms: u64) -> bool {
        self.last_auth_ms.load(Ordering::Relaxed) >= at_ms
    }

    /// Whether the peer may have lost this session. Only our own sends lead here, never a packet
    /// received, so a stranger cannot make us start a handshake.
    pub fn refresh_due(&self, now_ms: u64) -> bool {
        let since = self.unanswered_ms.load(Ordering::Relaxed);
        since != 0
            && now_ms.saturating_sub(since) >= ANSWER_MS
            && now_ms >= self.refresh_at_ms.load(Ordering::Relaxed)
    }

    /// Asked now, after `guesses` recent tries that spent a password guess on the peer. Those
    /// lengthen the wait, to stay under both sides' lockouts; tries nobody answered do not, so a
    /// host back after a long absence is found soon.
    pub fn note_refresh(&self, now_ms: u64, guesses: u32) {
        let gap = RECENT_AUTH_MS
            .saturating_mul(u64::from(guesses).saturating_add(1))
            .min(REFRESH_GAP_MAX_MS);
        self.refresh_at_ms
            .store(now_ms.saturating_add(gap), Ordering::Relaxed);
    }

    fn last(&self) -> u64 {
        self.last_ms.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    fn key_bytes(&self) -> [[u8; 16]; 4] {
        [
            self.keys.dg_send.expose(),
            self.keys.dg_recv.expose(),
            self.keys.im_send.expose(),
            self.keys.im_recv.expose(),
        ]
    }

    fn is_retiring(&self) -> bool {
        matches!(self.state, SessionState::Retiring { .. })
    }

    fn wipe_keys(&mut self) {
        for k in [
            &mut self.keys.dg_send,
            &mut self.keys.dg_recv,
            &mut self.keys.im_send,
            &mut self.keys.im_recv,
        ] {
            *k = ClassKey::from_bytes([0; 16]);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotRef {
    pub slot: u8,
    pub generation: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallError {
    Full,
    IndexInUse,
    OldPassword,
}

#[derive(Clone, Copy)]
struct Closed {
    peer: u64,
    pw_gen: u32,
    at_ms: u64,
    absent_since: Option<u64>,
}

struct GenMemory {
    closed: [Option<Closed>; CLOSED_MAX],
    cur: Option<u32>,
    prev: Option<(u32, u64)>,
}

impl GenMemory {
    const fn new() -> Self {
        Self {
            closed: [None; CLOSED_MAX],
            cur: None,
            prev: None,
        }
    }

    fn set(&mut self, pw_gen: u32, now_ms: u64) {
        if self.cur == Some(pw_gen) {
            return;
        }
        self.prev = self
            .cur
            .map(|c| (c, now_ms.saturating_add(SESSION_IDLE_MS)));
        self.cur = Some(pw_gen);
        let prev = self.prev;
        for c in &mut self.closed {
            if c.is_some_and(|c| c.pw_gen != pw_gen && prev.is_none_or(|(p, _)| c.pw_gen != p)) {
                *c = None;
            }
        }
    }

    fn is_current(&self, pw_gen: u32) -> bool {
        self.cur.is_none_or(|c| c == pw_gen)
    }

    fn held(&self, pw_gen: u32) -> bool {
        self.is_current(pw_gen) || self.prev.is_some_and(|(p, _)| p == pw_gen)
    }

    fn closed_usable(&self, pw_gen: u32, now_ms: u64) -> bool {
        self.is_current(pw_gen)
            || self
                .prev
                .is_some_and(|(p, until)| p == pw_gen && now_ms <= until)
    }

    fn closed_gen(&self, peer: u64, now_ms: u64) -> Option<u32> {
        self.closed
            .iter()
            .flatten()
            .find(|c| {
                c.peer == peer
                    && now_ms.saturating_sub(c.at_ms) <= SESSION_IDLE_MS
                    && self.closed_usable(c.pw_gen, now_ms)
            })
            .map(|c| c.pw_gen)
    }

    fn forget(&mut self, peer: u64) {
        for c in &mut self.closed {
            if c.is_some_and(|c| c.peer == peer) {
                *c = None;
            }
        }
    }

    fn expire(&mut self, now_ms: u64) {
        for c in &mut self.closed {
            if c.is_some_and(|c| now_ms.saturating_sub(c.at_ms) > SESSION_IDLE_MS) {
                *c = None;
            }
        }
    }

    /// A peer missed on every check for `MEMBER_GRACE_MS` has left: it loses an old password.
    fn sync_members(&mut self, is_member: impl Fn(u64) -> bool, now_ms: u64) {
        let cur = self.cur;
        for slot in &mut self.closed {
            let Some(c) = slot else { continue };
            if is_member(c.peer) {
                c.absent_since = None;
                continue;
            }
            let since = *c.absent_since.get_or_insert(now_ms);
            if cur.is_some_and(|g| g != c.pw_gen) && now_ms.saturating_sub(since) >= MEMBER_GRACE_MS
            {
                *slot = None;
            }
        }
    }

    fn remember(&mut self, s: &Session, at_ms: u64) {
        let peer = s.peer;
        let at = self
            .closed
            .iter()
            .position(|c| c.is_some_and(|c| c.peer == peer))
            .or_else(|| {
                self.closed
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, c)| c.map(|c| c.at_ms))
                    .map(|(i, _)| i)
            });
        if let Some(c) = at.and_then(|i| self.closed.get_mut(i))
            && c.is_none_or(|c| c.peer != peer || c.at_ms <= at_ms)
        {
            *c = Some(Closed {
                peer,
                pw_gen: s.pw_gen,
                at_ms,
                absent_since: s.absent_since,
            });
        }
    }
}

pub struct SessionTable {
    slots: [Slot<Session, { words::<Session>() }>; SESSIONS_MAX],
    next_gen: u32,
    gens: GenMemory,
    #[cfg(test)]
    last_wiped: Option<[[u8; 16]; 4]>,
}

impl Default for SessionTable {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionTable {
    pub const fn new() -> Self {
        Self {
            slots: [Slot::EMPTY; SESSIONS_MAX],
            next_gen: 1,
            gens: GenMemory::new(),
            #[cfg(test)]
            last_wiped: None,
        }
    }

    /// Live/retiring peers keep the previous generation untimed; others only for
    /// `SESSION_IDLE_MS` after the change. A second change drops it.
    pub fn set_password_gen(&mut self, pw_gen: u32, now_ms: u64) {
        self.gens.set(pw_gen, now_ms);
    }

    /// Closes the query sessions, retiring ones too, whose peer `keep` does not name. A remembered
    /// generation goes only once its peer has left, as in `sync_members`: `keep` may be a missed
    /// read.
    pub fn close_queries(&mut self, keep: impl Fn(u64) -> bool, now_ms: u64) -> bool {
        self.gens.sync_members(&keep, now_ms);
        self.close_where(now_ms, |s| s.kind == Kind::Query && !keep(s.peer))
    }

    /// Closes for good: the peer's next handshake uses the current password, even if it was a
    /// member before.
    fn close_strangers(&mut self, now_ms: u64, pred: impl Fn(&Session) -> bool) {
        let mut gone = [None; SESSIONS_MAX];
        for (s, g) in self.slots.iter().flatten().zip(gone.iter_mut()) {
            *g = pred(s).then_some(s.peer);
        }
        self.close_where(now_ms, pred);
        for p in gone.iter().flatten() {
            self.gens.forget(*p);
        }
    }

    pub fn install(
        &mut self,
        e: Established,
        pw_gen: u32,
        kind: Kind,
        now_ms: u64,
    ) -> Result<SlotRef, InstallError> {
        if !self.index_free(e.idx_local) {
            return Err(InstallError::IndexInUse);
        }
        let peer = e.peer;
        if kind == Kind::Query
            && !self.gens.is_current(pw_gen)
            && self.remembered_gen(peer, now_ms) != Some(pw_gen)
        {
            return Err(InstallError::OldPassword);
        }
        let path = self
            .live_for(peer)
            .map(|(_, s)| s.path)
            .or_else(|| {
                self.slots
                    .iter()
                    .flatten()
                    .find(|s| s.peer == peer)
                    .map(|s| s.path)
            })
            .unwrap_or_default();
        self.close_where(now_ms, |s| s.peer == peer && s.is_retiring());
        let old = self.live_slot(peer);
        let prior = old.and_then(|o| self.slots.get(o)?.as_ref());
        let silent = prior.map_or(0, |s| {
            if s.authed.load(Ordering::Relaxed) {
                0
            } else {
                s.silent.saturating_add(1)
            }
        });
        let (kind, absent_since, demoted_ms) = match prior {
            Some(s) if s.kind == Kind::Member => (Kind::Member, s.absent_since, None),
            Some(s) if kind == Kind::Query => (kind, None, s.demoted_ms),
            _ => (kind, None, None),
        };
        let ims = prior.map(|s| s.ims).unwrap_or_default();
        let at = self.make_room(kind, e.role == Role::Responder, old, now_ms)?;
        let slot = u8::try_from(at).map_err(|_| InstallError::Full)?;
        if let Some(o) = old.filter(|o| *o != at)
            && let Some(s) = self.slots.get_mut(o).and_then(Slot::as_mut)
        {
            s.state = SessionState::Retiring {
                until_ms: now_ms.saturating_add(OLD_SESSION_GRACE_MS),
            };
        }
        let generation = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1);
        let cell = self.slots.get_mut(at).ok_or(InstallError::Full)?;
        *cell = Slot::Full(Session {
            peer,
            idx_local: e.idx_local,
            idx_peer: e.idx_peer,
            keys: e.keys,
            ctr: [AtomicU32::new(0), AtomicU32::new(IM_RESENDS)],
            resent: AtomicU32::new(0),
            win: [Window::new(), Window::new()],
            adr: None,
            pw_gen,
            remember_gen: true,
            kind,
            absent_since,
            demoted_ms,
            last_ms: AtomicU64::new(now_ms),
            last_auth_ms: AtomicU64::new(now_ms),
            authed: AtomicBool::new(false),
            joining: AtomicBool::new(false),
            unanswered_ms: AtomicU64::new(0),
            refresh_at_ms: AtomicU64::new(0),
            silent,
            state: SessionState::Live,
            generation,
            label: 0,
            ims,
            path,
            game_high: 0,
        });
        Ok(SlotRef { slot, generation })
    }

    /// Empties a slot for `kind`; `old` (the peer's own live session) is the last resort. An
    /// `inbound` query never evicts a member, a `recently_demoted` query, nor one of the
    /// `QUERY_SPARED_MAX` most recently active queries (joins in progress); past those the least
    /// recently used still rotates out.
    fn make_room(
        &mut self,
        kind: Kind,
        inbound: bool,
        old: Option<usize>,
        now_ms: u64,
    ) -> Result<usize, InstallError> {
        let spare = inbound && kind == Kind::Query;
        let spared = if spare {
            self.spared_queries(now_ms)
        } else {
            [false; SESSIONS_MAX]
        };
        let query = |i: usize, s: &Session| {
            s.kind == Kind::Query
                && !spared.get(i).copied().unwrap_or(true)
                && !(spare && s.recently_demoted(now_ms))
        };
        if kind == Kind::Query && self.count(Kind::Query) >= QUERY_SESSIONS_MAX {
            let own = old.filter(|o| {
                self.slots
                    .get(*o)
                    .and_then(Slot::as_ref)
                    .is_some_and(|s| s.kind == Kind::Query)
            });
            let v = self
                .lru(|s| s.kind == Kind::Query && s.is_retiring())
                .or_else(|| self.lru_at(query))
                .or(own)
                .ok_or(InstallError::Full)?;
            self.close(v, now_ms);
            return Ok(v);
        }
        if let Some(free) = self.slots.iter().position(Slot::is_none) {
            return Ok(free);
        }
        let v = self
            .lru(Session::is_retiring)
            .or_else(|| self.lru_at(query))
            .or_else(|| {
                self.lru(|s| {
                    !spare
                        && s.kind == Kind::Member
                        && now_ms.saturating_sub(s.last()) >= SESSION_EVICT_IDLE_MS
                })
            })
            .or(old)
            .ok_or(InstallError::Full)?;
        self.close(v, now_ms);
        Ok(v)
    }

    fn spared_queries(&self, now_ms: u64) -> [bool; SESSIONS_MAX] {
        let rank = |i: usize| {
            self.slots
                .get(i)
                .and_then(Slot::as_ref)
                .filter(|s| s.kind == Kind::Query && s.active(now_ms))
                .map(|s| (s.last(), core::cmp::Reverse(i)))
        };
        let mut out = [false; SESSIONS_MAX];
        for (i, o) in out.iter_mut().enumerate() {
            if let Some(r) = rank(i) {
                let newer = (0..SESSIONS_MAX)
                    .filter(|j| rank(*j).is_some_and(|q| q > r))
                    .count();
                *o = newer < QUERY_SPARED_MAX;
            }
        }
        out
    }

    fn query_victim(&self, spare: &[Option<u64>]) -> Option<usize> {
        let q = |s: &Session| s.kind == Kind::Query && !spare.contains(&Some(s.peer));
        self.lru(|s| q(s) && s.is_retiring())
            .or_else(|| self.lru(q))
    }

    fn lru(&self, pred: impl Fn(&Session) -> bool) -> Option<usize> {
        self.lru_at(|_, s| pred(s))
    }

    fn lru_at(&self, pred: impl Fn(usize, &Session) -> bool) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().filter(|s| pred(i, s)).map(|s| (i, s.last())))
            .min_by_key(|(_, t)| *t)
            .map(|(i, _)| i)
    }

    fn count(&self, kind: Kind) -> usize {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.kind == kind)
            .count()
    }

    fn live_slot(&self, peer: u64) -> Option<usize> {
        self.slots.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.peer == peer && !s.is_retiring())
        })
    }

    fn slot_ref(i: usize, s: &Session) -> Option<SlotRef> {
        Some(SlotRef {
            slot: u8::try_from(i).ok()?,
            generation: s.generation,
        })
    }

    pub fn by_index(&self, idx: u32) -> Option<(SlotRef, &Session)> {
        if idx == 0 {
            return None;
        }
        self.slots.iter().enumerate().find_map(|(i, s)| {
            let s = s.as_ref().filter(|s| s.idx_local == idx)?;
            Some((Self::slot_ref(i, s)?, s))
        })
    }

    pub fn live_for(&self, peer: u64) -> Option<(SlotRef, &Session)> {
        let i = self.live_slot(peer)?;
        let s = self.slots.get(i)?.as_ref()?;
        Some((Self::slot_ref(i, s)?, s))
    }

    pub fn has_member(&self, peer: u64) -> bool {
        let member = |s: &Session| s.peer == peer && s.kind == Kind::Member;
        self.slots.iter().flatten().any(member)
    }

    pub fn has_peer(&self, peer: u64) -> bool {
        self.slots.iter().flatten().any(|s| s.peer == peer)
    }

    pub fn peers(&self) -> impl Iterator<Item = u64> + '_ {
        self.slots.iter().flatten().map(|s| s.peer)
    }

    pub fn remembered_gen(&self, peer: u64, now_ms: u64) -> Option<u32> {
        let mut retiring = None;
        for s in self
            .slots
            .iter()
            .flatten()
            .filter(|s| s.peer == peer && s.remember_gen)
        {
            if s.is_retiring() {
                retiring = Some(s.pw_gen);
            } else {
                return Some(s.pw_gen).filter(|g| self.gens.held(*g));
            }
        }
        if retiring.is_some() {
            return retiring.filter(|g| self.gens.held(*g));
        }
        self.gens.closed_gen(peer, now_ms)
    }

    pub fn forget_gen(&mut self, peer: u64) {
        for s in self.slots.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.remember_gen = false;
            s.refresh_at_ms.store(0, Ordering::Relaxed);
        }
        self.gens.forget(peer);
    }

    /// Makes members of the query sessions whose peer `is_member` names, and queries of the member
    /// sessions it has missed on every check for `MEMBER_GRACE_MS` (host migration, a busy read).
    /// A demoted session is never closed for the query cap here: other queries go first, and if
    /// none is left the table runs over the cap. Inbound queries cannot evict it for
    /// `MEMBER_GRACE_MS` after. A peer that has left also loses an old password, whether or not it
    /// still has a session.
    pub fn sync_members(&mut self, is_member: impl Fn(u64) -> bool, now_ms: u64) {
        self.gens.sync_members(&is_member, now_ms);
        let mut demote = [None; SESSIONS_MAX];
        let cur = self.gens.cur;
        let old = |s: &Session| cur.is_some_and(|c| c != s.pw_gen);
        for (s, d) in self.slots.iter_mut().flatten().zip(demote.iter_mut()) {
            if is_member(s.peer) {
                s.kind = Kind::Member;
                s.absent_since = None;
                s.demoted_ms = None;
            } else if s.kind == Kind::Member {
                let since = *s.absent_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= MEMBER_GRACE_MS {
                    *d = Some(s.peer);
                }
            } else if old(s) {
                s.demoted_ms.get_or_insert(now_ms);
            }
        }
        for p in demote.iter().flatten() {
            self.reclassify(*p, Kind::Query, &demote, Some(now_ms));
        }
        self.close_strangers(now_ms, |s| {
            old(s)
                && s.demoted_ms
                    .is_some_and(|d| now_ms.saturating_sub(d) >= MEMBER_GRACE_MS)
        });
    }

    pub fn set_kind(&mut self, peer: u64, kind: Kind) {
        self.reclassify(peer, kind, &[], None);
    }

    /// The game is joining `peer`, a member from now on. It may have dropped our session a moment
    /// ago (a new password, a restart), so the next send expects an answer at once.
    pub fn note_join(&mut self, peer: u64) {
        self.set_kind(peer, Kind::Member);
        if let Some((_, s)) = self.live_for(peer) {
            s.joining.store(true, Ordering::Relaxed);
        }
    }

    fn reclassify(
        &mut self,
        peer: u64,
        kind: Kind,
        spare: &[Option<u64>],
        demoted_ms: Option<u64>,
    ) {
        for s in self.slots.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.kind = kind;
            s.absent_since = None;
            s.demoted_ms = demoted_ms;
        }
        while self.count(Kind::Query) > QUERY_SESSIONS_MAX {
            let Some(v) = self.query_victim(spare) else {
                break;
            };
            let at = self
                .slots
                .get(v)
                .and_then(Slot::as_ref)
                .map_or(0, Session::last);
            self.close(v, at);
        }
    }

    pub fn challenge_due(&self, r: SlotRef, now_ms: u64) -> bool {
        self.session(r)
            .is_some_and(|s| s.path.challenge_due(now_ms))
    }

    pub fn take_challenge(&mut self, r: SlotRef, now_ms: u64, to: AdrKey) -> bool {
        self.get_mut(r)
            .is_some_and(|s| s.path.take_challenge(now_ms, to))
    }

    pub fn challenged(&self, r: SlotRef, adr: &AdrKey, now_ms: u64) -> Option<u64> {
        self.session(r)?.path.challenged(adr, now_ms)
    }

    pub fn take_response(&mut self, r: SlotRef, now_ms: u64) -> bool {
        self.get_mut(r)
            .is_some_and(|s| s.path.take_response(now_ms))
    }

    pub fn newest_game(&mut self, r: SlotRef, counter: u32) -> bool {
        match self.get_mut(r) {
            Some(s) if counter > s.game_high => {
                s.game_high = counter;
                true
            }
            _ => false,
        }
    }

    pub fn set_adr(&mut self, r: SlotRef, adr: AdrKey) -> bool {
        match self.get_mut(r) {
            Some(s) => {
                s.adr = Some(adr);
                true
            }
            None => false,
        }
    }

    pub fn set_label(&mut self, r: SlotRef, label: u32) -> bool {
        match self.get_mut(r) {
            Some(s) => {
                s.label = label;
                true
            }
            None => false,
        }
    }

    pub fn session(&self, r: SlotRef) -> Option<&Session> {
        self.slots
            .get(usize::from(r.slot))?
            .as_ref()
            .filter(|s| s.generation == r.generation)
    }

    fn get_mut(&mut self, r: SlotRef) -> Option<&mut Session> {
        self.slots
            .get_mut(usize::from(r.slot))?
            .as_mut()
            .filter(|s| s.generation == r.generation)
    }

    pub fn commit(&mut self, r: SlotRef, c: Class, counter: u32, now_ms: u64) -> bool {
        let Some(s) = self.get_mut(r) else {
            return false;
        };
        if let SessionState::Retiring { until_ms } = s.state
            && now_ms > until_ms
        {
            return false;
        }
        let ok = s.win.get_mut(c.at()).is_some_and(|w| w.commit(counter));
        if ok {
            s.last_ms.fetch_max(now_ms, Ordering::Relaxed);
            s.last_auth_ms.fetch_max(now_ms, Ordering::Relaxed);
            s.authed.store(true, Ordering::Relaxed);
            s.unanswered_ms.store(0, Ordering::Relaxed);
        }
        ok
    }

    /// Whether the message just committed is a resent copy of one that already opened. Only resend
    /// counters can be: the same bytes sent anew by the game are always a new message.
    pub fn is_repeat(&mut self, r: SlotRef, counter: u32, parts: &[&[u8]], now_ms: u64) -> bool {
        let Some(peer) = self.session(r).map(Session::peer) else {
            return false;
        };
        let at = self.live_slot(peer).unwrap_or(usize::from(r.slot));
        let Some(s) = self.slots.get_mut(at).and_then(Slot::as_mut) else {
            return false;
        };
        let hash = mac(&ClassKey::from_bytes([0; 16]), parts).max(1);
        if counter <= IM_RESENDS && s.ims.take(hash, now_ms) {
            return true;
        }
        s.ims.note(hash, now_ms);
        false
    }

    pub fn index_free(&self, idx: u32) -> bool {
        idx != 0 && !self.slots.iter().flatten().any(|s| s.idx_local == idx)
    }

    pub fn expire(&mut self, now_ms: u64) {
        self.close_where(now_ms, |s| {
            let over = match s.state {
                SessionState::Retiring { until_ms } => now_ms > until_ms,
                SessionState::Live => false,
            };
            over || now_ms.saturating_sub(s.last()) > SESSION_IDLE_MS
        });
        self.gens.expire(now_ms);
    }

    fn close_where(&mut self, now_ms: u64, pred: impl Fn(&Session) -> bool) -> bool {
        let mut any = false;
        for i in 0..SESSIONS_MAX {
            if self.slots.get(i).and_then(Slot::as_ref).is_some_and(&pred) {
                self.close(i, now_ms);
                any = true;
            }
        }
        any
    }

    /// Empties slot `i`, zeroing all of it; a member's generation is remembered. A query's peer may
    /// be a member coming back, so what it used before is left to `GenMemory::sync_members`.
    fn close(&mut self, i: usize, now_ms: u64) {
        let Some(slot) = self.slots.get_mut(i) else {
            return;
        };
        let Some(s) = slot.as_mut() else {
            return;
        };
        if s.kind == Kind::Member && s.remember_gen {
            self.gens.remember(s, now_ms);
        }
        s.wipe_keys();
        #[cfg(test)]
        {
            self.last_wiped = Some(s.key_bytes());
        }
        slot.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{PATH_GAP_MS, PATH_PER_PERIOD, PATH_PERIOD_MS};
    use proptest::prelude::*;

    const TO: AdrKey = AdrKey {
        kind: 3,
        bytes: [1; 12],
    };

    const T0: u64 = 1_000_000;

    fn peer(n: u64) -> u64 {
        0x0110_0001_0000_0000 + n
    }

    fn idx(n: u64) -> u32 {
        0x1000_0000 + n as u32
    }

    fn est(p: u64, idx_local: u32) -> Established {
        let k = |b: u8| ClassKey::from_bytes([b; 16]);
        Established {
            role: Role::Initiator,
            peer: p,
            idx_local,
            idx_peer: !idx_local,
            keys: SessionKeys {
                dg_send: k(1),
                dg_recv: k(2),
                im_send: k(3),
                im_recv: k(4),
            },
        }
    }

    fn put(t: &mut SessionTable, n: u64, kind: Kind, now: u64) -> SlotRef {
        t.install(est(peer(n), idx(n)), 1, kind, now).unwrap()
    }

    fn present(t: &SessionTable, n: u64) -> bool {
        t.by_index(idx(n)).is_some()
    }

    #[test]
    fn install_then_lookup() {
        let mut t = SessionTable::new();
        let r = t
            .install(est(peer(1), idx(1)), 7, Kind::Member, T0)
            .unwrap();
        let (r2, s) = t.by_index(idx(1)).unwrap();
        assert_eq!(r2, r);
        assert_eq!(s.peer(), peer(1));
        assert_eq!(s.idx_local(), idx(1));
        assert_eq!(s.idx_peer(), !idx(1));
        assert_eq!(s.pw_gen(), 7);
        assert_eq!(s.kind(), Kind::Member);
        assert_eq!(s.state(), SessionState::Live);
        assert_eq!(s.send_key(Class::Datagram).expose(), [1; 16]);
        assert_eq!(s.recv_key(Class::Datagram).expose(), [2; 16]);
        assert_eq!(s.send_key(Class::Instant).expose(), [3; 16]);
        assert_eq!(s.recv_key(Class::Instant).expose(), [4; 16]);
        assert!(s.recent_auth(T0 + RECENT_AUTH_MS));
        assert!(!s.recent_auth(T0 + RECENT_AUTH_MS + 1));
        let (r3, s3) = t.live_for(peer(1)).unwrap();
        assert_eq!(r3, r);
        assert_eq!(s3.idx_local(), idx(1));
        assert!(t.by_index(idx(2)).is_none());
        assert!(t.by_index(0).is_none());
        assert!(t.live_for(peer(2)).is_none());
    }

    #[test]
    fn path_gates_are_per_session() {
        let mut t = SessionTable::new();
        let a = put(&mut t, 1, Kind::Member, T0);
        let b = put(&mut t, 2, Kind::Member, T0);
        assert!(t.take_challenge(a, T0, TO));
        assert!(!t.challenge_due(a, T0 + 1) && !t.take_challenge(a, T0 + 1, TO));
        assert!(t.challenge_due(b, T0 + 1) && t.take_challenge(b, T0 + 1, TO));
        assert!(t.take_response(a, T0) && !t.take_response(a, T0 + 1));
        let a2 = t
            .install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 2)
            .unwrap();
        assert!(!t.take_challenge(a2, T0 + 2, TO));
        assert!(t.take_challenge(a2, T0 + PATH_GAP_MS, TO));
        t.expire(T0 + SESSION_IDLE_MS + 10);
        assert!(!t.challenge_due(b, T0 + SESSION_IDLE_MS + 10));
        assert!(!t.take_response(b, T0 + SESSION_IDLE_MS + 10));
    }

    #[test]
    fn labels_follow_the_session() {
        let mut t = SessionTable::new();
        let r = put(&mut t, 1, Kind::Member, T0);
        assert_eq!(t.session(r).map(Session::label), Some(0));
        assert!(t.set_label(r, 7));
        assert_eq!(t.live_for(peer(1)).map(|(_, s)| s.label()), Some(7));
        assert_eq!(t.session(r).map(Session::label), Some(7));
        t.expire(T0 + SESSION_IDLE_MS + 1);
        assert!(t.session(r).is_none());
        assert!(!t.set_label(r, 8));
        let r2 = put(&mut t, 2, Kind::Member, T0 + SESSION_IDLE_MS + 2);
        assert_eq!(t.session(r2).map(Session::label), Some(0));
    }

    #[test]
    fn indices_unique() {
        let mut t = SessionTable::new();
        assert!(!t.index_free(0));
        assert!(t.index_free(idx(1)));
        let r1 = put(&mut t, 1, Kind::Member, T0);
        assert!(!t.index_free(idx(1)));
        assert_eq!(
            t.install(est(peer(2), idx(1)), 1, Kind::Member, T0)
                .unwrap_err(),
            InstallError::IndexInUse
        );
        assert_eq!(
            t.install(est(peer(2), 0), 1, Kind::Member, T0).unwrap_err(),
            InstallError::IndexInUse
        );
        assert!(t.live_for(peer(2)).is_none());
        assert_eq!(t.by_index(idx(1)).unwrap().1.peer(), peer(1));
        assert_eq!(
            t.install(est(peer(1), idx(1)), 1, Kind::Member, T0)
                .unwrap_err(),
            InstallError::IndexInUse
        );
        let r2 = put(&mut t, 2, Kind::Member, T0);
        assert_ne!(r1.generation, r2.generation);
        assert_ne!(r1.slot, r2.slot);
    }

    #[test]
    fn has_peer_and_peers_cover_live_and_retiring() {
        let mut t = SessionTable::new();
        assert!(!t.has_peer(peer(1)));
        put(&mut t, 1, Kind::Member, T0);
        put(&mut t, 2, Kind::Query, T0);
        t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
            .unwrap();
        let mut ps: Vec<u64> = t.peers().collect();
        ps.sort_unstable();
        assert_eq!(ps, [peer(1), peer(1), peer(2)]);
        let until = T0 + 1 + OLD_SESSION_GRACE_MS;
        t.expire(until + 1);
        assert!(t.has_peer(peer(1)));
        assert_eq!(t.peers().count(), 2);
        t.expire(T0 + 1 + SESSION_IDLE_MS + 1);
        assert!(!t.has_peer(peer(1)) && !t.has_peer(peer(2)));
        assert_eq!(t.peers().count(), 0);
    }

    #[test]
    fn rekey_retires_old_for_2000ms() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        let now = T0 + 5;
        let rn = t
            .install(est(peer(1), idx(100)), 1, Kind::Member, now)
            .unwrap();
        let until = now + OLD_SESSION_GRACE_MS;
        let (ro, old) = t.by_index(idx(1)).unwrap();
        assert_eq!(old.state(), SessionState::Retiring { until_ms: until });
        assert_eq!(old.next_counter(Class::Datagram), None);
        assert_eq!(t.live_for(peer(1)).unwrap().0, rn);
        t.expire(until);
        assert!(t.commit(ro, Class::Datagram, 1, until));
        assert!(!t.commit(ro, Class::Datagram, 2, until + 1));
        t.expire(until + 1);
        assert!(!present(&t, 1));
        assert!(t.by_index(idx(100)).is_some());
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
            .unwrap();
        t.install(est(peer(1), idx(200)), 1, Kind::Member, T0 + 2)
            .unwrap();
        assert!(!present(&t, 1));
        assert!(matches!(
            t.by_index(idx(100)).unwrap().1.state(),
            SessionState::Retiring { .. }
        ));
        assert_eq!(t.live_for(peer(1)).unwrap().1.idx_local(), idx(200));
    }

    #[test]
    fn counters_start_at_1() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        let s = t.by_index(idx(1)).unwrap().1;
        assert_eq!(s.next_counter(Class::Datagram), Some(1));
        assert_eq!(s.next_counter(Class::Datagram), Some(2));
        assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 1));
        let resends: Vec<_> = std::iter::from_fn(|| s.next_resend()).collect();
        assert!(resends.into_iter().eq(1..=IM_RESENDS));
        assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 2));
    }

    #[test]
    fn counter_max_then_none() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        let s = t.by_index(idx(1)).unwrap().1;
        s.ctr[Class::Datagram.at()].store(COUNTER_MAX - 1, Ordering::Relaxed);
        assert_eq!(s.next_counter(Class::Datagram), Some(COUNTER_MAX));
        assert_eq!(s.next_counter(Class::Datagram), None);
        assert_eq!(s.next_counter(Class::Datagram), None);
        assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 1));
    }

    #[test]
    fn needs_rekey_at_0x7000_0000() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        let s = t.by_index(idx(1)).unwrap().1;
        for c in [Class::Datagram, Class::Instant] {
            s.ctr[0].store(0, Ordering::Relaxed);
            s.ctr[1].store(0, Ordering::Relaxed);
            s.ctr[c.at()].store(REKEY_AT - 2, Ordering::Relaxed);
            assert_eq!(s.next_counter(c), Some(REKEY_AT - 1));
            assert!(!s.needs_rekey());
            assert_eq!(s.next_counter(c), Some(REKEY_AT));
            assert!(s.needs_rekey());
        }
    }

    #[test]
    fn commit_rejects_stale_slotref() {
        let mut t = SessionTable::new();
        let r1 = put(&mut t, 1, Kind::Member, T0);
        t.expire(T0 + SESSION_IDLE_MS + 1);
        let r2 = put(&mut t, 2, Kind::Member, T0 + SESSION_IDLE_MS + 2);
        assert_eq!(r1.slot, r2.slot);
        assert!(!t.commit(r1, Class::Datagram, 1, T0 + SESSION_IDLE_MS + 3));
        assert!(t.by_index(idx(2)).unwrap().1.replay_ok(Class::Datagram, 1));
        let bogus = SlotRef {
            slot: u8::MAX,
            generation: r2.generation,
        };
        assert!(!t.commit(bogus, Class::Datagram, 1, T0));
    }

    #[test]
    fn replay_window_per_class_independent() {
        let mut t = SessionTable::new();
        let r = put(&mut t, 1, Kind::Member, T0);
        assert!(t.commit(r, Class::Datagram, 5, T0 + 1));
        let s = t.by_index(idx(1)).unwrap().1;
        assert!(!s.replay_ok(Class::Datagram, 5));
        assert!(s.replay_ok(Class::Instant, 5));
        assert!(t.commit(r, Class::Instant, 5, T0 + 2));
        assert!(!t.commit(r, Class::Datagram, 5, T0 + 3));
        assert!(!t.commit(r, Class::Instant, 5, T0 + 3));
        assert!(t.by_index(idx(1)).unwrap().1.recent_auth(T0 + 3));
    }

    #[test]
    fn query_sessions_capped_at_24_and_evicted_first() {
        let mut t = SessionTable::new();
        let n = QUERY_SESSIONS_MAX as u64;
        let refs: Vec<_> = (0..n)
            .map(|i| put(&mut t, i, Kind::Query, T0 + i))
            .collect();
        assert!(t.commit(refs[0], Class::Datagram, 1, T0 + 1000));
        put(&mut t, 100, Kind::Query, T0 + 1001);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        assert!(!present(&t, 1));
        assert!(present(&t, 0) && present(&t, 100));
        for i in 200..260 {
            put(&mut t, i, Kind::Query, T0 + 2000 + i);
            assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        }
        let mut t = SessionTable::new();
        for i in 0..40 {
            put(&mut t, 1000 + i, Kind::Member, T0);
        }
        for i in 0..n {
            put(&mut t, i, Kind::Query, T0 + 10 + i);
        }
        put(&mut t, 5000, Kind::Member, T0 + SESSION_EVICT_IDLE_MS + 100);
        assert!(!present(&t, 0));
        assert_eq!(t.count(Kind::Member), 41);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX - 1);
    }

    fn put_inbound(t: &mut SessionTable, n: u64, now: u64) -> Result<SlotRef, InstallError> {
        let e = Established {
            role: Role::Responder,
            ..est(peer(n), idx(n))
        };
        t.install(e, 1, Kind::Query, now)
    }

    fn put_active(t: &mut SessionTable, n: u64, at: u64) {
        let r = put_inbound(t, n, at).unwrap();
        assert!(t.commit(r, Class::Datagram, 1, at));
    }

    #[test]
    fn inbound_query_flood_never_evicts_a_recently_active_query() {
        let mut t = SessionTable::new();
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put_inbound(&mut t, i, T0 + i).unwrap();
        }
        let j = t.by_index(idx(0)).unwrap().0;
        assert!(t.commit(j, Class::Datagram, 1, T0 + 3000));
        for i in 1..QUERY_SPARED_MAX as u64 {
            let r = t.by_index(idx(i)).unwrap().0;
            assert!(t.commit(r, Class::Datagram, 1, T0 + 4000 + i));
        }
        for i in 100..400 {
            put_inbound(&mut t, i, T0 + 5000 + i).unwrap();
            assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        }
        assert!((0..QUERY_SPARED_MAX as u64).all(|i| present(&t, i)));
        let e = Established {
            role: Role::Responder,
            ..est(peer(0), idx(50))
        };
        t.install(e, 1, Kind::Query, T0 + 6000).unwrap();
        assert_eq!(t.live_for(peer(0)).unwrap().1.idx_local(), idx(50));
        let mut t = SessionTable::new();
        let members = (SESSIONS_MAX - 4) as u64;
        for i in 0..members {
            put(&mut t, 1000 + i, Kind::Member, T0);
        }
        for i in 0..4 {
            put_active(&mut t, i, T0 + 1);
        }
        let now = T0 + RECENT_AUTH_MS;
        assert_eq!(put_inbound(&mut t, 9, now).unwrap_err(), InstallError::Full);
        assert!((0..4).all(|i| present(&t, i)));
        put(&mut t, 2000, Kind::Member, now);
        assert_eq!(t.count(Kind::Query), 3);
    }

    #[test]
    fn active_query_flood_still_admits_a_newcomer() {
        let mut t = SessionTable::new();
        let n = QUERY_SESSIONS_MAX as u64;
        for i in 0..n {
            put_active(&mut t, i, T0 + i);
        }
        let now = T0 + n;
        put_inbound(&mut t, 900, now).unwrap();
        assert!(present(&t, 900) && !present(&t, 0));
        assert!((1..n).all(|i| present(&t, i)));
        for k in 0..100 {
            put_inbound(&mut t, 1000 + k, now + 1 + k).unwrap();
        }
        let spared = n - QUERY_SPARED_MAX as u64..n;
        assert!(spared.clone().all(|i| present(&t, i)));
        assert!((1..spared.start).all(|i| !present(&t, i)));
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        let r = t.by_index(idx(1000 + 99)).unwrap().0;
        assert!(t.commit(r, Class::Datagram, 1, now + 200));
        put_inbound(&mut t, 2000, now + 201).unwrap();
        assert!(!present(&t, spared.start) && present(&t, 1099));
    }

    #[test]
    fn spared_queries_are_the_most_recently_active() {
        let mut t = SessionTable::new();
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put_active(&mut t, i, T0 + 100 - i);
        }
        put(&mut t, 50, Kind::Member, T0 + 200);
        let s = t.spared_queries(T0 + 200);
        let spared: Vec<_> = (0..QUERY_SESSIONS_MAX as u64)
            .filter(|i| {
                let r = t.by_index(idx(*i)).unwrap().0;
                s[usize::from(r.slot)]
            })
            .collect();
        assert_eq!(spared, (0..QUERY_SPARED_MAX as u64).collect::<Vec<_>>());
        assert!(
            t.spared_queries(T0 + 101 + RECENT_AUTH_MS)
                .iter()
                .all(|b| !b)
        );
    }

    #[test]
    fn an_installed_query_that_never_sent_is_not_spared() {
        let mut t = SessionTable::new();
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put_inbound(&mut t, i, T0 + i).unwrap();
        }
        let now = T0 + QUERY_SESSIONS_MAX as u64;
        put_inbound(&mut t, 900, now).unwrap();
        assert!(!present(&t, 0) && present(&t, 900));
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }

    #[test]
    fn an_inbound_query_never_evicts_a_member() {
        let mut t = SessionTable::new();
        for i in 0..SESSIONS_MAX as u64 {
            put(&mut t, 3000 + i, Kind::Member, T0);
        }
        let idle = T0 + SESSION_EVICT_IDLE_MS + 1;
        assert_eq!(
            put_inbound(&mut t, 9, idle).unwrap_err(),
            InstallError::Full
        );
        assert!((0..SESSIONS_MAX as u64).all(|i| present(&t, 3000 + i)));
        put(&mut t, 5000, Kind::Member, idle);
        assert!(present(&t, 5000));
    }

    #[test]
    fn member_sessions_survive_query_flood() {
        let mut t = SessionTable::new();
        let members = (SESSIONS_MAX - QUERY_SESSIONS_MAX) as u64;
        for i in 0..members {
            put(&mut t, 1000 + i, Kind::Member, T0);
        }
        for i in 0..64 {
            put(&mut t, i, Kind::Query, T0 + 1 + i);
            assert_eq!(t.count(Kind::Member), members as usize);
        }
        assert!((0..members).all(|i| present(&t, 1000 + i)));
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        let mut t = SessionTable::new();
        for i in 0..5 {
            put(&mut t, 1000 + i, Kind::Member, T0);
        }
        for i in 0..64 {
            put(&mut t, i, Kind::Query, T0 + 1 + i);
        }
        assert_eq!(t.count(Kind::Member), 5);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }

    #[test]
    fn full_table_refuses_when_only_busy_members() {
        let mut t = SessionTable::new();
        let refs: Vec<_> = (0..SESSIONS_MAX as u64)
            .map(|i| put(&mut t, i, Kind::Member, T0))
            .collect();
        let busy = T0 + SESSION_EVICT_IDLE_MS - 1;
        for kind in [Kind::Query, Kind::Member] {
            assert_eq!(
                t.install(est(peer(500), idx(500)), 1, kind, busy)
                    .unwrap_err(),
                InstallError::Full
            );
        }
        assert!((0..SESSIONS_MAX as u64).all(|i| present(&t, i)));
        assert!(t.live_for(peer(500)).is_none());
        t.install(est(peer(3), idx(300)), 1, Kind::Member, busy)
            .unwrap();
        assert!(!present(&t, 3));
        assert_eq!(t.live_for(peer(3)).unwrap().1.idx_local(), idx(300));
        assert!(
            (0..SESSIONS_MAX as u64)
                .filter(|i| *i != 3)
                .all(|i| present(&t, i))
        );
        for (i, r) in refs.iter().enumerate() {
            if i != 7 && i != 3 {
                assert!(t.commit(*r, Class::Datagram, 1, T0 + 10));
            }
        }
        put(&mut t, 500, Kind::Query, T0 + SESSION_EVICT_IDLE_MS);
        assert!(!present(&t, 7));
        assert!(present(&t, 500));
    }

    #[test]
    fn full_table_evicts_retiring_first() {
        let mut t = SessionTable::new();
        for i in 0..SESSIONS_MAX as u64 - 2 {
            put(&mut t, i, Kind::Member, T0);
        }
        put(&mut t, 100, Kind::Query, T0);
        t.install(est(peer(5), idx(500)), 1, Kind::Member, T0 + 1)
            .unwrap();
        assert!(!t.slots.iter().any(Slot::is_none));
        put(&mut t, 200, Kind::Member, T0 + 2);
        assert!(!present(&t, 5));
        assert!(present(&t, 100));
        assert!(
            (0..SESSIONS_MAX as u64 - 2)
                .filter(|i| *i != 5)
                .all(|i| present(&t, i))
        );
        assert_eq!(t.live_for(peer(5)).unwrap().1.idx_local(), idx(500));
    }

    #[test]
    fn idle_expiry_600000() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        let r2 = put(&mut t, 2, Kind::Member, T0);
        assert!(t.commit(r2, Class::Instant, 1, T0 + 100));
        t.by_index(idx(1)).unwrap().1.note_send(T0 + 50);
        t.expire(T0 + 50 + SESSION_IDLE_MS);
        assert!(present(&t, 1) && present(&t, 2));
        t.expire(T0 + 51 + SESSION_IDLE_MS);
        assert!(!present(&t, 1));
        assert!(present(&t, 2));
        t.expire(T0 + 101 + SESSION_IDLE_MS);
        assert!(!present(&t, 2));
    }

    #[test]
    fn sync_members_promotes_only_named_sessions() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Query, T0);
        put(&mut t, 2, Kind::Query, T0);
        put(&mut t, 3, Kind::Member, T0);
        t.sync_members(|p| p == peer(1) || p == peer(3), T0);
        let kind = |n| t.live_for(peer(n)).map(|(_, s)| s.kind());
        assert_eq!(kind(1), Some(Kind::Member));
        assert_eq!(kind(2), Some(Kind::Query));
        assert_eq!(kind(3), Some(Kind::Member));
    }

    #[test]
    fn sync_members_demotes_after_the_grace() {
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        put(&mut t, 2, Kind::Member, T0);
        t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
            .unwrap();
        let kind = |t: &SessionTable, n| t.live_for(peer(n)).map(|(_, s)| s.kind());
        let only2 = |p| p == peer(2);
        for dt in (0..MEMBER_GRACE_MS).step_by(1000) {
            t.sync_members(only2, T0 + 10 + dt);
            assert_eq!(kind(&t, 1), Some(Kind::Member));
        }
        t.sync_members(|_| true, T0 + MEMBER_GRACE_MS);
        t.sync_members(only2, T0 + MEMBER_GRACE_MS + 1);
        t.sync_members(only2, T0 + 2 * MEMBER_GRACE_MS);
        assert_eq!(kind(&t, 1), Some(Kind::Member));
        t.sync_members(only2, T0 + 2 * MEMBER_GRACE_MS + 1);
        assert_eq!(kind(&t, 1), Some(Kind::Query));
        assert!(
            t.slots
                .iter()
                .flatten()
                .filter(|s| s.peer == peer(1))
                .all(|s| s.kind == Kind::Query)
        );
        assert_eq!(kind(&t, 2), Some(Kind::Member));
        t.sync_members(|_| true, T0 + 2 * MEMBER_GRACE_MS + 2);
        assert_eq!(kind(&t, 1), Some(Kind::Member));
    }

    #[test]
    fn sync_members_demotion_respects_the_query_cap() {
        let mut t = SessionTable::new();
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put(&mut t, i, Kind::Query, T0 + 10 + i);
        }
        put(&mut t, 900, Kind::Member, T0 + 1000);
        let none = |_| false;
        t.sync_members(none, T0 + 1000);
        t.sync_members(none, T0 + 1000 + MEMBER_GRACE_MS);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        assert!(!present(&t, 0) && present(&t, 900));
    }

    #[test]
    fn a_demoted_session_is_never_closed_for_the_query_cap() {
        let mut t = SessionTable::new();
        put(&mut t, 900, Kind::Member, T0);
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put(&mut t, i, Kind::Query, T0 + 10 + i);
        }
        let none = |_| false;
        t.sync_members(none, T0 + 1000);
        t.sync_members(none, T0 + 1000 + MEMBER_GRACE_MS);
        assert!(present(&t, 900));
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        assert!(!present(&t, 0));
        let mut t = SessionTable::new();
        for i in 0..=QUERY_SESSIONS_MAX as u64 {
            put(&mut t, 900 + i, Kind::Member, T0 + i);
        }
        t.sync_members(none, T0 + 1000);
        t.sync_members(none, T0 + 1000 + MEMBER_GRACE_MS);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX + 1);
        t.set_kind(900, Kind::Query);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }

    #[test]
    fn an_inbound_query_never_evicts_a_recently_demoted_member() {
        let mut t = SessionTable::new();
        put(&mut t, 900, Kind::Member, T0);
        let start = T0 + 100;
        for i in 0..QUERY_SESSIONS_MAX as u64 - 1 {
            put_active(&mut t, i, start + i);
        }
        let none = |_| false;
        t.sync_members(none, start + 100);
        let demoted = start + 100 + MEMBER_GRACE_MS;
        t.sync_members(none, demoted);
        assert_eq!(
            t.live_for(peer(900)).map(|(_, s)| s.kind()),
            Some(Kind::Query)
        );
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        for n in 0..2 * QUERY_SESSIONS_MAX as u64 {
            let now = demoted + 1 + n;
            put_active(&mut t, 2000 + n, now);
            assert!(present(&t, 900), "inbound {n}");
            assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        }
        put_active(&mut t, 3000, demoted + MEMBER_GRACE_MS);
        assert!(!present(&t, 900));
        let mut t = SessionTable::new();
        for i in 0..(QUERY_SESSIONS_MAX - QUERY_SPARED_MAX) as u64 {
            put(&mut t, 900 + i, Kind::Member, T0);
        }
        t.sync_members(none, start + 100);
        t.sync_members(none, demoted);
        for i in 0..QUERY_SPARED_MAX as u64 {
            put_active(&mut t, i, demoted + i);
        }
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
        assert_eq!(
            put_inbound(&mut t, 4000, demoted + 100).err(),
            Some(InstallError::Full)
        );
        assert!(
            t.install(est(peer(4001), idx(4001)), 1, Kind::Query, demoted + 101)
                .is_ok()
        );
    }

    #[test]
    fn rekeys_never_refill_the_path_budget() {
        let mut t = SessionTable::new();
        let mut r = put(&mut t, 1, Kind::Query, T0);
        let mut taken = 0;
        for step in 0..39u64 {
            let now = T0 + step * PATH_GAP_MS;
            assert!(now < T0 + PATH_PERIOD_MS);
            taken += usize::from(t.take_challenge(r, now, TO));
            if step % 5 == 4 {
                r = t
                    .install(est(peer(1), idx(200 + step)), 1, Kind::Query, now)
                    .unwrap();
            }
        }
        assert_eq!(taken, PATH_PER_PERIOD as usize);
    }

    #[test]
    fn set_kind_changes_priority() {
        let mut t = SessionTable::new();
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put(&mut t, i, Kind::Query, T0 + i);
        }
        t.set_kind(peer(0), Kind::Member);
        assert_eq!(t.by_index(idx(0)).unwrap().1.kind(), Kind::Member);
        for i in 100..200 {
            put(&mut t, i, Kind::Query, T0 + 1000 + i);
        }
        assert!(present(&t, 0));
        put(&mut t, 900, Kind::Member, T0 + 5000);
        t.set_kind(peer(900), Kind::Query);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }

    #[test]
    fn remembered_gen_for_live_retiring_and_recently_closed() {
        let mut t = SessionTable::new();
        assert_eq!(t.remembered_gen(peer(1), T0), None);
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        assert_eq!(t.remembered_gen(peer(1), T0), Some(3));
        t.install(est(peer(1), idx(2)), 4, Kind::Member, T0 + 1)
            .unwrap();
        assert_eq!(t.remembered_gen(peer(1), T0 + 1), Some(4));
        let mut t = SessionTable::new();
        t.install(est(peer(1), idx(1)), 6, Kind::Member, T0)
            .unwrap();
        t.slots
            .iter_mut()
            .flatten()
            .for_each(|s| s.state = SessionState::Retiring { until_ms: T0 + 10 });
        assert!(t.live_for(peer(1)).is_none());
        assert_eq!(t.remembered_gen(peer(1), T0 + 1), Some(6));
        t.expire(T0 + 11);
        assert!(t.slots.iter().all(Slot::is_none));
        assert_eq!(t.remembered_gen(peer(1), T0 + 5000), Some(6));
        assert_eq!(t.remembered_gen(peer(2), T0 + 5000), None);
    }

    #[test]
    fn remembered_gen_expires_after_session_idle_ms() {
        let mut t = SessionTable::new();
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        let closed_at = T0 + SESSION_IDLE_MS + 1;
        t.expire(closed_at);
        assert!(!present(&t, 1));
        assert_eq!(
            t.remembered_gen(peer(1), closed_at + SESSION_IDLE_MS),
            Some(3)
        );
        assert_eq!(
            t.remembered_gen(peer(1), closed_at + SESSION_IDLE_MS + 1),
            None
        );
    }

    #[test]
    fn previous_password_expires_from_the_change_not_renewed() {
        let mut t = SessionTable::new();
        t.set_password_gen(3, T0);
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        t.expire(T0 + SESSION_IDLE_MS + 1);
        let change = T0 + SESSION_IDLE_MS + 2;
        t.set_password_gen(4, change);
        assert_eq!(t.remembered_gen(peer(1), change + 10), Some(3));
        t.install(est(peer(1), idx(2)), 3, Kind::Member, change + 10)
            .unwrap();
        t.close_where(change + 20, |s| s.peer == peer(1));
        assert_eq!(t.remembered_gen(peer(1), change + SESSION_IDLE_MS), Some(3));
        assert_eq!(
            t.remembered_gen(peer(1), change + SESSION_IDLE_MS + 1),
            None
        );
    }

    #[test]
    fn live_member_keeps_its_generation_after_a_change() {
        let mut t = SessionTable::new();
        t.set_password_gen(3, T0);
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        t.set_password_gen(4, T0 + 1);
        assert_eq!(
            t.remembered_gen(peer(1), T0 + 10 * SESSION_IDLE_MS),
            Some(3)
        );
    }

    #[test]
    fn two_changes_drop_a_live_sessions_generation() {
        let mut t = SessionTable::new();
        t.set_password_gen(3, T0);
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        t.install(est(peer(2), idx(2)), 3, Kind::Member, T0)
            .unwrap();
        t.install(est(peer(2), idx(20)), 3, Kind::Member, T0 + 1)
            .unwrap();
        t.close_where(T0 + 1, |s| s.idx_local == idx(20));
        assert!(t.live_for(peer(2)).is_none());
        t.set_password_gen(4, T0 + 2);
        assert_eq!(t.remembered_gen(peer(1), T0 + 3), Some(3));
        assert_eq!(t.remembered_gen(peer(2), T0 + 3), Some(3));
        t.set_password_gen(5, T0 + 4);
        assert_eq!(t.remembered_gen(peer(1), T0 + 5), None);
        assert_eq!(t.remembered_gen(peer(2), T0 + 5), None);
        t.install(est(peer(3), idx(3)), 4, Kind::Member, T0 + 6)
            .unwrap();
        assert_eq!(
            t.remembered_gen(peer(3), T0 + 6 + 10 * SESSION_IDLE_MS),
            Some(4)
        );
    }

    #[test]
    fn query_flood_keeps_a_members_remembered_generation() {
        let mut t = SessionTable::new();
        t.install(est(peer(1), idx(1)), 7, Kind::Member, T0)
            .unwrap();
        t.close_where(T0 + 1, |s| s.peer == peer(1));
        for i in 0..(4 * SESSIONS_MAX as u64) {
            t.install(est(peer(100 + i), idx(100 + i)), 9, Kind::Query, T0 + 2 + i)
                .unwrap();
        }
        assert_eq!(t.remembered_gen(peer(1), T0 + 1000), Some(7));
    }

    #[test]
    fn generations_older_than_the_previous_are_forgotten() {
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        t.install(est(peer(1), idx(1)), 1, Kind::Member, T0)
            .unwrap();
        t.close_where(T0 + 1, |s| s.peer == peer(1));
        t.set_password_gen(2, T0 + 2);
        t.set_password_gen(3, T0 + 3);
        assert_eq!(t.remembered_gen(peer(1), T0 + 4), None);
    }

    #[test]
    fn forget_gen_falls_back_to_current() {
        let mut t = SessionTable::new();
        t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
            .unwrap();
        t.forget_gen(peer(1));
        assert_eq!(t.remembered_gen(peer(1), T0), None);
        t.expire(T0 + SESSION_IDLE_MS + 1);
        assert_eq!(t.remembered_gen(peer(1), T0 + SESSION_IDLE_MS + 2), None);
        t.install(
            est(peer(1), idx(2)),
            5,
            Kind::Member,
            T0 + SESSION_IDLE_MS + 3,
        )
        .unwrap();
        assert_eq!(t.remembered_gen(peer(1), T0 + SESSION_IDLE_MS + 3), Some(5));
        t.expire(T0 + 2 * SESSION_IDLE_MS + 10);
        assert_eq!(
            t.remembered_gen(peer(1), T0 + 2 * SESSION_IDLE_MS + 10),
            Some(5)
        );
        t.forget_gen(peer(1));
        assert_eq!(
            t.remembered_gen(peer(1), T0 + 2 * SESSION_IDLE_MS + 10),
            None
        );
    }

    #[test]
    fn a_former_members_generation_goes_with_its_query_session() {
        for rekey in [false, true] {
            let mut t = SessionTable::new();
            t.set_password_gen(1, T0);
            put(&mut t, 1, Kind::Member, T0);
            if rekey {
                t.install(est(peer(1), idx(2)), 1, Kind::Member, T0 + 1)
                    .unwrap();
                t.expire(T0 + 2 + OLD_SESSION_GRACE_MS);
            }
            t.sync_members(|_| false, T0 + 3000);
            t.sync_members(|_| false, T0 + 3000 + MEMBER_GRACE_MS);
            let left = T0 + 3000 + 2 * MEMBER_GRACE_MS;
            for i in 0..QUERY_SESSIONS_MAX as u64 {
                put(&mut t, 100 + i, Kind::Query, left + i);
            }
            assert!(!t.has_peer(peer(1)));
            t.set_password_gen(2, left + 100);
            t.close_queries(|_| false, left + 100);
            assert_eq!(t.remembered_gen(peer(1), left + 200), None, "{rekey}");
        }
    }

    #[test]
    fn a_returning_members_generation_outlives_its_query_session() {
        const BACK: u64 = T0 + 10;
        for at_the_change in [false, true] {
            let mut t = SessionTable::new();
            t.set_password_gen(1, T0);
            put(&mut t, 1, Kind::Member, T0);
            t.close_where(T0 + 1, |_| true);
            if at_the_change {
                put(&mut t, 1, Kind::Query, BACK);
                t.set_password_gen(2, BACK + 1);
                t.close_queries(|_| false, BACK + 1);
            } else {
                t.set_password_gen(2, T0 + 2);
                t.close_queries(|_| true, T0 + 2);
                t.install(est(peer(1), idx(1)), 1, Kind::Query, BACK)
                    .unwrap();
                for i in 0..QUERY_SESSIONS_MAX as u64 {
                    t.install(
                        est(peer(100 + i), idx(100 + i)),
                        2,
                        Kind::Query,
                        BACK + 1 + i,
                    )
                    .unwrap();
                }
            }
            assert!(!t.has_peer(peer(1)));
            let after = BACK + 100;
            assert_eq!(t.remembered_gen(peer(1), after), Some(1), "{at_the_change}");
            t.sync_members(|_| false, after);
            t.sync_members(|_| false, after + MEMBER_GRACE_MS);
            assert_eq!(t.remembered_gen(peer(1), after + MEMBER_GRACE_MS), None);
        }
    }

    #[test]
    fn a_change_forgets_closed_generations_of_peers_that_left() {
        const CHANGE: u64 = T0 + 2 + MEMBER_GRACE_MS;
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        for n in 1..4 {
            put(&mut t, n, Kind::Member, T0);
        }
        t.close_where(T0 + 1, |_| true);
        t.sync_members(|p| p != peer(1), T0 + 2);
        t.set_password_gen(2, CHANGE);
        t.close_queries(|p| p == peer(2), CHANGE);
        assert_eq!(t.remembered_gen(peer(1), CHANGE), None);
        assert_eq!(t.remembered_gen(peer(2), CHANGE), Some(1));
        assert_eq!(t.remembered_gen(peer(3), CHANGE), Some(1));
    }

    #[test]
    fn a_closed_members_old_generation_ends_once_it_has_left() {
        const GONE: u64 = T0 + 100_000;
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        for n in 1..3 {
            put(&mut t, n, Kind::Member, T0);
        }
        t.close_where(T0 + 1, |s| s.peer == peer(1));
        t.set_password_gen(2, T0 + 2);
        t.close_queries(|_| true, T0 + 2);
        t.sync_members(|_| false, T0 + 3);
        t.sync_members(|_| true, T0 + 2 + MEMBER_GRACE_MS);
        t.sync_members(|p| p == peer(1), GONE - 10_000);
        t.close_where(GONE - 5_000, |_| true);
        t.sync_members(|_| false, GONE);
        assert_eq!(t.remembered_gen(peer(2), GONE), Some(1));
        t.sync_members(|_| false, GONE - 10_000 + MEMBER_GRACE_MS);
        assert_eq!(t.remembered_gen(peer(2), GONE + MEMBER_GRACE_MS), None);
        t.sync_members(|_| false, GONE + MEMBER_GRACE_MS - 1);
        assert_eq!(t.remembered_gen(peer(1), GONE + MEMBER_GRACE_MS), Some(1));
        t.sync_members(|_| false, GONE + MEMBER_GRACE_MS);
        assert_eq!(t.remembered_gen(peer(1), GONE + MEMBER_GRACE_MS), None);
        let late = t.install(est(peer(1), idx(9)), 1, Kind::Query, GONE + MEMBER_GRACE_MS);
        assert_eq!(late, Err(InstallError::OldPassword));
    }

    #[test]
    fn a_query_under_the_previous_password_ends_unless_it_joins() {
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        for n in 1..3 {
            put(&mut t, n, Kind::Member, T0);
        }
        t.close_where(T0 + 1, |_| true);
        t.set_password_gen(2, T0 + 2);
        for n in 1..3 {
            t.install(est(peer(n), idx(10 + n)), 1, Kind::Query, T0 + 3)
                .unwrap();
        }
        t.sync_members(|_| false, T0 + 4);
        t.sync_members(|p| p == peer(2), T0 + 3 + MEMBER_GRACE_MS);
        assert!(t.has_peer(peer(1)));
        t.sync_members(|p| p == peer(2), T0 + 4 + MEMBER_GRACE_MS);
        assert!(!t.has_peer(peer(1)));
        assert_eq!(t.remembered_gen(peer(1), T0 + 5 + MEMBER_GRACE_MS), None);
        assert_eq!(
            t.live_for(peer(2)).map(|(_, s)| s.kind()),
            Some(Kind::Member)
        );
    }

    #[test]
    fn closed_memory_bounded() {
        let mut t = SessionTable::new();
        let n = CLOSED_MAX as u64 + 20;
        for i in 0..n {
            t.install(est(peer(i), idx(i)), i as u32, Kind::Member, T0 + i)
                .unwrap();
            t.close_where(T0 + i, |s| s.peer == peer(i));
        }
        let now = T0 + n;
        let remembered: Vec<u64> = (0..n)
            .filter(|i| t.remembered_gen(peer(*i), now).is_some())
            .collect();
        assert_eq!(remembered, (20..n).collect::<Vec<_>>());
        assert_eq!(t.remembered_gen(peer(n - 1), now), Some(n as u32 - 1));
    }

    #[test]
    fn session_drop_zeroizes_keys() {
        fn zeroize_on_drop<T: zeroize::ZeroizeOnDrop>() {}
        zeroize_on_drop::<ClassKey>();
        let mut t = SessionTable::new();
        put(&mut t, 1, Kind::Member, T0);
        assert_eq!(t.last_wiped, None);
        t.expire(T0 + SESSION_IDLE_MS + 1);
        assert!(!present(&t, 1));
        assert_eq!(t.last_wiped, Some([[0; 16]; 4]));
        let mut t = SessionTable::new();
        for i in 0..=QUERY_SESSIONS_MAX as u64 {
            put(&mut t, i, Kind::Query, T0 + i);
        }
        assert!(!present(&t, 0));
        assert_eq!(t.last_wiped, Some([[0; 16]; 4]));
    }

    #[cfg(all(target_os = "linux", not(miri)))]
    #[test]
    fn a_closed_slot_holds_no_key() {
        use std::os::unix::fs::FileExt;
        fn keys_in(t: &SessionTable) -> usize {
            let mut b = vec![0; size_of_val(&t.slots)];
            let at = std::ptr::from_ref(&t.slots).addr() as u64;
            let mem = std::fs::File::open("/proc/self/mem").unwrap();
            mem.read_exact_at(&mut b, at).unwrap();
            (0xA1..=0xA4)
                .filter(|k| b.windows(16).any(|w| w == [*k; 16]))
                .count()
        }
        let mut t = Box::new(SessionTable::new());
        let k = |b: u8| ClassKey::from_bytes([b; 16]);
        let keys = SessionKeys {
            dg_send: k(0xA1),
            dg_recv: k(0xA2),
            im_send: k(0xA3),
            im_recv: k(0xA4),
        };
        let e = Established {
            keys,
            ..est(peer(1), idx(1))
        };
        t.install(e, 1, Kind::Member, T0).unwrap();
        assert_eq!(keys_in(&t), 4);
        t.close_where(T0 + 1, |_| true);
        assert_eq!(keys_in(&t), 0);
    }

    #[derive(Debug, Clone)]
    enum Op {
        Install(u8, u32, bool, u32),
        ByIndex(u32),
        Commit(u8, u32, bool, u32),
        Expire(u32),
        SetKind(u8, bool),
        Sync(u8, u32),
        Forget(u8),
        Send(u8, bool),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (any::<u8>(), 0u32..300, any::<bool>(), 0u32..70_000)
                .prop_map(|(p, i, q, dt)| Op::Install(p, i, q, dt)),
            (0u32..300).prop_map(Op::ByIndex),
            (any::<u8>(), any::<u32>(), any::<bool>(), 0u32..3000)
                .prop_map(|(s, c, d, dt)| Op::Commit(s, c, d, dt)),
            (0u32..700_000).prop_map(Op::Expire),
            (any::<u8>(), any::<bool>()).prop_map(|(p, q)| Op::SetKind(p, q)),
            (any::<u8>(), 0u32..40_000).prop_map(|(m, dt)| Op::Sync(m, dt)),
            any::<u8>().prop_map(Op::Forget),
            (any::<u8>(), any::<bool>()).prop_map(|(p, d)| Op::Send(p, d)),
        ]
    }

    proptest! {
        #[test]
        fn proptest_table_never_panics(ops in proptest::collection::vec(op(), 0..300)) {
            let mut t = SessionTable::new();
            let mut now = T0;
            for o in ops {
                match o {
                    Op::Install(p, i, q, dt) => {
                        now += u64::from(dt);
                        let kind = if q { Kind::Query } else { Kind::Member };
                        let who = u64::from(p % 96);
                        let busy: Vec<_> = t.slots.iter().flatten()
                            .filter(|s| s.kind == Kind::Member && s.peer != who
                                && s.state == SessionState::Live
                                && now.saturating_sub(s.last()) < SESSION_EVICT_IDLE_MS)
                            .map(|s| s.idx_local).collect();
                        let was_retiring: Vec<_> = t.slots.iter().flatten()
                            .filter(|s| s.is_retiring()).map(|s| s.idx_local).collect();
                        let inbound = i % 2 == 1;
                        let spared = t.spared_queries(now);
                        let active: Vec<_> = t.slots.iter().enumerate()
                            .filter_map(|(i, s)| s.as_ref().filter(|s| s.peer != who
                                && spared[i]))
                            .map(|s| s.idx_local).collect();
                        let role = if inbound { Role::Responder } else { Role::Initiator };
                        let _ = t.install(Established { role, ..est(who, i) }, u32::from(p), kind, now);
                        if kind == Kind::Query {
                            prop_assert!(busy.iter().all(|i| t.by_index(*i).is_some()));
                            if inbound {
                                prop_assert!(active.iter().all(|i| t.by_index(*i).is_some()));
                            }
                        }
                        for s in t.slots.iter().flatten() {
                            if let SessionState::Retiring { until_ms } = s.state
                                && !was_retiring.contains(&s.idx_local)
                            {
                                prop_assert_eq!(until_ms, now + OLD_SESSION_GRACE_MS);
                            }
                        }
                    }
                    Op::ByIndex(i) => { let _ = t.by_index(i); }
                    Op::Commit(s, c, d, dt) => {
                        now += u64::from(dt);
                        let class = if d { Class::Datagram } else { Class::Instant };
                        let r = SlotRef { slot: s, generation: u32::from(s) };
                        let _ = t.commit(r, class, c, now);
                        if let Some((r, _)) = t.by_index(u32::from(s)) {
                            let _ = t.commit(r, class, c, now);
                        }
                    }
                    Op::Expire(dt) => { now += u64::from(dt); t.expire(now); }
                    Op::SetKind(p, q) => {
                        t.set_kind(u64::from(p % 96), if q { Kind::Query } else { Kind::Member });
                    }
                    Op::Sync(m, dt) => {
                        now += u64::from(dt);
                        let m = u64::from(m % 8);
                        t.sync_members(|p| p % 8 == m, now);
                        prop_assert!(t.slots.iter().flatten()
                            .all(|s| s.peer % 8 != m || s.kind == Kind::Member));
                    }
                    Op::Forget(p) => t.forget_gen(u64::from(p % 96)),
                    Op::Send(p, d) => {
                        if let Some((_, s)) = t.live_for(u64::from(p % 96)) {
                            let _ = s.next_counter(if d { Class::Datagram } else { Class::Instant });
                            let _ = s.needs_rekey();
                            s.note_send(now);
                        }
                        let _ = t.remembered_gen(u64::from(p % 96), now);
                    }
                }
                prop_assert!(t.count(Kind::Query) <= QUERY_SESSIONS_MAX);
                let live: Vec<_> = t.slots.iter().flatten()
                    .filter(|s| s.state == SessionState::Live).map(|s| s.peer).collect();
                let mut dedup = live.clone();
                dedup.sort_unstable();
                dedup.dedup();
                prop_assert_eq!(dedup.len(), live.len());
                let retiring: Vec<_> = t.slots.iter().flatten()
                    .filter(|s| s.is_retiring()).map(|s| s.peer).collect();
                let mut dedup = retiring.clone();
                dedup.sort_unstable();
                dedup.dedup();
                prop_assert_eq!(dedup.len(), retiring.len());
                let graces_ok = t.slots.iter().flatten().all(|s| match s.state {
                    SessionState::Retiring { until_ms } => until_ms <= now + OLD_SESSION_GRACE_MS,
                    SessionState::Live => true,
                });
                prop_assert!(graces_ok);
                let mut ids: Vec<_> = t.slots.iter().flatten().map(|s| s.idx_local).collect();
                prop_assert!(ids.iter().all(|i| *i != 0));
                ids.sort_unstable();
                let n = ids.len();
                ids.dedup();
                prop_assert_eq!(ids.len(), n);
            }
        }
    }
}
