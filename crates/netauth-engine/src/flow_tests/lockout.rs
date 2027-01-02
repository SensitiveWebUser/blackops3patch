// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;

use netauth::handshake::{HsMsg, RejectReason};
use netauth::limits::{HS_PENDING_INIT, HS_TIMEOUT_MS};

use crate::class::PeerAuthClass;
use crate::driver::{Ensure, FailKind};
use crate::engine::Sent;
use crate::event::{Event, RejectWhy};
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};

#[test]
fn rate_limited_init_fires_and_locked_out_peer_gets_busy() {
    let [a, b] = sides!(A, B);
    a.password(b"right");
    b.password(b"wrong");
    for i in 0..FAILS {
        let now = T0 + i * 1500;
        assert_eq!(a.ensure(B, now), Ensure::Started);
        settle(&[&a, &b], now, &all);
    }
    assert_eq!(fired(&b, PeerAuthClass::HandshakeConfirm), FAILS as usize);
    let after = T0 + FAILS * 1500;
    assert_eq!(a.ensure(B, after), Ensure::Refused(Refusal::LocalLockout));
    a.password_at(b"wrong", after);
    assert_eq!(a.ensure(B, after), Ensure::Started);
    let busy = Mutex::new(0);
    settle(&[&a, &b], after, &|p| {
        *busy.lock().unwrap() += usize::from(busy_reject(p));
        true
    });
    assert_eq!(*busy.lock().unwrap(), 1);
    assert!(fired(&b, PeerAuthClass::HandshakeRate) > 0);
    assert_eq!(
        a.env.failed.lock().unwrap().last(),
        Some(&(FailKind::Rejected(RejectReason::Busy), false))
    );
    assert_eq!(
        a.env.story_of(B).last(),
        Some(&Event::Rejected(RejectWhy::PeerBusy))
    );
}

fn guess_without_accept(a: &Side, h: &Side, t: u64, via_hint: bool, reject: Option<RejectReason>) {
    if via_hint {
        hint(a, h.local(), t);
    } else {
        assert_eq!(a.ensure(h.local(), t), Ensure::Started);
    }
    assert!(a.initiating(h.local()));
    let confirm = Mutex::new(None);
    settle(&[a, h], t, &|p| {
        if p.hs_kind() == Some(CONFIRM) {
            let Packet::Im { data, .. } = p else { panic!() };
            *confirm.lock().unwrap() = Some(HsMsg::decode(data).unwrap());
        }
        to_of(p) as u32 != a.local() as u32 || p.hs_kind() != Some(ACCEPT)
    });
    let Some(HsMsg::Confirm { idx_i, idx_r, .. }) = confirm.into_inner().unwrap() else {
        panic!("no Confirm went out")
    };
    match reject {
        Some(reason) => {
            let m = HsMsg::Reject {
                idx_i,
                idx_r,
                reason,
            };
            let mut buf = [0u8; netauth::limits::HS_MAX];
            let n = m.encode(&mut buf);
            a.e.on_handshake(a.local(), h.local(), &buf[..n], t + 1, &a.env)
                .unwrap();
        }
        None => a.flush(t + HS_TIMEOUT_MS),
    }
    assert!(!a.initiating(h.local()));
    a.env.take_out();
}

const FAILS: u64 = netauth::limits::CONFIRM_FAILS as u64;

const ATTEMPT_GAP: u64 = HS_TIMEOUT_MS + 1;
const _: () = assert!((FAILS - 1) * ATTEMPT_GAP < netauth::limits::CONFIRM_FAIL_PERIOD_MS);

#[test]
fn silent_host_after_confirm_is_blocked() {
    let [a, h] = sides!(A, B);
    for k in 0..FAILS {
        guess_without_accept(&a, &h, T0 + k * ATTEMPT_GAP, false, None);
    }
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::NoAnswer, false); FAILS as usize]
    );
    assert_eq!(
        a.ensure(B, T0 + FAILS * ATTEMPT_GAP),
        Ensure::Refused(Refusal::LocalLockout)
    );
    let last = T0 + (FAILS - 1) * ATTEMPT_GAP;
    assert_eq!(
        a.ensure(B, last + netauth::limits::LOCKOUT_MS),
        Ensure::Refused(Refusal::LocalLockout)
    );
    assert_eq!(
        a.ensure(B, last + netauth::limits::LOCKOUT_MS + 1),
        Ensure::Started
    );
}

#[test]
fn busy_reject_after_confirm_is_blocked() {
    let [a, h] = sides!(A, B);
    for k in 0..FAILS {
        guess_without_accept(
            &a,
            &h,
            T0 + k * ATTEMPT_GAP,
            false,
            Some(RejectReason::Busy),
        );
    }
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::Rejected(RejectReason::Busy), false); FAILS as usize]
    );
    assert_eq!(
        a.ensure(B, T0 + FAILS * ATTEMPT_GAP),
        Ensure::Refused(Refusal::LocalLockout)
    );
}

#[test]
fn hint_started_handshakes_count_toward_the_block() {
    let [a, h] = sides!(A, B);
    established(&a, &h, T0);
    prove(&a, &h, T0);
    let later = T0 + 20_000;
    for k in 0..FAILS {
        guess_without_accept(&a, &h, later + k * ATTEMPT_GAP, true, None);
    }
    let starts = a.env.started(true);
    hint(&a, B, later + FAILS * ATTEMPT_GAP);
    assert!(!a.initiating(B));
    assert_eq!(a.env.started(true), starts);
}

#[test]
fn successful_handshake_clears_the_guess_count() {
    let [a, h] = sides!(A, B);
    let gap = 1500;
    for k in 0..FAILS - 1 {
        guess_without_accept(&a, &h, T0 + k * gap, false, Some(RejectReason::Busy));
    }
    let t = T0 + FAILS * gap;
    established(&a, &h, t);
    prove(&a, &h, t);
    let t = t + 11_000;
    assert!(t + ATTEMPT_GAP - T0 < netauth::limits::CONFIRM_FAIL_PERIOD_MS);
    guess_without_accept(&a, &h, t, true, None);
    hint(&a, B, t + ATTEMPT_GAP);
    assert!(a.initiating(B));
}

#[test]
fn local_lockout_is_reported() {
    let [a, h] = sides!(A, B);
    a.e.mark_join_target(B);
    for k in 0..FAILS {
        guess_without_accept(&a, &h, T0 + k * ATTEMPT_GAP, false, None);
    }
    a.env.failed.lock().unwrap().clear();
    a.env.refusals.lock().unwrap().clear();
    a.e.mark_join_target(B);
    assert_eq!(
        a.ensure(B, T0 + FAILS * ATTEMPT_GAP),
        Ensure::Refused(Refusal::LocalLockout)
    );
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::TooManyAttempts, true)]
    );
    assert!(refused(&a, Refusal::LocalLockout) > 0);
    assert_eq!(refused(&a, Refusal::LocalBusy), 0);
}

#[test]
fn a_refused_send_is_counted_once() {
    let once = |a: &Side, to: u64, t: u64, why: Refusal| {
        for im in [true, false] {
            a.env.refusals.lock().unwrap().clear();
            let sent = if im {
                a.send_im(to, b"x", t)
            } else {
                a.send_dg(to, &[0x10, 1], t)
            };
            assert_eq!(sent, Sent::Refused(why));
            assert_eq!(*a.env.refusals.lock().unwrap(), [why], "im: {im}");
        }
    };
    let [a, h, full] = sides!(A, B, A);
    for k in 0..FAILS {
        guess_without_accept(&a, &h, T0 + k * ATTEMPT_GAP, false, None);
    }
    once(&a, B, T0 + FAILS * ATTEMPT_GAP, Refusal::LocalLockout);
    once(&a, 0, T0 + FAILS * ATTEMPT_GAP, Refusal::LocalBusy);
    for peer in 0..HS_PENDING_INIT as u64 {
        assert_eq!(full.ensure(B + 1 + peer, T0), Ensure::Started);
    }
    once(&full, B, T0, Refusal::LocalBusy);
}

#[test]
fn malformed_reply_is_not_a_guess() {
    let a = Side::new(test_engine!(with_prs), A);
    for k in 0..FAILS + 2 {
        let t = T0 + k * 1500;
        assert_eq!(a.ensure(B, t), Ensure::Started, "attempt {k}");
        drain_jobs(a.e);
        a.flush(t);
        let (_, data) = only_im(&a);
        let Ok(HsMsg::Init { idx_i, .. }) = HsMsg::decode(&data) else {
            panic!()
        };
        let m = HsMsg::Reply {
            idx_i,
            idx_r: 9,
            yb: netauth::cpace::Public([0xFF; 32]),
        };
        let mut buf = [0u8; netauth::limits::HS_MAX];
        let n = m.encode(&mut buf);
        a.e.on_handshake(A, B, &buf[..n], t, &a.env).unwrap();
        drain_jobs(a.e);
        a.flush(t);
        assert!(!a.initiating(B));
    }
}

#[test]
fn deferred_ensure_refused_drops_the_queue_instead_of_stalling() {
    let [a, h] = sides!(A, B);
    let n = netauth::limits::RATE_INIT_PER_PEER as u64;
    for k in 0..n {
        guess_without_accept(&a, &h, T0 + k * 10, false, Some(RejectReason::Busy));
    }
    a.env.failed.lock().unwrap().clear();
    let t1 = T0 + n * 10;
    let e = a.e;
    let held = hold(move || e.driver.lock_for_test());
    assert_eq!(a.send_dg(B, &[0x10, 1], t1), Sent::Queued);
    drop(held);
    a.flush(t1);
    assert!(!a.initiating(B));
    assert!(!a.e.dgq.try_lock().unwrap().has_peer(B));
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::LocalBusy, false)]
    );
    assert_eq!(
        a.env.story_of(B).last(),
        Some(&Event::Rejected(RejectWhy::LocalLimit))
    );
    let mut started = None;
    for i in 1..=60u64 {
        let now = t1 + i * 500;
        let r = a.send_dg(B, &[0x10, 1], now);
        a.flush(now);
        if a.initiating(B) {
            started = Some(now);
            break;
        }
        assert_eq!(r, Sent::Refused(Refusal::LocalBusy), "at {now}");
    }
    assert!(started.is_some(), "no handshake started within 30 s");
}

#[test]
fn busy_host_holds_the_joiner_at_the_first_lockout() {
    let [a, h] = sides!(A, B);
    let gap = 1500;
    let mut t = T0;
    for _ in 0..3 {
        for k in 0..FAILS {
            guess_without_accept(&a, &h, t + k * gap, false, Some(RejectReason::Busy));
        }
        let last = t + (FAILS - 1) * gap;
        assert_eq!(
            a.ensure(B, last + netauth::limits::LOCKOUT_MS),
            Ensure::Refused(Refusal::LocalLockout)
        );
        t = last + netauth::limits::LOCKOUT_MS + 1;
        assert_eq!(a.ensure(B, t), Ensure::Started);
        drain_jobs(a.e);
        a.flush(t);
        a.flush(t + HS_TIMEOUT_MS);
        a.env.take_out();
        t += HS_TIMEOUT_MS + 1;
    }
}
