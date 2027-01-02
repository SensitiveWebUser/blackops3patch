// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::testkit::fixture::{init_bytes, session_nick};
use crate::testkit::{A, B, T0};

const C: u64 = 0x0110_0001_0000_0003;

struct Script(Mutex<VecDeque<Option<Vec<u8>>>>);

impl Script {
    fn new(chunks: impl IntoIterator<Item = Option<Vec<u8>>>) -> Self {
        Self(Mutex::new(chunks.into_iter().collect()))
    }

    fn left(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl Rng for Script {
    fn fill(&self, out: &mut [u8]) -> bool {
        match self.0.lock().unwrap().pop_front().flatten() {
            Some(c) => {
                assert_eq!(c.len(), out.len(), "script chunk sized for another draw");
                out.copy_from_slice(&c);
                true
            }
            None => false,
        }
    }
}

fn idx(i: u32) -> Option<Vec<u8>> {
    Some(i.to_le_bytes().to_vec())
}

fn scalar(b: u8) -> Option<Vec<u8>> {
    Some(vec![b; 32])
}

fn degenerate() -> Option<Vec<u8>> {
    let mut y = vec![0u8; 32];
    y[31] = 0xf0;
    Some(y)
}

const STRANGERS: Lobby<'static> = Lobby {
    is_member: &|_| false,
    nick: &session_nick,
};

fn cx<'a>(prs: &'a PrsState, rings: &'a Rings, rng: &'a Script) -> Cx<'a> {
    Cx {
        local: A,
        now_ms: T0,
        prs,
        rings,
        rng,
    }
}

struct Rig {
    d: Box<Driver>,
    prs: PrsState,
    table: Box<SessionTable>,
    rings: Box<Rings>,
}

impl Rig {
    fn new() -> Self {
        Self {
            d: Box::new(Driver::new()),
            prs: PrsState::new(),
            table: Box::new(SessionTable::new()),
            rings: Box::new(Rings::new()),
        }
    }

    fn ensure(&mut self, peer: u64, rng: &Script) -> Ensure {
        self.d
            .ensure(&cx(&self.prs, &self.rings, rng), peer, &self.table)
    }

    fn message(&mut self, from: u64, data: &[u8], rng: &Script) -> Result<(), PeerAuthClass> {
        let cx = cx(&self.prs, &self.rings, rng);
        self.d
            .on_message(&cx, from, data, &mut self.table, STRANGERS)
    }

    fn on_init(&mut self, from: u64, idx_i: u32, rng: &Script) -> Result<(), PeerAuthClass> {
        self.message(from, &init_bytes(idx_i), rng)
    }

    fn refusals(&mut self) -> Vec<Refusal> {
        self.d
            .take_notes()
            .into_iter()
            .flatten()
            .filter_map(|n| match n {
                Note::Refusal(r) => Some(r),
                _ => None,
            })
            .collect()
    }

    fn init_job(&self) -> (u32, [u8; 32]) {
        match self.rings.initiator.try_pop() {
            Some(Job::InitStart { idx_i, y, .. }) => (idx_i, *y),
            _ => panic!("no initiator job queued"),
        }
    }

    fn respond_job(&self) -> (u32, [u8; 32]) {
        match self.rings.responder.try_pop() {
            Some(Job::Respond { idx_r, y, .. }) => (idx_r, *y),
            _ => panic!("no responder job queued"),
        }
    }

    fn no_jobs(&self) -> bool {
        self.rings.initiator.try_pop().is_none() && self.rings.responder.try_pop().is_none()
    }
}

#[test]
fn failed_index_draw_refuses_start() {
    let mut r = Rig::new();
    let rng = Script::new([None, scalar(1)]);
    assert_eq!(r.ensure(B, &rng), Ensure::Refused(Refusal::LocalBusy));
    assert_eq!(r.refusals(), [Refusal::LocalBusy]);
    assert_eq!(r.d.pending(), (0, 0));
    assert!(!r.d.initiating(B));
    assert!(r.no_jobs());
    assert_eq!(r.d.take_story().0.iter().flatten().count(), 0);
}

#[test]
fn failed_scalar_draw_refuses_start() {
    let mut r = Rig::new();
    let rng = Script::new([idx(5), None]);
    assert_eq!(r.ensure(B, &rng), Ensure::Refused(Refusal::LocalBusy));
    assert_eq!(r.refusals(), [Refusal::LocalBusy]);
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
}

#[test]
fn degenerate_scalar_twice_refuses_start() {
    let mut r = Rig::new();
    let rng = Script::new([idx(5), degenerate(), degenerate(), scalar(1)]);
    assert_eq!(r.ensure(B, &rng), Ensure::Refused(Refusal::LocalBusy));
    assert_eq!(rng.left(), 1, "only two scalar draws are tried");
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
}

#[test]
fn degenerate_scalar_once_is_redrawn() {
    let mut r = Rig::new();
    let rng = Script::new([idx(5), degenerate(), scalar(0x42)]);
    assert_eq!(r.ensure(B, &rng), Ensure::Started);
    assert_eq!(r.init_job(), (5, [0x42; 32]));
    assert_eq!(r.d.pending(), (1, 0));
}

#[test]
fn zero_and_pending_indices_are_redrawn() {
    let mut r = Rig::new();
    let first = Script::new([idx(7), scalar(1)]);
    assert_eq!(r.ensure(B, &first), Ensure::Started);
    assert_eq!(r.init_job().0, 7);
    let second = Script::new([idx(0), idx(7), idx(9), scalar(2)]);
    assert_eq!(r.ensure(C, &second), Ensure::Started);
    assert_eq!(r.init_job(), (9, [2; 32]));
    assert_eq!(second.left(), 0);
    assert_eq!(r.d.pending(), (2, 0));
}

#[test]
fn index_draws_give_up_after_the_try_limit() {
    let mut r = Rig::new();
    let mut chunks = vec![idx(0); INDEX_TRIES];
    chunks.extend([scalar(1), idx(9)]);
    let rng = Script::new(chunks);
    assert_eq!(r.ensure(B, &rng), Ensure::Refused(Refusal::LocalBusy));
    assert_eq!(rng.left(), 1);
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
}

#[test]
fn failed_draw_drops_an_inbound_init_quietly() {
    let mut r = Rig::new();
    let rng = Script::new([None, scalar(1)]);
    assert_eq!(r.on_init(B, 5, &rng), Ok(()));
    assert_eq!(r.refusals(), [Refusal::LocalBusy]);
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
    assert!(r.d.take_outbox(T0).sends().next().is_none());
}

#[test]
fn responder_index_avoids_a_pending_initiator_index() {
    let mut r = Rig::new();
    let first = Script::new([idx(7), scalar(1)]);
    assert_eq!(r.ensure(B, &first), Ensure::Started);
    assert_eq!(r.init_job().0, 7);
    let rng = Script::new([idx(7), idx(11), scalar(3)]);
    assert_eq!(r.on_init(C, 5, &rng), Ok(()));
    assert_eq!(r.respond_job(), (11, [3; 32]));
    assert_eq!(r.d.pending(), (1, 1));
}

#[test]
fn responder_index_avoids_a_pending_responder_index() {
    let mut r = Rig::new();
    let first = Script::new([idx(11), scalar(1)]);
    assert_eq!(r.on_init(B, 5, &first), Ok(()));
    assert_eq!(r.respond_job().0, 11);
    let second = Script::new([idx(11), idx(12), scalar(3)]);
    assert_eq!(r.on_init(C, 5, &second), Ok(()));
    assert_eq!(r.respond_job(), (12, [3; 32]));
    assert_eq!(second.left(), 0);
    assert_eq!(r.d.pending(), (0, 2));
}

#[test]
fn a_late_initiator_result_is_not_taken_by_the_slots_next_user() {
    let mut r = Rig::new();
    let rng = Script::new([idx(7), scalar(1)]);
    assert_eq!(r.ensure(B, &rng), Ensure::Started);
    let done = crate::worker::run(r.rings.initiator.try_pop().unwrap());
    let JobResult::InitStarted {
        slot,
        slot_gen,
        start,
        init,
    } = done
    else {
        panic!("not a start result")
    };
    let again = crate::worker::run(Job::InitStart {
        slot,
        slot_gen: slot_gen.wrapping_add(1),
        local: A,
        peer: B,
        idx_i: 7,
        prs: r.prs.current().unwrap(),
        y: Zeroizing::new([1; 32]),
    });
    r.d.on_done(again, T0);
    assert_eq!(r.d.pending(), (1, 0));
    assert!(!r.d.has_due());
    assert!(r.d.take_outbox(T0).sends().next().is_none());
    r.d.on_done(
        JobResult::InitStarted {
            slot,
            slot_gen,
            start,
            init,
        },
        T0,
    );
    assert!(r.d.has_due());
    let out = r.d.take_outbox(T0);
    assert_eq!(out.sends().map(|s| s.peer).collect::<Vec<_>>(), [B]);
}

fn respond_slot(r: &Rig) -> (u8, u32) {
    match r.rings.responder.try_pop() {
        Some(Job::Respond { slot, slot_gen, .. }) => (slot, slot_gen),
        _ => panic!("no responder job queued"),
    }
}

#[test]
fn a_failed_responder_job_frees_the_slot_and_reports_malformed() {
    let mut r = Rig::new();
    r.d.mark_join_target(B);
    let rng = Script::new([idx(11), scalar(3)]);
    assert_eq!(r.on_init(B, 5, &rng), Ok(()));
    let (slot, slot_gen) = respond_slot(&r);
    let _ = r.d.take_story();
    r.d.on_done(
        JobResult::Responded {
            slot,
            slot_gen: slot_gen.wrapping_add(1),
            r: Err(HsFail::Unexpected),
        },
        T0,
    );
    assert_eq!(r.d.pending(), (0, 1));
    assert!(r.d.take_events().iter().all(Option::is_none));

    r.d.on_done(
        JobResult::Responded {
            slot,
            slot_gen,
            r: Err(HsFail::Unexpected),
        },
        T0,
    );
    assert_eq!(r.d.pending(), (0, 0));
    let notes: Vec<_> = r.d.take_notes().into_iter().flatten().collect();
    assert_eq!(notes, [Note::Fire(PeerAuthClass::HandshakeMalformed)]);
    let events: Vec<_> = r.d.take_events().into_iter().flatten().collect();
    assert_eq!(
        events,
        [Failure {
            peer: B,
            why: FailKind::BadAccept,
            join_target: true,
            current: true,
        }]
    );
    let (story, lost) = r.d.take_story();
    let story: Vec<_> = story.into_iter().flatten().collect();
    assert_eq!(story, [(B, Event::Rejected(RejectWhy::Malformed))]);
    assert_eq!(lost, 0);
    assert!(r.d.take_outbox(T0).sends().next().is_none());
    assert!(!r.d.has_due());
}

#[test]
fn a_failure_of_the_join_before_this_one_is_told_as_such() {
    let mut r = Rig::new();
    let rng = Script::new([idx(7), scalar(1), idx(8), scalar(2)]);
    for peer in [B, C] {
        r.d.mark_join_target(peer);
        assert_eq!(r.ensure(peer, &rng), Ensure::Started);
    }
    r.d.tick(T0 + HS_TIMEOUT_MS);
    let events: Vec<_> = r.d.take_events().into_iter().flatten().collect();
    let failed = |peer, current| Failure {
        peer,
        why: FailKind::NoAnswer,
        join_target: true,
        current,
    };
    assert_eq!(events, [failed(B, false), failed(C, true)]);
}

#[test]
fn a_failed_join_is_still_the_current_one_once_its_mark_has_ended() {
    let mut r = Rig::new();
    let rng = Script::new([idx(7), scalar(1)]);
    r.d.mark_join_target(B);
    assert_eq!(r.ensure(B, &rng), Ensure::Started);
    r.d.expire_join(T0, |_| true);
    r.d.expire_join(T0 + 1000, |_| false);
    assert!(!r.d.is_join_target(B));
    r.d.tick(T0 + HS_TIMEOUT_MS);
    let failed = r.d.take_events().into_iter().flatten();
    let told: Vec<_> = failed.map(|f| (f.peer, f.join_target, f.current)).collect();
    assert_eq!(told, [(B, true, true)]);
}

#[test]
fn a_held_password_lock_drops_an_inbound_init_as_lock_busy() {
    let mut r = Rig::new();
    let rng = Script::new([idx(11), scalar(3)]);
    let held = r.prs.hold_for_test();
    let cx = cx(&r.prs, &r.rings, &rng);
    let got =
        r.d.on_message(&cx, B, &init_bytes(5), &mut r.table, STRANGERS);
    drop(held);
    assert_eq!(got, Ok(()));
    assert_eq!(r.refusals(), [Refusal::LockBusy]);
    assert_eq!(rng.left(), 2, "no index or scalar drawn");
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
    assert!(r.d.take_outbox(T0).sends().next().is_none());
    assert_eq!(r.on_init(B, 5, &rng), Ok(()));
    assert_eq!(r.respond_job(), (11, [3; 32]));
}

#[test]
fn a_hint_refused_on_a_busy_password_lock_leaves_the_next_one_free() {
    let mut r = Rig::new();
    let rng = Script::new([None, None, idx(7), scalar(1)]);
    let cx = cx(&r.prs, &r.rings, &rng);
    let mut hint = || r.d.hint_unknown_index(&cx, B, &r.table);
    let held = r.prs.hold_for_test();
    assert_eq!(hint(), Ensure::Refused(Refusal::LockBusy));
    drop(held);
    assert_eq!(rng.left(), 4);
    assert_eq!(hint(), Ensure::Refused(Refusal::LocalBusy), "a failed draw");
    assert_eq!(hint(), Ensure::Refused(Refusal::LocalBusy));
    assert_eq!(rng.left(), 2, "any other refusal uses up the gap");
    assert_eq!(r.refusals(), [Refusal::LockBusy, Refusal::LocalBusy]);
}

#[test]
fn handshakes_from_zero_or_self_are_ignored_before_decoding() {
    for from in [0, A] {
        let mut r = Rig::new();
        let rng = Script::new([idx(11), scalar(3)]);
        for data in [init_bytes(5), b"not a handshake".to_vec()] {
            assert_eq!(r.message(from, &data, &rng), Ok(()), "{from:#x}");
        }
        assert_eq!(rng.left(), 2, "{from:#x}");
        assert_eq!(r.d.pending(), (0, 0), "{from:#x}");
        assert!(r.no_jobs(), "{from:#x}");
        assert!(r.d.take_notes().iter().all(Option::is_none), "{from:#x}");
        assert_eq!(r.d.take_story().0.iter().flatten().count(), 0, "{from:#x}");
        assert!(!r.d.has_due(), "{from:#x}");
    }
}

#[test]
fn ensure_toward_zero_or_self_refuses_without_starting() {
    let mut r = Rig::new();
    let rng = Script::new([idx(11), scalar(3)]);
    for peer in [0, A] {
        assert_eq!(
            r.ensure(peer, &rng),
            Ensure::Refused(Refusal::LocalBusy),
            "{peer:#x}"
        );
        assert!(!r.d.initiating(peer), "{peer:#x}");
    }
    assert_eq!(rng.left(), 2);
    assert_eq!(r.refusals(), [Refusal::LocalBusy; 2], "once per call");
    assert_eq!(r.d.pending(), (0, 0));
    assert!(r.no_jobs());
    assert!(r.d.take_events().iter().all(Option::is_none));
}

#[test]
fn full_buffers_count_what_they_turn_away() {
    let mut d = Driver::new();
    for _ in 0..NOTES_MAX + 2 {
        d.note(Note::Refusal(Refusal::LocalBusy));
    }
    for _ in 0..EVENTS_MAX + 3 {
        d.refused(B, FailKind::LocalBusy);
    }
    let reject = HsMsg::Reject {
        idx_i: 1,
        idx_r: 2,
        reason: netauth::handshake::RejectReason::Busy,
    };
    for _ in 0..EXTRA_MAX + 1 {
        d.send_extra(B, &reject);
    }
    assert_eq!(
        d.take_lost(),
        Lost {
            notes: 2,
            events: 3,
            rejects: 1,
        }
    );
    assert_eq!(d.take_lost(), Lost::default());

    let mut d = Driver::new();
    for _ in 0..STORY_MAX + 4 {
        d.tell(B, Event::Established);
    }
    assert_eq!(d.take_story().1, 4);
    assert_eq!(d.take_story().1, 0);
}

#[test]
fn a_password_change_survives_a_full_note_buffer() {
    let mut d = Driver::new();
    d.note_password(1);
    assert!(
        !d.take_password_changed(),
        "the first generation is no change"
    );
    for _ in 0..NOTES_MAX {
        d.note(Note::Refusal(Refusal::LocalBusy));
    }
    d.note_password(2);
    assert!(d.take_password_changed());
    assert!(!d.take_password_changed());
    assert_eq!(d.take_lost(), Lost::default());
}
