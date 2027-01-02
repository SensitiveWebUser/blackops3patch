// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::thread::{JoinHandle, Thread};
use std::time::Duration;

use netauth::cpace::Scalar32;
use netauth::handshake::{
    AwaitAccept, AwaitConfirm, HsFail, HsMsg, InitStart, Routed, initiator_start, respond,
};
use netauth::limits::JOB_RING;
use zeroize::Zeroizing;

use crate::prs::PrsCopy;
use crate::ring::Ring;

pub trait Rng: Send + Sync {
    fn fill(&self, out: &mut [u8]) -> bool;
}

pub enum Job {
    InitStart {
        slot: u8,
        slot_gen: u32,
        local: u64,
        peer: u64,
        idx_i: u32,
        prs: PrsCopy,
        y: Zeroizing<[u8; 32]>,
    },
    InitReply {
        slot: u8,
        slot_gen: u32,
        start: InitStart,
        reply: HsMsg,
    },
    Respond {
        slot: u8,
        slot_gen: u32,
        local: u64,
        peer: u64,
        init: HsMsg,
        idx_r: u32,
        prs: PrsCopy,
        y: Zeroizing<[u8; 32]>,
    },
}

pub enum JobResult {
    InitStarted {
        slot: u8,
        slot_gen: u32,
        start: InitStart,
        init: HsMsg,
    },
    InitReplied {
        slot: u8,
        slot_gen: u32,
        r: Result<AwaitAccept, Routed<InitStart, HsFail>>,
    },
    Responded {
        slot: u8,
        slot_gen: u32,
        r: Result<AwaitConfirm, HsFail>,
    },
}

pub fn run(job: Job) -> JobResult {
    match job {
        Job::InitStart {
            slot,
            slot_gen,
            local,
            peer,
            idx_i,
            prs,
            y,
        } => {
            let (start, init) = initiator_start(
                local,
                peer,
                idx_i,
                prs.mode,
                prs.prs(),
                Scalar32::from_random(*y),
            );
            JobResult::InitStarted {
                slot,
                slot_gen,
                start,
                init,
            }
        }
        Job::InitReply {
            slot,
            slot_gen,
            start,
            reply,
        } => JobResult::InitReplied {
            slot,
            slot_gen,
            r: start.on_reply(&reply),
        },
        Job::Respond {
            slot,
            slot_gen,
            local,
            peer,
            init,
            idx_r,
            prs,
            y,
        } => JobResult::Responded {
            slot,
            slot_gen,
            r: respond(
                local,
                peer,
                &init,
                idx_r,
                prs.mode,
                prs.prs(),
                Scalar32::from_random(*y),
            ),
        },
    }
}

pub const DONE_RING: usize = 32;

pub struct Rings {
    pub initiator: Ring<Job, JOB_RING>,
    pub responder: Ring<Job, JOB_RING>,
    pub done: Ring<JobResult, DONE_RING>,
    waker: OnceLock<Thread>,
    spawned: AtomicBool,
    stop: AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub hold: AtomicBool,
    #[cfg(any(test, feature = "test-support"))]
    pub worker_locks: core::sync::atomic::AtomicU32,
}

impl Rings {
    pub const fn new() -> Self {
        Self {
            initiator: Ring::new(),
            responder: Ring::new(),
            done: Ring::new(),
            waker: OnceLock::new(),
            spawned: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            #[cfg(any(test, feature = "test-support"))]
            hold: AtomicBool::new(false),
            #[cfg(any(test, feature = "test-support"))]
            worker_locks: core::sync::atomic::AtomicU32::new(0),
        }
    }

    pub fn wake(&self) {
        if let Some(t) = self.waker.get() {
            t.unpark();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn next_job(&self) -> Option<Job> {
        #[cfg(any(test, feature = "test-support"))]
        if self.hold.load(Ordering::Acquire) {
            return None;
        }
        self.pop_job()
    }

    pub fn pop_job(&self) -> Option<Job> {
        self.initiator
            .try_pop()
            .or_else(|| self.responder.try_pop())
    }
}

impl Default for Rings {
    fn default() -> Self {
        Self::new()
    }
}

const IDLE_PARK: Duration = Duration::from_millis(50);
const DONE_FULL_PARK: Duration = Duration::from_millis(1);

pub struct HsWorker {
    rings: &'static Rings,
    handle: JoinHandle<()>,
}

impl HsWorker {
    pub fn spawn(rings: &'static Rings) -> std::io::Result<HsWorker> {
        if rings.spawned.swap(true, Ordering::AcqRel) {
            return Err(std::io::Error::other("handshake worker already spawned"));
        }
        let handle = std::thread::Builder::new()
            .name(String::from("blackops3patch-auth"))
            .spawn(move || work(rings))?;
        let _ = rings.waker.set(handle.thread().clone());
        rings.wake();
        Ok(HsWorker { rings, handle })
    }

    pub fn stop(self) {
        crate::locks::may_block();
        self.rings.stop.store(true, Ordering::Release);
        self.handle.thread().unpark();
        let _ = self.handle.join();
    }
}

fn work(rings: &'static Rings) {
    while !rings.stop.load(Ordering::Acquire) {
        let Some(job) = rings.next_job() else {
            crate::locks::may_block();
            std::thread::park_timeout(IDLE_PARK);
            continue;
        };
        let mut r = run(job);
        #[cfg(any(test, feature = "test-support"))]
        rings
            .worker_locks
            .store(crate::locks::acquired(), Ordering::Release);
        loop {
            match rings.done.try_push(r) {
                Ok(()) => break,
                Err(back) if !rings.stop.load(Ordering::Acquire) => {
                    r = back;
                    crate::locks::may_block();
                    std::thread::park_timeout(DONE_FULL_PARK);
                }
                Err(_) => return,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_spawn_is_refused_and_leaves_the_first_running() {
        static RINGS: Rings = Rings::new();
        let w = HsWorker::spawn(&RINGS).unwrap();
        assert!(HsWorker::spawn(&RINGS).is_err());
        assert!(!RINGS.stopped());
        assert!(!w.handle.is_finished());
        w.stop();
    }
}
