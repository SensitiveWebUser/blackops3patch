// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use netauth::handshake::{HsMsg, RejectReason};
use netauth::limits::{IM_QUEUE_SLOTS, QUERY_SESSIONS_MAX, SESSIONS_MAX};
use netauth::session::Kind;

use crate::driver::FailKind;
use crate::engine::Sent;
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};

#[test]
fn messages_behind_a_queue_keep_their_order() {
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    assert_eq!(a.send_im(B, b"1", T0), Sent::Queued);
    let step = |from: &Side, to: &Side| {
        drain_jobs(from.e);
        from.flush(T0);
        for p in from.env.take_out() {
            to.receive(p, T0);
        }
    };
    step(&a, &b);
    step(&b, &a);
    step(&a, &b);
    step(&b, &a);
    assert!(a.live(B).is_some());
    assert!(a.e.imq.try_lock().unwrap().has_peer(B));
    assert_eq!(a.send_im(B, b"2", T0), Sent::Queued);
    settle(&[&a, &b], T0, &all);
    let got: Vec<Vec<u8>> = b
        .env
        .got_im
        .lock()
        .unwrap()
        .iter()
        .map(|m| m.2.clone())
        .collect();
    assert_eq!(got, [b"1".to_vec(), b"2".to_vec()]);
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

fn filler(kind: Kind, i: u32) -> (u64, u32) {
    let q = u32::from(kind == Kind::Query) << 12;
    (
        0x0110_0001_0010_0000 + u64::from(i + q),
        0x7000_0000 + i + q,
    )
}

fn fill(side: &Side, kind: Kind, n: usize, now: u64) {
    use netauth::handshake::{Established, Role, SessionKeys};
    use netauth::keys::ClassKey;
    let mut t = side.e.sessions.try_lock().unwrap();
    for i in 0..n as u32 {
        let (peer, idx_local) = filler(kind, i);
        let k = || ClassKey::from_bytes([i as u8; 16]);
        let est = Established {
            role: Role::Responder,
            peer,
            idx_local,
            idx_peer: 0x7100_0000 + i,
            keys: SessionKeys {
                dg_send: k(),
                dg_recv: k(),
                im_send: k(),
                im_recv: k(),
            },
        };
        t.install(est, 0, kind, now).unwrap();
    }
}

fn busy_reject(p: &Packet) -> bool {
    let Packet::Im { data, .. } = p else {
        return false;
    };
    p.hs_kind() == Some(REJECT)
        && matches!(
            HsMsg::decode(data),
            Ok(HsMsg::Reject {
                reason: RejectReason::Busy,
                ..
            })
        )
}

#[test]
fn full_table_responder_rejects_busy_and_frees_its_slot() {
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    fill(&b, Kind::Member, SESSIONS_MAX, T0);
    assert_eq!(a.send_im(B, b"queued", T0), Sent::Queued);
    let busy = Mutex::new(0);
    settle(&[&a, &b], T0, &|p| {
        if busy_reject(p) {
            *busy.lock().unwrap() += 1;
        }
        true
    });
    assert_eq!(*busy.lock().unwrap(), 1);
    assert!(
        b.env
            .refusals
            .lock()
            .unwrap()
            .contains(&Refusal::SessionTableFull)
    );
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
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    assert_eq!(a.send_im(B, b"queued", T0), Sent::Queued);
    fill(&a, Kind::Member, SESSIONS_MAX, T0);
    settle(&[&a, &b], T0, &all);
    assert!(b.live(A).is_some(), "the responder installed its side");
    assert!(a.live(B).is_none());
    assert!(
        a.env
            .refusals
            .lock()
            .unwrap()
            .contains(&Refusal::SessionTableFull)
    );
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
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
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
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    for i in 0..IM_QUEUE_SLOTS as u8 {
        assert_eq!(a.send_im(B, &[i], T0), Sent::Queued, "{i}");
    }
    assert_eq!(
        a.send_im(B, b"one too many", T0),
        Sent::Refused(Refusal::QueueFull)
    );
    assert_eq!(*a.env.refusals.lock().unwrap(), [Refusal::QueueFull]);
    settle(&[&a, &b], T0, &all);
    let got: Vec<Vec<u8>> = b
        .env
        .got_im
        .lock()
        .unwrap()
        .iter()
        .map(|m| m.2.clone())
        .collect();
    let want: Vec<Vec<u8>> = (0..IM_QUEUE_SLOTS as u8).map(|i| vec![i]).collect();
    assert_eq!(got, want);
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
    let refused = n as usize - init_slots;
    assert!(refused > EVENTS_MAX, "{refused}");
    let lost = |r| {
        a.env
            .refusals
            .lock()
            .unwrap()
            .iter()
            .filter(|x| **x == r)
            .count()
    };
    assert_eq!(a.env.failed.lock().unwrap().len(), EVENTS_MAX);
    assert_eq!(lost(Refusal::EventLost), refused - EVENTS_MAX);
    assert!(lost(Refusal::NoteLost) > 0);
    assert!(a.env.story_lost.load(Ordering::Relaxed) > 0);

    a.flush(T0 + 1);
    assert_eq!(a.env.failed.lock().unwrap().len(), refused);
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
        assert!(m.e.mark_join_target(A));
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
    let h = Side::new(test_engine!(with_prs), A);
    let m = Side::new(test_engine!(with_prs), B);
    assert!(m.e.mark_join_target(A));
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
