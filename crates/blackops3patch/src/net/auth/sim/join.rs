// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::handshake::RejectReason;
use netauth::limits::{
    DG_LIMIT_IP, HS_TIMEOUT_MS, OLD_SESSION_GRACE_MS, PATH_GAP_MS, REKEY_AT, TRAILER,
};
use netauth::path::{Ctl, classify};
use netauth::session::{Kind, SessionState};
use netauth_engine::driver::FailKind;
use netauth_engine::engine::IDLE_TICK_MS;
use netauth_engine::event::{Event, Nick, PacketCount, RejectWhy};
use netauth_engine::refusal::Refusal;
use netauth_engine::testkit::fixture::INIT;

use super::*;

fn join(pw: Option<&[u8]>) -> (Net, usize, usize, (u64, u64)) {
    let (mut net, h, j) = Net::two(pw);
    let msg: Vec<u8> = (0..200u32).map(|i| (i * 7) as u8).collect();
    let t0 = net.now;
    assert!(net.send_im(j, xuid(1), LOBBY_IM, &msg));
    let mut live_at = None;
    for _ in 0..600 {
        net.frame();
        if live_at.is_none() && net.p(j).live(xuid(1)) {
            live_at = Some(net.now);
        }
        if !net.p(h).got.lock().unwrap().is_empty() {
            break;
        }
    }
    let live = live_at.expect("joined");
    let got = net.p(h).take_got();
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].from, got[0].im_type), (xuid(2), Some(LOBBY_IM)));
    assert_eq!(got[0].bytes, msg);
    (net, h, j, (live - t0, got[0].at - t0))
}

fn assert_latency(net: &Net, (live, delivered): (u64, u64)) {
    let rtt = 2 * net.link.p2p_ms;
    assert!(live >= 2 * rtt, "{live}");
    assert!(live <= 2 * rtt + 5 * FRAME_MS, "{live}");
    assert!(
        delivered <= live + net.link.p2p_ms + 2 * FRAME_MS,
        "{delivered}"
    );
}

fn datagrams_both_ways(net: &mut Net, h: usize, j: usize) {
    let (xh, xj) = (net.p(h).local, net.p(j).local);
    let big = game_dg(DG_LIMIT_IP - TRAILER, 3);
    let mut slack = game_dg(DG_LIMIT_IP, 5);
    slack[DG_LIMIT_IP - TRAILER..].fill(0);
    let frag = e0(xh, xj, &[0x42; 300]);
    let (ah, aj) = (net.p(h).adr, net.p(j).adr);
    for p in [&big, &slack, &frag] {
        assert_eq!(net.send_dg(j, &ah, p), 1);
    }
    let back = e0(xj, xh, &[0x24; 64]);
    assert_eq!(net.send_dg(h, &aj, &back), 1);
    net.frames(8);
    let bytes = |g: Vec<Got>| g.into_iter().map(|g| g.bytes).collect::<Vec<_>>();
    assert_eq!(bytes(net.p(h).take_got()), [big, slack, frag]);
    assert_eq!(bytes(net.p(j).take_got()), [back]);
}

#[test]
fn sim_join_public() {
    let (mut net, h, j, lat) = join(None);
    assert_latency(&net, lat);
    net.lobby(&[h, j]);
    datagrams_both_ways(&mut net, h, j);
    assert!(net.p(h).fires().is_empty() && net.p(j).fires().is_empty());
}

#[test]
fn sim_join_with_password() {
    let (mut net, h, j, lat) = join(Some(b"hunter2"));
    assert_latency(&net, lat);
    net.lobby(&[h, j]);
    datagrams_both_ways(&mut net, h, j);
    assert!(net.p(h).fires().is_empty() && net.p(j).fires().is_empty());
    assert_eq!(
        net.p(j).env().story_of(xuid(1)),
        [
            Event::Contact { inbound: false },
            Event::HsStarted { initiator: true },
            Event::Established,
        ]
    );
    assert_eq!(
        net.p(h).env().story_of(xuid(2)),
        [
            Event::Contact { inbound: true },
            Event::HsStarted { initiator: false },
            Event::Established,
        ]
    );
    let opened: Vec<Nick> = net
        .p(h)
        .env()
        .counts
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, c)| *c == PacketCount::Opened)
        .map(|(n, _)| *n)
        .collect();
    assert!(!opened.is_empty());
    assert!(
        opened
            .iter()
            .all(|n| *n != Nick::UNKNOWN && *n == opened[0])
    );
}

#[test]
fn sim_wrong_password_join_fails_cleanly() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"right"));
    let m = net.add(xuid(3), Some(b"right"));
    net.connect(m, h);
    net.lobby(&[h, m]);
    let j = net.add(xuid(2), Some(b"wrong"));
    net.p(j).e().mark_join_target(xuid(1));
    assert!(net.send_im(j, xuid(1), LOBBY_IM, b"join me"));
    assert_eq!(
        net.send_dg(j, &fixture::adr(xuid(1)), &e0(xuid(1), xuid(2), b"x")),
        1
    );
    net.until(400, |n| n.p(j).has_failed());
    assert_eq!(
        *net.p(j).env().failed.lock().unwrap(),
        [(FailKind::Rejected(RejectReason::ConfirmPassword), true)]
    );
    assert_eq!(net.p(h).fired(PeerAuthClass::HandshakeConfirm), 1);
    for (me, them) in [(j, xuid(1)), (h, xuid(2))] {
        assert_eq!(
            net.p(me).env().story_of(them).last(),
            Some(&Event::Rejected(RejectWhy::WrongPassword))
        );
    }
    net.frames(ms(HS_TIMEOUT_MS + IDLE_TICK_MS));
    assert!(net.p(h).take_got().iter().all(|g| g.from != xuid(2)));
    assert!(net.p(j).take_got().is_empty());
    assert!(!net.p(j).live(xuid(1)) && !net.p(h).live(xuid(2)));
    assert_eq!(net.p(j).s.pending(), (0, 0));
    assert_eq!(net.p(h).s.pending(), (0, 0));
    assert!(net.p(j).e().imq.try_lock().unwrap().is_empty());
    assert!(net.p(j).e().dgq.try_lock().unwrap().is_empty());
    let am = net.p(m).adr;
    assert_eq!(net.send_dg(h, &am, &game_dg(40, 1)), 1);
    net.frames(6);
    assert_eq!(net.p(m).take_got().len(), 1);
    assert!(net.p(m).fires().is_empty());
}

#[test]
fn sim_mid_match_join() {
    let (mut net, h, m1) = Net::two(Some(b"pw"));
    let m2 = net.add(xuid(3), Some(b"pw"));
    net.connect(m1, h);
    net.connect(m2, h);
    net.lobby(&[h, m1, m2]);
    net.connect(m1, m2);
    let n = net.add(xuid(4), Some(b"pw"));
    net.connect(n, h);
    net.lobby(&[h, m1, m2, n]);
    let host_hs = net.log.len();
    let at_host = |net: &Net| {
        net.log[host_hs..]
            .iter()
            .filter(|(_, w)| match w {
                Wire::Im { from, to, .. } => {
                    w.hs_kind().is_some() && (*from == xuid(1) || *to == xuid(1))
                }
                _ => false,
            })
            .count()
    };
    let an = net.p(n).adr;
    for (m, seed) in [(m1, 1u8), (m2, 2)] {
        let voice = e0(xuid(4), net.p(m).local, &[seed; 120]);
        assert_eq!(net.send_dg(m, &an, &voice), 1);
    }
    net.until(200, |net| net.p(n).got.lock().unwrap().len() >= 2);
    let got = net.p(n).take_got();
    assert_eq!(got.len(), 2);
    for g in &got {
        assert_eq!(
            g.bytes,
            e0(
                xuid(4),
                g.from,
                &[if g.from == xuid(2) { 1 } else { 2 }; 120]
            )
        );
    }
    for m in [m1, m2] {
        assert!(net.p(m).live(xuid(4)) && net.p(n).live(net.p(m).local));
    }
    assert_eq!(at_host(&net), 0);
    assert_eq!(net.p(h).sessions(), [xuid(2), xuid(3), xuid(4)]);
}

#[test]
fn sim_host_migration() {
    let (mut net, h, m1) = Net::two(None);
    let m2 = net.add(xuid(3), None);
    net.connect(m1, h);
    net.connect(m2, h);
    net.lobby(&[h, m1, m2]);
    net.connect(m2, m1);
    let inits = net.hs_count(INIT);
    net.peers[h].online.store(false, Ordering::Relaxed);
    net.lobby(&[m1, m2]);
    let (a1, a2) = (net.p(m1).adr, net.p(m2).adr);
    let bw = b"\xFF\xFF\xFF\xFFmigrateBandwidthTest 1 2 3".to_vec();
    let start = b"\xFF\xFF\xFF\xFFstartMigrate".to_vec();
    assert_eq!(net.send_dg(m2, &a1, &bw), 1);
    assert_eq!(net.send_dg(m1, &a2, &start), 1);
    for i in 0..30u8 {
        net.send_dg(m2, &a1, &e0(xuid(2), xuid(3), &[i; 40]));
        net.send_dg(m1, &a2, &game_dg(100, i));
        net.frame();
    }
    net.frames(6);
    let g1 = net.p(m1).take_got();
    let g2 = net.p(m2).take_got();
    assert_eq!(g1[0].bytes, bw);
    assert_eq!(g2[0].bytes, start);
    assert_eq!((g1.len(), g2.len()), (31, 31));
    assert_eq!(net.hs_count(INIT), inits, "no new handshake");
    for p in [m1, m2] {
        assert_eq!(net.p(p).refused(Refusal::DatagramUnresolved), 0);
        assert!(net.p(p).fires().is_empty());
    }
}

#[test]
fn sim_lobby_to_game() {
    let (mut net, h, j) = Net::lobby_of_two(Some(b"pw"));
    let inits = net.hs_count(INIT);
    let (ah, aj) = (net.p(h).adr, net.p(j).adr);
    assert_eq!(net.send_dg(j, &ah, b"\xFF\xFF\xFF\xFFgetchallenge"), 1);
    assert_eq!(
        net.send_dg(h, &aj, b"\xFF\xFF\xFF\xFFchallengeResponse 1234"),
        1
    );
    assert_eq!(
        net.send_dg(j, &ah, b"\xFF\xFF\xFF\xFFconnect \"\\name\\j\""),
        1
    );
    assert_eq!(net.send_dg(h, &aj, b"\xFF\xFF\xFF\xFFconnectResponse"), 1);
    for i in 0..120u8 {
        net.send_dg(j, &ah, &e0(xuid(1), xuid(2), &[i; 60]));
        net.send_dg(h, &aj, &e0(xuid(2), xuid(1), &[i; 900]));
        net.frame();
    }
    net.frames(6);
    assert_eq!(net.p(h).take_got().len(), 2 + 120);
    assert_eq!(net.p(j).take_got().len(), 2 + 120);
    assert_eq!(net.hs_count(INIT), inits, "no new handshake");
    for p in [h, j] {
        assert_eq!(net.p(p).refused(Refusal::DatagramUnresolved), 0);
        assert!(net.p(p).fires().is_empty());
    }
}

fn captured(net: &Net, from: usize, to: usize) -> Vec<Wire> {
    let (src, dst) = (net.p(from).adr, net.p(to).adr);
    net.log
        .iter()
        .filter(|(_, w)| matches!(w, Wire::Dg { src: s, dst: d, .. } if *s == src && *d == dst))
        .map(|(_, w)| w.clone())
        .collect()
}

#[test]
fn sim_restart() {
    let (mut net, h, j) = Net::lobby_of_two(Some(b"pw"));
    let ah = net.p(h).adr;
    for i in 0..10u8 {
        net.send_dg(j, &ah, &game_dg(80, i));
    }
    net.frames(6);
    net.p(h).take_got();
    let old = captured(&net, j, h);
    let (old_idx, _, _, old_gen) = net.p(h).s.live(xuid(2)).unwrap();
    net.p(h).s.password(b"pw2");
    net.restart(j, Some(b"pw"));
    assert_eq!(net.send_dg(j, &ah, &game_dg(80, 99)), 1);
    net.until(200, |n| {
        n.p(j).live(xuid(1)) && !n.p(h).got.lock().unwrap().is_empty()
    });
    let (new_idx, _, _, new_gen) = net.p(h).s.live(xuid(2)).unwrap();
    assert_ne!(new_idx, old_idx);
    assert_eq!(new_gen, old_gen);
    assert_eq!(net.p(h).take_got()[0].bytes, game_dg(80, 99));
    for w in old.iter().take(5) {
        net.inject(j, w.clone());
    }
    net.frames(6);
    net.frames(ms(OLD_SESSION_GRACE_MS + IDLE_TICK_MS));
    assert!(net.p(h).s.state_of(old_idx).is_none());
    for w in old.iter().skip(5) {
        net.inject(j, w.clone());
    }
    net.frames(6);
    assert!(net.p(h).take_got().is_empty());
    assert!(net.p(h).fired(PeerAuthClass::DatagramReplay) >= 1);
    assert!(net.p(h).fired(PeerAuthClass::DatagramNoSession) >= 5);
}

#[test]
fn sim_host_restart() {
    let (mut net, h, j) = Net::two(Some(b"pw"));
    net.connect(j, h);
    net.frames(ms(30_000));
    net.restart(h, Some(b"pw"));
    net.send_im(j, xuid(1), LOBBY_IM, b"one request");
    net.frames(ms(5_000));
    let got = net.p(h).take_got();
    assert_eq!(got.len(), 1, "once, without the game asking again");
    assert_eq!(got[0].bytes, b"one request");
    assert!(net.p(j).live(xuid(1)) && net.p(h).live(xuid(2)));
}

#[test]
fn sim_rekey() {
    let (mut net, a, b) = Net::two(Some(b"pw"));
    net.connect(a, b);
    net.lobby(&[a, b]);
    let (old_idx, ..) = net.p(b).s.live(xuid(1)).unwrap();
    let (a_old, ..) = net.p(a).s.live(xuid(2)).unwrap();
    {
        let t = net.p(a).e().sessions.try_read().unwrap();
        t.live_for(xuid(2))
            .unwrap()
            .1
            .set_counters_for_test(REKEY_AT - 3);
    }
    let ab = net.p(b).adr;
    let mut sent = Vec::new();
    for i in 0..60u8 {
        let p = game_dg(64, i * 2);
        assert_eq!(net.send_dg(a, &ab, &p), 1);
        sent.push(p);
        net.frame();
    }
    net.frames(6);
    let (new_idx, ..) = net.p(b).s.live(xuid(1)).unwrap();
    assert_ne!(new_idx, old_idx);
    assert_eq!(
        net.p(b)
            .take_got()
            .into_iter()
            .map(|g| g.bytes)
            .collect::<Vec<_>>(),
        sent
    );
    assert!(matches!(
        net.p(a).s.state_of(a_old),
        Some(SessionState::Retiring { .. }) | None
    ));
    net.frames(ms(OLD_SESSION_GRACE_MS + IDLE_TICK_MS));
    assert!(net.p(a).s.state_of(a_old).is_none());
    assert!(net.p(b).fires().is_empty());
    for (me, them) in [(a, xuid(2)), (b, xuid(1))] {
        let story = net.p(me).env().story_of(them);
        assert_eq!(
            story.iter().filter(|e| **e == Event::Rekeyed).count(),
            1,
            "{story:?}"
        );
        assert!(!story.contains(&Event::Expired) && !story.contains(&Event::Evicted));
    }
}

#[test]
fn sim_replay_across_sessions() {
    let (mut net, a, b) = Net::two(None);
    net.connect(a, b);
    net.lobby(&[a, b]);
    let ab = net.p(b).adr;
    net.send_dg(a, &ab, &game_dg(50, 1));
    net.send_im(a, xuid(2), LOBBY_IM, b"first session");
    net.frames(6);
    net.p(b).take_got();
    let caps: Vec<Wire> = net
        .log
        .iter()
        .filter(|(_, w)| match w {
            Wire::Im { from, im_type, .. } => *from == xuid(1) && *im_type == LOBBY_IM,
            Wire::Dg { dst, .. } => *dst == ab,
        })
        .map(|(_, w)| w.clone())
        .collect();
    assert!(caps.len() >= 3);
    net.restart(a, None);
    net.restart(b, None);
    net.connect(a, b);
    let fires = net.p(b).fires().len();
    for w in &caps {
        net.inject(a, w.clone());
    }
    net.send_dg(a, &ab, &game_dg(50, 2));
    let dup = net.log.last().unwrap().1.clone();
    net.inject(a, dup);
    net.frames(6);
    let got = net.p(b).take_got();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].bytes, game_dg(50, 2));
    let new: Vec<PeerAuthClass> = net.p(b).fires()[fires..].to_vec();
    assert_eq!(new.len(), caps.len() + 1);
    assert!(new.iter().all(|c| matches!(
        c,
        PeerAuthClass::DatagramNoSession
            | PeerAuthClass::ImNoSession
            | PeerAuthClass::DatagramReplay
    )));
    assert_eq!(
        new.iter()
            .filter(|c| **c == PeerAuthClass::DatagramReplay)
            .count(),
        1
    );
}

#[test]
fn sim_password_change_keeps_members() {
    let (mut net, h, m) = Net::lobby_of_two(Some(b"one"));
    let (old_idx, _, _, g1) = net.p(h).s.live(xuid(2)).unwrap();
    let inits = net.hs_count(INIT);
    let g2 = net.p(h).s.password(b"two");
    assert_ne!(g1, g2);
    let (ah, am) = (net.p(h).adr, net.p(m).adr);
    for i in 0..10u8 {
        net.send_dg(m, &ah, &game_dg(40, i));
        net.send_dg(h, &am, &game_dg(40, i));
        net.frame();
    }
    net.frames(6);
    assert_eq!(net.p(h).take_got().len(), 10);
    assert_eq!(net.p(m).take_got().len(), 10);
    assert_eq!(net.hs_count(INIT), inits);
    {
        let t = net.p(h).e().sessions.try_read().unwrap();
        t.live_for(xuid(2))
            .unwrap()
            .1
            .set_counters_for_test(REKEY_AT);
    }
    net.send_dg(h, &am, &game_dg(40, 77));
    net.until(200, |n| {
        n.p(h).s.live(xuid(2)).is_some_and(|l| l.0 != old_idx)
    });
    assert!(net.hs_count(INIT) > inits);
    let story = net.p(h).env().story_of(xuid(2));
    assert!(story.contains(&Event::Rekeyed), "{story:?}");
    net.frames(40);
    assert_eq!(net.p(h).s.live(xuid(2)).unwrap().3, g1);
    assert!(!net.p(h).has_failed());
    let n1 = net.add(xuid(3), Some(b"one"));
    net.send_im(n1, xuid(1), LOBBY_IM, b"old pw");
    net.until(400, |n| n.p(n1).has_failed());
    assert!(!net.p(n1).live(xuid(1)));
    let n2 = net.add(xuid(4), Some(b"two"));
    net.connect(n2, h);
    assert_eq!(net.p(h).s.live(xuid(4)).unwrap().3, g2);
    net.restart(m, Some(b"two"));
    net.send_im(m, xuid(1), LOBBY_IM, b"back");
    net.until(400, |n| n.p(m).has_failed());
    assert_eq!(
        *net.p(m).env().failed.lock().unwrap(),
        [(FailKind::Rejected(RejectReason::ConfirmPassword), false)]
    );
    net.send_im(m, xuid(1), LOBBY_IM, b"again");
    net.until(400, |n| n.p(m).live(xuid(1)));
    assert_eq!(net.p(h).s.live(xuid(2)).unwrap().3, g2);
    assert_eq!(net.p(h).s.live(xuid(2)).unwrap().2, Kind::Member);
}

fn is_control(d: &[u8], kind: Ctl) -> bool {
    classify(d).is_some_and(|c| c.ctl == kind)
}

#[test]
fn sim_first_datagrams_wait_for_the_path_proof() {
    let mut last = 0u64;
    for lose in 0..=3usize {
        let (mut net, h, j) = Net::two(None);
        net.connect(j, h);
        let ah = net.p(h).adr;
        let lost = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = lost.clone();
        net.tap = Box::new(move |w, from| match w {
            Wire::Dg { data, .. }
                if from == j && count.get() < lose && is_control(data, Ctl::Response) =>
            {
                count.set(count.get() + 1);
                Tap::Drop
            }
            _ => Tap::Pass,
        });
        let t0 = net.now;
        let join = e0(xuid(1), xuid(2), &[0x42; 40]);
        let mut at = None;
        for _ in 0..400 {
            assert_eq!(net.send_dg(j, &ah, &join), 1);
            net.frame();
            if !net.p(h).got.lock().unwrap().is_empty() {
                at = Some(net.now - t0);
                break;
            }
        }
        let at = at.expect("delivered");
        assert_eq!(lost.get(), lose);
        let since = at - last;
        if lose == 0 {
            assert!((2 * net.link.dg_ms..=300).contains(&at), "{at} ms");
        } else {
            let gap = PATH_GAP_MS..=PATH_GAP_MS + 4 * FRAME_MS;
            assert!(gap.contains(&since), "{lose} lost: {since} ms more");
        }
        assert!(net.p(h).fires().is_empty() && net.p(j).fires().is_empty());
        assert!(net.p(h).refused(Refusal::PathUnverified) > 0);
        last = at;
    }
}

#[test]
fn sim_a_join_request_sent_once_reaches_the_host() {
    for (lose_first_challenge, within) in [(false, 0..=300), (true, PATH_GAP_MS..=700)] {
        let (mut net, h, j) = Net::two(None);
        net.connect(j, h);
        let ah = net.p(h).adr;
        let lost = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = lost.clone();
        net.tap = Box::new(move |w, from| match w {
            Wire::Dg { data, .. }
                if from == h
                    && lose_first_challenge
                    && !seen.get()
                    && is_control(data, Ctl::Challenge) =>
            {
                seen.set(true);
                Tap::Drop
            }
            _ => Tap::Pass,
        });
        let t0 = net.now;
        let join = e0(xuid(1), xuid(2), &[0x42; 40]);
        let next = e0(xuid(1), xuid(2), &[0x43; 40]);
        assert_eq!(net.send_dg(j, &ah, &join), 1);
        net.frame();
        assert_eq!(net.send_dg(j, &ah, &next), 1);
        net.frames(ms(2000));
        assert_eq!(lost.get(), lose_first_challenge);
        let got = net.p(h).take_got();
        let bytes: Vec<&[u8]> = got.iter().map(|g| &g.bytes[..]).collect();
        assert_eq!(bytes, [&join[..], &next[..]], "{lose_first_challenge}");
        let at = got[0].at - t0;
        assert!(within.contains(&at), "{lose_first_challenge}: {at} ms");
        assert!(net.p(h).fires().is_empty() && net.p(j).fires().is_empty());
        assert_eq!(net.p(h).env().told(Event::AddressVerified), 1);
        assert_eq!(net.p(h).refused(Refusal::HeldStale), 0);
    }
}

#[test]
fn the_mark_is_set_on_the_thread_that_assembles() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let peers = [net.add(xuid(2), None), net.add(xuid(3), None)];
    let ah = net.p(h).adr;
    for &p in &peers {
        net.connect(p, h);
    }
    net.lobby(&[h, peers[0], peers[1]]);
    for (n, &p) in (0u8..).zip(&peers) {
        let from = net.p(p).local;
        assert_eq!(net.send_dg(p, &ah, &record(xuid(1), from, &[n; 40])), 1);
        assert_eq!(net.send_dg(p, &ah, &game_dg(40, n)), 1);
    }
    net.frames(ms(1000));
    let mut got = net.p(h).take_got();
    got.retain(|g| g.bytes[0] == netauth::geometry::E0_MARKER);
    assert_eq!(got.len(), 2, "the datagrams read after them took nothing");
    assert_eq!(sender::current(), Sender::Unknown, "the receiving thread");
    let read = std::thread::spawn(move || {
        assemble(&got, 0, |m| {
            let elsewhere = std::thread::spawn(sender::current).join().unwrap();
            assert_eq!(elsewhere, Sender::Unknown);
            (m.bytes[0], m.sender)
        })
    });
    let (mut read, refused) = read.join().unwrap();
    read.sort_unstable_by_key(|r| r.0);
    assert_eq!(
        read,
        [(0, Sender::Peer(xuid(2))), (1, Sender::Peer(xuid(3)))]
    );
    assert_eq!(refused, 0);
}

#[test]
fn sim_only_a_friends_own_request_brings_a_party() {
    use crate::net::vouch::{Vouched, on_party};
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let (friend, stranger) = (net.add(xuid(2), None), net.add(xuid(3), None));
    let ah = net.p(h).adr;
    for p in [friend, stranger] {
        net.connect(p, h);
    }
    for p in [friend, stranger] {
        let from = net.p(p).local;
        let request = record(xuid(1), from, &[from as u8; 60]);
        assert_eq!(net.send_dg(p, &ah, &request), 1);
    }
    net.frames(ms(1000));
    let got = net.p(h).take_got();
    assert_eq!(got.len(), 2, "both hold a session");

    let vouched = Vouched::new();
    let (read, _) = assemble(&got, 0, |m| {
        let Sender::Peer(leader) = m.sender else {
            panic!("no sender");
        };
        let party = [leader, xuid(10 + leader % 10)];
        on_party(leader, party.into_iter(), |x| x == xuid(2), &vouched, T0);
    });
    assert_eq!(read.len(), 2);
    let brought = |n| vouched.holds(xuid(n), T0);
    assert!(brought(10 + xuid(2) % 10), "the friend's party is expected");
    assert!(!brought(10 + xuid(3) % 10), "the stranger's is not");
}
