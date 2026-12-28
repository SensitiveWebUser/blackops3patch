// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::OnceLock;

use netauth::addrbook::{AddrBook, AdrCheck, AdrKey, Owner, Source, check_source};
use netauth::geometry::{SendFrame, recv_precheck, send_frame};
use netauth::limits::{
    ANSWER_MS, DG_QUEUE_SLOTS, DG_SEND_BUF, IM_BUF, IM_DATA_MAX, IM_QUEUE_SLOTS, LOCK_TRY_MAX,
    SESSIONS_MAX,
};
use netauth::path::PathKey;
use netauth::session::{Class, Kind, SessionTable, SlotRef};
use netauth::trailer::Trailer;

use crate::class::PeerAuthClass;
use crate::driver::{
    Driver, EVENTS_MAX, Ensure, FailKind, HsEvent, Lost, NOTES_MAX, Note, Outbox, STORY_MAX,
};
use crate::event::{Event, Nick, PacketCount};
use crate::locks::{LockId, Ordered, leaf};
use crate::prs::PrsState;
use crate::queue::{DgQueue, ImQueue, NETADR_LEN, QueuePush};
use crate::refusal::Refusal;
use crate::seal;
use crate::worker::{DONE_RING, Rings, Rng};

mod flush;
mod hold;
mod open;
mod path;
mod send;

pub use hold::{Arrival, Held, HoldBuf, LEAD_MAX};
pub use open::Inbound;
pub use path::{CtlOut, Quiet, Reply};

pub const HS_IM_TYPE: u8 = 0x7B;

pub const FLUSH_MAX: usize = 16;

pub const IDLE_TICK_MS: u64 = 1000;

pub trait Env: Rng {
    fn send_im(&self, peer: u64, im_type: u8, data: &[u8]) -> bool;
    fn send_dg(&self, netsrc: i32, adr: &[u8; NETADR_LEN], data: &[u8]) -> bool;
    /// Called under auth locks: a lock-free read of game memory only, no waiting call, no log.
    fn is_member(&self, peer: u64) -> bool;
    fn session_nick(&self, peer: u64) -> Nick;
    /// Called under the driver lock before a closed session is told, so a session installed
    /// before the late forget keeps its name.
    fn retire(&self, peer: u64);
    fn forget_exempt(&self, adr: &AdrKey);
    fn fire(&self, class: PeerAuthClass, now_ms: u64);
    fn opened(&self, peer: Nick, now_ms: u64);
    fn refusal(&self, r: Refusal, now_ms: u64);
    fn story(&self, peer: u64, e: Event, now_ms: u64);
    fn story_lost(&self, n: u32);
    /// Called on every sealed packet: relaxed atomics only, no lock, no logging.
    fn count(&self, peer: Nick, c: PacketCount);
    fn failed(&self, why: FailKind, join_target: bool, now_ms: u64);
    fn password_changed(&self);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sent {
    Sent(bool),
    Queued,
    Refused(Refusal),
}

#[derive(Default)]
pub struct Tally {
    pub macs: Cell<u32>,
    pub who: Cell<Nick>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpenFail {
    Fire(PeerAuthClass),
    LockBusy,
    Quiet(Quiet),
}

pub struct Engine {
    pub driver: Ordered<Driver>,
    pub sessions: Ordered<SessionTable>,
    pub addr: Ordered<AddrBook>,
    pub dgq: Ordered<DgQueue>,
    pub imq: Ordered<ImQueue>,
    pub ctl: Ordered<CtlOut>,
    pub hold: Ordered<HoldBuf>,
    pub rings: Rings,
    prs: &'static PrsState,
    work: AtomicBool,
    next_tick_ms: AtomicU64,
    want_ensure: AtomicBool,
    dg_queued: AtomicBool,
    im_queued: AtomicBool,
    im_copies: AtomicBool,
    ctl_queued: AtomicBool,
    held: AtomicBool,
    proofs: AtomicU32,
    path_key: OnceLock<PathKey>,
    pending_drop: [AtomicU64; PENDING_DROPS],
    #[cfg(any(test, feature = "test-support"))]
    pub locked_flushes: core::sync::atomic::AtomicU32,
}

type Events = [Option<HsEvent>; EVENTS_MAX];
type Notes = [Option<Note>; NOTES_MAX];

#[derive(Default)]
struct Taken {
    events: Events,
    notes: Notes,
    story: [Option<(u64, Event)>; STORY_MAX],
    story_lost: u32,
    lost: Lost,
    password_changed: bool,
}

impl Taken {
    fn from(d: &mut Driver) -> Self {
        let (story, story_lost) = d.take_story();
        Self {
            events: d.take_events(),
            notes: d.take_notes(),
            story,
            story_lost,
            lost: d.take_lost(),
            password_changed: d.take_password_changed(),
        }
    }
}

const PENDING_DROPS: usize = 8;

type Peers = [Option<u64>; DG_QUEUE_SLOTS];

type QueuedPeers = [Option<u64>; DG_QUEUE_SLOTS + IM_QUEUE_SLOTS];

fn add_peer(ps: &mut [Option<u64>], p: u64) {
    if !ps.contains(&Some(p))
        && let Some(free) = ps.iter_mut().find(|s| s.is_none())
    {
        *free = Some(p);
    }
}

fn expire(d: &mut Driver, t: &mut SessionTable, now_ms: u64) {
    let mut before = [None; SESSIONS_MAX];
    for (o, p) in before.iter_mut().zip(t.peers()) {
        *o = Some(p);
    }
    t.expire(now_ms);
    for p in before.iter().flatten() {
        if !t.has_peer(*p) {
            d.note_expired(*p);
        }
    }
}

impl Engine {
    pub const fn new(prs: &'static PrsState) -> Self {
        Self {
            driver: Ordered::new(LockId::Driver, Driver::new()),
            sessions: Ordered::new(LockId::Sessions, SessionTable::new()),
            addr: Ordered::new(LockId::Addr, AddrBook::new()),
            dgq: Ordered::new(LockId::DgQ, DgQueue::new()),
            imq: Ordered::new(LockId::ImQ, ImQueue::new()),
            ctl: Ordered::new(LockId::CtlQ, CtlOut::new()),
            hold: Ordered::new(LockId::Hold, HoldBuf::new()),
            rings: Rings::new(),
            prs,
            work: AtomicBool::new(false),
            next_tick_ms: AtomicU64::new(0),
            want_ensure: AtomicBool::new(false),
            dg_queued: AtomicBool::new(false),
            im_queued: AtomicBool::new(false),
            im_copies: AtomicBool::new(false),
            ctl_queued: AtomicBool::new(false),
            held: AtomicBool::new(false),
            proofs: AtomicU32::new(0),
            path_key: OnceLock::new(),
            pending_drop: [const { AtomicU64::new(0) }; PENDING_DROPS],
            #[cfg(any(test, feature = "test-support"))]
            locked_flushes: core::sync::atomic::AtomicU32::new(0),
        }
    }

    /// Must run under the session lock before anything reads a remembered generation.
    fn sync(&self, d: &mut Driver, t: &mut SessionTable, now_ms: u64, env: &impl Env) {
        let _l = leaf(LockId::Prs);
        if let Some(g) = self.prs.sync_sessions(|g, at| t.set_password_gen(g, at))
            && d.note_password(g)
        {
            d.end_strangers(t, now_ms, &|p| env.is_member(p));
            self.want_ensure.store(true, Ordering::Release);
        }
    }

    fn with_driver<R>(
        &self,
        tries: usize,
        now_ms: u64,
        env: &impl Env,
        f: impl FnOnce(&mut Driver, &mut SessionTable) -> R,
    ) -> Option<R> {
        let (r, taken) = {
            let mut d = self.driver.try_lock_bounded(tries)?;
            let mut t = self.sessions.try_lock_bounded(tries)?;
            self.sync(&mut d, &mut t, now_ms, env);
            let r = f(&mut d, &mut t);
            self.work.store(true, Ordering::Release);
            (r, Taken::from(&mut d))
        };
        self.settle(&taken, now_ms, env);
        Some(r)
    }

    fn settle(&self, taken: &Taken, now_ms: u64, env: &impl Env) {
        for n in taken.notes.iter().flatten() {
            match *n {
                Note::Refusal(r) => env.refusal(r, now_ms),
                Note::Fire(c) => env.fire(c, now_ms),
            }
        }
        if taken.password_changed {
            env.password_changed();
        }
        for (r, n) in taken.lost.by_refusal() {
            for _ in 0..n {
                env.refusal(r, now_ms);
            }
        }
        if taken.lost.events != 0 {
            self.want_ensure.store(true, Ordering::Release);
        }
        for (peer, e) in taken.story.iter().flatten() {
            env.story(*peer, *e, now_ms);
        }
        if taken.story_lost != 0 {
            env.story_lost(taken.story_lost);
        }
        for e in taken.events.iter().flatten() {
            if let HsEvent::Failed {
                peer,
                why,
                join_target,
            } = *e
            {
                self.drop_queued(peer);
                env.failed(why, join_target, now_ms);
            }
        }
    }

    /// Deferred to the next flush if the queue is busy; with no room, the handshake retry is
    /// refused again and comes back here, so steady traffic cannot keep a dead queue alive.
    fn drop_queued(&self, peer: u64) {
        match (self.dgq.try_lock(), self.imq.try_lock()) {
            (Some(mut dq), Some(mut iq)) => {
                dq.drop_peer(peer);
                iq.drop_peer(peer);
            }
            _ => {
                let parked = self.pending_drop.iter().any(|s| {
                    s.load(Ordering::Acquire) == peer
                        || s.compare_exchange(0, peer, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                });
                if !parked {
                    self.want_ensure.store(true, Ordering::Release);
                }
            }
        }
    }

    fn apply_pending_drops(&self) {
        if self
            .pending_drop
            .iter()
            .all(|s| s.load(Ordering::Acquire) == 0)
        {
            return;
        }
        let (Some(mut dq), Some(mut iq)) = (self.dgq.try_lock(), self.imq.try_lock()) else {
            return;
        };
        for s in &self.pending_drop {
            let peer = s.swap(0, Ordering::AcqRel);
            if peer != 0 {
                dq.drop_peer(peer);
                iq.drop_peer(peer);
            }
        }
    }

    pub fn ensure(&self, local: u64, peer: u64, now_ms: u64, env: &impl Env) -> Ensure {
        self.with_driver(1, now_ms, env, |d, t| {
            d.ensure(local, peer, now_ms, self.prs, t, &self.rings, env)
        })
        .unwrap_or(Ensure::Refused(Refusal::LockBusy))
    }

    const KNOWS_PEER_ROUNDS: usize = 16;

    /// `None` while a table is busy.
    fn peer_known(&self, xuid: u64) -> Option<bool> {
        if self.sessions.try_lock_bounded(LOCK_TRY_MAX)?.has_peer(xuid) {
            return Some(true);
        }
        Some(self.addr.try_lock_bounded(LOCK_TRY_MAX)?.knows_xuid(xuid))
    }

    /// A busy table reads as known.
    pub fn knows_peer(&self, xuid: u64) -> bool {
        self.peer_known(xuid).unwrap_or(true)
    }

    /// As [`Self::knows_peer`], yielding a few times to a table's holder before giving up.
    pub fn knows_peer_patient(&self, xuid: u64) -> bool {
        Self::patient(|| self.peer_known(xuid)).unwrap_or(true)
    }

    /// Whether a member session with `peer` is open; `None` if the table stayed busy.
    pub fn member_session(&self, peer: u64) -> Option<bool> {
        Self::patient(|| {
            let t = self.sessions.try_lock_bounded(LOCK_TRY_MAX)?;
            Some(t.has_member(peer))
        })
    }

    /// Whether this side has a handshake with `peer` in progress; `None` if the driver stayed busy.
    pub fn initiating(&self, peer: u64) -> Option<bool> {
        Self::patient(|| Some(self.driver.try_lock_bounded(LOCK_TRY_MAX)?.initiating(peer)))
    }

    fn patient<T>(mut ask: impl FnMut() -> Option<T>) -> Option<T> {
        for _ in 0..Self::KNOWS_PEER_ROUNDS {
            if let Some(answer) = ask() {
                return Some(answer);
            }
            std::thread::yield_now();
        }
        None
    }

    /// Its sessions (open query one included) become a member's, at the next flush if the
    /// session table is busy. False if the driver was busy.
    pub fn mark_join_target(&self, peer: u64) -> bool {
        let Some(mut d) = self.driver.try_lock() else {
            return false;
        };
        d.mark_join_target(peer);
        match self.sessions.try_lock_bounded(LOCK_TRY_MAX) {
            Some(mut t) => t.note_join(peer),
            None => {
                d.defer_member_upgrade(peer);
                self.work.store(true, Ordering::Release);
            }
        }
        true
    }
}
