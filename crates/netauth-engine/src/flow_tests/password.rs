// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::session::Kind;

use crate::engine::Sent;
use crate::event::{Event, RejectWhy};
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0};

fn got(s: &Side) -> usize {
    s.env.got_im.lock().unwrap().len()
}

fn with_password(
    e: (
        &'static crate::engine::Engine,
        &'static crate::prs::PrsState,
    ),
    x: u64,
    pw: &[u8],
) -> Side {
    let s = Side::new(e, x);
    s.password(pw);
    s
}

#[test]
fn a_strangers_session_ends_with_the_password() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    established(&h, &x, T0);
    assert_eq!(h.live(B).unwrap().2, Kind::Query);
    h.password(b"secret");
    for s in 1..40u64 {
        let _ = x.send_im(A, b"join", T0 + s * 60_000);
        settle(&[&h, &x], T0 + s * 60_000, &all);
    }
    assert_eq!(got(&h), 0, "nothing opens without the password");
    assert!(h.live(B).is_none());
}

#[test]
fn the_new_password_opens_a_new_session() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    established(&h, &x, T0);
    h.password(b"secret");
    h.flush(T0 + 1_000);
    x.password(b"secret");
    x.flush(T0 + 1_000);
    let _ = x.send_im(A, b"join", T0 + 1_100);
    settle(&[&h, &x], T0 + 1_100, &all);
    assert_eq!(got(&h), 1);
    assert!(x.env.failed.lock().unwrap().is_empty());
}

#[test]
fn members_keep_their_session() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    established(&h, &x, T0);
    assert_eq!(h.live(B).unwrap().2, Kind::Query);
    let idx = h.live(B).unwrap().0;
    h.env.members.lock().unwrap().push(B);
    h.password(b"secret");
    h.flush(T0 + 100);
    assert_eq!(h.live(B).unwrap().0, idx);
    let _ = x.send_im(A, b"hello", T0 + 200);
    settle(&[&h, &x], T0 + 200, &all);
    assert_eq!(got(&h), 1);
}

#[test]
fn a_join_in_progress_keeps_its_session() {
    let j = Side::new(test_engine!(with_prs), A);
    let h = Side::new(test_engine!(with_prs), B);
    established(&j, &h, T0);
    let idx = j.live(B).unwrap().0;
    j.e.driver.try_lock().unwrap().mark_join_target(B);
    j.password(b"secret");
    j.flush(T0 + 100);
    assert_eq!(j.live(B).unwrap().0, idx);
}

#[test]
fn sessions_made_since_the_change_stay() {
    let h = with_password(test_engine!(with_prs), A, b"one");
    let x = with_password(test_engine!(with_prs), B, b"two");
    h.flush(T0);
    h.password(b"two");
    h.flush(T0 + 100);
    established(&h, &x, T0 + 200);
    let idx = h.live(B).unwrap().0;
    for k in 0..20 {
        h.flush(T0 + 1_000 + k * 1_000);
    }
    assert_eq!(h.live(B).unwrap().0, idx);
}

#[test]
fn a_handshake_in_flight_does_not_outlive_the_password() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    let _ = x.ensure(A, T0);
    settle(&[&h, &x], T0, &|p| p.hs_kind() != Some(CONFIRM));
    assert_eq!(h.pending(), (0, 1));
    h.password(b"secret");
    h.flush(T0 + 1_000);
    assert_eq!(h.pending(), (0, 0));
    assert!(h.env.failed.lock().unwrap().is_empty());
    settle(&[&h, &x], T0 + 1_000, &all);
    settle(&[&h, &x], T0 + 2_000, &all);
    assert!(h.live(B).is_none());
}

#[test]
fn a_message_waiting_on_a_handshake_goes_out_under_the_new_password() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    assert_eq!(h.send_im(B, b"hello", T0), Sent::Queued);
    settle(&[&h, &x], T0, &|p| p.hs_kind() != Some(INIT));
    assert_eq!(h.pending(), (1, 0));
    h.password(b"secret");
    x.password(b"secret");
    settle(&[&h, &x], T0 + 1_000, &all);
    assert_eq!(got(&x), 1);
    assert!(h.env.failed.lock().unwrap().is_empty());
}

fn left_after_a_change(h: &Side, b: &Side) {
    established(h, b, T0);
    h.env.members.lock().unwrap().push(B);
    h.flush(T0 + 1_000);
    h.password(b"secret");
    h.flush(T0 + 2_000);
    assert_eq!(h.live(B).unwrap().2, Kind::Member);
    h.env.members.lock().unwrap().clear();
}

fn flush_each_second(h: &Side, secs: core::ops::RangeInclusive<u64>) {
    for s in secs {
        h.flush(T0 + s * 1_000);
    }
}

#[test]
fn a_confirm_held_back_does_not_outlive_a_former_members_session() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    left_after_a_change(&h, &x);
    flush_each_second(&h, 3..=62);
    assert!(h.live(B).is_some());
    let y = Side::new(test_engine!(with_prs), B);
    let _ = y.ensure(A, T0 + 62_500);
    settle(&[&h, &y], T0 + 62_500, &|p| p.hs_kind() != Some(CONFIRM));
    assert_eq!(h.pending(), (0, 1));
    flush_each_second(&h, 63..=65);
    assert!(h.live(B).is_none());
    settle(&[&h, &y], T0 + 65_500, &all);
    assert!(h.live(B).is_none(), "the late confirm installs nothing");
    assert!(
        h.env
            .story_of(B)
            .contains(&Event::Rejected(RejectWhy::WrongPassword))
    );
    assert_eq!(h.pending(), (0, 0));
    for s in 66..200 {
        let _ = y.send_im(A, b"join", T0 + s * 1_000);
        settle(&[&h, &y], T0 + s * 1_000, &all);
    }
    assert_eq!(got(&h), 0);
}

#[test]
fn an_accept_held_back_does_not_outlive_a_former_members_session() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    left_after_a_change(&h, &x);
    flush_each_second(&h, 3..=62);
    bind(&h, &x, T0 + 62_000);
    hint(&h, B, T0 + 62_500);
    settle(&[&h, &x], T0 + 62_500, &|p| p.hs_kind() != Some(ACCEPT));
    assert_eq!(h.pending(), (1, 0));
    flush_each_second(&h, 63..=65);
    assert!(h.live(B).is_none());
    settle(&[&h, &x], T0 + 65_500, &all);
    assert!(h.live(B).is_none(), "the late accept installs nothing");
    assert_eq!(h.pending(), (0, 0));
}

#[test]
fn a_former_member_without_a_session_cannot_return_with_the_old_password() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    established(&h, &x, T0);
    h.env.members.lock().unwrap().push(B);
    flush_each_second(&h, 1..=605);
    assert!(h.live(B).is_none());
    let _ = h.prs.configure(Some(b"secret"), T0 + 605_500);
    flush_each_second(&h, 606..=610);
    h.env.members.lock().unwrap().clear();
    flush_each_second(&h, 611..=641);
    let y = Side::new(test_engine!(with_prs), B);
    for s in 642..700 {
        let _ = y.send_im(A, b"join", T0 + s * 1_000);
        settle(&[&h, &y], T0 + s * 1_000, &all);
        assert!(h.live(B).is_none());
    }
    assert_eq!(got(&h), 0);
}

#[test]
fn a_member_without_a_session_missed_at_the_change_keeps_its_password() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    established(&h, &x, T0);
    h.env.members.lock().unwrap().push(B);
    flush_each_second(&h, 1..=605);
    assert!(h.live(B).is_none());
    let _ = h.prs.configure(Some(b"secret"), T0 + 605_500);
    h.env.members.lock().unwrap().clear();
    h.flush(T0 + 606_000);
    h.env.members.lock().unwrap().push(B);
    h.flush(T0 + 607_000);
    let y = Side::new(test_engine!(with_prs), B);
    let _ = y.send_im(A, b"hello", T0 + 608_000);
    settle(&[&h, &y], T0 + 608_000, &all);
    assert_eq!(got(&h), 1);
}

#[test]
fn a_members_late_confirm_still_installs() {
    let h = Side::new(test_engine!(with_prs), A);
    let x = Side::new(test_engine!(with_prs), B);
    left_after_a_change(&h, &x);
    h.env.members.lock().unwrap().push(B);
    let y = Side::new(test_engine!(with_prs), B);
    let _ = y.ensure(A, T0 + 62_500);
    settle(&[&h, &y], T0 + 62_500, &|p| p.hs_kind() != Some(CONFIRM));
    let old = h.live(B).unwrap().0;
    settle(&[&h, &y], T0 + 65_500, &all);
    assert_ne!(h.live(B).unwrap().0, old);
    let _ = y.send_im(A, b"hello", T0 + 65_600);
    settle(&[&h, &y], T0 + 65_600, &all);
    assert_eq!(got(&h), 1);
}
