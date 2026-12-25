// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;

use netauth::addrbook::{Owner, Source, VERIFIED_FRESH_MS};
use netauth::limits::{CTL_DG, HOLD_PER_PEER, PATH_EPOCH_MS, PATH_GAP_MS, REKEY_AT};

use crate::class::PeerAuthClass;
use crate::engine::{OpenFail, Sent};
use crate::event::Event;
use crate::locks::{self, LockId};
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0};

const H: u64 = A;
const J: u64 = B;
const M: u64 = 0x0110_0001_0000_0003;
const M2: u64 = 0x0110_0001_0000_0013;

fn is_ctl(p: &Packet) -> bool {
    matches!(p, Packet::Dg { data, .. } if data.len() == CTL_DG && data[..5] == [0xFF, 0xFF, 0xFF, 0xFF, 0])
}

fn owner(s: &Side, x: u64) -> Owner {
    s.e.addr.try_lock().unwrap().owner(&adr_key(x))
}

fn held(s: &Side) -> usize {
    s.env
        .refusals
        .lock()
        .unwrap()
        .iter()
        .filter(|r| **r == Refusal::PathUnverified)
        .count()
}

fn leading(s: &Side, x: u64) -> Option<netauth::addrbook::AdrKey> {
    s.e.addr.try_lock().unwrap().leading(x)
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

fn via(p: Packet, x: u64) -> Packet {
    match p {
        Packet::Dg { adr, data, .. } => Packet::Dg { from: x, adr, data },
        im => im,
    }
}

fn got(s: &Side) -> usize {
    s.env.got_dg.lock().unwrap().len()
}

fn ctl_out(s: &Side, now: u64) -> Vec<Packet> {
    s.flush(now);
    let out = s.env.take_out();
    assert!(out.iter().all(is_ctl), "only control datagrams were due");
    out
}

#[test]
fn first_contact_proves_both_addresses_in_one_exchange() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1, 2, 3], T0), Sent::Sent(true));
    let ctl = Cell::new(0);
    settle(&[&h, &j], T0, &|p| {
        ctl.set(ctl.get() + usize::from(is_ctl(p)));
        true
    });
    assert_eq!(ctl.get(), 4);
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    assert!(owner(&j, H) == Owner::Xuid(H, Source::Verified));
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 1, 2, 3]]);
    assert_eq!(got(&j), 0);
    assert_eq!(held(&h), 1);
    assert_eq!(h.env.told(Event::AddressVerified), 1);
    assert_eq!(j.env.told(Event::AddressVerified), 1);
    assert!(h.env.fires.lock().unwrap().is_empty() && j.env.fires.lock().unwrap().is_empty());
    assert!(h.env.open_fail.lock().unwrap().is_empty());
    assert_eq!(j.send_dg(H, &[0x10, 4], T0 + 1), Sent::Sent(true));
    assert_eq!(round(&[&h, &j], T0 + 1, &all), 1);
    assert_eq!(got(&h), 2);
}

#[test]
fn a_spoofing_member_cannot_squat_a_joiner() {
    let h = Side::new(test_engine!(with_prs), H);
    let m = Side::new(test_engine!(with_prs), M);
    let j = Side::new(test_engine!(with_prs), J);
    established(&m, &h, T0);
    prove(&m, &h, T0);
    assert_eq!(m.send_dg(H, &[0x10, 9], T0), Sent::Sent(true));
    let [Packet::Dg { data, .. }] = <[Packet; 1]>::try_from(m.env.take_out()).unwrap() else {
        panic!("no datagram")
    };
    let spoofed = |data: &Vec<u8>| Packet::Dg {
        from: J,
        adr: adr(H),
        data: data.clone(),
    };
    let t = T0 + PATH_GAP_MS;
    let before = held(&h);
    h.receive(spoofed(&data), t);
    assert_eq!((got(&h), held(&h)), (0, before + 1));
    let challenge = ctl_out(&h, t);
    assert_eq!(challenge.len(), 1);
    assert_eq!(to_of(&challenge[0]) as u32, J as u32);
    let started = j.env.started(true);
    for p in challenge {
        j.receive(p, t);
    }
    j.flush(t + 1);
    assert!(j.env.take_out().is_empty());
    assert_eq!(j.env.started(true), started);
    assert!(owner(&h, J) == Owner::None);
    established(&j, &h, t + 10);
    prove(&j, &h, t + 10);
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    assert_eq!(m.send_dg(H, &[0x10, 10], t + 20), Sent::Sent(true));
    let [Packet::Dg { data, .. }] = <[Packet; 1]>::try_from(m.env.take_out()).unwrap() else {
        panic!("no datagram")
    };
    h.receive(spoofed(&data), t + 20);
    assert_eq!(
        h.env.open_fail.lock().unwrap().last(),
        Some(&OpenFail::Fire(PeerAuthClass::DatagramIdentity))
    );
    assert_eq!(got(&h), 0);
}

#[test]
fn a_stranger_cannot_take_a_members_second_path() {
    let h = Side::new(test_engine!(with_prs), H);
    let m = Side::new(test_engine!(with_prs), M);
    let s = Side::new(test_engine!(with_prs), J);
    established(&m, &h, T0);
    prove(&m, &h, T0);
    established(&s, &h, T0);
    prove(&s, &h, T0);
    let from_m2 = |p: Packet| match p {
        Packet::Dg { adr, data, .. } => Packet::Dg {
            from: M2,
            adr,
            data,
        },
        im => im,
    };
    let t = T0 + VERIFIED_FRESH_MS;
    assert_eq!(s.send_dg(H, &[0x10, 1], t), Sent::Sent(true));
    for p in s.env.take_out() {
        h.receive(from_m2(p), t);
    }
    assert_eq!(got(&h), 0);
    let to_s = ctl_out(&h, t);
    assert_eq!(to_of(&to_s[0]) as u32, M2 as u32);
    assert!(owner(&h, M2) == Owner::None);
    assert_eq!(m.send_dg(H, &[0x10, 2], t + 1000), Sent::Sent(true));
    let first: Vec<Packet> = m.env.take_out().into_iter().map(from_m2).collect();
    for p in first.clone() {
        h.receive(p, t + 1000);
    }
    assert_eq!(got(&h), 0);
    for p in ctl_out(&h, t + 1000) {
        m.receive(p, t + 1000);
    }
    for p in ctl_out(&m, t + 1000) {
        h.receive(from_m2(p), t + 1000);
    }
    assert!(owner(&h, M2) == Owner::Xuid(M, Source::Verified));
    assert!(owner(&h, M) == Owner::Xuid(M, Source::Verified));
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 2]]);
    assert_eq!(leading(&h, M), Some(adr_key(M2)));
    for p in first {
        h.receive(p, t + 2000);
    }
    assert_eq!(
        h.env.open_fail.lock().unwrap().last(),
        Some(&OpenFail::Fire(PeerAuthClass::DatagramReplay))
    );
    assert_eq!(s.send_dg(H, &[0x10, 3], t + 3000), Sent::Sent(true));
    for p in s.env.take_out() {
        h.receive(from_m2(p), t + 3000);
    }
    assert_eq!(
        h.env.open_fail.lock().unwrap().last(),
        Some(&OpenFail::Fire(PeerAuthClass::DatagramIdentity))
    );
    assert_eq!(got(&h), 1);
}

#[test]
fn an_on_path_copy_from_elsewhere_never_wins() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    let t = T0 + PATH_GAP_MS;
    assert_eq!(j.send_dg(H, &[0x10, 7], t), Sent::Sent(true));
    let [Packet::Dg { data, adr: to, .. }] = <[Packet; 1]>::try_from(j.env.take_out()).unwrap()
    else {
        panic!("no datagram")
    };
    h.receive(
        Packet::Dg {
            from: M2,
            adr: to,
            data: data.clone(),
        },
        t,
    );
    h.receive(
        Packet::Dg {
            from: J,
            adr: to,
            data,
        },
        t,
    );
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 7]]);
    let to_copy = ctl_out(&h, t);
    assert_eq!(to_copy.len(), 1);
    assert!(owner(&h, M2) == Owner::None);
}

#[test]
fn loss_and_late_answers() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    let not_jc = |p: &Packet| !(is_ctl(p) && to_of(p) as u32 == H as u32);
    let send = |now| {
        assert_eq!(j.send_dg(H, &[0x10, 1], now), Sent::Sent(true));
        for p in j.env.take_out().into_iter().filter(not_jc) {
            h.receive(p, now);
        }
    };
    send(T0);
    assert_eq!(ctl_out(&h, T0).len(), 1);
    send(T0 + PATH_GAP_MS - 1);
    assert!(ctl_out(&h, T0 + PATH_GAP_MS - 1).is_empty());
    let t1 = T0 + PATH_GAP_MS;
    send(t1);
    for p in ctl_out(&h, t1) {
        j.receive(p, t1);
    }
    assert_eq!(ctl_out(&j, t1).len(), 1);
    let t2 = t1 + PATH_GAP_MS;
    send(t2);
    for p in ctl_out(&h, t2) {
        j.receive(p, t2);
    }
    let late = ctl_out(&j, t2);
    let stale = t2 + 2 * PATH_EPOCH_MS + 1;
    for p in late {
        h.receive(p, stale);
    }
    assert!(owner(&h, J) == Owner::None);
    assert!(
        h.env
            .refusals
            .lock()
            .unwrap()
            .contains(&Refusal::PathTokenStale)
    );
    send(stale);
    for p in ctl_out(&h, stale) {
        j.receive(p, stale);
    }
    for p in ctl_out(&j, stale) {
        h.receive(p, stale + 100);
    }
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    assert!(h.env.fires.lock().unwrap().is_empty());
    assert_eq!(refused(&h, Refusal::HeldExpired), 4);
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 1]]);
}

#[test]
fn replayed_or_relayed_answers_prove_nothing() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    for p in j.env.take_out().into_iter().filter(|p| !is_ctl(p)) {
        h.receive(p, T0);
    }
    let challenge = ctl_out(&h, T0);
    for p in challenge.clone() {
        j.receive(p, T0);
    }
    let response = ctl_out(&j, T0);
    for p in challenge {
        j.receive(p, T0);
    }
    assert_eq!(
        *j.env.open_fail.lock().unwrap(),
        [OpenFail::Fire(PeerAuthClass::DatagramReplay)]
    );
    assert!(ctl_out(&j, T0).is_empty());
    let relay = |p: &Packet| match p {
        Packet::Dg { adr, data, .. } => Packet::Dg {
            from: M2,
            adr: *adr,
            data: data.clone(),
        },
        Packet::Im { .. } => unreachable!(),
    };
    h.receive(relay(&response[0]), T0);
    assert!(owner(&h, M2) == Owner::None && owner(&h, J) == Owner::None);
    assert!(
        h.env
            .refusals
            .lock()
            .unwrap()
            .contains(&Refusal::PathTokenStale)
    );
    h.receive(response[0].clone(), T0);
    assert!(owner(&h, J) == Owner::None);
    assert_eq!(
        h.env.open_fail.lock().unwrap().last(),
        Some(&OpenFail::Fire(PeerAuthClass::DatagramReplay))
    );
    assert_eq!(got(&h), 0);
    prove(&j, &h, T0 + PATH_GAP_MS);
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 1]]);
}

#[test]
fn a_rekey_between_challenge_and_response_still_binds() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    for p in j.env.take_out().into_iter().filter(|p| !is_ctl(p)) {
        h.receive(p, T0);
    }
    let challenge = ctl_out(&h, T0);
    let (old, ..) = h.live(J).unwrap();
    h.e.sessions
        .try_read()
        .unwrap()
        .live_for(J)
        .unwrap()
        .1
        .set_counters_for_test(REKEY_AT);
    let _ = h.send_im(J, b"rekey", T0 + 1);
    settle(&[&h, &j], T0 + 1, &|p| !matches!(p, Packet::Dg { .. }));
    assert_ne!(h.live(J).unwrap().0, old);
    for p in challenge {
        j.receive(p, T0 + 2);
    }
    for p in ctl_out(&j, T0 + 2) {
        h.receive(p, T0 + 2);
    }
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
}

#[test]
fn a_control_datagram_with_an_unknown_index_never_hints() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    let [Packet::Dg { mut data, .. }] = <[Packet; 1]>::try_from(j.env.take_out()).unwrap() else {
        panic!("no datagram")
    };
    let n = data.len();
    data[n - 16..n - 12].copy_from_slice(&0x6EEE_EEEFu32.to_le_bytes());
    let later = T0 + 20_000;
    let starts = h.env.started(true);
    let mut ctl = vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    ctl.extend_from_slice(&data[n - 16..]);
    assert_eq!(ctl.len(), CTL_DG);
    h.receive(
        Packet::Dg {
            from: J,
            adr: adr(H),
            data: ctl,
        },
        later,
    );
    assert_eq!(h.env.started(true), starts);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
    assert_eq!(refused(&h, Refusal::PathNoSession), 1);
    h.receive(
        Packet::Dg {
            from: J,
            adr: adr(H),
            data,
        },
        later,
    );
    assert_eq!(h.env.started(true), starts + 1);
}

#[test]
fn an_observer_relay_never_moves_a_sending_peers_address() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    let rounds = 2 * VERIFIED_FRESH_MS / 100;
    for i in 0..rounds {
        let t = T0 + 1 + i * 100;
        assert_eq!(j.send_dg(H, &[0x10, i as u8], t), Sent::Sent(true));
        assert_eq!(h.send_dg(J, &[0x20, i as u8], t), Sent::Sent(true));
        for p in h.env.take_out() {
            j.receive(p, t);
        }
        let [dg] = <[Packet; 1]>::try_from(j.env.take_out()).unwrap();
        h.receive(via(dg.clone(), M2), t);
        h.receive(dg, t);
        for _ in 0..3 {
            for p in ctl_out(&h, t) {
                j.receive(via(p, M2), t);
            }
            for p in ctl_out(&j, t) {
                h.receive(via(p, M2), t);
            }
        }
        assert!(owner(&h, M2) == Owner::None && owner(&j, M2) == Owner::None);
    }
    assert_eq!(got(&h), rounds as usize);
    assert_eq!(got(&j), rounds as usize);
    assert_eq!(leading(&h, J), Some(adr_key(J)));
    assert_eq!(leading(&j, H), Some(adr_key(H)));
    assert!(refused(&h, Refusal::PathInUse) > 0);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

fn rebind(h: &Side, j: &Side, last_old: u64, h_sends: bool) -> u64 {
    let mut t = last_old;
    let mut moved = None;
    while moved.is_none() {
        t += 100;
        if h_sends {
            h.e.addr
                .try_lock()
                .unwrap()
                .learn(adr_key(J), J, Source::Fragmenter, t);
        }
        assert!(
            t < last_old + VERIFIED_FRESH_MS + 1000,
            "the rebind never proved"
        );
        assert_eq!(j.send_dg(H, &[0x10, 1], t), Sent::Sent(true));
        for p in j.env.take_out() {
            h.receive(via(p, M2), t);
        }
        for p in ctl_out(h, t) {
            j.receive(p, t);
        }
        for p in ctl_out(j, t) {
            h.receive(via(p, M2), t);
        }
        if got(h) > 1 {
            moved = Some(t);
        }
    }
    moved.unwrap()
}

#[test]
fn a_nat_rebind_heals_while_we_keep_sending_to_the_old_address() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 0], T0 + 1), Sent::Sent(true));
    for p in j.env.take_out() {
        h.receive(p, T0 + 1);
    }
    assert!(rebind(&h, &j, T0 + 1, true) >= T0 + 1 + VERIFIED_FRESH_MS);
    assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
}

#[test]
fn a_nat_rebind_moves_once_the_old_address_is_quiet_and_reverts_on_newer_traffic() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    let last_old = T0 + 1;
    assert_eq!(j.send_dg(H, &[0x10, 0], last_old), Sent::Sent(true));
    for p in j.env.take_out() {
        h.receive(p, last_old);
    }
    assert_eq!(got(&h), 1);
    let moved = rebind(&h, &j, last_old, false);
    assert!(
        moved >= last_old + VERIFIED_FRESH_MS,
        "proved at {}",
        moved - last_old
    );
    assert!(refused(&h, Refusal::PathInUse) > 0);
    assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
    assert_eq!(j.send_dg(H, &[0x10, 2], moved + 1), Sent::Sent(true));
    for p in j.env.take_out() {
        h.receive(via(p, M2), moved + 1);
    }
    assert_eq!(leading(&h, J), Some(adr_key(M2)));
    assert_eq!(j.send_dg(H, &[0x10, 3], moved + 2), Sent::Sent(true));
    for p in j.env.take_out() {
        h.receive(p, moved + 2);
    }
    assert_eq!(leading(&h, J), Some(adr_key(J)));
    assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
    let g = h.env.got_dg.lock().unwrap().clone();
    let replayed = g.len() - 3;
    assert!((1..=HOLD_PER_PEER).contains(&replayed), "{replayed}");
    assert!(g[1..=replayed].iter().all(|d| d == &[0x10, 1]));
    assert_eq!(g[replayed + 1..], [vec![0x10, 2], vec![0x10, 3]]);
    assert!(refused(&h, Refusal::HeldExpired) > 0);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn a_relay_of_another_kind_never_displaces_an_address_in_use() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    let mut t = T0 + VERIFIED_FRESH_MS + 1;
    assert_eq!(j.send_dg(H, &[0x10, 0], t), Sent::Sent(true));
    for p in j.env.take_out() {
        h.receive(via(p, M2), t);
    }
    for _ in 0..3 {
        for p in ctl_out(&h, t) {
            j.receive(p, t);
        }
        for p in ctl_out(&j, t) {
            h.receive(via(p, M2), t);
        }
    }
    assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
    let relay = M2 | DW;
    let rounds = 20u64;
    let before = got(&h);
    for i in 0..rounds {
        t += 100;
        for from in [J, M2] {
            assert_eq!(j.send_dg(H, &[0x10, i as u8], t), Sent::Sent(true));
            let [dg] = <[Packet; 1]>::try_from(j.env.take_out()).unwrap();
            h.receive(via(dg.clone(), relay), t);
            h.receive(via(dg, from), t);
        }
        for _ in 0..3 {
            for p in ctl_out(&h, t) {
                j.receive(via(p, relay), t);
            }
            for p in ctl_out(&j, t) {
                h.receive(via(p, relay), t);
            }
        }
        assert!(owner(&h, relay) == Owner::None, "round {i}");
        assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
        assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
    }
    assert!(refused(&h, Refusal::PathInUse) > 0);
    assert_eq!(got(&h), before + 2 * rounds as usize);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn a_send_to_a_proven_address_takes_no_session_write_lock() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    prove(&j, &h, T0);
    let t = T0 + 10 * PATH_GAP_MS;
    let before = locks::writes(LockId::Sessions);
    for i in 0..10 {
        assert_eq!(j.send_dg(H, &[0x10, i], t + u64::from(i)), Sent::Sent(true));
    }
    assert_eq!(locks::writes(LockId::Sessions), before);
    assert!(j.env.take_out().iter().all(|p| !is_ctl(p)));
}

#[test]
fn a_flushed_datagram_to_a_table_address_is_not_challenged() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    let sent =
        j.e.send_datagram(J, H, 0, &adr(H), Some(H), &[0x10, 1], T0, &j.env);
    assert_eq!(sent, Sent::Queued);
    let ctl = Cell::new(0);
    settle(&[&h, &j], T0, &|p| {
        if is_ctl(p) && to_of(p) as u32 == H as u32 {
            ctl.set(ctl.get() + 1);
        }
        !matches!(p, Packet::Dg { .. })
    });
    assert!(j.live(H).is_some());
    assert_eq!(ctl.get(), 0);
}

#[test]
fn a_challenge_under_pending_keys_installs_and_is_answered() {
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    assert_eq!(j.ensure(H, T0), crate::driver::Ensure::Started);
    settle(&[&h, &j], T0, &|p| p.hs_kind() != Some(ACCEPT));
    assert!(h.live(J).is_some() && j.live(H).is_none() && j.initiating(H));
    assert_eq!(h.send_dg(J, &[0x10, 1, 2, 3], T0 + 10), Sent::Sent(true));
    let (ctl, game): (Vec<_>, Vec<_>) = h.env.take_out().into_iter().partition(is_ctl);
    assert_eq!((ctl.len(), game.len()), (1, 1));
    for p in ctl {
        j.receive(p, T0 + 10);
    }
    assert!(j.live(H).is_some() && !j.initiating(H));
    assert!(j.env.open_fail.lock().unwrap().is_empty());
    assert!(j.env.fires.lock().unwrap().is_empty());
    assert_eq!(got(&j), 0, "a control datagram never reaches the game");
    let answers = ctl_out(&j, T0 + 10);
    assert_eq!(answers.len(), 2);
    for p in answers {
        h.receive(p, T0 + 10);
    }
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    for p in game {
        j.receive(p, T0 + 10);
    }
    settle(&[&h, &j], T0 + 10, &all);
    assert_eq!(*j.env.got_dg.lock().unwrap(), [vec![0x10, 1, 2, 3]]);
    assert!(owner(&j, H) == Owner::Xuid(H, Source::Verified));
}

#[test]
fn without_a_path_key_an_unproven_source_is_held_unchallenged() {
    use core::sync::atomic::Ordering;
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    let game: Vec<_> = j
        .env
        .take_out()
        .into_iter()
        .filter(|p| !is_ctl(p))
        .collect();
    assert_eq!(game.len(), 1);
    h.env.rng_fails.store(true, Ordering::Relaxed);
    for p in game {
        h.receive(p, T0);
    }
    h.env.rng_fails.store(false, Ordering::Relaxed);
    assert_eq!(held(&h), 1);
    assert!(h.e.holding());
    assert_eq!(got(&h), 0);
    assert!(h.env.open_fail.lock().unwrap().is_empty());
    h.flush(T0);
    assert!(h.env.take_out().is_empty(), "nothing to challenge with");
    assert_eq!(j.send_dg(H, &[0x10, 2], T0 + 1), Sent::Sent(true));
    settle(&[&h, &j], T0 + 1, &all);
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    assert_eq!(
        *h.env.got_dg.lock().unwrap(),
        [vec![0x10, 1], vec![0x10, 2]]
    );
}

#[test]
fn an_unholdable_datagram_from_an_unproven_source_is_challenged_not_held() {
    use crate::engine::{Inbound, Quiet, Reply, Tally};
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    let mut game = j.env.take_out().into_iter().filter(|p| !is_ctl(p));
    let Some(Packet::Dg { data: wire, .. }) = game.next() else {
        panic!("no datagram")
    };
    let from = adr_key(J);
    let tally = Tally::default();
    let mut w = wire.clone();
    let r = h.e.open_datagram_counted(
        H,
        Inbound::live(&from, Reply::to(&from), None),
        &mut w,
        T0,
        &h.env,
        &|_, _| true,
        &tally,
    );
    assert_eq!(
        r,
        Err(OpenFail::Quiet(Quiet::refused(Refusal::PathUnverified)))
    );
    assert_eq!(tally.macs.get(), 1, "a due challenge is worth the tag");
    assert!(!h.e.holding());
    let out = ctl_out(&h, T0);
    assert_eq!(out.len(), 1, "challenged");
    for p in out {
        j.receive(p, T0);
    }
    settle(&[&h, &j], T0, &all);
    assert!(owner(&h, J) == Owner::Xuid(J, Source::Verified));
    assert_eq!(got(&h), 0, "the dropped datagram is not handed back");
    assert_eq!(j.send_dg(H, &[0x10, 2], T0 + 1), Sent::Sent(true));
    settle(&[&h, &j], T0 + 1, &all);
    assert_eq!(*h.env.got_dg.lock().unwrap(), [vec![0x10, 2]]);
}

#[test]
fn a_response_from_an_address_the_table_gives_another_proves_nothing() {
    use netauth::path::{Ctl, classify};
    let h = Side::new(test_engine!(with_prs), H);
    let j = Side::new(test_engine!(with_prs), J);
    established(&j, &h, T0);
    assert_eq!(j.send_dg(H, &[0x10, 1], T0), Sent::Sent(true));
    for p in j.env.take_out().into_iter().filter(|p| !is_ctl(p)) {
        h.receive(via(p, M2), T0);
    }
    for p in ctl_out(&h, T0) {
        j.receive(p, T0);
    }
    let response = ctl_out(&j, T0).into_iter().find_map(|p| match p {
        Packet::Dg { data, .. } if classify(&data).is_some_and(|c| c.ctl == Ctl::Response) => {
            Some(data)
        }
        _ => None,
    });
    let response = response.expect("no response");
    let open = |game_owner| {
        h.e.open_datagram(
            H,
            &adr_key(M2),
            game_owner,
            &mut response.clone(),
            T0,
            &h.env,
            &|_, _| true,
        )
    };
    assert_eq!(
        open(Some(M)),
        Err(OpenFail::Fire(PeerAuthClass::DatagramIdentity))
    );
    assert!(owner(&h, M2) == Owner::None);
    assert!(matches!(open(None), Err(OpenFail::Quiet(_))));
    assert!(owner(&h, M2) == Owner::Xuid(J, Source::Verified));
}

#[test]
fn a_left_players_address_goes_to_the_next() {
    const C: u64 = 0x0110_0001_0000_0003;
    let h = Side::new(test_engine!(with_prs), A);
    let b = Side::new(test_engine!(with_prs), B);
    let c = Side::new(test_engine!(with_prs), C);
    established(&h, &b, T0);
    bind(&h, &b, T0);
    let open = |data: &mut [u8], owner, now| {
        h.e.open_datagram(A, &adr_key(B), owner, data, now, &h.env, &|_, _| true)
    };
    assert!(b.send_dg(A, &[0x10; 30], T0) == Sent::Sent(true));
    for p in b.env.take_out() {
        if let Packet::Dg { mut data, .. } = p {
            assert!(open(&mut data, Some(B), T0).is_ok());
        }
    }
    established(&h, &c, T0 + 1_000);
    let mut heard = None;
    for s in 2..60u64 {
        let now = T0 + s * 1_000;
        let owner = (s < 20).then_some(B);
        let _ = c.send_dg(A, &[0x10; 30], now);
        for p in c.env.take_out() {
            if let Packet::Dg { mut data, .. } = p {
                let game = data.len() != CTL_DG;
                let r = open(&mut data, owner, now);
                if game && !matches!(r, Err(OpenFail::Fire(_))) {
                    heard = heard.or(Some(s));
                }
            }
        }
        h.flush(now);
        h.env.take_out();
    }
    assert_eq!(
        heard,
        Some(20),
        "once the table drops the first, not in 10 minutes"
    );
}
