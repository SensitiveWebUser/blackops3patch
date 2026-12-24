// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::addrbook::Owner;
use netauth_engine::refusal::Refusal;

use super::*;
use crate::net::auth::dedicated::{INITIATION_SET, Record};

fn record(on: bool) -> &'static Dedicated {
    let d: &'static Dedicated = Box::leak(Box::new(Dedicated::new()));
    assert!(d.install(&["sim-local-connect"], |_| true));
    d.set_enabled(on);
    d
}

fn known(net: &Net, c: usize, k: &AdrKey) -> bool {
    let p = net.p(c);
    TableSnapshot::from_rows(&p.table.lock().unwrap())
        .table_owner(k)
        .is_some()
        || p.e()
            .addr
            .try_lock()
            .is_some_and(|a| a.owner(k) != Owner::None)
}

const CHALLENGE: &[u8] = b"\xFF\xFF\xFF\xFFgetchallenge";
const RESPONSE: &[u8] = b"\xFF\xFF\xFF\xFFchallengeResponse 77";

#[test]
fn sim_dedicated_server_on_off() {
    assert_eq!(INITIATION_SET, ["hkLobbyJoinSource_IP"]);

    let mut net = Net::new();
    let c = net.add(xuid(1), None);
    let s = net.add_unpatched(xuid(0xDED));
    let p = net.add(xuid(2), None);
    let d = record(false);
    net.peers[c].dedicated = Some(d);
    net.connect(c, p);
    net.lobby(&[c, p]);
    let (ac, as_, ap) = (net.p(c).adr, net.p(s).adr, net.p(p).adr);
    let ks = adr_key(&as_).unwrap();

    assert_eq!(
        d.on_local_connect(&ks, |k| known(&net, c, k), None, net.now),
        Record::RefusedSettingOff
    );
    assert_eq!(net.send_dg(c, &as_, CHALLENGE), 0);
    assert_eq!(net.p(c).refused(Refusal::DatagramUnresolved), 1);

    d.set_enabled(true);
    assert_eq!(
        d.on_local_connect(&ks, |k| known(&net, c, k), None, net.now),
        Record::Set
    );
    assert_eq!(net.send_dg(c, &as_, CHALLENGE), 1);
    net.send_dg(s, &ac, RESPONSE);
    let pp = e0(xuid(2), xuid(1), &[1; 50]);
    assert_eq!(net.send_dg(c, &ap, &pp), 1);
    net.inject(
        s,
        Wire::Dg {
            src: ap,
            dst: ac,
            data: e0(xuid(1), xuid(2), &[2; 50]),
        },
    );
    net.frames(6);
    assert_eq!(net.p(s).take_got()[0].bytes, CHALLENGE);
    assert_eq!(net.p(c).take_got()[0].bytes, RESPONSE);
    assert_eq!(net.p(p).take_got()[0].bytes, pp);
    assert!(
        net.log
            .iter()
            .any(|(_, w)| matches!(w, Wire::Dg { dst, data, .. }
        if *dst == ap && data.len() == pp.len() + netauth::limits::TRAILER))
    );
    assert_eq!(net.p(c).fired(PeerAuthClass::DatagramNoSession), 1);

    d.set_enabled(false);
    net.send_dg(s, &ac, RESPONSE);
    net.frames(6);
    assert!(net.p(c).take_got().is_empty());
    assert_eq!(net.p(c).fired(PeerAuthClass::DatagramNoSession), 2);
    assert_eq!(net.send_dg(c, &as_, CHALLENGE), 0);
    assert_eq!(net.p(c).refused(Refusal::DatagramUnresolved), 2);
    d.set_enabled(true);
    assert_eq!(net.send_dg(c, &as_, CHALLENGE), 0);
}

#[test]
fn sim_fake_dedicated_claim() {
    let mut net = Net::new();
    let c = net.add(xuid(1), None);
    let h = net.add(xuid(2), None);
    let s = net.add_unpatched(xuid(0xDED));
    let d = record(true);
    net.peers[c].dedicated = Some(d);
    net.connect(c, h);
    net.lobby(&[c, h]);
    let (ac, ah, as_) = (net.p(c).adr, net.p(h).adr, net.p(s).adr);
    let (kh, ks) = (adr_key(&ah).unwrap(), adr_key(&as_).unwrap());
    net.send_im(
        h,
        xuid(1),
        LOBBY_IM,
        b"hosttype=dedicated LobbyConnectedToDedicatedHost",
    );
    net.send_dg(
        h,
        &ac,
        b"\xFF\xFF\xFF\xFFinfoResponse \\hosttype\\dedicated",
    );
    net.frames(6);
    assert_eq!(net.p(c).take_got().len(), 2);
    assert!(!d.is_exempt(&kh) && !d.is_exempt(&ks));
    assert_eq!(
        d.on_local_connect(&kh, |k| known(&net, c, k), None, net.now),
        Record::RefusedKnownPeer
    );
    net.inject(
        h,
        Wire::Dg {
            src: ah,
            dst: ac,
            data: e0(xuid(1), xuid(2), &[3; 20]),
        },
    );
    net.frames(6);
    assert!(net.p(c).take_got().is_empty());
    assert_eq!(
        d.on_local_connect(&ks, |k| known(&net, c, k), None, net.now),
        Record::Set
    );
    assert!(d.is_exempt(&ks) && !d.is_exempt(&kh));
    let mut other_port = as_;
    other_port[4..6].copy_from_slice(&3075u16.to_le_bytes());
    assert!(!d.is_exempt(&adr_key(&other_port).unwrap()));
    net.inject(
        h,
        Wire::Dg {
            src: ah,
            dst: ac,
            data: b"\xFF\xFF\xFF\xFFprint hi".to_vec(),
        },
    );
    net.frames(6);
    assert!(net.p(c).take_got().is_empty());
    net.p(c).table.lock().unwrap().push((xuid(2), Some(ks)));
    net.send_dg(s, &ac, RESPONSE);
    net.frames(6);
    assert!(net.p(c).take_got().is_empty());
    assert!(!d.is_exempt(&ks));
}

#[test]
fn sim_a_joined_dedicated_server_stays_exempt_as_the_lobby_host() {
    use crate::net::auth::dedicated::ACCOUNT_GAME_SERVER;
    let id = (1 << 56) | (ACCOUNT_GAME_SERVER << 52) | (1 << 32) | 0xDED;
    let mut net = Net::new();
    let c = net.add(xuid(1), None);
    let s = net.add_unpatched(id);
    let d = record(true);
    net.peers[c].dedicated = Some(d);
    let (ac, as_) = (net.p(c).adr, net.p(s).adr);
    let ks = adr_key(&as_).unwrap();
    let row = |x| (x, Some(ks));
    for _ in 0..2 {
        assert_eq!(
            d.on_local_connect(&ks, |_| false, None, net.now),
            Record::Set
        );
        assert!(d.im_send_exempt(id, true, |_| false));
        d.on_join_lobby_send(Some(&ks), net.now);
        *net.p(c).table.lock().unwrap() = vec![row(id)];
        assert_eq!(net.send_dg(c, &as_, CHALLENGE), 1);
        net.send_dg(s, &ac, RESPONSE);
        net.frames(6);
        assert_eq!(net.p(s).take_got()[0].bytes, CHALLENGE);
        assert_eq!(net.p(c).take_got()[0].bytes, RESPONSE);
        assert!(net.p(c).fires().is_empty());
    }
    net.p(c).table.lock().unwrap().push(row(xuid(2)));
    net.send_dg(s, &ac, RESPONSE);
    net.frames(6);
    assert!(net.p(c).take_got().is_empty());
    assert!(!d.is_exempt(&ks));
}
