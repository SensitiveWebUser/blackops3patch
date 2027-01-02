// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use netauth::addrbook::Source;
use netauth::limits::{HOLD_ANSWER_MS, HOLD_MS, HOLD_PER_PEER, PATH_GAP_MS, WINDOW};

use crate::class::PeerAuthClass;
use crate::engine::{Engine, OpenFail, Sent};
use crate::locks::LockId;
use crate::refusal::Refusal;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, Step, T0, meanwhile};

const H: u64 = A;
const J: u64 = B;
const X: u64 = 0x0110_0001_0000_0013;

fn wire_of(p: Packet) -> Vec<u8> {
    match p {
        Packet::Dg { data, .. } => data,
        Packet::Im { .. } => unreachable!(),
    }
}

fn got(s: &Side) -> Vec<Vec<u8>> {
    s.env.got_dg.lock().unwrap().clone()
}

fn held(s: &Side) -> usize {
    s.e.hold.try_lock().unwrap().len()
}

fn sealed(j: &Side, payload: &[u8], now: u64) -> Packet {
    game_dg(j, H, payload, now)
}

fn pair(h: &Side, j: &Side) {
    established(j, h, T0);
    bind(j, h, T0);
}

fn step(h: &Side, j: &Side, t: &mut u64) {
    *t += 50;
    h.replay_held(*t);
    round(&[h, j], *t, &all);
}

/// Goes on until nothing is held: handed back or expired.
fn drain(h: &Side, j: &Side, mut t: u64) {
    while held(h) > 0 {
        step(h, j, &mut t);
    }
}

/// Goes on until `h` has opened `n` datagrams, and returns when that was.
fn until_got(h: &Side, j: &Side, n: usize, mut t: u64) -> u64 {
    while got(h).len() < n {
        assert!(t + 50 < T0 + HOLD_MS, "J's address was never proven");
        step(h, j, &mut t);
    }
    t
}

#[test]
fn only_the_address_it_came_from_releases_it() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    h.receive(via(sealed(&j, &[0x10, 1], T0), X), T0);
    assert_eq!(held(&h), 1);
    prove(&j, &h, T0 + PATH_GAP_MS);
    assert!(got(&h).is_empty(), "nothing but the proving datagram");
    assert_eq!(held(&h), 1);
    h.replay_held(T0 + HOLD_MS);
    assert_eq!((held(&h), refused(&h, Refusal::HeldExpired)), (0, 1));
    assert!(got(&h).is_empty());
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn a_relayed_copy_is_never_handed_back_as_the_peers() {
    let [h, j] = sides!(H, J);
    pair(&h, &j);
    let d = sealed(&j, &[0x10, 7], T0 + 1);
    h.receive(via(d.clone(), X), T0 + 1);
    h.receive(d, T0 + 1);
    assert_eq!(got(&h), [vec![0x10, 7]]);
    assert_eq!(held(&h), 1);
    for _ in 0..3 {
        h.flush(T0 + 2);
        j.receive_via(X, h.env.take_out().into_iter().filter(is_ctl), T0 + 2);
        j.flush(T0 + 2);
        h.receive_via(X, j.env.take_out().into_iter().filter(is_ctl), T0 + 2);
    }
    assert_ne!(owner(&h, X).xuid(), Some(J));
    assert!(refused(&h, Refusal::PathInUse) > 0);
    assert_eq!(got(&h).len(), 1);
    learn(&h, X, J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(held(&h), 0);
    assert_eq!(refused(&h, Refusal::HeldStale), 1);
    assert_eq!(got(&h).len(), 1);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn held_datagrams_meet_the_replay_window_when_handed_back() {
    let [h, j] = sides!(H, J);
    pair(&h, &j);
    let old = sealed(&j, &[0x10, 1], T0 + 1);
    h.receive(via(old, X), T0 + 1);
    h.receive(sealed(&j, &[0x10, 2], T0 + 2), T0 + 2);
    learn(&h, X, J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(got(&h), [vec![0x10, 2], vec![0x10, 1]]);
    let [h, j] = sides!(H, J);
    pair(&h, &j);
    let old = sealed(&j, &[0x10, 1], T0 + 1);
    h.receive(via(old, X), T0 + 1);
    j.e.sessions
        .try_read()
        .unwrap()
        .live_for(H)
        .unwrap()
        .1
        .set_counters_for_test(WINDOW + 10);
    h.receive(sealed(&j, &[0x10, 2], T0 + 2), T0 + 2);
    learn(&h, X, J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(got(&h), [vec![0x10, 2]]);
    assert_eq!(refused(&h, Refusal::HeldStale), 1);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn a_forged_datagram_is_never_held() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    h.receive(sealed(&j, &[0x10, 1], T0), T0);
    assert_eq!(held(&h), 1);
    let Packet::Dg {
        from,
        adr,
        mut data,
    } = sealed(&j, &[0x10, 2, 3, 4], T0 + 1)
    else {
        unreachable!()
    };
    data[2] ^= 0x55;
    h.receive(Packet::Dg { from, adr, data }, T0 + 1);
    assert_eq!(held(&h), 1);
    assert_eq!(
        *h.env.open_fail.lock().unwrap(),
        [OpenFail::Fire(PeerAuthClass::DatagramTag)]
    );
    settle(&[&h, &j], T0 + 2, &all);
    assert_eq!(got(&h), [vec![0x10, 1]]);
}

#[test]
fn a_full_share_keeps_the_first_and_counts_the_rest() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let n = HOLD_PER_PEER as u8 + 2;
    for i in 0..n {
        h.receive(sealed(&j, &[0x10, i], T0), T0);
    }
    assert_eq!(held(&h), HOLD_PER_PEER);
    assert_eq!(refused(&h, Refusal::PathUnverified), usize::from(n));
    assert_eq!(refused(&h, Refusal::HeldFull), 0);
    let t = T0 + PATH_GAP_MS;
    let Packet::Dg { mut data, .. } = sealed(&j, &[0x10, n], t) else {
        unreachable!()
    };
    let r = h.open_dg(&adr_key(J), &mut data, t);
    assert!(matches!(r, Err(OpenFail::Quiet(_))));
    assert_eq!(refused(&h, Refusal::HeldFull), 1);
    settle(&[&h, &j], t, &all);
    let want: Vec<Vec<u8>> = (0..HOLD_PER_PEER as u8).map(|i| vec![0x10, i]).collect();
    assert_eq!(got(&h), want);
    assert_eq!(held(&h), 0);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

/// Lets `skip` tries of the hold lock pass, then makes one meet it busy.
fn hold_busy_once(e: &'static Engine, skip: usize) {
    meanwhile(Step::Try(LockId::Hold), move || {
        if skip > 0 {
            return hold_busy_once(e, skip - 1);
        }
        let other = hold(|| e.hold.lock_for_test());
        meanwhile(Step::Try(LockId::Hold), move || drop(other));
    });
}

#[test]
fn a_hold_busy_for_a_moment_still_takes_what_arrives() {
    let run = |[h, j]: [Side; 2], skip| {
        established(&j, &h, T0);
        h.receive(sealed(&j, &[0x10, 1], T0), T0);
        assert_eq!(held(&h), 1);
        let second = sealed(&j, &[0x10, 2], T0 + 1);
        hold_busy_once(h.e, skip);
        h.open_dg(&adr_key(J), &mut wire_of(second), T0 + 1)
            .unwrap_err();
        assert_eq!(held(&h), 2, "after {skip} tries");
        assert_eq!(refused(&h, Refusal::LockBusy), 0);
    };
    run(sides!(H, J), 0);
    run(sides!(H, J), 1);
    run(sides!(H, J), 2);
}

#[test]
fn a_hold_busy_for_a_moment_still_knows_a_copy() {
    use crate::adr::raw_of;
    use crate::engine::{Arrival, Inbound, Reply, Tally};
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let first = sealed(&j, &[0x10, 1], T0);
    h.receive(first.clone(), T0);
    let (from, tally) = (adr_key(X), Tally::default());
    let arrival = Arrival::bare(raw_of(&from), 0);
    let inb = Inbound {
        arrival: Some(&arrival),
        ..Inbound::live(&from, Reply::to(&from), None)
    };
    hold_busy_once(h.e, 0);
    let t = T0 + PATH_GAP_MS;
    let r =
        h.e.open_datagram_counted(H, inb, &mut wire_of(first), t, &h.env, &|_, _| true, &tally);
    assert!(matches!(r, Err(OpenFail::Quiet(_))));
    assert_eq!((tally.macs.get(), held(&h)), (0, 1));
}

#[test]
fn a_hold_busy_all_along_refuses_what_arrives() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    h.receive(sealed(&j, &[0x10, 1], T0), T0);
    let at = [(T0 + 1, false), (T0 + PATH_GAP_MS, true)];
    let late = at.map(|(t, due)| (wire_of(sealed(&j, &[0x10, 2], t)), t, due));
    let before = refused(&h, Refusal::PathUnverified);
    let e = h.e;
    let other = hold(|| e.hold.lock_for_test());
    for (i, (mut wire, t, due)) in late.into_iter().enumerate() {
        h.open_dg(&adr_key(J), &mut wire, t).unwrap_err();
        assert_eq!(refused(&h, Refusal::PathUnverified), before + i + 1);
        assert_eq!(refused(&h, Refusal::LockBusy), usize::from(due));
    }
    drop(other);
    assert_eq!(held(&h), 1);
}

#[test]
fn an_address_proven_too_late_gets_nothing_back() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let lose = |now| {
        h.flush(now);
        drop(h.env.take_out());
    };
    h.receive(sealed(&j, &[0x10, 1], T0), T0);
    lose(T0);
    h.replay_held(T0 + HOLD_MS - 1);
    lose(T0 + HOLD_MS - 1);
    assert_eq!(held(&h), 1);
    h.replay_held(T0 + HOLD_MS);
    assert_eq!((held(&h), refused(&h, Refusal::HeldExpired)), (0, 1));
    prove(&j, &h, T0 + HOLD_MS + PATH_GAP_MS);
    assert!(got(&h).is_empty());
}

#[test]
fn the_hold_challenges_again_without_new_traffic() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    h.receive(sealed(&j, &[0x10, 1], T0), T0);
    h.flush(T0);
    let first: Vec<Packet> = h.env.take_out().into_iter().filter(is_ctl).collect();
    assert_eq!(first.len(), 1);
    h.replay_held(T0 + 100);
    h.flush(T0 + 100);
    assert!(h.env.take_out().is_empty());
    let t = T0 + PATH_GAP_MS;
    h.replay_held(t);
    h.flush(t);
    let again: Vec<Packet> = h.env.take_out();
    assert_eq!(again.len(), 1);
    assert!(is_ctl(&again[0]));
    j.receive_all(again, t);
    settle(&[&h, &j], t, &all);
    assert_eq!(got(&h), [vec![0x10, 1]]);
}

fn full_share_amid_spoofed_copies(h: &Side, j: &Side) -> Vec<Vec<u8>> {
    let want: Vec<Vec<u8>> = (0..HOLD_PER_PEER as u8).map(|i| vec![0x10, i]).collect();
    for body in &want {
        let d = sealed(j, body, T0);
        for x in [X, X + 1, X + 2] {
            h.receive(via(d.clone(), x), T0);
        }
        h.receive(d.clone(), T0);
        h.receive(via(d, X + 3), T0);
    }
    assert_eq!(held(h), HOLD_PER_PEER, "each datagram once");
    want
}

#[test]
fn more_spoofed_copies_than_sources_kept_still_let_the_real_one_through() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let d = sealed(&j, &[0x10, 1], T0);
    for x in 0..2 * netauth::limits::HOLD_SOURCES as u64 {
        h.receive(via(d.clone(), X + x), T0);
    }
    h.receive(d, T0);
    assert_eq!(held(&h), 1);
    let t = until_got(&h, &j, 1, T0);
    assert!(t < T0 + 3000, "{t}");
    assert_eq!(got(&h), [vec![0x10, 1]]);
    assert!(knows_adr(&h, J));
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn a_spoofed_flood_from_unproven_sources_costs_a_bounded_number_of_macs() {
    use netauth::addrbook::AdrKey;

    use crate::adr::raw_of;
    use crate::engine::{Arrival, Inbound, Reply, Tally};
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let tally = Tally::default();
    let open = |from: AdrKey, wire: &[u8], now: u64| {
        let arrival = Arrival::bare(raw_of(&from), 0);
        let inb = Inbound {
            from: &from,
            reply: Reply::to(&from),
            game_owner: None,
            arrival: Some(&arrival),
            replay: false,
        };
        let mut w = wire.to_vec();
        let _ =
            h.e.open_datagram_counted(H, inb, &mut w, now, &h.env, &|_, _| true, &tally);
    };
    let first = wire_of(sealed(&j, &[0x10, 1], T0));
    let next = wire_of(sealed(&j, &[0x10, 2], T0));
    open(adr_key(X), &first, T0);
    assert_eq!(tally.macs.get(), 1);
    let mut t = T0;
    for i in 0..1200u64 {
        t = T0 + i;
        open(adr_key(X + 1 + i), &first, t);
        let mut forged = next.clone();
        forged[1] ^= (i as u8) | 1;
        open(adr_key(X + 5000 + i), &forged, t);
    }
    assert!(
        t >= T0 + 4 * PATH_GAP_MS,
        "the flood spans several challenge gaps"
    );
    let gaps = (t - T0) / PATH_GAP_MS + 1;
    assert!(
        tally.macs.get() <= 1 + gaps as u32,
        "{} MACs",
        tally.macs.get()
    );
    assert_eq!(held(&h), 1);
    let t = t + HOLD_ANSWER_MS;
    let before = tally.macs.get();
    open(adr_key(J), &first, t);
    assert_eq!(tally.macs.get(), before, "a copy costs no MAC");
    until_got(&h, &j, 1, t);
    assert_eq!(got(&h), [vec![0x10, 1]]);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn forgeries_from_a_challenged_address_do_not_cost_its_real_datagram() {
    let [h, j] = sides!(H, J);
    established(&j, &h, T0);
    let from = adr_key(J);
    let open = |wire: &[u8], now: u64| {
        let mut w = wire.to_vec();
        let _ = h.open_dg(&from, &mut w, now);
    };
    let first = wire_of(sealed(&j, &[0x10, 1], T0));
    let next = wire_of(sealed(&j, &[0x10, 2], T0));
    open(&first, T0);
    assert_eq!(held(&h), 1);
    h.flush(T0);
    drop(h.env.take_out());
    for i in 0..200u64 {
        let mut forged = next.clone();
        forged[1] ^= (i as u8) | 1;
        open(&forged, T0 + 1 + i);
    }
    assert_eq!(held(&h), 1, "forgeries hold nothing");
    open(&next, T0 + 201);
    assert_eq!(held(&h), 2, "the real datagram is still held");
    until_got(&h, &j, 2, T0 + 201);
    assert_eq!(got(&h), [vec![0x10, 1], vec![0x10, 2]]);
}

fn seeded_pair(seed: u64) -> (Side, Side) {
    use crate::prs::PrsState;

    let fresh = || -> (&'static Engine, &'static PrsState) {
        let prs: &'static PrsState = Box::leak(Box::new(PrsState::new()));
        (Box::leak(Box::new(Engine::new(prs))), prs)
    };
    let h = Side::new(fresh(), H);
    let j = Side::new(fresh(), J);
    h.env.rng.store(seed << 32, Ordering::Relaxed);
    established(&j, &h, T0);
    (h, j)
}

fn lost_of_24(run: impl Fn(u64) -> bool + Send + 'static) -> usize {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || (0..24).filter(|&s| !run(s)).count())
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn spoofed_copies_cost_the_real_source_some_datagrams_but_not_all() {
    let back = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&back);
    let lost = lost_of_24(move |seed| {
        let (h, j) = seeded_pair(seed);
        let want = full_share_amid_spoofed_copies(&h, &j);
        drain(&h, &j, T0);
        let got = got(&h);
        let mut rest = want.iter();
        assert!(got.iter().all(|g| rest.any(|w| w == g)), "in order, once");
        no_alarms(&h);
        count.fetch_add(got.len(), Ordering::Relaxed);
        !got.is_empty()
    });
    let back = back.load(Ordering::Relaxed);
    assert_eq!(lost, 0);
    assert!(back >= 24 * HOLD_PER_PEER / 2, "{back} handed back");
}

fn original_survives_a_spoofed_copy(seed: u64) -> bool {
    let (h, j) = seeded_pair(seed);
    let d = sealed(&j, &[0x10, 1], T0);
    h.receive(via(d.clone(), X), T0);
    h.receive(d, T0 + 10);
    let mut t = T0 + 10;
    while got(&h).is_empty() && t + 50 < T0 + HOLD_MS {
        step(&h, &j, &mut t);
    }
    !got(&h).is_empty()
}

#[test]
fn a_spoofed_copy_challenged_first_never_costs_the_original_its_hold() {
    assert_eq!(lost_of_24(original_survives_a_spoofed_copy), 0);
}

#[test]
fn a_challenged_source_is_safe_in_every_datagram_it_sent() {
    let run = |seed, h_sent_first: bool| {
        let (h, j) = seeded_pair(seed);
        if h_sent_first {
            assert_eq!(h.send_dg(J, &[0x10, 0], T0), Sent::Sent(true));
        } else {
            h.receive(sealed(&j, &[0x10, 1], T0), T0);
        }
        let d = sealed(&j, &[0x10, 2], T0 + 10);
        h.receive(d.clone(), T0 + 10);
        for x in 0..16 {
            h.receive(via(d.clone(), X + x), T0 + 15);
        }
        drain(&h, &j, T0 + 15);
        got(&h).contains(&vec![0x10, 2])
    };
    assert_eq!(lost_of_24(move |s| run(s, false)), 0);
    assert_eq!(lost_of_24(move |s| run(s, true)), 0);
}

#[test]
fn a_send_that_challenges_a_held_source_protects_it() {
    let run = |seed| {
        let (h, j) = seeded_pair(seed);
        let d = sealed(&j, &[0x10, 1], T0);
        h.receive(via(d.clone(), X), T0);
        h.receive(d.clone(), T0 + 1);
        h.flush(T0 + PATH_GAP_MS);
        assert_eq!(h.send_dg(J, &[0x10, 0], T0 + PATH_GAP_MS), Sent::Sent(true));
        for x in 1..17 {
            h.receive(via(d.clone(), X + x), T0 + PATH_GAP_MS + 5);
        }
        drain(&h, &j, T0 + PATH_GAP_MS + 5);
        got(&h).contains(&vec![0x10, 1])
    };
    assert_eq!(lost_of_24(run), 0);
}

#[test]
fn a_challenge_back_to_a_held_source_protects_it() {
    let run = |seed| {
        let (h, j) = seeded_pair(seed);
        assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
        let (ctl, mut game): (Vec<_>, Vec<_>) = j.env.take_out().into_iter().partition(is_ctl);
        let (d, Some(Packet::Dg { mut data, .. })) = (game.remove(0), ctl.into_iter().next())
        else {
            panic!("one datagram and one challenge");
        };
        h.receive(via(d.clone(), X), T0);
        h.receive(d.clone(), T0 + 1);
        let t = T0 + PATH_GAP_MS;
        let from = adr_key(J);
        let r = h.open_dg(&from, &mut data, t);
        assert!(matches!(r, Err(OpenFail::Quiet(_))));
        for x in 1..17 {
            h.receive(via(d.clone(), X + x), t + 5);
        }
        drain(&h, &j, t + 5);
        got(&h).contains(&vec![0x10, 1])
    };
    assert_eq!(lost_of_24(run), 0);
}
