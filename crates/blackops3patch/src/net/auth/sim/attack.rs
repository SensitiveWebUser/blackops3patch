// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;

use netauth::cpace::{Mode, Scalar32};
use netauth::handshake::{HsMsg, RejectReason, initiator_start};
use netauth::limits::{
    DG_LIMIT_DW, HS_MAX, HS_PENDING_INIT, HS_PENDING_RESP, HS_TIMEOUT_MS, RATE_INIT_PER_PEER,
    TRAILER,
};
use netauth::pool::CONFIRM_WAIT_MS;
use netauth_engine::driver::FailKind;
use netauth_engine::refusal::Refusal;
use netauth_engine::testkit::fixture::{ACCEPT, CONFIRM, INIT, REJECT, REPLY, init_bytes};

use super::*;

fn stranger_public(seed: u8) -> netauth::cpace::Public {
    let (_, m) = initiator_start(
        1,
        2,
        1,
        Mode::NoPassword,
        b"",
        Scalar32::from_random([seed; 32]),
    );
    match m {
        HsMsg::Init { ya, .. } => ya,
        _ => unreachable!(),
    }
}

fn inject_init(net: &mut Net, via: usize, from: u64, to: u64, idx_i: u32) {
    net.inject(
        via,
        Wire::Im {
            from,
            to,
            im_type: HS_IM_TYPE,
            data: init_bytes(idx_i),
        },
    );
}

fn hs_msgs(net: &Net, kind: u8) -> Vec<(u64, u64, HsMsg)> {
    net.log
        .iter()
        .filter_map(|(_, w)| match w {
            Wire::Im { from, to, data, .. } if w.hs_kind() == Some(kind) => {
                HsMsg::decode(data).ok().map(|m| (*from, *to, m))
            }
            _ => None,
        })
        .collect()
}

fn hs_bytes(m: &HsMsg) -> Vec<u8> {
    let mut b = [0u8; HS_MAX];
    let n = m.encode(&mut b);
    b[..n].to_vec()
}

fn send_from(net: &mut Net, i: usize, adr: [u8; NETADR_LEN], to: &[u8; NETADR_LEN], p: &[u8]) {
    let own = net.peers[i].adr;
    net.peers[i].adr = adr;
    net.send_dg(i, to, p);
    net.peers[i].adr = own;
}

#[test]
fn sim_member_forgery() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"pw"));
    let m1 = net.add(xuid(2), Some(b"pw"));
    let m2 = net.add(xuid(3), Some(b"pw"));
    net.connect(m1, h);
    net.connect(m2, h);
    net.lobby(&[h, m1, m2]);
    let (ah, a1) = (net.p(h).adr, net.p(m1).adr);
    assert_eq!(net.send_dg(m2, &ah, &e0(xuid(1), xuid(2), &[9; 40])), 1);
    send_from(&mut net, m2, a1, &ah, &game_dg(40, 9));
    net.send_im(m2, xuid(1), LOBBY_IM, b"as m1");
    let Some((
        _,
        Wire::Im {
            to, im_type, data, ..
        },
    )) = net.log.last().cloned()
    else {
        panic!()
    };
    net.tap = Box::new(|w, _| match w {
        Wire::Im { from, .. } if *from == xuid(3) => Tap::Drop,
        _ => Tap::Pass,
    });
    net.inject(
        m2,
        Wire::Im {
            from: xuid(2),
            to,
            im_type,
            data,
        },
    );
    net.frames(6);
    assert!(net.p(h).take_got().is_empty());
    assert_eq!(net.p(h).fired(PeerAuthClass::DatagramIdentity), 2);
    assert_eq!(net.p(h).fired(PeerAuthClass::ImIdentity), 1);
    net.send_dg(m1, &ah, &game_dg(40, 1));
    net.send_im(m1, xuid(1), LOBBY_IM, b"me");
    net.frames(6);
    assert_eq!(net.p(h).take_got().len(), 2);
}

#[test]
fn sim_spoofing_member_cannot_squat_a_join() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let m = net.add(xuid(2), None);
    let j = net.add(xuid(3), None);
    net.connect(m, h);
    net.lobby(&[h, m]);
    let (ah, aj) = (net.p(h).adr, net.p(j).adr);
    let inits = net.hs_count(INIT);
    for i in 0..20u8 {
        send_from(&mut net, m, aj, &ah, &game_dg(30, i));
        net.frame();
    }
    assert!(net.p(h).take_got().is_empty());
    assert_eq!(net.hs_count(INIT), inits);
    let owner = |net: &Net| {
        net.p(h)
            .e()
            .addr
            .try_lock()
            .unwrap()
            .owner(&adr_key(&aj).unwrap())
    };
    assert!(owner(&net) == netauth::addrbook::Owner::None);
    net.connect(j, h);
    let joiner: Vec<Vec<u8>> = (0..40u8).map(|i| e0(xuid(1), xuid(3), &[i; 30])).collect();
    for (i, p) in (0..40u8).zip(&joiner) {
        send_from(&mut net, m, aj, &ah, &game_dg(30, i));
        assert_eq!(net.send_dg(j, &ah, p), 1);
        net.frame();
    }
    net.frames(10);
    let got: Vec<Vec<u8>> = net.p(h).take_got().into_iter().map(|g| g.bytes).collect();
    assert!(!got.is_empty());
    assert!(
        got.iter().all(|g| joiner.contains(g)),
        "a spoofed datagram was delivered"
    );
    assert!(matches!(owner(&net), netauth::addrbook::Owner::Xuid(x, _) if x == xuid(3)));
    assert!(net.p(h).fired(PeerAuthClass::DatagramIdentity) > 0);
}

#[test]
fn sim_outsider_claims_member_address() {
    let mut net = Net::new();
    let b = net.add(xuid(1), None);
    let m = net.add(xuid(2), None);
    let o = net.add(xuid(99), None);
    net.connect(m, b);
    net.lobby(&[b, m]);
    net.connect(o, b);
    *net.p(o).table.lock().unwrap() = vec![(xuid(1), adr_key(&net.p(b).adr))];
    let (ab, am) = (net.p(b).adr, net.p(m).adr);
    let got = |net: &mut Net| net.p(b).take_got().len();
    send_from(&mut net, o, am, &ab, &game_dg(30, 1));
    net.frames(6);
    assert_eq!(got(&mut net), 0);
    net.send_dg(m, &ab, &game_dg(30, 2));
    net.frames(6);
    assert_eq!(got(&mut net), 1);
    net.p(b).table.lock().unwrap().clear();
    send_from(&mut net, o, am, &ab, &game_dg(30, 3));
    net.frames(6);
    assert_eq!(got(&mut net), 0);
    assert_eq!(net.p(b).fired(PeerAuthClass::DatagramIdentity), 2);
    let fresh = fixture::adr(0x55);
    let held = net.p(b).refused(Refusal::PathUnverified);
    send_from(&mut net, o, fresh, &ab, &game_dg(30, 8));
    send_from(&mut net, m, fresh, &ab, &game_dg(30, 5));
    net.frames(6);
    assert!(net.p(b).take_got().is_empty());
    assert_eq!(net.p(b).refused(Refusal::PathUnverified), held + 2);
    assert!(
        net.p(b)
            .e()
            .addr
            .try_lock()
            .unwrap()
            .owner(&adr_key(&fresh).unwrap())
            == netauth::addrbook::Owner::None
    );
    *net.p(b).table.lock().unwrap() = vec![(xuid(2), adr_key(&fresh))];
    send_from(&mut net, m, fresh, &ab, &game_dg(30, 6));
    send_from(&mut net, o, fresh, &ab, &game_dg(30, 10));
    net.frames(6);
    let g: Vec<Vec<u8>> = net.p(b).take_got().into_iter().map(|g| g.bytes).collect();
    assert_eq!(g, [game_dg(30, 5), game_dg(30, 6)]);
    let inits = net.hs_count(INIT);
    for i in 0..50u8 {
        net.inject(
            o,
            Wire::Dg {
                src: am,
                dst: ab,
                data: game_dg(40, i),
            },
        );
    }
    net.frames(6);
    assert_eq!(net.hs_count(INIT), inits);
    assert!(net.p(b).take_got().is_empty());
}

#[test]
fn sim_mitm_reply_substitution() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"secret"));
    let j = net.add(xuid(2), Some(b"secret"));
    net.tap = Box::new(|w, _| match w {
        Wire::Im {
            from,
            to,
            im_type,
            data,
        } if w.hs_kind() == Some(REPLY) => {
            let Ok(HsMsg::Reply { idx_i, idx_r, .. }) = HsMsg::decode(data) else {
                return Tap::Pass;
            };
            let m = HsMsg::Reply {
                idx_i,
                idx_r,
                yb: stranger_public(3),
            };
            Tap::Replace(Wire::Im {
                from: *from,
                to: *to,
                im_type: *im_type,
                data: hs_bytes(&m),
            })
        }
        _ => Tap::Pass,
    });
    net.send_im(j, xuid(1), LOBBY_IM, b"join");
    net.frames(ms(HS_TIMEOUT_MS + 1000));
    assert!(!net.p(j).live(xuid(1)) && !net.p(h).live(xuid(2)));
    assert!(net.p(h).take_got().is_empty());
    assert!(net.p(h).fired(PeerAuthClass::HandshakeConfirm) >= 1);
}

#[test]
fn sim_mitm_forged_reply_from_third_party() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"secret"));
    let j = net.add(xuid(2), Some(b"secret"));
    let x = net.add(xuid(66), Some(b"secret"));
    net.send_im(j, xuid(1), LOBBY_IM, b"join");
    net.frames(4);
    let idx_i = hs_msgs(&net, INIT)
        .into_iter()
        .find_map(|(_, _, m)| match m {
            HsMsg::Init { idx_i, .. } => Some(idx_i),
            _ => None,
        })
        .unwrap();
    let fake = HsMsg::Reply {
        idx_i,
        idx_r: 77,
        yb: stranger_public(4),
    };
    net.inject(
        x,
        Wire::Im {
            from: xuid(66),
            to: xuid(2),
            im_type: HS_IM_TYPE,
            data: hs_bytes(&fake),
        },
    );
    net.until(200, |n| {
        n.p(j).live(xuid(1)) && !n.p(h).got.lock().unwrap().is_empty()
    });
    assert!(!net.p(j).live(xuid(66)));
    assert_eq!(net.p(h).take_got()[0].bytes, b"join");
}

#[test]
fn sim_mitm_sender_spoof() {
    for (pw, guess, wins) in [
        (Some(&b"secret"[..]), Some(&b"wrong"[..]), false),
        (Some(&b"secret"[..]), Some(&b"secret"[..]), true),
        (None, None, true),
    ] {
        let mut net = Net::new();
        let _h = net.add(xuid(1), pw);
        let j = net.add(xuid(2), pw);
        let x = net.add(xuid(1), guess);
        net.tap = Box::new(move |w, _| match w {
            Wire::Im { from, to, .. } if *from == xuid(2) && *to == xuid(1) => Tap::To(x),
            _ => Tap::Pass,
        });
        net.send_im(j, xuid(1), LOBBY_IM, b"for the host");
        net.frames(ms(HS_TIMEOUT_MS + 1000));
        let got = net.p(x).take_got();
        if wins {
            assert!(net.p(j).live(xuid(1)));
            assert_eq!(got.len(), 1);
        } else {
            assert!(!net.p(j).live(xuid(1)));
            assert!(got.is_empty());
            assert_eq!(net.p(x).fired(PeerAuthClass::HandshakeConfirm), 1);
            assert!(
                net.p(j)
                    .env()
                    .failed
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|f| f.0 == FailKind::Rejected(RejectReason::ConfirmPassword))
            );
        }
    }
}

#[test]
fn sim_browse_with_password_exposure() {
    let mut net = Net::new();
    let v = net.add(xuid(1), Some(b"secret"));
    let right = 7usize;
    let hosts: Vec<usize> = (0..18u64)
        .map(|i| {
            let guess = if i as usize == right {
                b"secret".to_vec()
            } else {
                format!("guess{i}").into_bytes()
            };
            net.add(xuid(100 + i), Some(&guess))
        })
        .collect();
    let mut left = Vec::new();
    for &hst in &hosts {
        if !net.send_im(v, net.p(hst).local, LOBBY_IM, b"info?") {
            left.push(hst);
        }
    }
    assert_eq!(left.len(), hosts.len() - HS_PENDING_INIT);
    net.frames(ms(HS_TIMEOUT_MS));
    for &hst in &left {
        assert!(net.send_im(v, net.p(hst).local, LOBBY_IM, b"info?"));
    }
    net.frames(ms(HS_TIMEOUT_MS));
    for (i, &hst) in hosts.iter().enumerate() {
        let wrong = net.p(hst).fired(PeerAuthClass::HandshakeConfirm);
        let ok = usize::from(net.p(hst).live(xuid(1)));
        assert_eq!(wrong + ok, 1, "host {i}");
        assert_eq!(ok == 1, i == right);
    }
    let confirms: HashSet<u32> = hs_msgs(&net, CONFIRM)
        .into_iter()
        .filter_map(|(from, _, m)| match m {
            HsMsg::Confirm { idx_i, .. } if from == xuid(1) => Some(idx_i),
            _ => None,
        })
        .collect();
    assert_eq!(confirms.len(), hosts.len());
    assert_eq!(net.p(v).sessions(), [xuid(100 + right as u64)]);
}

#[test]
fn sim_sybil_exhaustion_and_browse_load() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let j = net.add(xuid(3), None);
    let m = net.add(xuid(2), None);
    net.connect(m, j);
    net.lobby(&[j, m]);
    let (m_idx, ..) = net.p(j).s.live(xuid(2)).unwrap();
    let browse: Vec<usize> = (0..18u64).map(|i| net.add(xuid(200 + i), None)).collect();
    assert!(net.send_im(j, xuid(1), LOBBY_IM, b"join"));
    let mut browsing = Vec::new();
    for &b in &browse {
        if net.send_im(j, net.p(b).local, LOBBY_IM, b"info?") {
            browsing.push(b);
        }
    }
    assert_eq!(browsing.len(), HS_PENDING_INIT - 1);
    let (aj, am) = (net.p(j).adr, net.p(m).adr);
    let mut sybil = 0u64;
    let mut max_resp = 0;
    let frames = ms(HS_TIMEOUT_MS);
    for f in 0..frames {
        if f < 50 {
            for _ in 0..4 {
                inject_init(&mut net, h, xuid(0x1000 + sybil), xuid(3), 1 + sybil as u32);
                sybil += 1;
            }
        }
        net.send_dg(m, &aj, &game_dg(40, f as u8));
        net.send_dg(j, &am, &game_dg(40, f as u8));
        net.frame();
        max_resp = max_resp.max(net.p(j).s.pending().1);
    }
    net.frames(6);
    assert_eq!(sybil, 200);
    assert!(max_resp <= HS_PENDING_RESP);
    assert!(net.p(j).fired(PeerAuthClass::HandshakeRate) > 0);
    assert!(net.p(j).live(xuid(1)), "the join completes");
    assert_eq!(net.p(h).take_got().len(), 1);
    for &b in &browsing {
        assert!(net.p(j).live(net.p(b).local), "browse");
    }
    assert_eq!(net.p(j).s.live(xuid(2)).unwrap().0, m_idx);
    assert_eq!(net.p(m).take_got().len(), frames);
    assert_eq!(
        net.p(j)
            .take_got()
            .iter()
            .filter(|g| g.from == xuid(2))
            .count(),
        frames
    );
}

#[test]
fn sim_sybil_flood_at_host_join_completes() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let m = net.add(xuid(2), None);
    net.connect(m, h);
    net.lobby(&[h, m]);
    let (m_idx, ..) = net.p(h).s.live(xuid(2)).unwrap();
    let j = net.add(xuid(3), None);
    assert!(net.send_im(j, xuid(1), LOBBY_IM, b"join"));
    let (ah, am) = (net.p(h).adr, net.p(m).adr);
    let mut sybil = 0u64;
    let mut max_resp = 0;
    let mut retries = 0;
    let frames = 2 * ms(HS_TIMEOUT_MS);
    for f in 0..frames {
        if f < 50 {
            for _ in 0..4 {
                inject_init(&mut net, h, xuid(0x1000 + sybil), xuid(1), 1 + sybil as u32);
                sybil += 1;
            }
        }
        if !net.p(j).live(xuid(1)) && net.p(j).has_failed() {
            net.p(j).take_failed();
            retries += 1;
            assert!(net.send_im(j, xuid(1), LOBBY_IM, b"join"));
        }
        net.send_dg(m, &ah, &game_dg(40, f as u8));
        net.send_dg(h, &am, &game_dg(40, f as u8));
        net.frame();
        max_resp = max_resp.max(net.p(h).s.pending().1);
    }
    net.frames(6);
    assert_eq!(sybil, 200);
    assert!(max_resp <= HS_PENDING_RESP);
    assert!(net.p(h).fired(PeerAuthClass::HandshakeRate) > 0);
    assert!(net.p(j).live(xuid(1)), "the join completes");
    assert!(retries <= 1, "{retries}");
    assert!(net.p(h).take_got().iter().any(|g| g.from == xuid(3)));
    assert_eq!(net.p(h).s.live(xuid(2)).unwrap().0, m_idx);
    assert_eq!(net.p(m).take_got().len(), frames);
}

#[test]
fn sim_sustained_sybil_reinit_join_completes() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"pw"));
    let j = net.add(xuid(3), Some(b"pw"));
    let sybils: Vec<u64> = (0..16).map(|i| xuid(0x2000 + i)).collect();
    let mut next_idx = 1u32;
    let period = ms(CONFIRM_WAIT_MS) - 2;
    let join_at = ms(5_000);
    let frames = ms(120_000);
    let (mut attempts, mut joined_at) = (0, None);
    for f in 0..frames {
        for (k, &x) in sybils.iter().enumerate() {
            if f % period == k * period / sybils.len() {
                inject_init(&mut net, h, x, xuid(1), next_idx);
                next_idx += 1;
            }
        }
        if f >= join_at && joined_at.is_none() {
            let failed = net.p(j).has_failed();
            if attempts == 0 || failed {
                net.p(j).take_failed();
                attempts += 1;
                assert!(net.send_im(j, xuid(1), LOBBY_IM, b"join"));
            }
            if net.p(j).live(xuid(1)) {
                joined_at = Some(f);
            }
        }
        net.frame();
        assert!(net.p(h).s.pending().1 <= HS_PENDING_RESP);
    }
    let joined = joined_at.expect("the join completes");
    assert!(attempts <= 3, "{attempts} attempts");
    assert!(
        joined - join_at <= ms(3 * HS_TIMEOUT_MS),
        "{} frames",
        joined - join_at
    );
    assert_eq!(
        net.p(h)
            .take_got()
            .iter()
            .filter(|g| g.from == xuid(3))
            .count(),
        1
    );
    let busy_to_sybils = hs_msgs(&net, REJECT)
        .iter()
        .filter(|(_, to, m)| {
            sybils.contains(to)
                && matches!(
                    m,
                    HsMsg::Reject {
                        reason: RejectReason::Busy,
                        ..
                    }
                )
        })
        .count();
    assert!(busy_to_sybils >= sybils.len(), "{busy_to_sybils}");
    assert!(!sybils.iter().any(|&x| net.p(h).live(x)));
}

#[test]
fn sim_loss_under_spoofed_hints() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"pw"));
    let j = net.add(xuid(2), Some(b"pw"));
    net.connect(j, h);
    net.lobby(&[h, j]);
    net.link.dg_loss_pm = 100;
    net.link.dg_jitter_ms = 40;
    let (idx, ..) = net.p(j).s.live(xuid(1)).unwrap();
    let inits = net.hs_count(INIT);
    let (ah, aj) = (net.p(h).adr, net.p(j).adr);
    let mut forged = u32::MAX / 2;
    let frames = 600;
    for f in 0..frames {
        let mut p = game_dg(200, 0);
        p[1..3].copy_from_slice(&(f as u16).to_le_bytes());
        net.send_dg(h, &aj, &p);
        for _ in 0..5 {
            forged += 1;
            let mut d = game_dg(60, 0);
            d.extend_from_slice(&forged.to_le_bytes());
            d.extend_from_slice(&1u32.to_le_bytes());
            d.extend_from_slice(&[0x5A; 8]);
            net.inject(
                h,
                Wire::Dg {
                    src: ah,
                    dst: aj,
                    data: d,
                },
            );
        }
        net.frame();
    }
    net.frames(10);
    let got = net.p(j).take_got();
    assert!(
        got.len() >= frames * 85 / 100 && got.len() <= frames,
        "{}",
        got.len()
    );
    let mut seen = HashSet::new();
    for g in &got {
        assert_eq!(g.bytes.len(), 200);
        assert!(seen.insert(g.bytes.clone()));
    }
    assert_eq!(net.hs_count(INIT), inits, "no hint while the host is live");
    assert_eq!(net.p(j).s.live(xuid(1)).unwrap().0, idx);
    let fires = net.p(j).fires();
    assert!(fires.len() >= frames * 5 * 85 / 100);
    assert!(fires.iter().all(|c| *c == PeerAuthClass::DatagramNoSession));
}

#[test]
fn sim_lost_accept_recovery() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"pw"));
    let j = net.add(xuid(2), Some(b"pw"));
    net.lobby(&[h, j]);
    net.tap = Box::new(|w, _| {
        if w.hs_kind() == Some(ACCEPT) {
            Tap::Drop
        } else {
            Tap::Pass
        }
    });
    assert!(net.send_im(j, xuid(1), LOBBY_IM, b"queued"));
    let aj = net.p(j).adr;
    let mut sent = 0;
    for _ in 0..60 {
        if net.p(h).live(xuid(2)) {
            assert_eq!(net.send_dg(h, &aj, &game_dg(30, sent as u8)), 1);
            sent += 1;
        }
        net.frame();
    }
    net.frames(6);
    assert!(net.hs_count(ACCEPT) >= 1);
    assert!(
        net.p(j).live(xuid(1)),
        "installed from the host's first datagram"
    );
    assert!(!net.p(j).has_failed());
    let hg = net.p(h).take_got();
    assert_eq!(hg.len(), 1);
    assert_eq!(hg[0].bytes, b"queued");
    assert_eq!(net.p(j).take_got().len(), sent);
}

#[test]
fn sim_demonware_im_blocked() {
    let locals = LocalSet::new([xuid(1), 0]);
    let mut stripped = 0;
    let mut passed = Vec::new();
    let r = im::send_instant(
        &[xuid(2), xuid(1), xuid(3)],
        |x| locals.contains(x),
        |kept| {
            passed.extend_from_slice(kept);
            1
        },
        || stripped += 1,
    );
    assert_eq!((r, passed.as_slice(), stripped), (1, &[xuid(1)][..], 1));
    let r = im::send_instant(&[xuid(2)], |x| locals.contains(x), |_| panic!(), || {});
    assert_eq!(r, 0);
    let init = init_bytes(5);
    // SAFETY: the replacement ignores every argument.
    let r = unsafe {
        crate::net::vmt::global_instant_message(
            0,
            xuid(2),
            core::ptr::null(),
            init.as_ptr() as usize,
            init.len() as u32,
        )
    };
    assert_eq!(r, 0);

    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"pw"));
    let j = net.add(xuid(2), Some(b"pw"));
    net.peers[h].adr = dw_adr(xuid(1));
    net.peers[j].adr = dw_adr(xuid(2));
    assert!(!net.send_im(j, xuid(1), HS_IM_TYPE, &init));
    net.connect(j, h);
    net.lobby(&[h, j]);
    let (ah, aj) = (net.p(h).adr, net.p(j).adr);
    let p = game_dg(DG_LIMIT_DW - TRAILER, 1);
    assert_eq!(net.send_dg(j, &ah, &p), 1);
    assert_eq!(net.send_dg(h, &aj, &game_dg(100, 2)), 1);
    let mut over = game_dg(DG_LIMIT_DW - TRAILER + 1, 3);
    *over.last_mut().unwrap() = 1;
    assert_eq!(net.send_dg(j, &ah, &over), 0);
    assert_eq!(net.p(j).refused(Refusal::DatagramNoRoom), 1);
    net.frames(6);
    assert_eq!(net.p(h).take_got()[0].bytes, p);
    assert_eq!(net.p(j).take_got().len(), 1);
    assert!(
        net.log
            .iter()
            .any(|(_, w)| matches!(w, Wire::Dg { data, .. } if data.len() == DG_LIMIT_DW))
    );
    net.inject(
        j,
        Wire::Dg {
            src: aj,
            dst: ah,
            data: game_dg(100, 4),
        },
    );
    net.frames(6);
    assert!(net.p(h).take_got().is_empty());
    assert_eq!(net.p(h).fired(PeerAuthClass::DatagramNoSession), 1);
    assert!(net.log.iter().all(|(_, w)| match w {
        Wire::Dg { data, .. } => data.len() > TRAILER,
        Wire::Im { .. } => true,
    }));
}

#[test]
fn sim_unpatched_peer() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let u = net.add_unpatched(xuid(2));
    net.lobby(&[h, u]);
    let (ah, au) = (net.p(h).adr, net.p(u).adr);
    net.send_im(u, xuid(1), LOBBY_IM, &[0x33; 40]);
    net.send_im(u, xuid(1), LOBBY_IM, b"short");
    net.send_dg(u, &ah, &game_dg(80, 1));
    net.p(h).e().mark_join_target(xuid(2));
    assert!(net.send_im(h, xuid(2), LOBBY_IM, b"hello"));
    assert_eq!(net.send_dg(h, &au, &game_dg(80, 2)), 1);
    net.frames(ms(HS_TIMEOUT_MS + 1000));
    assert!(net.p(h).take_got().is_empty());
    assert_eq!(net.p(h).fired(PeerAuthClass::ImNoSession), 1);
    assert_eq!(net.p(h).fired(PeerAuthClass::ImTrailerMissing), 1);
    assert_eq!(net.p(h).fired(PeerAuthClass::DatagramNoSession), 1);
    assert_eq!(
        *net.p(h).env().failed.lock().unwrap(),
        [(FailKind::NoAnswer, true)]
    );
    assert!(net.p(u).take_got().is_empty());
    assert!(net.log.iter().all(|(_, w)| match w {
        Wire::Im { from, im_type, .. } if *from == xuid(1) => *im_type == HS_IM_TYPE,
        Wire::Dg { src, .. } => *src != ah,
        _ => true,
    }));
}

#[test]
fn sim_handshake_spam() {
    let mut net = Net::new();
    let h = net.add(xuid(1), None);
    let m = net.add(xuid(2), None);
    net.connect(m, h);
    net.lobby(&[h, m]);
    let spammer = xuid(0xBAD);
    let (ah, am) = (net.p(h).adr, net.p(m).adr);
    let frames = ms(10_000);
    for f in 0..frames {
        if f % 10 < 6 {
            inject_init(&mut net, h, spammer, xuid(1), 1 + f as u32);
        }
        net.send_dg(m, &ah, &game_dg(40, f as u8));
        net.send_dg(h, &am, &game_dg(40, f as u8));
        net.frame();
        assert!(net.p(h).s.pending().1 <= HS_PENDING_RESP);
    }
    net.frames(6);
    let replies = net
        .log
        .iter()
        .filter(|(_, w)| {
            w.hs_kind() == Some(REPLY) && matches!(w, Wire::Im { to, .. } if *to == spammer)
        })
        .count();
    assert!(replies as u32 <= 2 * RATE_INIT_PER_PEER, "{replies}");
    assert!(net.p(h).fired(PeerAuthClass::HandshakeRate) > 0);
    assert_eq!(net.p(h).take_got().len(), frames);
    assert_eq!(net.p(m).take_got().len(), frames);
}
