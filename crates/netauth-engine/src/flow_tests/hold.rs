// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::addrbook::Source;
use netauth::limits::{CTL_DG, HOLD_ANSWER_MS, HOLD_MS, HOLD_PER_PEER, PATH_GAP_MS, WINDOW};

use crate::class::PeerAuthClass;
use crate::engine::{OpenFail, Sent};
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0};

const H: u64 = A;
const J: u64 = B;
const X: u64 = 0x0110_0001_0000_0013;

fn is_ctl(p: &Packet) -> bool {
    matches!(p, Packet::Dg { data, .. } if data.len() == CTL_DG && data[..5] == [0xFF, 0xFF, 0xFF, 0xFF, 0])
}

fn via(p: Packet, x: u64) -> Packet {
    match p {
        Packet::Dg { adr, data, .. } => Packet::Dg { from: x, adr, data },
        im => im,
    }
}

fn got(s: &Side) -> Vec<Vec<u8>> {
    s.env.got_dg.lock().unwrap().clone()
}

fn refused(s: &Side, r: Refusal) -> usize {
    s.env
        .refusals
        .lock()
        .unwrap()
        .iter()
        .filter(|x| **x == r)
        .count()
}

fn held(s: &Side) -> usize {
    s.e.hold.try_lock().unwrap().len()
}

fn sealed(j: &Side, payload: &[u8], now: u64) -> Packet {
    assert_eq!(j.send_dg(H, payload, now), Sent::Sent(true));
    let mut game: Vec<Packet> = j
        .env
        .take_out()
        .into_iter()
        .filter(|p| !is_ctl(p))
        .collect();
    assert_eq!(game.len(), 1);
    game.remove(0)
}

fn pair(h: &Side, j: &Side) {
    established(j, h, T0);
    bind(j, h, T0);
}

#[test]
fn only_the_address_it_came_from_releases_it() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    pair(&h, &j);
    let d = sealed(&j, &[0x10, 7], T0 + 1);
    h.receive(via(d.clone(), X), T0 + 1);
    h.receive(d, T0 + 1);
    assert_eq!(got(&h), [vec![0x10, 7]]);
    assert_eq!(held(&h), 1);
    for _ in 0..3 {
        h.flush(T0 + 2);
        for p in h.env.take_out().into_iter().filter(is_ctl) {
            j.receive(via(p, X), T0 + 2);
        }
        j.flush(T0 + 2);
        for p in j.env.take_out().into_iter().filter(is_ctl) {
            h.receive(via(p, X), T0 + 2);
        }
    }
    assert_ne!(
        h.e.addr.try_lock().unwrap().owner(&adr_key(X)).xuid(),
        Some(J)
    );
    assert!(refused(&h, Refusal::PathInUse) > 0);
    assert_eq!(got(&h).len(), 1);
    h.e.addr
        .try_lock()
        .unwrap()
        .learn(adr_key(X), J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(held(&h), 0);
    assert_eq!(refused(&h, Refusal::HeldStale), 1);
    assert_eq!(got(&h).len(), 1);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn held_datagrams_meet_the_replay_window_when_handed_back() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    pair(&h, &j);
    let old = sealed(&j, &[0x10, 1], T0 + 1);
    h.receive(via(old, X), T0 + 1);
    h.receive(sealed(&j, &[0x10, 2], T0 + 2), T0 + 2);
    h.e.addr
        .try_lock()
        .unwrap()
        .learn(adr_key(X), J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(got(&h), [vec![0x10, 2], vec![0x10, 1]]);
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    h.e.addr
        .try_lock()
        .unwrap()
        .learn(adr_key(X), J, Source::GameTable, T0 + 3);
    h.replay_held(T0 + 3);
    assert_eq!(got(&h), [vec![0x10, 2]]);
    assert_eq!(refused(&h, Refusal::HeldStale), 1);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn a_forged_datagram_is_never_held() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    let r =
        h.e.open_datagram(H, &adr_key(J), None, &mut data, t, &h.env, &|_, _| true);
    assert!(matches!(r, Err(OpenFail::Quiet(_))));
    assert_eq!(refused(&h, Refusal::HeldFull), 1);
    settle(&[&h, &j], t, &all);
    let want: Vec<Vec<u8>> = (0..HOLD_PER_PEER as u8).map(|i| vec![0x10, i]).collect();
    assert_eq!(got(&h), want);
    assert_eq!(held(&h), 0);
    assert!(h.env.fires.lock().unwrap().is_empty());
}

#[test]
fn an_address_proven_too_late_gets_nothing_back() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    for p in again {
        j.receive(p, t);
    }
    settle(&[&h, &j], t, &all);
    assert_eq!(got(&h), [vec![0x10, 1]]);
}

#[test]
fn spoofed_copies_cannot_keep_out_the_real_sources_datagrams() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    let spoofed = [X, X + 1, X + 2];
    let n = HOLD_PER_PEER as u8;
    for i in 0..n {
        let d = sealed(&j, &[0x10, i], T0);
        for x in spoofed {
            h.receive(via(d.clone(), x), T0);
        }
        h.receive(d.clone(), T0);
        h.receive(via(d, X + 3), T0);
    }
    assert_eq!(held(&h), HOLD_PER_PEER, "each datagram once");
    let mut t = T0;
    while got(&h).len() < usize::from(n) {
        t += 50;
        assert!(t < T0 + 1500, "J's address was never proven");
        h.replay_held(t);
        round(&[&h, &j], t, &all);
    }
    let want: Vec<Vec<u8>> = (0..n).map(|i| vec![0x10, i]).collect();
    assert_eq!(got(&h), want);
    assert_eq!(held(&h), 0);
    assert!(h.env.fires.lock().unwrap().is_empty());
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn more_spoofed_copies_than_sources_kept_still_let_the_real_one_through() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    let d = sealed(&j, &[0x10, 1], T0);
    for x in 0..2 * netauth::limits::HOLD_SOURCES as u64 {
        h.receive(via(d.clone(), X + x), T0);
    }
    h.receive(d, T0);
    assert_eq!(held(&h), 1);
    let mut t = T0;
    while got(&h).is_empty() {
        t += 50;
        assert!(t < T0 + 3000, "J's address was never proven");
        h.replay_held(t);
        round(&[&h, &j], t, &all);
    }
    assert_eq!(got(&h), [vec![0x10, 1]]);
    assert_eq!(
        h.e.addr.try_lock().unwrap().owner(&adr_key(J)).xuid(),
        Some(J)
    );
    assert!(h.env.fires.lock().unwrap().is_empty());
    eprintln!("handed back after {} ms", t - T0);
}

#[test]
fn a_spoofed_flood_from_unproven_sources_costs_a_bounded_number_of_macs() {
    use netauth::addrbook::AdrKey;

    use crate::adr::raw_of;
    use crate::engine::{Arrival, Inbound, Reply, Tally};
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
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
    let wire = |p: Packet| match p {
        Packet::Dg { data, .. } => data,
        _ => unreachable!(),
    };
    let first = wire(sealed(&j, &[0x10, 1], T0));
    let next = wire(sealed(&j, &[0x10, 2], T0));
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
    let mut t = t + HOLD_ANSWER_MS;
    let before = tally.macs.get();
    open(adr_key(J), &first, t);
    assert_eq!(tally.macs.get(), before, "a copy costs no MAC");
    while got(&h).is_empty() {
        t += 50;
        assert!(t < T0 + HOLD_MS, "J's address was never proven");
        h.replay_held(t);
        round(&[&h, &j], t, &all);
    }
    assert_eq!(got(&h), [vec![0x10, 1]]);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn forgeries_from_a_challenged_address_do_not_cost_its_real_datagram() {
    use crate::adr::raw_of;
    use crate::engine::{Arrival, Inbound, Reply, Tally};
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    let tally = Tally::default();
    let from = adr_key(J);
    let open = |wire: &[u8], now: u64| {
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
    let wire = |p: Packet| match p {
        Packet::Dg { data, .. } => data,
        _ => unreachable!(),
    };
    let first = wire(sealed(&j, &[0x10, 1], T0));
    let next = wire(sealed(&j, &[0x10, 2], T0));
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
    let mut t = T0 + 201;
    while got(&h).len() < 2 {
        t += 50;
        assert!(t < T0 + HOLD_MS, "J's address was never proven");
        h.replay_held(t);
        round(&[&h, &j], t, &all);
    }
    assert_eq!(got(&h), [vec![0x10, 1], vec![0x10, 2]]);
}

fn seeded_pair(seed: u64) -> (Side, Side) {
    use core::sync::atomic::Ordering;

    use crate::engine::Engine;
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

fn original_survives_a_spoofed_copy(seed: u64) -> bool {
    let (h, j) = seeded_pair(seed);
    let d = sealed(&j, &[0x10, 1], T0);
    h.receive(via(d.clone(), X), T0);
    h.receive(d, T0 + 10);
    let mut t = T0 + 10;
    while got(&h).is_empty() && t + 50 < T0 + HOLD_MS {
        t += 50;
        h.replay_held(t);
        round(&[&h, &j], t, &all);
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
        let mut t = T0 + 15;
        while held(&h) > 0 {
            t += 50;
            h.replay_held(t);
            round(&[&h, &j], t, &all);
        }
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
        let mut t = T0 + PATH_GAP_MS + 5;
        while held(&h) > 0 {
            t += 50;
            h.replay_held(t);
            round(&[&h, &j], t, &all);
        }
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
        let r =
            h.e.open_datagram(H, &from, None, &mut data, t, &h.env, &|_, _| true);
        assert!(matches!(r, Err(OpenFail::Quiet(_))));
        for x in 1..17 {
            h.receive(via(d.clone(), X + x), t + 5);
        }
        let mut t = t + 5;
        while held(&h) > 0 {
            t += 50;
            h.replay_held(t);
            round(&[&h, &j], t, &all);
        }
        got(&h).contains(&vec![0x10, 1])
    };
    assert_eq!(lost_of_24(run), 0);
}
