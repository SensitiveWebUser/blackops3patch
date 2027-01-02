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

    #[cfg(any(test, feature = "test-support"))]
    pub fn pw_gen(&self) -> u32 {
        self.pw_gen
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    #[cfg(any(test, feature = "test-support"))]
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
        self.step(self.ctr.get(c.at())?, COUNTER_MAX)
    }

    /// The next counter for a message already sent under an earlier session; `None` once they run
    /// out and while retiring.
    pub fn next_resend(&self) -> Option<u32> {
        self.step(&self.resent, IM_RESENDS)
    }

    fn step(&self, counter: &AtomicU32, max: u32) -> Option<u32> {
        if self.state != SessionState::Live {
            return None;
        }
        let prev = counter
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| {
                (v < max).then(|| v.saturating_add(1))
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

    /// Whether it lost its member status, or was first seen under an old password, less than
    /// `MEMBER_GRACE_MS` ago.
    fn recently_demoted(&self, now_ms: u64) -> bool {
        self.demoted_ms
            .is_some_and(|d| now_ms.saturating_sub(d) < MEMBER_GRACE_MS)
    }

    fn set_kind(&mut self, kind: Kind, demoted_ms: Option<u64>) {
        self.kind = kind;
        self.absent_since = None;
        self.demoted_ms = demoted_ms;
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

    /// Whether the peer may have lost this session, judged only by our own unanswered sends.
    pub fn refresh_due(&self, now_ms: u64) -> bool {
        let since = self.unanswered_ms.load(Ordering::Relaxed);
        since != 0
            && now_ms.saturating_sub(since) >= ANSWER_MS
            && now_ms >= self.refresh_at_ms.load(Ordering::Relaxed)
    }

    /// Sets when the next refresh may start. The wait grows with `guesses`, our recent tries that
    /// spent a password guess on the peer.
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

    fn is_retiring(&self) -> bool {
        matches!(self.state, SessionState::Retiring { .. })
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
        }
    }

    /// Live/retiring peers keep the previous generation untimed; others only for
    /// `SESSION_IDLE_MS` after the change. A second change drops it.
    pub fn set_password_gen(&mut self, pw_gen: u32, now_ms: u64) {
        self.gens.set(pw_gen, now_ms);
    }

    /// Closes the query sessions, retiring ones too, whose peer `keep` does not name; returns
    /// whether any was closed. A remembered generation goes only once its peer has left.
    pub fn close_queries(&mut self, keep: impl Fn(u64) -> bool, now_ms: u64) -> bool {
        self.gens.sync_members(&keep, now_ms);
        self.close_where(now_ms, |s| s.kind == Kind::Query && !keep(s.peer))
    }

    /// Closes the sessions `pred` picks and forgets their peers' generations, members included.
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

    /// Empties a slot for `kind`; `old`, the peer's own live session, is the last resort. An
    /// `inbound` query never evicts a member, a `recently_demoted` query or one of the
    /// `QUERY_SPARED_MAX` most recently active queries.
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

    fn trim_queries(&mut self, now_ms: u64) {
        let query = |s: &Session| s.kind == Kind::Query && !s.recently_demoted(now_ms);
        while self.count(Kind::Query) > QUERY_SESSIONS_MAX {
            let Some(v) = self
                .lru(|s| query(s) && s.is_retiring())
                .or_else(|| self.lru(query))
            else {
                break;
            };
            self.close(v, now_ms);
        }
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
    /// sessions it missed on every check for `MEMBER_GRACE_MS`; the query cap spares those for as
    /// long again. A peer that has left also loses an old password.
    pub fn sync_members(&mut self, is_member: impl Fn(u64) -> bool, now_ms: u64) {
        self.gens.sync_members(&is_member, now_ms);
        let mut demote = [None; SESSIONS_MAX];
        let cur = self.gens.cur;
        let old = |s: &Session| cur.is_some_and(|c| c != s.pw_gen);
        for (s, d) in self.slots.iter_mut().flatten().zip(demote.iter_mut()) {
            if is_member(s.peer) {
                s.set_kind(Kind::Member, None);
            } else if s.kind == Kind::Member {
                let since = *s.absent_since.get_or_insert(now_ms);
                if now_ms.saturating_sub(since) >= MEMBER_GRACE_MS {
                    *d = Some(s.peer);
                }
            } else if old(s) {
                s.demoted_ms.get_or_insert(now_ms);
            }
        }
        for s in self.slots.iter_mut().flatten() {
            if demote.contains(&Some(s.peer)) {
                s.set_kind(Kind::Query, Some(now_ms));
            }
        }
        self.close_strangers(now_ms, |s| {
            old(s)
                && s.demoted_ms
                    .is_some_and(|d| now_ms.saturating_sub(d) >= MEMBER_GRACE_MS)
        });
        self.trim_queries(now_ms);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_kind(&mut self, peer: u64, kind: Kind) {
        for s in self.slots.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.set_kind(kind, None);
        }
    }

    /// The game is joining `peer`: its sessions become a member's, and the next send expects an
    /// answer at once.
    pub fn note_join(&mut self, peer: u64) {
        for s in self.slots.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.set_kind(Kind::Member, None);
        }
        if let Some((_, s)) = self.live_for(peer) {
            s.joining.store(true, Ordering::Relaxed);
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

    /// Whether the message just committed is a resent copy of one that already opened. Only a
    /// resend counter can make it one.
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

    /// Empties slot `i` and zeroes all of it. Only a member's generation is remembered.
    fn close(&mut self, i: usize, now_ms: u64) {
        let Some(slot) = self.slots.get_mut(i) else {
            return;
        };
        let Some(s) = slot.as_ref() else {
            return;
        };
        if s.kind == Kind::Member && s.remember_gen {
            self.gens.remember(s, now_ms);
        }
        slot.clear();
    }
}

#[cfg(test)]
mod tests;
