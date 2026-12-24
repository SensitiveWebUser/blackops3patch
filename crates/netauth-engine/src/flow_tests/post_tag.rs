// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;

use netauth::addrbook::Source;
use netauth::limits::OLD_SESSION_GRACE_MS;
use netauth::session::{Class, SessionState};
use netauth::trailer::Trailer;

use crate::class::PeerAuthClass;
use crate::engine::{Inbound, OpenFail, Reply, Sent, Tally};
use crate::event::Nick;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0};

const C: u64 = 0x0110_0001_0000_0003;

fn sealed_dg(from: &Side, to: u64, payload: &[u8], now: u64) -> Vec<u8> {
    assert_eq!(from.send_dg(to, payload, now), Sent::Sent(true));
    match from.env.take_out().pop() {
        Some(Packet::Dg { data, .. }) => data,
        other => panic!("{other:?}"),
    }
}

fn sealed_im(from: &Side, to: u64, data: &[u8], now: u64) -> (u8, Vec<u8>) {
    assert_eq!(from.send_im(to, data, now), Sent::Sent(true));
    match from.env.take_out().pop() {
        Some(Packet::Im { im_type, data, .. }) => (im_type, data),
        other => panic!("{other:?}"),
    }
}

#[test]
fn source_claimed_during_the_tag_check_drops_after_the_mac() {
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    established(&a, &b, T0);
    bind(&a, &b, T0);
    let payload = [0x10, 7, 7, 7];
    let sealed = sealed_dg(&b, A, &payload, T0);
    let e = a.e;
    let from = adr_key(B);
    let claim = |_: u64, _: &[u8]| {
        e.addr
            .try_lock()
            .unwrap()
            .learn(from, C, Source::GameTable, T0);
        true
    };
    let dropped = Tally::default();
    let mut wire = sealed.clone();
    assert_eq!(
        e.open_datagram_counted(
            A,
            Inbound::live(&from, Reply::to(&from), None),
            &mut wire,
            T0,
            &a.env,
            &claim,
            &dropped
        ),
        Err(OpenFail::Fire(PeerAuthClass::DatagramIdentity))
    );
    assert_eq!(dropped.macs.get(), 1, "decided after the tag");
    assert_ne!(
        dropped.who.get(),
        Nick::UNKNOWN,
        "past the tag it is the peer's drop"
    );
    assert_eq!(
        e.addr.try_lock().unwrap().owner(&from).xuid(),
        Some(C),
        "the claim is kept"
    );

    e.addr.try_lock().unwrap().forget(C);
    assert!(e.addr.try_lock().unwrap().learn_verified(from, B, T0));
    let opened = Tally::default();
    let mut wire = sealed;
    let n = e
        .open_datagram_counted(
            A,
            Inbound::live(&from, Reply::to(&from), None),
            &mut wire,
            T0,
            &a.env,
            &|_, _| true,
            &opened,
        )
        .unwrap();
    assert_eq!(&wire[..n], &payload);
    assert_eq!(opened.who.get(), dropped.who.get());
    assert_eq!(e.addr.try_lock().unwrap().owner(&from).xuid(), Some(B));
}

#[test]
fn retired_session_traffic_past_the_grace_drops_after_the_tag() {
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    established(&a, &b, T0);
    bind(&a, &b, T0);
    let (old_idx, ..) = a.live(B).unwrap();
    let in_grace = sealed_dg(&b, A, &[0x10, 1], T0);
    let late = sealed_dg(&b, A, &[0x10, 2], T0);
    let (im_type, im_in_grace) = sealed_im(&b, A, b"in grace", T0);
    let (_, im_late) = sealed_im(&b, A, b"late", T0);

    let restart = T0 + 100;
    let b2 = Side::new(test_engine!(with_prs), B);
    assert_eq!(b2.ensure(A, restart), crate::driver::Ensure::Started);
    settle(&[&a, &b2], restart, &all);
    let until = restart + OLD_SESSION_GRACE_MS;
    assert_ne!(a.live(B).unwrap().0, old_idx);
    assert_eq!(
        a.state_of(old_idx),
        Some(SessionState::Retiring { until_ms: until })
    );
    let from = adr_key(B);

    let mut wire = in_grace;
    let n =
        a.e.open_datagram(A, &from, None, &mut wire, until, &a.env, &|_, _| true)
            .unwrap();
    assert_eq!(&wire[..n], &[0x10, 1]);
    let who = Cell::new(Nick::UNKNOWN);
    let n =
        a.e.open_im_from(B, im_type, &im_in_grace, until, &a.env, &who)
            .unwrap();
    assert_eq!(&im_in_grace[..n], b"in grace");

    let tally = Tally::default();
    let mut wire = late.clone();
    assert_eq!(
        a.e.open_datagram_counted(
            A,
            Inbound::live(&from, Reply::to(&from), None),
            &mut wire,
            until + 1,
            &a.env,
            &|_, _| true,
            &tally
        ),
        Err(OpenFail::Fire(PeerAuthClass::DatagramReplay))
    );
    assert_eq!(
        tally.macs.get(),
        1,
        "a fresh counter passes the keyless look"
    );
    assert_ne!(tally.who.get(), Nick::UNKNOWN);
    let who = Cell::new(Nick::UNKNOWN);
    assert_eq!(
        a.e.open_im_from(B, im_type, &im_late, until + 1, &a.env, &who),
        Err(OpenFail::Fire(PeerAuthClass::ImReplay))
    );
    assert_ne!(who.get(), Nick::UNKNOWN);

    {
        let t = a.e.sessions.try_read().unwrap();
        let (_, s) = t.by_index(old_idx).unwrap();
        for (class, sealed) in [(Class::Datagram, &late), (Class::Instant, &im_late)] {
            let tr = Trailer::from_tail(sealed).unwrap().0;
            assert!(s.replay_ok(class, tr.value()));
        }
    }
    assert_eq!(
        a.state_of(old_idx),
        Some(SessionState::Retiring { until_ms: until })
    );
    assert!(a.env.got_dg.lock().unwrap().is_empty());
    assert!(a.env.got_im.lock().unwrap().is_empty());
}

#[test]
fn held_replay_whose_source_was_forgotten_during_the_tag_is_stale() {
    use crate::engine::Quiet;
    use crate::refusal::Refusal;
    let a = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    established(&a, &b, T0);
    bind(&a, &b, T0);
    let payload = [0x10, 9, 9];
    let sealed = sealed_dg(&b, A, &payload, T0);
    let e = a.e;
    let from = adr_key(B);
    let forget = |_: u64, _: &[u8]| {
        e.addr.try_lock().unwrap().forget(B);
        true
    };
    let replay = Inbound {
        replay: true,
        ..Inbound::live(&from, Reply::to(&from), None)
    };
    let tally = Tally::default();
    let mut wire = sealed.clone();
    assert_eq!(
        e.open_datagram_counted(A, replay, &mut wire, T0, &a.env, &forget, &tally),
        Err(OpenFail::Quiet(Quiet::refused(Refusal::HeldStale)))
    );
    assert_eq!(tally.macs.get(), 1, "decided after the tag");
    assert_ne!(tally.who.get(), Nick::UNKNOWN);
    assert!(!e.holding());
    a.flush(T0);
    assert!(a.env.take_out().is_empty(), "a replay is never challenged");
    assert!(e.addr.try_lock().unwrap().learn_verified(from, B, T0));
    let mut wire = sealed;
    let n = e
        .open_datagram_counted(
            A,
            replay,
            &mut wire,
            T0,
            &a.env,
            &|_, _| true,
            &Tally::default(),
        )
        .unwrap();
    assert_eq!(&wire[..n], &payload);
}
