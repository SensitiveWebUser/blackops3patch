// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::limits::*;
use netauth::session::Kind;

use crate::driver::{Ensure, FailKind};
use crate::engine::{OpenFail, Quiet, Sent};
use crate::event::{Event, RejectWhy};
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};

const MIN: u64 = 60_000;

fn run(sides: &[&Side], from: u64, to: u64) {
    for now in (from..to).step_by(100) {
        settle(sides, now, &all);
    }
}

fn inits(s: &Side) -> usize {
    s.env.started(true)
}

fn quiet_failures(s: &Side) {
    assert!(s.env.failed.lock().unwrap().is_empty());
    assert_eq!(s.env.told(Event::LocalLockout), 0);
    no_alarms(s);
}

fn first_message_reaches(new: &Side, old: &Side, quiet: u64) {
    let now = T0 + quiet;
    assert_eq!(old.send_im(new.local(), b"join", now), Sent::Sent(true));
    run(&[new, old], now, now + 3_000);
    assert_eq!(ims(new), [b"join".to_vec()]);
    assert!(old.env.failed.lock().unwrap().is_empty());
}

#[test]
fn a_joiner_reaches_a_restarted_host() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    first_message_reaches(&Side::new(test_engine!(with_prs), A), &j, 30_000);
}

#[test]
fn a_host_reaches_a_restarted_joiner() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    h.env.members.lock().unwrap().push(B);
    first_message_reaches(&Side::new(test_engine!(with_prs), B), &h, 30_000);
}

#[test]
fn a_quick_restart_recovers_once_quiet() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let h = Side::new(test_engine!(with_prs), A);
    let mut now = T0 + 5_000;
    while h.env.got_im.lock().unwrap().is_empty() {
        assert!(now < T0 + RECENT_AUTH_MS + 5_000, "never reached");
        let _ = j.send_im(A, b"info", now);
        run(&[&h, &j], now, now + 1_000);
        now += 1_000;
    }
}

#[test]
fn a_joiner_reaches_a_host_that_evicted_it() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    fill(&h, Kind::Query, QUERY_SESSIONS_MAX, T0 + 1_000);
    assert!(h.live(B).is_none() && j.live(A).is_some());
    first_message_reaches(&h, &j, 30_000);
}

#[test]
fn datagrams_reach_a_restarted_host() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let h = Side::new(test_engine!(with_prs), A);
    for k in 0..30 {
        let now = T0 + 30_000 + k * 100;
        let _ = j.send_dg(A, &[0x10; 40], now);
        settle(&[&h, &j], now, &all);
    }
    assert!(!h.env.got_dg.lock().unwrap().is_empty());
    assert_eq!(inits(&j), 1, "one handshake replaced it");
}

#[test]
fn a_resent_message_already_opened_is_dropped_quietly() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    first_message_reaches(&h, &j, 30_000);
    assert_eq!(inits(&j), 1);
    assert_eq!(
        *h.env.open_fail.lock().unwrap(),
        [OpenFail::Quiet(Quiet::default())]
    );
}

#[test]
fn a_stranger_cannot_start_a_handshake() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let _ = j.send_im(A, b"x", T0);
    let mut fake = j.env.take_out();
    if let Some(Packet::Im { data, .. }) = fake.first_mut() {
        let n = data.len();
        data[n - 17..].fill(0xA5);
    }
    let before = inits(&h);
    for s in 0..60 {
        let now = T0 + 30_000 + s * 1_000;
        h.receive(fake[0].clone(), now);
        h.flush(now);
        assert!(h.env.take_out().is_empty());
    }
    assert_eq!(inits(&h), before);
}

fn healthy_hour(h: &Side, j: &Side, gap: u64, answer_ms: Option<u64>, dg: bool) -> usize {
    established(h, j, T0);
    if dg {
        prove(h, j, T0);
    }
    let start = inits(h) + inits(j);
    let mut sent = Vec::new();
    let mut answers = 0;
    for (n, at) in (T0 + gap..T0 + 60 * MIN).step_by(gap as usize).enumerate() {
        let body = (n as u32).to_le_bytes().to_vec();
        if dg {
            let _ = j.send_dg(A, &[&[0x10; 20][..], &body].concat(), at);
        } else {
            assert_eq!(j.send_im(A, &body, at), Sent::Sent(true));
        }
        sent.push(body);
        let mut now = at;
        while now < at + gap.min(3_000) {
            if answer_ms == Some(now - at) {
                let _ = h.send_im(B, &(n as u32).to_le_bytes(), now);
                answers += 1;
            }
            settle(&[h, j], now, &all);
            assert!(h.live(B).is_some() && j.live(A).is_some());
            now += 100;
        }
    }
    if dg {
        let got = h.env.got_dg.lock().unwrap();
        assert_eq!(got.len(), sent.len(), "each datagram once");
    } else {
        assert_eq!(ims(h), sent, "each message once, in order");
    }
    assert_eq!(ims(j).len(), answers);
    quiet_failures(h);
    quiet_failures(j);
    inits(h) + inits(j) - start
}

macro_rules! healthy_hours {
    ($($name:ident: $gap:expr, $answer:expr, $dg:expr, $most:expr;)*) => {$(
        #[test]
        fn $name() {
            let [h, j] = sides!(A, B);
            let n = healthy_hour(&h, &j, $gap, $answer, $dg);
            assert!(n <= $most, "{n}");
        }
    )*};
}

healthy_hours! {
    hour_of_answered_messages: 1_000, Some(100), false, 0;
    hour_of_sparse_answered_messages: 15_000, Some(100), false, 0;
    hour_of_slowly_answered_messages: 15_000, Some(2_000), false, 63;
    hour_of_one_way_messages: 1_000, None, false, 63;
    hour_of_sparse_one_way_messages: 15_000, None, false, 63;
    hour_of_rare_one_way_messages: 90_000, None, false, 63;
    hour_of_one_way_datagrams: 100, None, true, 63;
    hour_of_sparse_one_way_datagrams: 15_000, None, true, 63;
}

#[test]
fn both_rekeying_after_a_long_load_converge() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    for k in 1..=5u64 {
        let now = T0 + k * 90_000;
        for t in [now, now + ANSWER_MS] {
            let _ = h.send_dg(B, &[0x10; 30], t);
            let _ = j.send_dg(A, &[0x10; 30], t);
            h.flush(t);
            j.flush(t);
            h.env.out.lock().unwrap().retain(|p| p.hs_kind().is_some());
            j.env.out.lock().unwrap().retain(|p| p.hs_kind().is_some());
        }
        let _ = h.send_im(B, &[k as u8, 1], now + ANSWER_MS + 10);
        let _ = j.send_im(A, &[k as u8, 2], now + ANSWER_MS + 10);
        run(&[&h, &j], now + ANSWER_MS + 10, now + 5_000);
        assert!(agreed(&h, &j), "one session, shared");
        assert_eq!(ims(&h), [vec![k as u8, 2]]);
        assert_eq!(ims(&j), [vec![k as u8, 1]]);
        assert!(!h.initiating(B) && !j.initiating(A));
    }
    quiet_failures(&h);
    quiet_failures(&j);
}

#[test]
fn a_failed_replacement_costs_nothing() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let old = j.live(A).unwrap().0;
    let mut want = Vec::new();
    for k in 0..90u8 {
        let now = T0 + 30_000 + u64::from(k) * 1_000;
        let _ = j.send_im(A, &[k], now);
        want.push(vec![k]);
        for t in (now..now + 1_000).step_by(100) {
            settle(&[&h, &j], t, &|p| p.hs_kind().is_none());
        }
    }
    assert_eq!(ims(&h), want);
    assert_eq!(j.live(A).unwrap().0, old);
    quiet_failures(&j);
    assert_eq!(j.env.told(Event::TimedOut), 0, "still connected");
    assert!((2..=10).contains(&inits(&j)), "{}", inits(&j));
}

#[test]
fn a_replacement_that_times_out_after_its_session_closed_is_told() {
    let run = |h: Side, j: Side, ours: bool| {
        established(&h, &j, T0);
        let sent = T0 + 2 * MIN;
        assert_eq!(j.send_dg(A, &[0x10; 30], sent), Sent::Sent(true));
        j.flush(sent);
        drop(j.env.take_out());
        let now = sent + SESSION_IDLE_MS - 1_000;
        if ours {
            assert_eq!(j.ensure(A, now), Ensure::Live);
        } else {
            h.flush(now);
            assert_eq!(h.ensure(B, now), Ensure::Started);
            round(&[&h, &j], now, &all);
        }
        assert_eq!(j.pending(), if ours { (1, 0) } else { (0, 1) });
        assert!(j.live(A).is_some());
        let mut t = now;
        while j.pending() != (0, 0) {
            t += 100;
            j.flush(t);
            drop(j.env.take_out());
            assert!(t < now + 2 * HS_TIMEOUT_MS, "never timed out");
        }
        assert!(j.live(A).is_none(), "the old session expired meanwhile");
        assert_eq!(j.env.told(Event::Expired), 1);
        assert_eq!(j.env.told(Event::TimedOut), 1);
        assert_eq!(*j.env.failed.lock().unwrap(), [(FailKind::NoAnswer, false)]);
    };
    let (h, j) = (test_engine!(with_prs), test_engine!(with_prs));
    run(Side::new(h, A), Side::new(j, B), true);
    let (h, j) = (test_engine!(with_prs), test_engine!(with_prs));
    run(Side::new(h, A), Side::new(j, B), false);
}

#[test]
fn a_replaced_member_session_stays_a_member() {
    let [h, j] = sides!(A, B);
    h.env.members.lock().unwrap().push(B);
    established(&h, &j, T0);
    run(&[&h, &j], T0, T0 + 3_000);
    assert_eq!(h.live(B).unwrap().2, Kind::Member);
    let old = h.live(B).unwrap().0;
    let _ = j.send_im(A, b"x", T0 + 30_000);
    run(&[&h, &j], T0 + 30_000, T0 + 32_000);
    let now = h.live(B).unwrap();
    assert!(now.0 != old && now.2 == Kind::Member);
}

#[test]
fn a_password_that_moved_on_neither_locks_out_nor_drops() {
    let [h, j] = sides!(A, B);
    h.password(b"one");
    j.password(b"one");
    established(&h, &j, T0);
    h.env.members.lock().unwrap().push(B);
    h.flush(T0);
    h.password(b"two");
    h.password(b"three");
    let mut want = 0;
    for at in (T0 + 1_000..T0 + 60 * MIN).step_by(5_000) {
        let _ = j.send_im(A, &at.to_le_bytes(), at);
        want += 1;
        run(&[&h, &j], at, at + 1_000);
    }
    assert_eq!(ims(&h).len(), want);
    for s in [&h, &j] {
        assert_eq!(s.env.told(Event::LocalLockout), 0);
        assert_eq!(refused(s, Refusal::LocalLockout), 0);
    }
    let n = inits(&j) + inits(&h);
    assert!(n <= 125, "{n}");
}

fn asks_until_back(h: &Side, j: &Side, down: u64) -> (u64, usize) {
    let (start, before) = (T0 + 30_000, inits(j));
    let up = start + down;
    let mut dead = 0;
    for now in (start..up + MIN).step_by(100) {
        if (now - start).is_multiple_of(5_000) {
            let _ = j.send_im(h.local(), b"info", now);
        }
        if now < up {
            drain_jobs(j.e);
            j.flush(now);
            j.env.take_out();
            dead = inits(j) - before;
        } else {
            settle(&[h, j], now, &all);
            if !ims(h).is_empty() {
                assert_eq!(j.env.told(Event::LocalLockout), 0);
                return (now - up, dead);
            }
        }
    }
    panic!("never reached after {down} ms");
}

#[test]
fn a_host_back_after_any_absence_is_reached_soon() {
    macro_rules! absences {
        ($($down:expr),*) => {$(
            let [late, j] = sides!(A, B);
            let (fresh, _) = asks_until_back(&late, &j, $down);
            let [h, j] = sides!(A, B);
            established(&h, &j, T0);
            let h = Side::new(test_engine!(with_prs), A);
            let (lost, dead) = asks_until_back(&h, &j, $down);
            assert!(fresh <= RECENT_AUTH_MS && lost <= RECENT_AUTH_MS + ANSWER_MS, "{lost} {fresh}");
            assert!(dead as u64 <= $down / RECENT_AUTH_MS + 1, "{dead}");
        )*};
    }
    absences!(12_000, 35_000, 62_000, 95_000, 300_000);
}

#[test]
fn a_restarted_hosts_new_password_locks_nobody_out() {
    let [h, j] = sides!(A, B);
    established(&h, &j, T0);
    let h = Side::new(test_engine!(with_prs), A);
    h.password(b"new");
    for at in (T0 + 30_000..T0 + 60 * MIN).step_by(5_000) {
        let _ = j.send_im(A, b"info", at);
        run(&[&h, &j], at, at + 5_000);
    }
    assert!(ims(&h).is_empty());
    assert!(j.env.told(Event::Rejected(RejectWhy::WrongPassword)) > 1);
    for s in [&h, &j] {
        assert_eq!(s.env.told(Event::LocalLockout), 0);
        assert_eq!(s.env.told(Event::Rejected(RejectWhy::LockedOut)), 0);
    }
    let n = inits(&j);
    assert!(n <= 125, "{n}");
}
