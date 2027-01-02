// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use netauth::handshake::{HsMsg, RejectReason};
use netauth::limits::{
    HS_PENDING_INIT, HS_PENDING_RESP, HS_TIMEOUT_MS, RATE_INIT_GLOBAL_PER_S, RECENT_AUTH_MS,
    UNKNOWN_IDX_HINT_MS,
};
use netauth::session::{Kind, SessionState};

use crate::class::PeerAuthClass;
use crate::driver::{Ensure, FailKind};
use crate::engine::{self, Engine, HS_IM_TYPE, Inbound, OpenFail, Sent};
use crate::event::{Event, Nick, PacketCount, RejectWhy};
use crate::prs::PrsState;
use crate::refusal::Refusal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};
use crate::worker::HsWorker;

const C: u64 = 0x0110_0001_0000_0003;

#[test]
fn handshake_establishes_both_sides() {
    let [a, b] = sides!(A, B);
    a.password(b"hunter2");
    b.password(b"hunter2");
    let wa = HsWorker::spawn(&a.e.rings).unwrap();
    let wb = HsWorker::spawn(&b.e.rings).unwrap();

    assert_eq!(a.send_im(B, b"hello", T0), Sent::Queued);
    let dg: Vec<u8> = (0..40u8).map(|i| i ^ 0x10).collect();
    assert_eq!(a.send_dg(B, &dg, T0), Sent::Queued);

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut now = T0;
    while (b.env.got_im.lock().unwrap().is_empty() || !knows_adr(&b, A) || !knows_adr(&a, B))
        && Instant::now() < deadline
    {
        for s in [&a, &b] {
            s.flush(now);
        }
        deliver(&[&a, &b], now, &all);
        std::thread::sleep(Duration::from_millis(1));
        now += 1;
    }
    wa.stop();
    wb.stop();
    assert_eq!(*b.env.got_dg.lock().unwrap(), std::slice::from_ref(&dg));

    assert!(agreed(&a, &b));
    assert_eq!(a.live(B).unwrap().2, Kind::Query);
    assert_eq!(
        *b.env.got_im.lock().unwrap(),
        [(A, LOBBY_IM, b"hello".to_vec())]
    );
    assert_eq!(b.send_im(A, b"back", now), Sent::Sent(true));
    assert_eq!(a.send_dg(B, &dg, now), Sent::Sent(true));
    deliver(&[&a, &b], now, &all);
    assert_eq!(a.env.got_im.lock().unwrap().len(), 1);
    assert_eq!(b.env.got_dg.lock().unwrap().len(), 2);
    assert!(a.env.open_fail.lock().unwrap().is_empty());
    assert!(b.env.open_fail.lock().unwrap().is_empty());
}

#[test]
fn wrong_password_rejected_and_reported() {
    let [a, b] = sides!(A, B);
    a.password(b"Password");
    b.password(b"password");
    a.e.mark_join_target(B);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    let rejects = Mutex::new(Vec::new());
    settle(&[&a, &b], T0, &|p| {
        if p.hs_kind() == Some(REJECT) {
            let Packet::Im { data, .. } = p else { panic!() };
            rejects.lock().unwrap().push(HsMsg::decode(data).unwrap());
        }
        true
    });
    let r = rejects.into_inner().unwrap();
    assert!(matches!(
        r.as_slice(),
        [HsMsg::Reject {
            reason: RejectReason::ConfirmPassword,
            ..
        }]
    ));
    assert_eq!(
        *a.env.failed.lock().unwrap(),
        [(FailKind::Rejected(RejectReason::ConfirmPassword), true)]
    );
    assert_eq!(
        *b.env.fires.lock().unwrap(),
        [PeerAuthClass::HandshakeConfirm]
    );
    assert!(a.live(B).is_none() && b.live(A).is_none());
    assert_eq!(a.pending(), (0, 0));
    assert_eq!(b.pending(), (0, 0));
}

#[test]
fn handshake_flow_records_story() {
    let [a, b] = sides!(A, B);
    a.password(b"hunter2");
    b.password(b"hunter2");
    established(&a, &b, T0);
    assert_eq!(
        a.env.story_of(B),
        [
            Event::Contact { inbound: false },
            Event::HsStarted { initiator: true },
            Event::Established,
        ]
    );
    assert_eq!(
        b.env.story_of(A),
        [
            Event::Contact { inbound: true },
            Event::HsStarted { initiator: false },
            Event::Established,
        ]
    );
    prove(&a, &b, T0);
    let nick_a = *a
        .env
        .counts
        .lock()
        .unwrap()
        .iter()
        .find(|(_, c)| *c == PacketCount::Sealed)
        .map(|(n, _)| n)
        .unwrap();
    assert_ne!(nick_a, Nick::UNKNOWN);
    assert_eq!(a.send_dg(B, &[0x10; 40], T0), Sent::Sent(true));
    let mut data = only_dg(&a);
    const ELSEWHERE: u64 = 0x0110_0001_0000_00EE;
    let open = |from: u64, wire: &mut Vec<u8>| {
        let tally = engine::Tally::default();
        let from = adr_key(from);
        let r = b.e.open_datagram_counted(
            B,
            Inbound::live(&from, engine::Reply::to(&from), None),
            wire,
            T0,
            &b.env,
            &|_, _| true,
            &tally,
        );
        (r, tally.who.get())
    };
    let first = open(A, &mut data);
    let label_b =
        b.e.sessions
            .try_read()
            .unwrap()
            .live_for(A)
            .unwrap()
            .1
            .label();
    assert_ne!(label_b, 0);
    let blamed = Nick::from_label(label_b);
    assert!(first.0.is_ok());
    assert_eq!(first.1, blamed);
    let again = open(A, &mut data);
    assert!(again.0.is_err());
    assert_eq!(again.1, blamed);
    assert_eq!(a.send_dg(B, &[0x10; 40], T0), Sent::Sent(true));
    let good = only_dg(&a);
    let mut forged = good.clone();
    forged[0] ^= 1;
    let tag = Err(OpenFail::Fire(PeerAuthClass::DatagramTag));
    let replay = Err(OpenFail::Fire(PeerAuthClass::DatagramReplay));
    let held = Err(OpenFail::Quiet(engine::Quiet::refused(
        Refusal::PathUnverified,
    )));
    assert_eq!(open(ELSEWHERE, &mut forged.clone()), (held, Nick::UNKNOWN));
    assert_eq!(open(A, &mut forged.clone()), (tag, blamed));
    assert!(open(A, &mut good.clone()).0.is_ok());
    assert_eq!(open(ELSEWHERE, &mut good.clone()), (replay, Nick::UNKNOWN));
    assert_eq!(open(A, &mut good.clone()), (replay, blamed));
    let late = T0 + netauth::limits::SESSION_IDLE_MS + 2_000;
    a.flush(late);
    a.flush(late + 1);
    assert_eq!(a.env.story_of(B).last(), Some(&Event::Expired));
    assert_eq!(a.env.told(Event::Expired), 1);

    let [c, d] = sides!(A, B);
    c.password(b"Password");
    d.password(b"password");
    assert_eq!(c.ensure(B, T0), Ensure::Started);
    settle(&[&c, &d], T0, &all);
    assert_eq!(
        c.env.story_of(B),
        [
            Event::Contact { inbound: false },
            Event::HsStarted { initiator: true },
            Event::Rejected(RejectWhy::WrongPassword),
        ]
    );
    assert_eq!(
        d.env.story_of(A),
        [
            Event::Contact { inbound: true },
            Event::HsStarted { initiator: false },
            Event::Rejected(RejectWhy::WrongPassword),
        ]
    );
}

#[test]
fn no_answer_times_out_at_hs_timeout_after_ensure() {
    let a = Side::new(test_engine!(with_prs), A);
    a.e.mark_join_target(B);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    drain_jobs(a.e);
    a.flush(T0 + 100);
    a.flush(T0 + HS_TIMEOUT_MS - 1);
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert!(a.initiating(B));
    a.flush(T0 + HS_TIMEOUT_MS);
    assert_eq!(*a.env.failed.lock().unwrap(), [(FailKind::NoAnswer, true)]);
    assert_eq!(*a.env.failed_peers.lock().unwrap(), [B]);
    assert!(!a.initiating(B));
}

#[test]
fn resends_count_from_first_send() {
    let a = Side::new(test_engine!(with_prs), A);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    let inits = |a: &Side| {
        a.env
            .take_out()
            .iter()
            .filter(|p| p.hs_kind() == Some(INIT))
            .count()
    };
    a.flush(T0 + 20);
    assert_eq!(inits(&a), 0);
    drain_jobs(a.e);
    a.flush(T0 + 40);
    assert_eq!(inits(&a), 1);
    let mut at = Vec::new();
    for t in T0 + 41..T0 + 5000 {
        a.flush(t);
        if inits(&a) > 0 {
            at.push(t - T0);
        }
    }
    assert_eq!(at, [1040, 2040]);
}

#[test]
fn duplicate_init_answered_with_stored_reply() {
    let b = Side::new(test_engine!(with_prs), B);
    let init = init_bytes(0x1234);
    b.e.on_handshake(B, A, &init, T0, &b.env).unwrap();
    assert_eq!(drain_jobs(b.e), 1);
    b.flush(T0);
    let first = b.env.take_out();
    b.e.on_handshake(B, A, &init, T0 + 5, &b.env).unwrap();
    assert_eq!(drain_jobs(b.e), 0, "a duplicate makes no new job");
    b.flush(T0 + 5);
    let second = b.env.take_out();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].hs_kind(), Some(REPLY));
    let (Packet::Im { data: d1, .. }, Packet::Im { data: d2, .. }) = (&first[0], &second[0]) else {
        panic!()
    };
    assert_eq!(d1, d2);
}

#[test]
fn duplicate_confirm_answered_with_stored_accept() {
    let [a, b] = sides!(A, B);
    let confirm = Mutex::new(None);
    a.ensure(B, T0);
    settle(&[&a, &b], T0, &|p| {
        if p.hs_kind() == Some(CONFIRM) {
            *confirm.lock().unwrap() = Some(p.clone());
        }
        true
    });
    assert!(b.live(A).is_some());
    let Some(Packet::Im { data, .. }) = confirm.into_inner().unwrap() else {
        panic!()
    };
    let accepts = |b: &Side| -> Vec<Vec<u8>> {
        b.env
            .take_out()
            .into_iter()
            .filter(|p| p.hs_kind() == Some(ACCEPT))
            .map(|p| match p {
                Packet::Im { data, .. } => data,
                Packet::Dg { .. } => unreachable!(),
            })
            .collect()
    };
    b.e.on_handshake(B, A, &data, T0 + 1, &b.env).unwrap();
    assert_eq!(drain_jobs(b.e), 0);
    b.flush(T0 + 1);
    let again = accepts(&b);
    assert_eq!(again.len(), 1);
    b.e.on_handshake(B, A, &data, T0 + 2, &b.env).unwrap();
    b.flush(T0 + 2);
    assert_eq!(accepts(&b), again);
    assert!(b.live(A).is_some());
}

#[test]
fn lost_accept_recovered_by_implicit_accept() {
    let [a, b] = sides!(A, B);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    settle(&[&a, &b], T0, &|p| p.hs_kind() != Some(ACCEPT));
    assert!(b.live(A).is_some());
    assert!(a.live(B).is_none() && a.initiating(B));
    assert_eq!(b.send_dg(A, &[0x10, 1, 2, 3], T0 + 10), Sent::Sent(true));
    settle(&[&a, &b], T0 + 10, &all);
    assert!(knows_adr(&a, B));
    assert_eq!(*a.env.got_dg.lock().unwrap(), [vec![0x10, 1, 2, 3]]);
    assert!(agreed(&a, &b));
    a.flush(T0 + HS_TIMEOUT_MS + 1);
    assert!(a.env.failed.lock().unwrap().is_empty());
    let t2 = T0 + HS_TIMEOUT_MS + 2;
    let c = Side::new(test_engine!(with_prs), C);
    assert_eq!(a.ensure(c.local(), t2), Ensure::Started);
    settle(&[&a, &c], t2, &|p| p.hs_kind() != Some(ACCEPT));
    assert_eq!(c.send_im(A, b"hi", t2), Sent::Sent(true));
    round(&[&a, &c], t2, &all);
    assert!(a.live(c.local()).is_some());
    assert_eq!(a.env.got_im.lock().unwrap().len(), 1);
}

fn lose_accept(a: &Side, b: &Side) {
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    settle(&[a, b], T0, &|p| p.hs_kind() != Some(ACCEPT));
    assert!(b.live(A).is_some());
    assert!(a.live(B).is_none() && a.initiating(B));
}

fn still_awaiting_accept(a: &Side) {
    assert!(a.live(B).is_none());
    assert!(a.initiating(B));
}

#[test]
fn implicit_accept_im_refuses_wrong_sender_tamper_and_replay() {
    let [a, b] = sides!(A, B);
    lose_accept(&a, &b);
    assert_eq!(b.send_im(A, b"hi", T0 + 10), Sent::Sent(true));
    let [Packet::Im { data, .. }] = <[Packet; 1]>::try_from(b.env.take_out()).unwrap() else {
        panic!("no IM")
    };
    let open = |sender: u64, im_type: u8, wire: &[u8]| {
        let who = core::cell::Cell::new(Nick::UNKNOWN);
        let r =
            a.e.open_im_from(sender, im_type, wire, T0 + 10, &a.env, &who);
        (r, who.get())
    };
    let fire = |c| Err(OpenFail::Fire(c));
    assert_eq!(
        open(C, LOBBY_IM, &data),
        (fire(PeerAuthClass::ImIdentity), Nick::UNKNOWN)
    );
    still_awaiting_accept(&a);
    let mut forged = data.clone();
    forged[0] ^= 1;
    assert_eq!(
        open(B, LOBBY_IM, &forged),
        (fire(PeerAuthClass::ImTag), Nick::UNKNOWN)
    );
    assert_eq!(
        open(B, LOBBY_IM + 1, &data),
        (fire(PeerAuthClass::ImTag), Nick::UNKNOWN)
    );
    still_awaiting_accept(&a);
    let (r, who) = open(B, LOBBY_IM, &data);
    assert_eq!(r, Ok(2));
    assert!(agreed(&a, &b));
    assert!(!a.initiating(B));
    assert_ne!(who, Nick::UNKNOWN);
    assert_eq!(
        open(B, LOBBY_IM, &data),
        (fire(PeerAuthClass::ImReplay), who)
    );
}

#[test]
fn implicit_accept_datagram_refuses_conflicting_source() {
    let [a, b] = sides!(A, B);
    lose_accept(&a, &b);
    let payload = [0x10, 1, 2, 3];
    assert_eq!(b.send_dg(A, &payload, T0 + 10), Sent::Sent(true));
    let [Packet::Dg { data, .. }, Packet::Dg { data: ctl, .. }] =
        <[Packet; 2]>::try_from(b.env.take_out()).unwrap()
    else {
        panic!("no datagram")
    };
    let open_wire = |wire: &[u8], from: u64, game_owner: Option<u64>| {
        let tally = engine::Tally::default();
        let from = adr_key(from);
        let mut wire = wire.to_vec();
        let r = a.e.open_datagram_counted(
            A,
            Inbound::live(&from, engine::Reply::to(&from), game_owner),
            &mut wire,
            T0 + 10,
            &a.env,
            &|_, _| true,
            &tally,
        );
        (
            r.map(|n| wire[..n].to_vec()),
            tally.macs.get(),
            tally.who.get(),
        )
    };
    let open = |from, game_owner| open_wire(&data, from, game_owner);
    let conflict = Err(OpenFail::Fire(PeerAuthClass::DatagramIdentity));
    assert_eq!(open(B, Some(C)), (conflict.clone(), 0, Nick::UNKNOWN));
    still_awaiting_accept(&a);
    learn(&a, C, C, netauth::addrbook::Source::GameTable, T0);
    assert_eq!(open(C, None), (conflict, 0, Nick::UNKNOWN));
    still_awaiting_accept(&a);
    assert!(a.env.fires.lock().unwrap().is_empty());
    let mut forged = data.clone();
    forged[0] ^= 1;
    let mut forged_ctl = ctl;
    *forged_ctl.last_mut().unwrap() ^= 1;
    for (wire, macs) in [(&forged, 1), (&forged_ctl, 2)] {
        assert_eq!(
            open_wire(wire, B, Some(B)),
            (
                Err(OpenFail::Fire(PeerAuthClass::DatagramTag)),
                macs,
                Nick::UNKNOWN
            )
        );
        still_awaiting_accept(&a);
    }
    let (r, macs, who) = open(B, Some(B));
    assert_eq!((r, macs), (Ok(payload.to_vec()), 1));
    assert_ne!(who, Nick::UNKNOWN);
    assert!(agreed(&a, &b));
    assert!(knows_adr(&a, B));
}

#[test]
fn collision_lower_xuid_wins_and_attaches_queue_and_join_mark() {
    let [a, b] = sides!(A, B);
    b.e.mark_join_target(A);
    assert_eq!(b.send_im(A, b"join", T0), Sent::Queued);
    b.e.mark_join_target(0x0110_0001_0000_0077);
    assert_eq!(a.ensure(B, T0), Ensure::Started);
    drain_jobs(a.e);
    drain_jobs(b.e);
    a.flush(T0);
    b.flush(T0);
    let (oa, ob) = (a.env.take_out(), b.env.take_out());
    assert_eq!((oa.len(), ob.len()), (1, 1));
    b.receive_all(oa, T0);
    a.receive_all(ob, T0);
    assert!(a.initiating(B));
    assert!(!b.initiating(A));
    assert_eq!(b.pending(), (0, 1));
    settle(&[&a, &b], T0, &all);
    assert!(a.live(B).is_some() && b.live(A).is_some());
    assert_eq!(
        *a.env.got_im.lock().unwrap(),
        [(B, LOBBY_IM, b"join".to_vec())]
    );
    assert_eq!(b.live(A).unwrap().2, Kind::Member);

    let [c, d] = sides!(0x0110_0001_0000_0001, 0x0110_0001_0000_0002);
    c.password(b"one");
    d.password(b"two");
    d.e.mark_join_target(c.local());
    assert_eq!(d.ensure(c.local(), T0), Ensure::Started);
    d.e.mark_join_target(0x0110_0001_0000_0077);
    assert_eq!(c.ensure(d.local(), T0), Ensure::Started);
    settle(&[&c, &d], T0, &all);
    assert_eq!(*d.env.failed.lock().unwrap(), [(FailKind::BadAccept, true)]);
    assert_eq!(*d.env.failed_late.lock().unwrap(), [c.local()]);
}

#[test]
fn an_answer_never_confirmed_is_no_failure_once_connected() {
    let [a, b] = sides!(A, B);
    a.e.mark_join_target(B);
    assert_eq!(b.ensure(A, T0), Ensure::Started);
    drain_jobs(b.e);
    b.flush(T0);
    a.receive_all(b.env.take_out(), T0);
    drain_jobs(a.e);
    assert_eq!(a.send_im(B, b"hello", T0), Sent::Queued);
    drain_jobs(a.e);
    settle(&[&a, &b], T0, &all);
    assert!(agreed(&a, &b));
    assert_eq!(a.pending(), (0, 1));
    a.flush(T0 + HS_TIMEOUT_MS);
    assert_eq!(a.pending(), (0, 0));
    assert!(a.live(B).is_some());
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert_eq!(a.env.told(Event::TimedOut), 0);
}

#[test]
fn a_start_never_answered_is_no_failure_once_connected() {
    let [a, b] = sides!(A, B);
    a.e.mark_join_target(B);
    assert_eq!(b.ensure(A, T0), Ensure::Started);
    drain_jobs(b.e);
    b.flush(T0);
    a.receive_all(b.env.take_out(), T0);
    drain_jobs(a.e);
    assert_eq!(a.send_im(B, b"hello", T0), Sent::Queued);
    settle(&[&a, &b], T0, &|p| {
        !matches!(p, Packet::Im { from: A, data, .. }
            if matches!(HsMsg::decode(data), Ok(HsMsg::Init { .. })))
    });
    assert!(agreed(&a, &b));
    assert!(a.initiating(B));
    a.flush(T0 + HS_TIMEOUT_MS);
    assert!(!a.initiating(B));
    assert!(a.live(B).is_some());
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert_eq!(a.env.told(Event::TimedOut), 0);
}

#[test]
fn sybil_exhaustion() {
    let [b, h] = sides!(B, 0x0110_0001_0000_00AA);
    let mut replies = 0;
    let mut max_pool = 0;
    for i in 0..200u64 {
        let x = 0x0110_0001_1000_0000 + i;
        b.receive(
            Packet::Im {
                from: x,
                to: B,
                im_type: HS_IM_TYPE,
                data: init_bytes(1 + i as u32),
            },
            T0,
        );
        max_pool = max_pool.max(b.pending().1);
        if i % 8 == 7 {
            drain_jobs(b.e);
            b.flush(T0);
            replies += b
                .env
                .take_out()
                .iter()
                .filter(|p| p.hs_kind() == Some(REPLY))
                .count();
        }
    }
    assert!(max_pool <= HS_PENDING_RESP);
    assert_eq!(b.pending().1, HS_PENDING_RESP);
    assert!(replies <= RATE_INIT_GLOBAL_PER_S as usize, "{replies}");
    assert!(replies >= HS_PENDING_RESP);
    let fires = b.env.fires.lock().unwrap().clone();
    assert!(!fires.is_empty());
    assert!(fires.iter().all(|c| *c == PeerAuthClass::HandshakeRate));
    assert_eq!(b.ensure(h.local(), T0), Ensure::Started);
    settle(&[&b, &h], T0, &all);
    assert!(b.live(h.local()).is_some());
    assert!(b.pending().1 <= HS_PENDING_RESP);
}

#[test]
fn browse_load() {
    static HPRS: PrsState = PrsState::new();
    static HOSTS: [Engine; 18] = [const { Engine::new(&HPRS) }; 18];
    let a = Side::new(test_engine!(with_prs), A);
    let hosts: Vec<Side> = HOSTS
        .iter()
        .enumerate()
        .map(|(i, e)| Side::new((e, &HPRS), 0x0110_0001_2000_0000 + i as u64))
        .collect();
    let join = hosts[3].local();
    a.e.mark_join_target(join);
    let r: Vec<Ensure> = hosts.iter().map(|h| a.ensure(h.local(), T0)).collect();
    assert_eq!(
        r.iter().filter(|e| **e == Ensure::Started).count(),
        HS_PENDING_INIT
    );
    assert_eq!(
        &r[HS_PENDING_INIT..],
        [Ensure::Refused(Refusal::LocalBusy); 2]
    );
    let mut sides: Vec<&Side> = vec![&a];
    sides.extend(hosts.iter());
    settle(&sides, T0, &all);
    for h in &hosts[HS_PENDING_INIT..] {
        assert_eq!(a.ensure(h.local(), T0 + 1), Ensure::Started);
    }
    settle(&sides, T0 + 1, &all);
    for h in &hosts {
        let kind = a.live(h.local()).unwrap().2;
        let want = if h.local() == join {
            Kind::Member
        } else {
            Kind::Query
        };
        assert_eq!(kind, want);
    }
}

#[test]
fn joining_a_queried_peer_makes_its_session_a_member_session() {
    let [a, b, c] = sides!(A, B, C);
    established(&a, &b, T0);
    established(&a, &c, T0);
    assert_eq!(a.live(B).unwrap().2, Kind::Query);
    assert_eq!(a.live(c.local()).unwrap().2, Kind::Query);
    let before = a.live(B).unwrap();
    a.e.mark_join_target(B);
    let after = a.live(B).unwrap();
    assert_eq!(after.2, Kind::Member);
    assert_eq!((after.0, after.1, after.3), (before.0, before.1, before.3));
    assert_eq!(a.live(c.local()).unwrap().2, Kind::Query);
    assert_eq!(b.live(A).unwrap().2, Kind::Query);
}

#[test]
fn loss_under_spoofed_hints() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    prove(&a, &b, T0);
    let base_starts = a.env.started(true);
    let mut idx = 0x7000_0000u32;
    let mut forged = || {
        idx += 1;
        let mut d = vec![0x10, 4, 4, 4];
        d.extend_from_slice(&idx.to_le_bytes());
        d.extend_from_slice(&[1, 0, 0, 0]);
        d.extend_from_slice(&[0x5A; 8]);
        d
    };
    for i in 0..1000u64 {
        let now = T0 + i;
        if i % 10 == 0 {
            assert_eq!(b.send_dg(A, &[0x10, i as u8], now), Sent::Sent(true));
            round(&[&a, &b], now, &all);
        }
        let mut f = forged();
        let r = a.open_dg(&adr_key(B), &mut f, now);
        assert_eq!(r, Err(OpenFail::Fire(PeerAuthClass::DatagramNoSession)));
    }
    assert_eq!(
        a.env.got_dg.lock().unwrap().len(),
        100,
        "no authentic packet lost"
    );
    assert_eq!(a.env.started(true), base_starts, "no hint while B is live");
    assert!(!a.initiating(B));
    let quiet = T0 + 1000 + RECENT_AUTH_MS + 1;
    let mut starts = Vec::new();
    for step in 0..120u64 {
        let now = quiet + step * 100;
        let mut f = forged();
        let _ = a.open_dg(&adr_key(B), &mut f, now);
        let n = a.env.started(true);
        if n > base_starts + starts.len() {
            starts.push(now);
        }
        a.flush(now);
        a.env.take_out();
    }
    assert!(!starts.is_empty());
    assert!(
        starts
            .windows(2)
            .all(|w| w[1] - w[0] >= UNKNOWN_IDX_HINT_MS),
        "{starts:?}"
    );
}

#[test]
fn restart_replaces_after_install_only() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let (old_idx, ..) = a.live(B).unwrap();
    let b2 = Side::new(test_engine!(with_prs), B);
    assert_eq!(b2.ensure(A, T0 + 100), Ensure::Started);
    let mut seen_confirm = false;
    for _ in 0..16 {
        drain_jobs(a.e);
        drain_jobs(b2.e);
        a.flush(T0 + 100);
        b2.flush(T0 + 100);
        for p in b2.env.take_out() {
            if p.hs_kind() == Some(CONFIRM) {
                assert_eq!(a.live(B).unwrap().0, old_idx);
                seen_confirm = true;
            }
            a.receive(p, T0 + 100);
        }
        b2.receive_all(a.env.take_out(), T0 + 100);
    }
    assert!(seen_confirm);
    let (new_idx, ..) = a.live(B).unwrap();
    assert_ne!(new_idx, old_idx);
    assert!(matches!(
        a.state_of(old_idx),
        Some(SessionState::Retiring { .. })
    ));
    assert!(b2.live(A).is_some());
}

#[test]
fn rehandshake_uses_remembered_generation() {
    let [a, b] = sides!(A, B);
    let g1 = a.password(b"one");
    assert_eq!(b.password(b"one"), g1);
    a.env.members.lock().unwrap().push(B);
    b.env.members.lock().unwrap().push(A);
    established(&a, &b, T0);
    let g2 = a.password(b"two");
    b.password(b"two");
    assert_ne!(g1, g2);
    prove(&a, &b, T0);
    let later = T0 + 20_000;
    hint(&a, B, later);
    assert!(a.initiating(B));
    settle(&[&a, &b], later, &all);
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert_eq!(a.live(B).unwrap().3, g1);
    assert_eq!(b.live(A).unwrap().3, g1);
    let c = Side::new(test_engine!(with_prs), C);
    c.password(b"two");
    assert_eq!(a.ensure(c.local(), later), Ensure::Started);
    settle(&[&a, &c], later, &all);
    assert_eq!(a.live(c.local()).unwrap().3, g2);
}

#[test]
fn falls_back_to_current_after_confirm_failure() {
    let [a, b] = sides!(A, B);
    a.password(b"one");
    b.password(b"one");
    a.env.members.lock().unwrap().push(B);
    established(&a, &b, T0);
    prove(&a, &b, T0);
    let g2 = a.password(b"two");
    let b2 = Side::new(test_engine!(with_prs), B);
    b2.password(b"two");
    let later = T0 + 20_000;
    hint(&a, B, later);
    settle(&[&a, &b2], later, &all);
    assert!(a.env.failed.lock().unwrap().is_empty());
    assert_eq!(a.env.told(Event::Rejected(RejectWhy::WrongPassword)), 1);
    hint(&a, B, later + UNKNOWN_IDX_HINT_MS - 1);
    assert!(!a.initiating(B));
    hint(&a, B, later + UNKNOWN_IDX_HINT_MS);
    settle(&[&a, &b2], later + UNKNOWN_IDX_HINT_MS, &all);
    assert_eq!(a.live(B).unwrap().3, g2);
    assert!(b2.live(A).is_some());
}

#[test]
fn closed_session_forgets_the_peer_address() {
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    prove(&a, &b, T0);
    assert!(knows_adr(&a, B));
    a.flush(T0 + netauth::limits::SESSION_IDLE_MS + 10);
    assert!(a.live(B).is_none());
    assert_eq!(owner(&a, B), netauth::addrbook::Owner::None);
}

#[test]
fn password_change_is_reported_for_the_notice() {
    let a = Side::new(test_engine!(with_prs), A);
    a.flush(T0);
    assert_eq!(a.env.password_changes.load(Ordering::Relaxed), 0);
    a.password(b"new");
    let _ = a.ensure(B, T0 + 1);
    assert_eq!(a.env.password_changes.load(Ordering::Relaxed), 1);
    let _ = a.ensure(C, T0 + 2);
    assert_eq!(a.env.password_changes.load(Ordering::Relaxed), 1);
}

#[cfg(all(target_os = "linux", not(miri)))]
#[test]
fn a_closed_session_leaves_no_key_in_the_engine() {
    use std::os::unix::fs::FileExt;

    use netauth::session::Class;

    fn read(at: usize, n: usize) -> Vec<u8> {
        let mut b = vec![0; n];
        let mem = std::fs::File::open("/proc/self/mem").unwrap();
        mem.read_exact_at(&mut b, at as u64).unwrap();
        b
    }
    let keys = |s: &Side, peer| {
        let t = s.e.sessions.try_read().unwrap();
        let (_, l) = t.live_for(peer).unwrap();
        [Class::Datagram, Class::Instant]
            .map(|c| [l.send_key(c), l.recv_key(c)])
            .concat()
            .into_iter()
            .map(|k| read(std::ptr::from_ref(k).addr(), 16))
            .collect::<Vec<_>>()
    };
    let left = |s: &Side, keys: &[Vec<u8>]| {
        let b = read(std::ptr::from_ref(s.e).addr(), size_of_val(s.e));
        keys.iter()
            .map(|k| b.windows(16).filter(|w| w == k).count())
            .collect::<Vec<_>>()
    };
    let [a, b] = sides!(A, B);
    established(&a, &b, T0);
    let k = keys(&a, B);
    assert!(left(&a, &k).iter().chain(&left(&b, &k)).all(|n| *n > 0));
    for s in 1..=620 {
        a.flush(T0 + s * 1_000);
        b.flush(T0 + s * 1_000);
    }
    assert!(a.live(B).is_none() && b.live(A).is_none());
    assert_eq!((left(&a, &k), left(&b, &k)), (vec![0; 4], vec![0; 4]));
}
