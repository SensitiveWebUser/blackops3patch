// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::cpace::Mode;
use netauth::handshake::{
    AwaitAccept, AwaitConfirm, Established, HsFail, HsMsg, InitStart, RejectReason, Routed,
    confirm_eq, initiator_wins,
};
use netauth::keys::ClassKey;
use netauth::limits::{
    HS_MAX, HS_PENDING_INIT, HS_PENDING_RESP, HS_RESEND_MS, HS_TIMEOUT_MS, JOIN_HINT_MS,
    SESSIONS_MAX, UNKNOWN_IDX_HINT_MS,
};
use netauth::pool::{RespPick, RespView, pick_resp_slot};
use netauth::rate::{RateLimiter, RateVerdict};
use netauth::session::{InstallError, Kind, SessionTable, SlotRef};
use netauth::slot::{Slot, words};
use zeroize::Zeroizing;

use crate::class::PeerAuthClass;
use crate::event::{Event, Nick, RejectWhy};
use crate::locks::{LockId, leaf};
use crate::prs::{PrsCopy, PrsState};
use crate::refusal::Refusal;
use crate::worker::{Job, JobResult, Rings, Rng};

const _: () = assert!(HS_PENDING_INIT <= 256 && HS_PENDING_RESP <= 256);

pub const OUTBOX_MAX: usize = 8;
const EXTRA_MAX: usize = 8;
pub const EVENTS_MAX: usize = 32;
pub const NOTES_MAX: usize = 32;
pub const STORY_MAX: usize = 32;
const HINTS_MAX: usize = 32;
const INDEX_TRIES: usize = 8;

#[derive(Clone, Copy)]
pub struct HsSend {
    pub peer: u64,
    pub buf: [u8; HS_MAX],
    pub len: u8,
}

impl HsSend {
    fn new(peer: u64, m: &HsMsg) -> Self {
        let mut buf = [0u8; HS_MAX];
        let n = m.encode(&mut buf);
        Self {
            peer,
            buf,
            len: u8::try_from(n).unwrap_or(0),
        }
    }

    pub fn bytes(&self) -> &[u8] {
        self.buf.get(..usize::from(self.len)).unwrap_or_default()
    }
}

pub struct Outbox {
    sends: [Option<HsSend>; OUTBOX_MAX],
}

impl Outbox {
    pub const fn new() -> Self {
        Self {
            sends: [None; OUTBOX_MAX],
        }
    }

    pub fn sends(&self) -> impl Iterator<Item = &HsSend> {
        self.sends.iter().flatten()
    }

    fn push(&mut self, s: HsSend) -> bool {
        put(&mut self.sends, s)
    }

    fn full(&self) -> bool {
        self.sends.iter().all(Option::is_some)
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ensure {
    Live,
    Pending,
    Started,
    Refused(Refusal),
}

impl Ensure {
    fn from_start(r: Result<(), Refusal>) -> Self {
        match r {
            Ok(()) => Ensure::Started,
            Err(r) => Ensure::Refused(r),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FailKind {
    NoAnswer,
    Rejected(RejectReason),
    BadAccept,
    LocalBusy,
    TooManyAttempts,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HsEvent {
    Established {
        peer: u64,
    },
    Failed {
        peer: u64,
        why: FailKind,
        join_target: bool,
    },
}

impl core::fmt::Debug for HsEvent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            HsEvent::Established { .. } => f.write_str("Established"),
            HsEvent::Failed {
                why, join_target, ..
            } => f
                .debug_struct("Failed")
                .field("why", why)
                .field("join_target", join_target)
                .finish_non_exhaustive(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    Refusal(Refusal),
    Fire(PeerAuthClass),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Lost {
    pub notes: u32,
    pub events: u32,
    pub rejects: u32,
}

impl Lost {
    pub fn by_refusal(self) -> [(Refusal, u32); 3] {
        [
            (Refusal::NoteLost, self.notes),
            (Refusal::EventLost, self.events),
            (Refusal::RejectLost, self.rejects),
        ]
    }
}

fn count_lost(n: &mut u32, kept: bool) {
    if !kept {
        *n = n.saturating_add(1);
    }
}

enum InitState {
    Starting,
    AwaitReply { st: InitStart, init: HsMsg },
    Replying { init: HsMsg },
    AwaitAccept(AwaitAccept),
}

struct InitSlot {
    peer: u64,
    slot_gen: u32,
    idx_i: u32,
    created_ms: u64,
    pw_gen: u32,
    remembered: bool,
    join_target: bool,
    state: InitState,
    sent_ms: Option<u64>,
    resends: usize,
    tx_due: bool,
    guessed: bool,
    spare: bool,
}

impl InitSlot {
    fn resend_due_at(&self) -> Option<u64> {
        if !matches!(
            self.state,
            InitState::AwaitReply { .. } | InitState::AwaitAccept(_)
        ) {
            return None;
        }
        let delay = HS_RESEND_MS.get(self.resends)?;
        Some(self.sent_ms?.saturating_add(*delay))
    }
}

enum RespState {
    Working,
    AwaitConfirm(AwaitConfirm),
    Accepted { accept: HsMsg, mac: [u8; 16] },
}

struct RespSlot {
    peer: u64,
    slot_gen: u32,
    idx_i: u32,
    idx_r: u32,
    arrived_ms: u64,
    pw_gen: u32,
    remembered: bool,
    has_password: bool,
    join_target: bool,
    state: RespState,
    tx_due: bool,
    replied_ms: Option<u64>,
    counted: bool,
    spare: bool,
}

impl RespSlot {
    fn unconfirmed(&self, now_ms: u64, abandoned: bool) -> bool {
        !self.counted
            && matches!(self.state, RespState::AwaitConfirm(_))
            && self.replied_ms.is_some()
            && (abandoned || self.view().expired(now_ms))
    }

    fn view(&self) -> RespView {
        RespView {
            peer: self.peer,
            arrived_ms: self.arrived_ms,
            replied_ms: self.replied_ms,
        }
    }
}

#[derive(Clone, Copy)]
struct JoinTarget {
    peer: u64,
    since_ms: Option<u64>,
    joined: bool,
}

pub struct Driver {
    init: [Slot<InitSlot, { words::<InitSlot>() }>; HS_PENDING_INIT],
    resp: [Slot<RespSlot, { words::<RespSlot>() }>; HS_PENDING_RESP],
    rate: RateLimiter,
    own: RateLimiter,
    own_pw_gen: Option<u32>,
    last_hint: [Option<(u64, u64)>; HINTS_MAX],
    join_target: Option<JoinTarget>,
    member_upgrade: Option<u64>,
    next_gen: u32,
    extra: [Option<HsSend>; EXTRA_MAX],
    events: [Option<HsEvent>; EVENTS_MAX],
    notes: [Option<Note>; NOTES_MAX],
    story: [Option<(u64, Event)>; STORY_MAX],
    story_lost: u32,
    lost: Lost,
    password_changed: bool,
    expired: [Option<u64>; SESSIONS_MAX],
    had: [Option<u64>; SESSIONS_MAX],
    table_changed: bool,
}

impl Default for Driver {
    fn default() -> Self {
        Self::new()
    }
}

fn put<T: Copy>(arr: &mut [Option<T>], v: T) -> bool {
    match arr.iter_mut().find(|s| s.is_none()) {
        Some(free) => {
            *free = Some(v);
            true
        }
        None => false,
    }
}

fn take_all<T: Copy, const N: usize>(arr: &mut [Option<T>; N]) -> [Option<T>; N] {
    core::mem::replace(arr, [None; N])
}

fn fresh_scalar(rng: &impl Rng) -> Option<Zeroizing<[u8; 32]>> {
    for _ in 0..2 {
        let mut y = Zeroizing::new([0u8; 32]);
        if !rng.fill(y.as_mut_slice()) {
            return None;
        }
        let (last, rest) = y.split_last()?;
        if last & 0x0f != 0 || rest.iter().any(|&b| b != 0) {
            return Some(y);
        }
    }
    None
}

fn prs_for(prs: &PrsState, remembered: Option<u32>) -> Option<(PrsCopy, bool)> {
    let _l = leaf(LockId::Prs);
    if let Some(g) = remembered
        && let Some(c) = prs.by_gen(g)
    {
        return Some((c, true));
    }
    prs.current().map(|c| (c, false))
}

impl Driver {
    pub const fn new() -> Self {
        Self {
            init: [Slot::EMPTY; HS_PENDING_INIT],
            resp: [Slot::EMPTY; HS_PENDING_RESP],
            rate: RateLimiter::new(),
            own: RateLimiter::new(),
            own_pw_gen: None,
            last_hint: [None; HINTS_MAX],
            join_target: None,
            member_upgrade: None,
            next_gen: 1,
            extra: [None; EXTRA_MAX],
            events: [None; EVENTS_MAX],
            notes: [None; NOTES_MAX],
            story: [None; STORY_MAX],
            story_lost: 0,
            lost: Lost {
                notes: 0,
                events: 0,
                rejects: 0,
            },
            password_changed: false,
            expired: [None; SESSIONS_MAX],
            had: [None; SESSIONS_MAX],
            table_changed: false,
        }
    }

    fn note(&mut self, n: Note) {
        count_lost(&mut self.lost.notes, put(&mut self.notes, n));
    }

    pub fn tell(&mut self, peer: u64, e: Event) {
        if !put(&mut self.story, (peer, e)) {
            self.story_lost = self.story_lost.saturating_add(1);
        }
    }

    fn event(&mut self, e: HsEvent) {
        count_lost(&mut self.lost.events, put(&mut self.events, e));
    }

    /// A lost reject is covered by the peer's own resend.
    fn send_extra(&mut self, peer: u64, m: &HsMsg) {
        count_lost(
            &mut self.lost.rejects,
            put(&mut self.extra, HsSend::new(peer, m)),
        );
    }

    fn bump_gen(&mut self) -> u32 {
        let g = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1);
        g
    }

    /// A password change clears our recorded failures: they were guesses with the old password.
    /// Whether this replaces an earlier generation.
    pub fn note_password(&mut self, pw_gen: u32) -> bool {
        if self.own_pw_gen == Some(pw_gen) {
            return false;
        }
        let changed = self.own_pw_gen.is_some();
        self.password_changed |= changed;
        self.own_pw_gen = Some(pw_gen);
        self.own.reset();
        changed
    }

    /// After a password change: ends the sessions and handshakes of everyone who is neither a
    /// member nor being joined. They got them without the new password.
    pub fn end_strangers(
        &mut self,
        table: &mut SessionTable,
        now_ms: u64,
        is_member: &impl Fn(u64) -> bool,
    ) {
        let target = self.join_target.map(|j| j.peer);
        let keep = |p| target == Some(p) || is_member(p);
        for s in &mut self.init {
            if s.as_ref().is_some_and(|s| !s.join_target && !keep(s.peer)) {
                s.clear();
            }
        }
        for s in &mut self.resp {
            if s.as_ref().is_some_and(|s| !s.join_target && !keep(s.peer)) {
                s.clear();
            }
        }
        if table.close_queries(keep, now_ms) {
            self.table_changed = true;
        }
    }

    fn init_at(&self, peer: u64) -> Option<usize> {
        self.init
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.peer == peer))
    }

    fn index_pending(&self, idx: u32) -> bool {
        self.init.iter().flatten().any(|s| s.idx_i == idx)
            || self.resp.iter().flatten().any(|s| s.idx_r == idx)
    }

    fn fresh_index(&self, table: &SessionTable, rng: &impl Rng) -> Option<u32> {
        for _ in 0..INDEX_TRIES {
            let mut b = [0u8; 4];
            if !rng.fill(&mut b) {
                return None;
            }
            let i = u32::from_le_bytes(b);
            if table.index_free(i) && !self.index_pending(i) {
                return Some(i);
            }
        }
        None
    }

    /// Also starts a rekey, or replaces a session the peer may have lost; the old session carries
    /// traffic until its successor installs.
    #[allow(clippy::too_many_arguments)]
    pub fn ensure(
        &mut self,
        local: u64,
        peer: u64,
        now_ms: u64,
        prs: &PrsState,
        table: &SessionTable,
        rings: &Rings,
        rng: &impl Rng,
    ) -> Ensure {
        if peer == 0 || peer == local {
            return Ensure::Refused(Refusal::LocalBusy);
        }
        let live = table.live_for(peer).map(|(_, s)| s);
        if live.is_some_and(|s| !s.needs_rekey() && !s.refresh_due(now_ms)) {
            return Ensure::Live;
        }
        let r = if self.init_at(peer).is_some() {
            Ensure::Pending
        } else {
            Ensure::from_start(self.start(local, peer, now_ms, prs, table, rings, rng))
        };
        match live {
            Some(s) => {
                if r != Ensure::Refused(Refusal::LockBusy) {
                    s.note_refresh(now_ms, self.own.recent_failures(peer, now_ms));
                }
                Ensure::Live
            }
            None => r,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn start(
        &mut self,
        local: u64,
        peer: u64,
        now_ms: u64,
        prs: &PrsState,
        table: &SessionTable,
        rings: &Rings,
        rng: &impl Rng,
    ) -> Result<(), Refusal> {
        let refuse = |d: &mut Self, r: Refusal| {
            d.note(Note::Refusal(r));
            Err(r)
        };
        let Some(at) = self.init.iter().position(Slot::is_none) else {
            return refuse(self, Refusal::LocalBusy);
        };
        let Some((copy, remembered)) = prs_for(prs, table.remembered_gen(peer, now_ms)) else {
            return refuse(self, Refusal::LockBusy);
        };
        let spare = table.live_for(peer).is_some();
        match self.own.on_init(peer, true, now_ms) {
            RateVerdict::Allow => {}
            RateVerdict::LockedOut => {
                let join_target = self.is_join_target(peer);
                self.failed(
                    peer,
                    FailKind::TooManyAttempts,
                    join_target,
                    spare,
                    false,
                    Event::LocalLockout,
                );
                return refuse(self, Refusal::LocalLockout);
            }
            RateVerdict::PeerLimited | RateVerdict::GlobalLimited | RateVerdict::FailuresCapped => {
                return refuse(self, Refusal::LocalBusy);
            }
        }
        let (Some(idx_i), Some(y)) = (self.fresh_index(table, rng), fresh_scalar(rng)) else {
            return refuse(self, Refusal::LocalBusy);
        };
        let Ok(slot) = u8::try_from(at) else {
            return refuse(self, Refusal::LocalBusy);
        };
        let slot_gen = self.bump_gen();
        let pw_gen = copy.pw_gen;
        let job = Job::InitStart {
            slot,
            slot_gen,
            local,
            peer,
            idx_i,
            prs: copy,
            y,
        };
        if rings.initiator.try_push(job).is_err() {
            return refuse(self, Refusal::LocalBusy);
        }
        rings.wake();
        let join_target = self.is_join_target(peer);
        if let Some(s) = self.init.get_mut(at) {
            *s = Slot::Full(InitSlot {
                peer,
                slot_gen,
                idx_i,
                created_ms: now_ms,
                pw_gen,
                remembered,
                join_target,
                state: InitState::Starting,
                sent_ms: None,
                resends: 0,
                tx_due: false,
                guessed: false,
                spare,
            });
        }
        if !spare {
            self.tell(peer, Event::Contact { inbound: false });
        }
        self.tell(peer, Event::HsStarted { initiator: true });
        Ok(())
    }

    /// An unknown index from `peer` may mean it restarted: rehandshake unless recent
    /// authenticated traffic (forgery or late packet) or a recent hint says otherwise.
    #[allow(clippy::too_many_arguments)]
    pub fn hint_unknown_index(
        &mut self,
        local: u64,
        peer: u64,
        now_ms: u64,
        prs: &PrsState,
        table: &SessionTable,
        rings: &Rings,
        rng: &impl Rng,
    ) -> Ensure {
        if table
            .live_for(peer)
            .is_some_and(|(_, s)| s.recent_auth(now_ms))
        {
            return Ensure::Live;
        }
        if self.init_at(peer).is_some() {
            return Ensure::Pending;
        }
        let mine = self
            .last_hint
            .iter()
            .enumerate()
            .find_map(|(i, h)| match h {
                Some((p, t)) if *p == peer => Some((i, *t)),
                _ => None,
            });
        let at = match mine {
            Some((_, t)) if now_ms.saturating_sub(t) < UNKNOWN_IDX_HINT_MS => {
                return Ensure::Refused(Refusal::LocalBusy);
            }
            Some((i, _)) => i,
            None => self
                .last_hint
                .iter()
                .enumerate()
                .min_by_key(|(_, h)| h.map(|(_, t)| t))
                .map_or(0, |(i, _)| i),
        };
        if let Some(h) = self.last_hint.get_mut(at) {
            *h = Some((peer, now_ms));
        }
        Ensure::from_start(self.start(local, peer, now_ms, prs, table, rings, rng))
    }

    pub fn mark_join_target(&mut self, peer: u64) {
        self.join_target = Some(JoinTarget {
            peer,
            since_ms: None,
            joined: false,
        });
        for s in self.init.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.join_target = true;
        }
        for s in self.resp.iter_mut().flatten().filter(|s| s.peer == peer) {
            s.join_target = true;
        }
    }

    pub fn is_join_target(&self, peer: u64) -> bool {
        self.join_target.is_some_and(|j| j.peer == peer)
    }

    pub fn expire_join(&mut self, now_ms: u64, is_member: impl Fn(u64) -> bool) {
        if let Some(j) = &mut self.join_target {
            let member = is_member(j.peer);
            let since = *j.since_ms.get_or_insert(now_ms);
            if (j.joined && !member) || now_ms.saturating_sub(since) > JOIN_HINT_MS {
                self.join_target = None;
            } else {
                j.joined |= member;
            }
        }
    }

    pub fn defer_member_upgrade(&mut self, peer: u64) {
        self.member_upgrade = Some(peer);
    }

    pub fn take_member_upgrade(&mut self) -> Option<u64> {
        self.member_upgrade.take()
    }

    fn kind_for(&self, peer: u64, join_target: bool, is_member: &impl Fn(u64) -> bool) -> Kind {
        if join_target || self.is_join_target(peer) || is_member(peer) {
            Kind::Member
        } else {
            Kind::Query
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_message(
        &mut self,
        local: u64,
        sender: u64,
        data: &[u8],
        now_ms: u64,
        prs: &PrsState,
        table: &mut SessionTable,
        rings: &Rings,
        rng: &impl Rng,
        is_member: &impl Fn(u64) -> bool,
        nick: &impl Fn(u64) -> Nick,
    ) -> Result<(), PeerAuthClass> {
        if sender == 0 || sender == local {
            return Ok(());
        }
        let msg = HsMsg::decode(data).map_err(|_| PeerAuthClass::HandshakeMalformed)?;
        match msg {
            HsMsg::Init { idx_i, .. } => {
                self.on_init(local, sender, msg, idx_i, now_ms, prs, table, rings, rng)
            }
            HsMsg::Reply { idx_i, .. } => {
                self.on_reply(sender, msg, idx_i, rings);
                Ok(())
            }
            HsMsg::Confirm { idx_i, idx_r, mac } => self.on_confirm(
                sender,
                &msg,
                (idx_i, idx_r),
                mac,
                now_ms,
                table,
                is_member,
                nick,
            ),
            HsMsg::Accept { idx_i, .. } | HsMsg::Reject { idx_i, .. } => {
                self.on_answer(sender, &msg, idx_i, now_ms, table, is_member, nick);
                Ok(())
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_init(
        &mut self,
        local: u64,
        sender: u64,
        msg: HsMsg,
        idx_i: u32,
        now_ms: u64,
        prs: &PrsState,
        table: &mut SessionTable,
        rings: &Rings,
        rng: &impl Rng,
    ) -> Result<(), PeerAuthClass> {
        if let Some(r) = self
            .resp
            .iter_mut()
            .flatten()
            .find(|r| r.peer == sender && r.idx_i == idx_i)
        {
            if matches!(r.state, RespState::AwaitConfirm(_)) {
                r.tx_due = true;
            }
            return Ok(());
        }
        let ours = self.init_at(sender);
        if ours.is_some() && initiator_wins(local, sender) {
            return Ok(());
        }
        let known =
            table.live_for(sender).is_some() || table.remembered_gen(sender, now_ms).is_some();
        match self.rate.on_init(sender, known, now_ms) {
            RateVerdict::Allow => {}
            RateVerdict::LockedOut => {
                self.tell(sender, Event::Rejected(RejectWhy::LockedOut));
                if let Some(idx_r) = self.fresh_index(table, rng) {
                    self.send_extra(
                        sender,
                        &HsMsg::Reject {
                            idx_i,
                            idx_r,
                            reason: RejectReason::Busy,
                        },
                    );
                }
                return Err(PeerAuthClass::HandshakeRate);
            }
            RateVerdict::PeerLimited | RateVerdict::GlobalLimited | RateVerdict::FailuresCapped => {
                return Err(PeerAuthClass::HandshakeRate);
            }
        }
        let Some((copy, remembered)) = prs_for(prs, table.remembered_gen(sender, now_ms)) else {
            self.note(Note::Refusal(Refusal::LockBusy));
            return Ok(());
        };
        let (Some(idx_r), Some(y)) = (self.fresh_index(table, rng), fresh_scalar(rng)) else {
            self.note(Note::Refusal(Refusal::LocalBusy));
            return Ok(());
        };
        let mut views = [None; HS_PENDING_RESP];
        for (v, r) in views.iter_mut().zip(&self.resp) {
            *v = r.as_ref().map(RespSlot::view);
        }
        let at = match pick_resp_slot(&views, sender, now_ms) {
            RespPick::Same(i) => {
                self.count_unconfirmed(i, now_ms, true);
                i
            }
            RespPick::Evict(i) => {
                self.count_unconfirmed(i, now_ms, false);
                i
            }
            RespPick::Free(i) => i,
            RespPick::Full => return Ok(()),
        };
        let Some(slot) = u8::try_from(at).ok() else {
            return Ok(());
        };
        let slot_gen = self.bump_gen();
        let pw_gen = copy.pw_gen;
        let has_password = copy.mode == Mode::Password;
        let job = Job::Respond {
            slot,
            slot_gen,
            local,
            peer: sender,
            init: msg,
            idx_r,
            prs: copy,
            y,
        };
        if rings.responder.try_push(job).is_err() {
            self.note(Note::Refusal(Refusal::LocalBusy));
            return Ok(());
        }
        rings.wake();
        let carried = ours
            .and_then(|i| self.init.get_mut(i))
            .and_then(Slot::take)
            .is_some_and(|s| s.join_target);
        let join_target = carried || self.is_join_target(sender);
        let spare = table.live_for(sender).is_some();
        if let Some(r) = self.resp.get_mut(at) {
            *r = Slot::Full(RespSlot {
                peer: sender,
                slot_gen,
                idx_i,
                idx_r,
                arrived_ms: now_ms,
                pw_gen,
                remembered,
                has_password,
                join_target,
                state: RespState::Working,
                tx_due: false,
                replied_ms: None,
                counted: false,
                spare,
            });
        }
        if !spare {
            self.tell(sender, Event::Contact { inbound: true });
        }
        self.tell(sender, Event::HsStarted { initiator: false });
        Ok(())
    }

    fn init_mut(&mut self, at: usize) -> Option<&mut InitSlot> {
        self.init.get_mut(at).and_then(Slot::as_mut)
    }

    fn clear_resp(&mut self, at: usize) {
        if let Some(s) = self.resp.get_mut(at) {
            s.clear();
        }
    }

    fn not_installed(&mut self, e: InstallError, peer: u64, join_target: bool, spare: bool) {
        let why = match e {
            InstallError::OldPassword => RejectWhy::WrongPassword,
            InstallError::Full | InstallError::IndexInUse => {
                self.note(Note::Refusal(Refusal::SessionTableFull));
                RejectWhy::TableFull
            }
        };
        self.failed(
            peer,
            FailKind::LocalBusy,
            join_target,
            spare,
            false,
            Event::Rejected(why),
        );
    }

    fn init_for(&self, sender: u64, idx_i: u32) -> Option<usize> {
        self.init.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.idx_i == idx_i && s.peer == sender)
        })
    }

    fn on_reply(&mut self, sender: u64, msg: HsMsg, idx_i: u32, rings: &Rings) {
        let Some(at) = self.init_for(sender, idx_i) else {
            return;
        };
        let Some(s) = self.init_mut(at) else {
            return;
        };
        let state = core::mem::replace(&mut s.state, InitState::Starting);
        s.state = match state {
            InitState::AwaitReply { st, init } if st.peer() == sender => {
                let job = Job::InitReply {
                    slot: u8::try_from(at).unwrap_or(u8::MAX),
                    slot_gen: s.slot_gen,
                    start: st,
                    reply: msg,
                };
                match rings.initiator.try_push(job) {
                    Ok(()) => {
                        rings.wake();
                        InitState::Replying { init }
                    }
                    Err(Job::InitReply { start, .. }) => InitState::AwaitReply { st: start, init },
                    Err(_) => InitState::Replying { init },
                }
            }
            other => other,
        };
    }

    #[allow(clippy::too_many_arguments)]
    fn on_answer(
        &mut self,
        sender: u64,
        msg: &HsMsg,
        idx_i: u32,
        now_ms: u64,
        table: &mut SessionTable,
        is_member: &impl Fn(u64) -> bool,
        nick: &impl Fn(u64) -> Nick,
    ) {
        let Some(at) = self.init_for(sender, idx_i) else {
            return;
        };
        let Some(s) = self.init_mut(at) else {
            return;
        };
        let state = core::mem::replace(&mut s.state, InitState::Starting);
        let outcome = match state {
            InitState::AwaitReply { st, init } if st.peer() == sender => match st.on_reply(msg) {
                Err(Routed::NotMine(st)) => {
                    s.state = InitState::AwaitReply { st, init };
                    return;
                }
                Err(Routed::Failed(f)) => Err(f),
                Ok((_, aa)) => {
                    s.state = InitState::AwaitAccept(aa);
                    return;
                }
            },
            InitState::AwaitAccept(aa) if aa.peer() == sender => match aa.on_accept(msg) {
                Ok(est) => Ok(est),
                Err(Routed::NotMine(aa)) => {
                    s.state = InitState::AwaitAccept(aa);
                    return;
                }
                Err(Routed::Failed(f)) => Err(f),
            },
            other => {
                s.state = other;
                return;
            }
        };
        match outcome {
            Ok(est) => {
                let _ = self.install_init(at, est, now_ms, table, is_member, nick);
            }
            Err(f) => {
                let mismatch = matches!(
                    f,
                    HsFail::Confirm
                        | HsFail::Rejected(
                            RejectReason::ConfirmPassword | RejectReason::ConfirmNoPassword
                        )
                );
                self.fail_init(at, fail_kind(&f), mismatch.then_some(table), now_ms);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_confirm(
        &mut self,
        sender: u64,
        msg: &HsMsg,
        idx: (u32, u32),
        mac: [u8; 16],
        now_ms: u64,
        table: &mut SessionTable,
        is_member: &impl Fn(u64) -> bool,
        nick: &impl Fn(u64) -> Nick,
    ) -> Result<(), PeerAuthClass> {
        let Some(at) = self.resp.iter().position(|r| {
            r.as_ref()
                .is_some_and(|r| (r.idx_i, r.idx_r) == idx && r.peer == sender)
        }) else {
            return Ok(());
        };
        let Some(r) = self.resp.get_mut(at).and_then(Slot::as_mut) else {
            return Ok(());
        };
        let state = core::mem::replace(&mut r.state, RespState::Working);
        let ac = match state {
            RespState::AwaitConfirm(ac) if ac.peer() == sender => ac,
            RespState::Accepted { accept, mac: seen } => {
                if confirm_eq(&mac, &seen) {
                    r.tx_due = true;
                }
                r.state = RespState::Accepted { accept, mac: seen };
                return Ok(());
            }
            other => {
                r.state = other;
                return Ok(());
            }
        };
        let (peer, pw_gen, remembered, join_target, spare) =
            (r.peer, r.pw_gen, r.remembered, r.join_target, r.spare);
        match ac.on_confirm(msg, r.has_password) {
            Err(Routed::NotMine(ac)) => {
                r.state = RespState::AwaitConfirm(ac);
                Ok(())
            }
            Err(Routed::Failed((reject, _))) => {
                self.clear_resp(at);
                self.send_extra(peer, &reject);
                self.rate.on_confirm_failed(peer, now_ms);
                if remembered {
                    table.forget_gen(peer);
                }
                let mismatch = self.conclusive(remembered, pw_gen);
                self.failed(
                    peer,
                    FailKind::BadAccept,
                    join_target,
                    spare,
                    mismatch,
                    Event::Rejected(RejectWhy::WrongPassword),
                );
                Err(PeerAuthClass::HandshakeConfirm)
            }
            Ok((accept, est)) => {
                let (idx_i, idx_r) = idx;
                let kind = self.kind_for(peer, join_target, is_member);
                self.table_changed = true;
                let rekey = table.live_for(peer).is_some();
                match table.install(est, pw_gen, kind, now_ms) {
                    Ok(sr) => {
                        if let Some(r) = self.resp.get_mut(at).and_then(Slot::as_mut) {
                            r.state = RespState::Accepted { accept, mac };
                            r.tx_due = true;
                        }
                        self.established(peer, table, sr, rekey, nick);
                    }
                    Err(e) => {
                        self.clear_resp(at);
                        self.send_extra(
                            peer,
                            &HsMsg::Reject {
                                idx_i,
                                idx_r,
                                reason: RejectReason::Busy,
                            },
                        );
                        self.not_installed(e, peer, join_target, spare);
                    }
                }
                Ok(())
            }
        }
    }

    fn established(
        &mut self,
        peer: u64,
        table: &mut SessionTable,
        r: SlotRef,
        rekey: bool,
        nick: &impl Fn(u64) -> Nick,
    ) {
        self.rate.on_established(peer);
        self.own.on_established(peer);
        self.event(HsEvent::Established { peer });
        let _ = table.set_label(r, nick(peer).label());
        self.tell(
            peer,
            if rekey {
                Event::Rekeyed
            } else {
                Event::Established
            },
        );
    }

    fn install_init(
        &mut self,
        at: usize,
        est: Established,
        now_ms: u64,
        table: &mut SessionTable,
        is_member: &impl Fn(u64) -> bool,
        nick: &impl Fn(u64) -> Nick,
    ) -> Option<SlotRef> {
        let s = self.init.get_mut(at).and_then(Slot::take)?;
        let kind = self.kind_for(s.peer, s.join_target, is_member);
        self.table_changed = true;
        let rekey = table.live_for(s.peer).is_some();
        match table.install(est, s.pw_gen, kind, now_ms) {
            Ok(r) => {
                self.established(s.peer, table, r, rekey, nick);
                Some(r)
            }
            Err(e) => {
                self.not_installed(e, s.peer, s.join_target, s.spare);
                None
            }
        }
    }

    /// Responder failures report too: a collision can leave this side answering the lobby it
    /// was joining.
    /// With a session to spare nothing failed for the game, so its queue and the player hear of it
    /// only if the passwords proved to differ (`mismatch`).
    fn failed(
        &mut self,
        peer: u64,
        why: FailKind,
        join_target: bool,
        spare: bool,
        mismatch: bool,
        told: Event,
    ) {
        self.tell(peer, told);
        if spare && !mismatch {
            return;
        }
        self.event(HsEvent::Failed {
            peer,
            why,
            join_target,
        });
    }

    fn conclusive(&self, remembered: bool, pw_gen: u32) -> bool {
        !remembered || self.own_pw_gen.is_none_or(|g| g == pw_gen)
    }

    /// `mismatch` (a verification failed; malformed is not one) forgets a remembered generation.
    /// Only a mismatch before our `Confirm` went out is counted here, so nothing counts twice.
    fn fail_init(
        &mut self,
        at: usize,
        why: FailKind,
        mismatch: Option<&mut SessionTable>,
        now_ms: u64,
    ) {
        let proven = mismatch.is_some();
        let Some(s) = self.init.get_mut(at).and_then(Slot::take) else {
            return;
        };
        if let Some(t) = mismatch {
            if s.guessed {
                self.own.note_verified(s.peer);
            } else {
                self.own.on_confirm_failed(s.peer, now_ms);
            }
            if s.remembered {
                t.forget_gen(s.peer);
            }
        }
        let told = match why {
            FailKind::NoAnswer => Event::TimedOut,
            FailKind::Rejected(r) => Event::Rejected(reject_why(r)),
            FailKind::BadAccept if proven => Event::Rejected(RejectWhy::WrongPassword),
            FailKind::BadAccept => Event::Rejected(RejectWhy::Malformed),
            FailKind::LocalBusy => Event::Rejected(RejectWhy::Other),
            FailKind::TooManyAttempts => Event::LocalLockout,
        };
        let mismatch = proven && self.conclusive(s.remembered, s.pw_gen);
        self.failed(s.peer, why, s.join_target, s.spare, mismatch, told);
    }

    pub fn on_done(&mut self, r: JobResult, now_ms: u64) {
        match r {
            JobResult::InitStarted {
                slot,
                slot_gen,
                start,
                init,
            } => {
                if let Some(s) = self.init_slot(slot, slot_gen)
                    && matches!(s.state, InitState::Starting)
                {
                    s.state = InitState::AwaitReply { st: start, init };
                    s.sent_ms = None;
                    s.resends = 0;
                    s.tx_due = true;
                }
            }
            JobResult::InitReplied { slot, slot_gen, r } => {
                let Some(s) = self.init_slot(slot, slot_gen) else {
                    return;
                };
                let init = match core::mem::replace(&mut s.state, InitState::Starting) {
                    InitState::Replying { init } => init,
                    other => {
                        s.state = other;
                        return;
                    }
                };
                match r {
                    Ok((_, aa)) => {
                        s.state = InitState::AwaitAccept(aa);
                        s.sent_ms = None;
                        s.resends = 0;
                        s.tx_due = true;
                    }
                    Err(Routed::NotMine(st)) => s.state = InitState::AwaitReply { st, init },
                    Err(Routed::Failed(f)) => {
                        self.fail_init(usize::from(slot), fail_kind(&f), None, now_ms);
                    }
                }
            }
            JobResult::Responded { slot, slot_gen, r } => {
                let at = usize::from(slot);
                let Some(s) =
                    self.resp.get_mut(at).and_then(Slot::as_mut).filter(|s| {
                        s.slot_gen == slot_gen && matches!(s.state, RespState::Working)
                    })
                else {
                    return;
                };
                match r {
                    Ok((_, ac)) => {
                        s.state = RespState::AwaitConfirm(ac);
                        s.tx_due = true;
                    }
                    Err(_) => {
                        let (peer, join_target, spare) = (s.peer, s.join_target, s.spare);
                        self.clear_resp(at);
                        self.note(Note::Fire(PeerAuthClass::HandshakeMalformed));
                        self.failed(
                            peer,
                            FailKind::BadAccept,
                            join_target,
                            spare,
                            false,
                            Event::Rejected(RejectWhy::Malformed),
                        );
                    }
                }
            }
        }
    }

    fn init_slot(&mut self, slot: u8, slot_gen: u32) -> Option<&mut InitSlot> {
        self.init
            .get_mut(usize::from(slot))?
            .as_mut()
            .filter(|s| s.slot_gen == slot_gen)
    }

    pub fn tick(&mut self, now_ms: u64) {
        for at in 0..HS_PENDING_INIT {
            let Some(s) = self.init_mut(at) else {
                continue;
            };
            if now_ms.saturating_sub(s.created_ms) >= HS_TIMEOUT_MS {
                self.fail_init(at, FailKind::NoAnswer, None, now_ms);
                continue;
            }
            if s.resend_due_at().is_some_and(|t| now_ms >= t) {
                s.tx_due = true;
                s.resends = s.resends.saturating_add(1);
            }
        }
        for at in 0..HS_PENDING_RESP {
            self.count_unconfirmed(at, now_ms, false);
            let Some(r) = self.resp.get_mut(at) else {
                continue;
            };
            if r.as_ref()
                .is_some_and(|r| now_ms.saturating_sub(r.arrived_ms) >= HS_TIMEOUT_MS)
                && let Some(s) = r.take()
                && !matches!(s.state, RespState::Accepted { .. })
            {
                self.failed(
                    s.peer,
                    FailKind::NoAnswer,
                    s.join_target,
                    s.spare,
                    false,
                    Event::TimedOut,
                );
            }
        }
    }

    /// An unconfirmed or abandoned `Reply` counts one failure, so re-initiating to hold slots
    /// gets locked out.
    fn count_unconfirmed(&mut self, at: usize, now_ms: u64, abandoned: bool) {
        let Some(r) = self
            .resp
            .get_mut(at)
            .and_then(Slot::as_mut)
            .filter(|r| r.unconfirmed(now_ms, abandoned))
        else {
            return;
        };
        r.counted = true;
        let peer = r.peer;
        self.rate.on_unconfirmed(peer, now_ms);
    }

    pub fn pending_keys(&self, idx: u32) -> Option<(u64, &ClassKey, &ClassKey)> {
        self.init.iter().flatten().find_map(|s| match &s.state {
            InitState::AwaitAccept(aa) if s.idx_i == idx => {
                let (dg, im) = aa.recv_keys();
                Some((aa.peer(), dg, im))
            }
            _ => None,
        })
    }

    pub fn implicit_accept(
        &mut self,
        idx: u32,
        now_ms: u64,
        table: &mut SessionTable,
        is_member: &impl Fn(u64) -> bool,
        nick: &impl Fn(u64) -> Nick,
    ) -> Option<SlotRef> {
        let at = self.init.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.idx_i == idx && matches!(s.state, InitState::AwaitAccept(_)))
        })?;
        let s = self.init_mut(at)?;
        let InitState::AwaitAccept(aa) = core::mem::replace(&mut s.state, InitState::Starting)
        else {
            return None;
        };
        self.install_init(at, aa.implicit(), now_ms, table, is_member, nick)
    }

    /// A `Confirm`'s first send counts a failure at once: the peer can test a guess against it
    /// whatever it answers. Only an established session clears the count.
    pub fn take_outbox(&mut self, now_ms: u64) -> Outbox {
        let mut out = Outbox::new();
        let mut guessed = [None; OUTBOX_MAX];
        self.fill_outbox(&mut out, &mut guessed, now_ms);
        for p in guessed.iter().flatten() {
            self.own.on_guess(*p, now_ms);
        }
        out
    }

    fn fill_outbox(&mut self, out: &mut Outbox, guessed: &mut [Option<u64>], now_ms: u64) {
        for s in self.init.iter_mut().flatten().filter(|s| s.tx_due) {
            let m = match &s.state {
                InitState::AwaitReply { init, .. } => *init,
                InitState::AwaitAccept(aa) => aa.confirm_bytes(),
                InitState::Starting | InitState::Replying { .. } => {
                    s.tx_due = false;
                    continue;
                }
            };
            if !out.push(HsSend::new(s.peer, &m)) {
                return;
            }
            s.tx_due = false;
            s.sent_ms.get_or_insert(now_ms);
            if matches!(s.state, InitState::AwaitAccept(_)) && !s.guessed {
                s.guessed = true;
                let _ = put(guessed, s.peer);
            }
        }
        for r in self.resp.iter_mut().flatten().filter(|r| r.tx_due) {
            let m = match &r.state {
                RespState::AwaitConfirm(ac) => ac.reply_bytes(),
                RespState::Accepted { accept, .. } => *accept,
                RespState::Working => {
                    r.tx_due = false;
                    continue;
                }
            };
            if !out.push(HsSend::new(r.peer, &m)) {
                return;
            }
            r.tx_due = false;
            if matches!(r.state, RespState::AwaitConfirm(_)) {
                r.replied_ms.get_or_insert(now_ms);
            }
        }
        for e in &mut self.extra {
            if out.full() {
                break;
            }
            if let Some(s) = e.take() {
                out.push(s);
            }
        }
    }

    pub fn take_events(&mut self) -> [Option<HsEvent>; EVENTS_MAX] {
        take_all(&mut self.events)
    }

    pub fn take_notes(&mut self) -> [Option<Note>; NOTES_MAX] {
        take_all(&mut self.notes)
    }

    pub fn take_lost(&mut self) -> Lost {
        core::mem::take(&mut self.lost)
    }

    pub fn take_password_changed(&mut self) -> bool {
        core::mem::take(&mut self.password_changed)
    }

    pub fn take_story(&mut self) -> ([Option<(u64, Event)>; STORY_MAX], u32) {
        (
            take_all(&mut self.story),
            core::mem::take(&mut self.story_lost),
        )
    }

    pub fn note_expired(&mut self, peer: u64) {
        if !self.expired.contains(&Some(peer)) {
            let _ = put(&mut self.expired, peer);
        }
    }

    pub fn closed_peers(&self, table: &SessionTable) -> [Option<u64>; SESSIONS_MAX] {
        let mut out = [None; SESSIONS_MAX];
        for p in self.had.iter().flatten().filter(|p| !table.has_peer(**p)) {
            let _ = put(&mut out, *p);
        }
        out
    }

    pub fn tell_closed(&mut self, closed: &[Option<u64>]) {
        for p in closed.iter().flatten() {
            let e = if self.expired.contains(&Some(*p)) {
                Event::Expired
            } else {
                Event::Evicted
            };
            self.tell(*p, e);
        }
        self.expired = [None; SESSIONS_MAX];
    }

    pub fn commit_peers(&mut self, table: &SessionTable) {
        let mut had = [None; SESSIONS_MAX];
        for p in table.peers() {
            if !had.contains(&Some(p)) {
                let _ = put(&mut had, p);
            }
        }
        self.had = had;
    }

    pub fn refused(&mut self, peer: u64, why: FailKind) {
        let join_target = self.is_join_target(peer);
        self.failed(
            peer,
            why,
            join_target,
            false,
            false,
            Event::Rejected(RejectWhy::LocalLimit),
        );
    }

    pub fn take_table_changed(&mut self) -> bool {
        core::mem::take(&mut self.table_changed)
    }

    pub fn mark_table_changed(&mut self) {
        self.table_changed = true;
    }

    pub fn next_deadline(&self) -> Option<u64> {
        let init = self.init.iter().flatten().flat_map(|s| {
            let timeout = s.created_ms.saturating_add(HS_TIMEOUT_MS);
            [Some(timeout), s.resend_due_at()].into_iter().flatten()
        });
        let resp = self
            .resp
            .iter()
            .flatten()
            .map(|r| r.arrived_ms.saturating_add(HS_TIMEOUT_MS));
        init.chain(resp).min()
    }

    pub fn has_due(&self) -> bool {
        self.init.iter().flatten().any(|s| s.tx_due)
            || self.resp.iter().flatten().any(|r| r.tx_due)
            || self.extra.iter().any(Option::is_some)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending(&self) -> (usize, usize) {
        (
            self.init.iter().flatten().count(),
            self.resp.iter().flatten().count(),
        )
    }

    pub fn initiating(&self, peer: u64) -> bool {
        self.init_at(peer).is_some()
    }
}

fn reject_why(r: RejectReason) -> RejectWhy {
    match r {
        RejectReason::ConfirmPassword | RejectReason::ConfirmNoPassword => RejectWhy::WrongPassword,
        RejectReason::Busy | RejectReason::Version => RejectWhy::Other,
    }
}

fn fail_kind(f: &HsFail) -> FailKind {
    match f {
        HsFail::Rejected(r) => FailKind::Rejected(*r),
        HsFail::Malformed(_)
        | HsFail::Unexpected
        | HsFail::Cpace(_)
        | HsFail::Kdf
        | HsFail::Confirm => FailKind::BadAccept,
    }
}

#[cfg(test)]
mod tests;
