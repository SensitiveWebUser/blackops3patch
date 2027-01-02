// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use netauth::handshake::RejectReason;
use netauth::limits::{CTL_DG, HS_PENDING_INIT, HS_TIMEOUT_MS, JOB_RING, SESSION_IDLE_MS};
use netauth::session::Kind;

use crate::class::PeerAuthClass;
use crate::driver::{Ensure, FailKind};
use crate::engine::{self, Engine, OpenFail, Sent};
use crate::event::Event;
use crate::locks::{self, LockId, held_count};
use crate::prs::PrsState;
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};
use crate::worker::HsWorker;

#[test]
fn no_send_while_any_lock_held() {
    let [a, b] = sides!(A, B);
    bind(&a, &b, T0);
    for i in 0..16u8 {
        assert_eq!(a.send_im(B, &[i; 20], T0), Sent::Queued);
        assert_eq!(a.send_dg(B, &[0x10, i, i, i], T0), Sent::Queued);
    }
    settle(&[&a, &b], T0, &all);
    assert_eq!(b.env.got_im.lock().unwrap().len(), 16);
    assert_eq!(b.env.got_dg.lock().unwrap().len(), 16);

    let c = Side::new(test_engine!(with_prs), 0x0110_0001_0000_0003);
    c.password(b"other");
    assert_eq!(a.ensure(c.local(), T0), Ensure::Started);
    round(&[&a, &c], T0, &all);
    let init = init_bytes(77);
    c.e.on_handshake(c.local(), 0x0110_0001_0000_0009, &init, T0, &c.env)
        .unwrap();
    drain_jobs(c.e);
    c.flush(T0);
    c.e.on_handshake(c.local(), 0x0110_0001_0000_0009, &init, T0, &c.env)
        .unwrap();
    settle(&[&a, &c], T0, &all);
    assert!(
        a.env
            .failed
            .lock()
            .unwrap()
            .contains(&(FailKind::Rejected(RejectReason::ConfirmPassword), false))
    );
    let d = 0x0110_0001_0000_0004;
    assert_eq!(a.ensure(d, T0), Ensure::Started);
    for t in [T0, T0 + 1000, T0 + 2000, T0 + HS_TIMEOUT_MS] {
        drain_jobs(a.e);
        a.flush(t);
    }
    assert_eq!(a.env.sends.load(Ordering::Relaxed), 39);
    assert_eq!(c.env.sends.load(Ordering::Relaxed), 4);
    assert_eq!(held_count(), 0);
}

#[test]
fn lock_order_enforced() {
    let [a, b] = sides!(A, B);
    assert_eq!(a.send_im(B, b"x", T0), Sent::Queued);
    assert_eq!(a.send_dg(B, &[0x10, 1, 2], T0), Sent::Queued);
    settle(&[&a, &b], T0, &|p| p.hs_kind() != Some(ACCEPT));
    assert!(a.live(B).is_none());
    assert_eq!(b.send_dg(A, &[0x10, 9, 9], T0), Sent::Sent(true));
    settle(&[&a, &b], T0, &all);
    assert!(a.live(B).is_some());
    let mut forged = vec![0x10, 1, 2, 3];
    forged.extend_from_slice(&[0xAB; 16]);
    let now = T0 + 20_000;
    let r = a.open_dg(&adr_key(B), &mut forged, now);
    assert_eq!(r, Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession)));
    assert!(a.initiating(B));
    a.flush(now);
    assert_eq!(held_count(), 0);
    assert!(locks::acquired() > 0);
}

#[test]
#[should_panic(expected = "out of order")]
fn lock_order_violation_panics() {
    let (e, _) = test_engine!(with_prs);
    let _t = e.sessions.try_lock().unwrap();
    let _d = e.driver.try_lock();
}

#[test]
fn contention_never_waits() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let e = a.e;
    let held = hold(move || e.sessions.lock_for_test());

    assert_eq!(within_1ms(|| a.send_im(B, b"q", T0)), Sent::Queued);
    assert_eq!(within_1ms(|| a.send_dg(B, &[0x10, 1], T0)), Sent::Queued);
    assert_eq!(
        within_1ms(|| a.ensure(0x0110_0001_0000_0042, T0)),
        Ensure::Refused(Refusal::LockBusy)
    );
    b.send_im(A, b"in", T0);
    let (_, data) = only_im(&b);
    assert_eq!(
        within_1ms(|| a.e.open_im(B, LOBBY_IM, &data, T0, &a.env)),
        Err(OpenFail::LockBusy)
    );
    assert_eq!(
        within_1ms(|| a.e.on_handshake(A, B, &init_bytes(5), T0, &a.env)),
        Err(OpenFail::LockBusy)
    );
    assert_eq!(
        within_1ms(|| {
            let mut dg = vec![0x10; 40];
            a.open_dg(&adr_key(B), &mut dg, T0)
        }),
        Err(OpenFail::LockBusy)
    );
    within_1ms(|| a.flush(T0));
    assert!(refused(&a, Refusal::LockBusy) >= 3);
    drop(held);
    a.flush(T0);
    let out = a.env.take_out();
    assert!(out.len() >= 2);
    assert!(out.iter().all(|p| to_of(p) as u32 == B as u32));
}

fn within_1ms<R>(mut f: impl FnMut() -> R) -> R {
    let mut worst = Duration::ZERO;
    for _ in 0..10 {
        let t = Instant::now();
        let r = f();
        let d = t.elapsed();
        if d < Duration::from_millis(1) {
            return r;
        }
        worst = worst.max(d);
    }
    panic!("never under 1 ms (slowest {worst:?})");
}

#[test]
fn queue_busy_send_returns_failure() {
    let a = Side::new(test_engine!(with_prs), A);
    let e = a.e;
    let _held = hold(move || (e.sessions.lock_for_test(), e.imq.lock_for_test()));
    assert_eq!(
        within_1ms(|| a.send_im(B, b"x", T0)),
        Sent::Refused(Refusal::LockBusy)
    );
}

#[test]
fn busy_queue_refuses_rather_than_reorder() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let c = 0x0110_0001_0000_0003;
    assert_eq!(a.send_im(c, b"queued", T0), Sent::Queued);
    assert_eq!(a.send_dg(c, &[0x10, 1], T0), Sent::Queued);
    let e = a.e;
    let held = hold(move || (e.dgq.lock_for_test(), e.imq.lock_for_test()));
    assert_eq!(
        within_1ms(|| a.send_im(B, b"x", T0)),
        Sent::Refused(Refusal::LockBusy)
    );
    assert_eq!(
        within_1ms(|| a.send_dg(B, &[0x10, 2], T0)),
        Sent::Refused(Refusal::LockBusy)
    );
    drop(held);
    assert_eq!(a.send_im(B, b"x", T0), Sent::Sent(true));
    assert_eq!(a.send_dg(B, &[0x10, 2], T0), Sent::Sent(true));
}

#[test]
fn a_failed_handshake_empties_a_busy_queue_at_the_next_flush() {
    let a = Side::new(test_engine!(with_prs), A);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    let sent = T0 + HS_TIMEOUT_MS / 2;
    assert_eq!(a.send_im(B, b"x", sent), Sent::Queued);
    assert_eq!(a.send_dg(B, &[0x10, 1], sent), Sent::Queued);
    let e = a.e;
    let held = hold(move || (e.dgq.lock_for_test(), e.imq.lock_for_test()));
    let end = T0 + HS_TIMEOUT_MS;
    a.flush(end);
    assert_eq!(*a.env.failed.lock().unwrap(), [(FailKind::NoAnswer, false)]);
    assert_eq!(a.env.told(Event::TimedOut), 1);
    drop(held);
    assert!(a.e.imq.try_lock().unwrap().has_peer(B));
    a.flush(end);
    assert!(!a.e.dgq.try_lock().unwrap().has_peer(B));
    assert!(!a.e.imq.try_lock().unwrap().has_peer(B));
}

#[test]
fn a_flush_that_meets_a_busy_queue_starts_the_handshake_at_the_next() {
    let a = Side::new(test_engine!(with_prs), A);
    let e = a.e;
    let held = hold(move || e.driver.lock_for_test());
    assert_eq!(a.send_im(B, b"x", T0), Sent::Queued);
    drop(held);
    let held = hold(move || e.dgq.lock_for_test());
    a.flush(T0);
    assert!(!a.initiating(B));
    drop(held);
    a.flush(T0);
    assert!(a.initiating(B));
}

#[test]
fn join_mark_with_busy_sessions_upgrades_at_the_next_flush() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    assert_eq!(a.live(B).unwrap().2, Kind::Query);
    let e = a.e;
    let held = hold(move || e.sessions.lock_for_test());
    a.e.mark_join_target(B);
    a.flush(T0);
    drop(held);
    assert_eq!(a.live(B).unwrap().2, Kind::Query);
    a.flush(T0);
    assert_eq!(a.live(B).unwrap().2, Kind::Member);
}

#[test]
fn join_mark_with_a_busy_driver_upgrades_at_the_next_flush() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let e = a.e;
    let held = hold(move || e.driver.lock_for_test());
    within_1ms(|| a.e.mark_join_target(B));
    a.flush(T0);
    drop(held);
    assert_eq!(a.live(B).unwrap().2, Kind::Query);
    a.flush(T0);
    assert_eq!(a.live(B).unwrap().2, Kind::Member);
}

#[test]
fn join_mark_with_a_busy_driver_reaches_a_handshake_about_to_fail() {
    let [a, b] = sides!(A, B);
    let e = a.e;
    let mark = || {
        let _held = hold(move || e.driver.lock_for_test());
        e.mark_join_target(B);
    };
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    mark();
    a.flush(T0 + HS_TIMEOUT_MS);
    assert_eq!(*a.env.failed.lock().unwrap(), [(FailKind::NoAnswer, true)]);

    a.e.mark_join_target(A);
    a.env.failed.lock().unwrap().clear();
    a.password(b"one");
    b.password(b"two");
    let t = T0 + HS_TIMEOUT_MS + 1;
    assert_eq!(a.ensure(B, t), Ensure::Started);
    let reject = std::sync::Mutex::new(None);
    settle(&[&a, &b], t, &|p| {
        if p.hs_kind() == Some(REJECT) {
            *reject.lock().unwrap() = Some(p.clone());
            return false;
        }
        true
    });
    mark();
    a.receive(reject.into_inner().unwrap().unwrap(), t);
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::Rejected(RejectReason::ConfirmPassword), true)]
    );
}

#[test]
fn a_tick_that_meets_a_busy_table_is_done_at_the_next_flush() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    prove(&a, &b, T0);
    let e = a.e;
    let late = T0 + SESSION_IDLE_MS + 10;
    let held = hold(move || e.sessions.lock_for_test());
    a.flush(late);
    drop(held);
    assert!(a.live(B).is_some());
    let held = hold(move || e.addr.lock_for_test());
    a.flush(late);
    drop(held);
    assert!(a.live(B).is_none());
    assert!(knows_adr(&a, B));
    a.flush(late);
    assert!(!knows_adr(&a, B));
    assert_eq!(a.env.told(Event::Expired), 1);
}

#[test]
fn a_session_closed_during_a_flush_loses_no_queued_message() {
    for (im, ea, eb) in [
        (true, test_engine!(with_prs), test_engine!(with_prs)),
        (false, test_engine!(with_prs), test_engine!(with_prs)),
    ] {
        let a = Side::new(ea, A);
        let b = Side::new(eb, B);
        bind(&a, &b, T0);
        let bodies = [[0x10, 1], [0x10, 2], [0x10, 3]];
        for body in &bodies {
            let sent = if im {
                a.send_im(B, body, T0)
            } else {
                a.send_dg(B, body, T0)
            };
            assert_eq!(sent, Sent::Queued);
        }
        let e = a.e;
        *a.env.on_game_send.lock().unwrap() = Some(Box::new(move || {
            assert!(e.sessions.try_lock().unwrap().close_queries(|_| false, T0));
        }));
        settle(&[&a, &b], T0, &all);
        assert!(a.env.on_game_send.lock().unwrap().is_none());
        let got = if im {
            ims(&b)
        } else {
            b.env.got_dg.lock().unwrap().clone()
        };
        assert_eq!(got, bodies, "im: {im}");
        assert_eq!(a.env.started(true), 2);
        for r in [Refusal::ImNoRoom, Refusal::DatagramNoRoom] {
            assert_eq!(refused(&a, r), 0);
        }
    }
}

#[test]
fn game_thread_calls_bounded_while_worker_blocked() {
    let [a, h] = sides!(A, 0x0110_0001_0000_00AA);
    a.e.rings.hold.store(true, Ordering::Release);
    let w = HsWorker::spawn(&a.e.rings).unwrap();
    for i in 0..HS_PENDING_INIT as u64 {
        assert_eq!(a.ensure(0x0110_0001_3000_0000 + i, T0), Ensure::Started);
    }
    for i in 0..(JOB_RING as u64 + 4) {
        let x = 0x0110_0001_4000_0000 + i;
        let _ =
            a.e.on_handshake(A, x, &init_bytes(1 + i as u32), T0, &a.env);
    }
    let one_ms = Duration::from_millis(1);
    let mut slow = 0;
    let mut now = T0;
    let game = locks::game_thread();
    for i in 0..10_000u64 {
        now = T0 + i;
        let x = 0x0110_0001_5000_0000 + i;
        let t = Instant::now();
        match i % 4 {
            0 => {
                let _ = a.ensure(x, now);
            }
            1 => {
                let _ = a.e.on_handshake(A, x, &init_bytes(9), now, &a.env);
            }
            2 => a.flush(now),
            _ => {
                let mut f = vec![0x10; 32];
                let _ = a.open_dg(&adr_key(x), &mut f, now);
            }
        }
        if t.elapsed() >= one_ms {
            slow += 1;
        }
    }
    drop(game);
    assert!(slow <= 100, "{slow} of 10000 calls took 1 ms or more");
    assert!(
        a.env
            .failed
            .lock()
            .unwrap()
            .iter()
            .all(|(w, _)| matches!(w, FailKind::NoAnswer | FailKind::LocalBusy))
    );
    assert!(!a.env.failed.lock().unwrap().is_empty());
    assert!(refused(&a, Refusal::LocalBusy) > 0);
    a.e.rings.hold.store(false, Ordering::Release);
    a.e.rings.wake();
    let later = now + HS_TIMEOUT_MS;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !(a.e.rings.initiator.is_empty() && a.e.rings.responder.is_empty())
        && Instant::now() < deadline
    {
        a.flush(later);
        std::thread::sleep(Duration::from_millis(1));
    }
    a.flush(later);
    assert_eq!(a.ensure(h.local(), later), Ensure::Started);
    while a.live(h.local()).is_none() && Instant::now() < deadline {
        a.flush(later);
        drain_jobs(h.e);
        h.flush(later);
        for p in a.env.take_out() {
            if to_of(&p) as u32 == h.local() as u32 {
                h.receive(p, later);
            }
        }
        a.receive_all(h.env.take_out(), later);
        std::thread::sleep(Duration::from_millis(1));
    }
    w.stop();
    assert!(a.live(h.local()).is_some());
}

#[test]
fn worker_takes_no_auth_lock() {
    let [a, b] = sides!(A, B);
    let wa = HsWorker::spawn(&a.e.rings).unwrap();
    let wb = HsWorker::spawn(&b.e.rings).unwrap();
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    let deadline = Instant::now() + Duration::from_secs(20);
    while (a.live(B).is_none() || b.live(A).is_none()) && Instant::now() < deadline {
        for s in [&a, &b] {
            s.flush(T0);
        }
        deliver(&[&a, &b], T0, &all);
        std::thread::sleep(Duration::from_millis(1));
    }
    wa.stop();
    wb.stop();
    assert!(a.live(B).is_some());
    assert_eq!(a.e.rings.worker_locks.load(Ordering::Acquire), 0);
    assert_eq!(b.e.rings.worker_locks.load(Ordering::Acquire), 0);
    assert!(locks::acquired() > 0);
}

#[test]
fn busy_address_book_counts_lock_busy_after_release() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    prove(&a, &b, T0);
    a.env.refusals.lock().unwrap().clear();
    assert_eq!(b.send_dg(A, &[0x10, 7], T0), Sent::Sent(true));
    let mut data = only_dg(&b);
    let e = a.e;
    let held = hold(move || e.addr.lock_for_test());
    let r = a.open_dg(&adr_key(B), &mut data, T0);
    drop(held);
    assert_eq!(r, Err(OpenFail::LockBusy));
    assert_eq!(*a.env.refusals.lock().unwrap(), [Refusal::LockBusy]);
}

#[test]
fn idle_flush_takes_no_lock() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let t = T0 + 5000;
    a.flush(t);
    let before = a.e.locked_flushes.load(Ordering::Relaxed);
    for i in 0..1000u64 {
        let now = t + i % engine::IDLE_TICK_MS;
        assert_eq!(a.send_im(B, b"steady", now), Sent::Sent(true));
        let n = locks::acquired();
        a.flush(now);
        assert_eq!(locks::acquired(), n);
    }
    assert_eq!(a.e.locked_flushes.load(Ordering::Relaxed), before);
    a.flush(t + engine::IDLE_TICK_MS);
    assert_eq!(a.e.locked_flushes.load(Ordering::Relaxed), before + 1);
}

#[test]
fn a_stray_packet_leaves_the_driver_alone() {
    let a = Side::new(test_engine!(with_prs), A);
    a.flush(T0);
    a.flush(T0);
    let writes = || [LockId::Driver, LockId::Sessions].map(locks::writes);
    let (before, flushes) = (writes(), a.e.locked_flushes.load(Ordering::Relaxed));
    let r = a.open_dg(&adr_key(B), &mut [0x10; 40], T0);
    assert_eq!(r, Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession)));
    let mut ctl = [0u8; CTL_DG];
    ctl[..6].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF, 0, 1]);
    assert!(netauth::path::classify(&ctl).is_some());
    let r = a.open_dg(&adr_key(B), &mut ctl, T0);
    assert!(matches!(r, Err(OpenFail::Quiet(_))));
    assert_eq!(*a.env.refusals.lock().unwrap(), [Refusal::PathNoSession]);
    let r = a.e.open_im(B, LOBBY_IM, &[0x10; 40], T0, &a.env);
    assert_eq!(r, Err(OpenFail::Fire(PeerAuthClass::ImNoSession)));
    assert_eq!(writes(), [before[0], before[1] + 3]);
    a.flush(T0);
    assert_eq!(a.e.locked_flushes.load(Ordering::Relaxed), flushes);
}

#[test]
fn pending_handshake_ticks_are_throttled() {
    let a = Side::new(test_engine!(with_prs), A);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    drain_jobs(a.e);
    a.flush(T0);
    a.flush(T0);
    let before = a.e.locked_flushes.load(Ordering::Relaxed);
    for t in T0..T0 + 1000 {
        a.flush(t);
    }
    assert_eq!(a.e.locked_flushes.load(Ordering::Relaxed), before);
    a.flush(T0 + 1000);
    assert_eq!(a.e.locked_flushes.load(Ordering::Relaxed), before + 1);
}

#[test]
fn busy_driver_on_first_send_queues_and_the_flush_starts_the_handshake() {
    let [a, b] = sides!(A, B);
    bind(&a, &b, T0);
    let e = a.e;
    let held = hold(move || e.driver.lock_for_test());
    assert_eq!(a.send_im(B, b"first", T0), Sent::Queued);
    assert_eq!(a.send_dg(B, &[0x10, 1], T0), Sent::Queued);
    assert_eq!(refused(&a, Refusal::LockBusy), 0);
    drop(held);
    assert!(!a.initiating(B));
    a.flush(T0);
    assert!(a.initiating(B));
    settle(&[&a, &b], T0, &all);
    assert_eq!(
        *b.env.got_im.lock().unwrap(),
        [(A, LOBBY_IM, b"first".to_vec())]
    );
    assert_eq!(b.env.got_dg.lock().unwrap().len(), 1);
}

#[test]
fn busy_sessions_on_first_send_queue_and_the_flush_starts_the_handshake() {
    for (im, e) in [
        (true, test_engine!(with_prs)),
        (false, test_engine!(with_prs)),
    ] {
        let a = Side::new(e, A);
        let e = a.e;
        let held = hold(move || e.sessions.lock_for_test());
        let sent = if im {
            a.send_im(B, b"first", T0)
        } else {
            a.send_dg(B, &[0x10, 1], T0)
        };
        assert_eq!(sent, Sent::Queued);
        drop(held);
        assert!(!a.initiating(B));
        a.flush(T0);
        assert!(a.initiating(B), "im: {im}");
    }
}

#[test]
fn known_peer_by_session_or_book_and_busy_counts_as_known() {
    let [a, b] = sides!(A, B);
    let c = 0x0110_0001_0000_0003;
    let e = a.e;
    assert!(!e.knows_peer_patient(B));
    established(&a, &b, T0);
    assert!(e.knows_peer_patient(B));
    assert!(!e.knows_peer_patient(c));
    learn(&a, c, c, netauth::addrbook::Source::GameTable, T0);
    assert!(e.knows_peer_patient(c));
    e.addr.try_lock().unwrap().forget(c);
    assert!(!e.knows_peer_patient(c));

    let held = hold(move || e.sessions.lock_for_test());
    assert!(within_1ms(|| e.peer_known(c).is_none()));
    assert!(e.knows_peer_patient(c));
    drop(held);
    let held = hold(move || e.addr.lock_for_test());
    assert!(within_1ms(|| e.peer_known(c).is_none()));
    assert!(
        within_1ms(|| e.peer_known(B) == Some(true)),
        "the session alone answers"
    );
    assert!(e.knows_peer_patient(c), "still busy after every round");
    drop(held);
    let held = hold(move || (e.sessions.try_read().unwrap(), e.addr.try_read().unwrap()));
    assert_eq!(
        e.peer_known(c),
        Some(false),
        "another reader is no obstacle"
    );
    assert_eq!(e.member_session(c), Some(false));
    drop(held);
    assert!(!e.knows_peer_patient(c));
    assert!(e.knows_peer_patient(B));
}

type Statics = (&'static Engine, &'static PrsState);

fn busy_drop_recovers(ea: Statics, eb: Statics, kind: u8) {
    let (a, b) = (&Side::new(ea, A), &Side::new(eb, B));
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    let mut dropped = false;
    let mut now = T0;
    while now < T0 + HS_TIMEOUT_MS && (a.live(B).is_none() || b.live(A).is_none()) {
        for s in [a, b] {
            drain_jobs(s.e);
            s.flush(now);
        }
        for s in [a, b] {
            for p in s.env.take_out() {
                let to = if to_of(&p) as u32 == A as u32 { a } else { b };
                if dropped || p.hs_kind() != Some(kind) {
                    to.receive(p, now);
                    continue;
                }
                dropped = true;
                let e = to.e;
                let _held = hold(move || e.driver.try_lock().unwrap());
                to.receive(p, now);
                assert_eq!(*to.env.open_fail.lock().unwrap(), [OpenFail::LockBusy]);
            }
        }
        now += 50;
    }
    assert!(dropped, "no {kind} sent");
    assert!(
        a.live(B).is_some() && b.live(A).is_some(),
        "{kind} not recovered"
    );
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert!(b.env.failed.lock().unwrap().is_empty());
}

#[test]
fn init_dropped_on_a_busy_driver_is_resent() {
    busy_drop_recovers(test_engine!(with_prs), test_engine!(with_prs), INIT);
}

#[test]
fn reply_dropped_on_a_busy_driver_is_answered_again() {
    busy_drop_recovers(test_engine!(with_prs), test_engine!(with_prs), REPLY);
}

#[test]
fn confirm_dropped_on_a_busy_driver_is_resent() {
    busy_drop_recovers(test_engine!(with_prs), test_engine!(with_prs), CONFIRM);
}

#[test]
fn accept_dropped_on_a_busy_driver_is_answered_again() {
    busy_drop_recovers(test_engine!(with_prs), test_engine!(with_prs), ACCEPT);
}

#[test]
fn a_member_session_and_a_handshake_in_progress_answer_apart() {
    let [a, b] = sides!(A, B);
    let c = 0x0110_0001_0000_0003;
    let e = a.e;
    let answers = move |x| (e.member_session(x), e.initiating(x));
    assert_eq!(answers(B), (Some(false), Some(false)));
    established(&a, &b, T0);
    e.sessions.lock_for_test().set_kind(B, Kind::Query);
    assert_eq!(answers(B), (Some(false), Some(false)), "a query session");
    e.sessions.lock_for_test().set_kind(B, Kind::Member);
    assert_eq!(answers(B), (Some(true), Some(false)));
    assert_eq!(a.ensure(c, T0), Ensure::Started);
    assert_eq!(answers(c), (Some(false), Some(true)));

    let held = hold(move || e.sessions.lock_for_test());
    assert_eq!(answers(B), (None, Some(false)));
    drop(held);
    let held = hold(move || e.driver.lock_for_test());
    assert_eq!(answers(c), (Some(false), None));
    drop(held);
}
