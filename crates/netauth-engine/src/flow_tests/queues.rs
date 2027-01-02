// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use netauth::handshake::RejectReason;
use netauth::limits::{ANSWER_MS, IM_QUEUE_SLOTS, QUERY_SESSIONS_MAX, SESSIONS_MAX};
use netauth::session::Kind;

use crate::driver::FailKind;
use crate::engine::Sent;
use crate::locks::LockId;
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, Step, T0, drain_jobs, meanwhile};

#[test]
fn messages_behind_a_queue_keep_their_order() {
    let [a, b] = sides!(A, B);
    assert_eq!(a.send_im(B, b"1", T0), Sent::Queued);
    let step = |from: &Side, to: &Side| {
        drain_jobs(from.e);
        from.flush(T0);
        to.receive_all(from.env.take_out(), T0);
    };
    step(&a, &b);
    step(&b, &a);
    step(&a, &b);
    step(&b, &a);
    assert!(a.live(B).is_some());
    assert!(a.e.imq.try_lock().unwrap().has_peer(B));
    assert_eq!(a.send_im(B, b"2", T0), Sent::Queued);
    settle(&[&a, &b], T0, &all);
    assert_eq!(ims(&b), [b"1".to_vec(), b"2".to_vec()]);
}

#[test]
fn a_queued_message_steam_refuses_is_counted_and_not_sent_again() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let e = a.e;
    let held = hold(move || e.sessions.lock_for_test());
    assert_eq!(a.send_im(B, b"join", T0), Sent::Queued);
    drop(held);
    a.env.im_ok.store(false, Ordering::Relaxed);
    a.flush(T0);
    a.env.im_ok.store(true, Ordering::Relaxed);
    a.flush(T0);
    assert_eq!(refused(&a, Refusal::ImSendFailed), 1);
    assert_eq!(a.env.take_out().len(), 1);
}

#[test]
fn a_queued_datagram_that_was_not_sent_is_counted_and_not_sent_again() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    bind(&a, &b, T0);
    let e = a.e;
    let held = hold(move || e.sessions.lock_for_test());
    assert_eq!(a.send_dg(B, &[0x10, 1], T0), Sent::Queued);
    drop(held);
    a.env.dg_ok.store(false, Ordering::Relaxed);
    a.flush(T0);
    a.env.dg_ok.store(true, Ordering::Relaxed);
    a.flush(T0);
    assert_eq!(refused(&a, Refusal::DatagramSendFailed), 1);
    only_dg(&a);
}

#[test]
fn queue_without_a_handshake_gets_one_at_the_next_flush() {
    let a = Side::new(test_engine!(with_prs), A);
    let queued =
        a.e.queue_datagram(B, 0, &adr(B), None, &[0x10, 1], T0, &a.env);
    assert_eq!(queued, Sent::Queued);
    assert_eq!(a.send_dg(B, &[0x10, 2], T0), Sent::Queued);
    assert!(!a.initiating(B), "left to the flush");
    a.flush(T0);
    assert!(a.initiating(B));
}

#[test]
fn full_table_responder_rejects_busy_and_frees_its_slot() {
    let [a, b] = sides!(A, B);
    fill(&b, Kind::Member, SESSIONS_MAX, T0);
    assert_eq!(a.send_im(B, b"queued", T0), Sent::Queued);
    let busy = Mutex::new(0);
    settle(&[&a, &b], T0, &|p| {
        *busy.lock().unwrap() += usize::from(busy_reject(p));
        true
    });
    assert_eq!(*busy.lock().unwrap(), 1);
    assert!(refused(&b, Refusal::SessionTableFull) > 0);
    assert_eq!(
        *b.env.failed.lock().unwrap(),
        [(FailKind::LocalBusy, false)]
    );
    assert_eq!(b.pending(), (0, 0));
    assert!(b.live(A).is_none());
    assert_eq!(
        a.env.failed.lock().unwrap().last(),
        Some(&(FailKind::Rejected(RejectReason::Busy), false))
    );
    assert_eq!(a.pending(), (0, 0));
    assert!(a.live(B).is_none());
    assert!(!a.e.imq.try_lock().unwrap().has_peer(B));
    assert!(b.env.got_im.lock().unwrap().is_empty());
}

#[test]
fn full_table_initiator_fails_its_install_and_frees_its_slot() {
    let [a, b] = sides!(A, B);
    assert_eq!(a.send_im(B, b"queued", T0), Sent::Queued);
    fill(&a, Kind::Member, SESSIONS_MAX, T0);
    settle(&[&a, &b], T0, &all);
    assert!(b.live(A).is_some(), "the responder installed its side");
    assert!(a.live(B).is_none());
    assert!(refused(&a, Refusal::SessionTableFull) > 0);
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::LocalBusy, false)]
    );
    assert_eq!(a.pending(), (0, 0));
    assert!(!a.e.imq.try_lock().unwrap().has_peer(B));
    assert!(b.env.got_im.lock().unwrap().is_empty());
}

#[test]
fn full_table_evicts_a_query_session_for_a_member() {
    let [a, b] = sides!(A, B);
    for s in [&a, &b] {
        fill(s, Kind::Member, SESSIONS_MAX - QUERY_SESSIONS_MAX, T0);
        fill(s, Kind::Query, QUERY_SESSIONS_MAX, T0);
    }
    a.env.members.lock().unwrap().push(B);
    b.env.members.lock().unwrap().push(A);
    established(&a, &b, T0 + 1);
    for (s, peer) in [(&a, B), (&b, A)] {
        assert_eq!(s.live(peer).map(|l| l.2), Some(Kind::Member));
        let t = s.e.sessions.try_read().unwrap();
        let queries = (0..QUERY_SESSIONS_MAX as u32)
            .filter(|i| t.live_for(filler(Kind::Query, *i).0).is_some())
            .count();
        assert_eq!(queries, QUERY_SESSIONS_MAX - 1);
        let members = (0..(SESSIONS_MAX - QUERY_SESSIONS_MAX) as u32)
            .filter(|i| t.live_for(filler(Kind::Member, *i).0).is_some())
            .count();
        assert_eq!(members, SESSIONS_MAX - QUERY_SESSIONS_MAX);
        drop(t);
        assert!(s.env.failed.lock().unwrap().is_empty());
    }
}

#[test]
fn full_im_queue_refuses_and_keeps_what_it_holds() {
    let [a, b] = sides!(A, B);
    for i in 0..IM_QUEUE_SLOTS as u8 {
        assert_eq!(a.send_im(B, &[i], T0), Sent::Queued, "{i}");
    }
    assert_eq!(
        a.send_im(B, b"one too many", T0),
        Sent::Refused(Refusal::QueueFull)
    );
    assert_eq!(*a.env.refusals.lock().unwrap(), [Refusal::QueueFull]);
    settle(&[&a, &b], T0, &all);
    let want: Vec<Vec<u8>> = (0..IM_QUEUE_SLOTS as u8).map(|i| vec![i]).collect();
    assert_eq!(ims(&b), want);
}

#[test]
fn refusals_past_the_event_buffer_are_counted_and_retried() {
    use crate::driver::EVENTS_MAX;
    let a = Side::new(test_engine!(with_prs), A);
    let peer = |i: u64| 0x0110_0001_0020_0000 + i;
    assert_eq!(a.send_dg(peer(0), &[0x10, 0], T0), Sent::Queued);
    let n = 60;
    {
        let mut q = a.e.dgq.try_lock().unwrap();
        for i in 1..n {
            q.push(peer(i), 0, &adr(peer(i)), None, &[0x10, 1], T0);
        }
    }
    assert_eq!(a.send_dg(peer(1), &[0x10, 2], T0), Sent::Queued);
    a.flush(T0);
    let (init_slots, _) = a.pending();
    let failures = n as usize - init_slots;
    assert!(failures > EVENTS_MAX, "{failures}");
    assert_eq!(a.env.failed.lock().unwrap().len(), EVENTS_MAX);
    assert_eq!(refused(&a, Refusal::EventLost), failures - EVENTS_MAX);
    assert!(refused(&a, Refusal::NoteLost) > 0);
    assert!(a.env.story_lost.load(Ordering::Relaxed) > 0);

    a.flush(T0 + 1);
    assert_eq!(a.env.failed.lock().unwrap().len(), failures);
    let mut queued: Vec<u64> = a.e.dgq.try_lock().unwrap().peers().collect();
    queued.sort_unstable();
    queued.dedup();
    assert_eq!(queued.len(), init_slots);
    assert!(
        queued.iter().all(|p| a.initiating(*p)),
        "a queue without a handshake"
    );
}

#[test]
fn host_promotes_joined_peers_and_keeps_them_through_a_query_flood() {
    use netauth::limits::RECENT_AUTH_MS;

    use crate::engine::Engine;
    use crate::prs::PrsState;
    static MPRS: PrsState = PrsState::new();
    static MEMBERS: [Engine; 4] = [const { Engine::new(&MPRS) }; 4];
    let h = Side::new(test_engine!(with_prs), A);
    let members: Vec<Side> = MEMBERS
        .iter()
        .enumerate()
        .map(|(i, e)| Side::new((e, &MPRS), 0x0110_0001_3000_0000 + i as u64))
        .collect();
    for m in &members {
        m.e.mark_join_target(A);
        established(m, &h, T0);
        assert_eq!(h.live(m.local()).unwrap().2, Kind::Query);
        assert_eq!(m.live(A).unwrap().2, Kind::Member);
    }
    h.env
        .members
        .lock()
        .unwrap()
        .extend(members.iter().map(Side::local));
    let later = T0 + RECENT_AUTH_MS + 1;
    h.flush(later);
    for m in &members {
        assert_eq!(h.live(m.local()).unwrap().2, Kind::Member);
    }
    let flood = 2 * QUERY_SESSIONS_MAX;
    fill(&h, Kind::Query, flood, later + 1);
    let kept = (0..flood as u32)
        .filter(|i| h.live(filler(Kind::Query, *i).0).is_some())
        .count();
    assert_eq!(kept, QUERY_SESSIONS_MAX);
    for m in &members {
        assert_eq!(h.live(m.local()).map(|l| l.2), Some(Kind::Member));
    }
}

#[test]
fn a_member_that_left_becomes_a_query_after_the_grace() {
    use netauth::limits::MEMBER_GRACE_MS;
    let [h, m] = sides!(A, B);
    m.e.mark_join_target(A);
    established(&m, &h, T0);
    h.env.members.lock().unwrap().push(B);
    let s0 = T0 + 2000;
    h.flush(s0);
    assert_eq!(h.live(B).unwrap().2, Kind::Member);
    h.env.members.lock().unwrap().clear();
    h.flush(s0 + 1000);
    h.flush(s0 + 1000 + MEMBER_GRACE_MS - 1000);
    assert_eq!(h.live(B).unwrap().2, Kind::Member);
    h.flush(s0 + 1000 + MEMBER_GRACE_MS);
    assert_eq!(h.live(B).unwrap().2, Kind::Query);
    m.flush(s0 + 1000 + MEMBER_GRACE_MS);
    assert_eq!(m.live(A).unwrap().2, Kind::Member);
}

#[test]
fn a_flush_between_a_refused_start_and_the_push_still_leaves_the_handshake_due() {
    let run = |a: Side, queue: LockId, send: fn(&Side) -> Sent| {
        let e = a.e;
        let held = hold(|| e.driver.lock_for_test());
        meanwhile(Step::Try(queue), move || {
            drop(held);
            e.flush(A, T0, &TestEnv::new(A));
        });
        assert_eq!(send(&a), Sent::Queued);
        assert!(!a.initiating(B));
        a.flush(T0);
        assert!(a.initiating(B), "{queue:?}");
    };
    let [im, dg] = sides!(A, A);
    run(im, LockId::ImQ, |a| a.send_im(B, b"once", T0));
    run(dg, LockId::DgQ, |a| a.send_dg(B, &[0x10, 1], T0));
}

#[test]
fn a_message_sent_during_a_flush_is_looked_after_in_time() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let j: &'static Side = Box::leak(Box::new(j));
    let now = T0 + 30_000;
    meanwhile(Step::NextTick, move || {
        let sent = std::thread::spawn(move || j.send_im(A, b"join", now)).join();
        assert_eq!(sent.unwrap(), Sent::Sent(true));
    });
    j.flush(now);
    assert!(!j.initiating(A));
    j.flush(now + ANSWER_MS);
    assert!(j.initiating(A), "the host may have lost the session");
}
