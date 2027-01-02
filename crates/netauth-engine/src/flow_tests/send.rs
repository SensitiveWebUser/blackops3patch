// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::netadr;
use netauth::geometry::Transport;
use netauth::handshake::Role;
use netauth::limits::{DG_LIMIT_IP, DG_SEND_BUF, IM_BUF, IM_DATA_MAX, TRAILER};
use netauth::session::Kind;

use crate::engine::Sent;
use crate::refusal::Refusal;
use crate::seal;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs};

const STRANGER: u64 = 0x0110_0001_0000_0099;

fn install(side: &Side, peer: u64) {
    install_filler(
        side.e,
        Role::Initiator,
        Kind::Member,
        peer,
        (180, 181),
        40,
        T0,
    );
}

#[test]
fn unsealable_datagrams_are_refused_without_queueing() {
    let a = Side::new(test_engine!(with_prs), A);
    install(&a, B);
    let mut loopback = adr(B);
    loopback[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&netadr::TYPE_LOOPBACK.to_le_bytes());
    let too_long = [9; DG_LIMIT_IP - TRAILER + 1];
    let unsealable = [
        (B, adr(B), &[][..], Refusal::DatagramNoRoom),
        (B, adr(B), &too_long[..], Refusal::DatagramNoRoom),
        (B, loopback, &[1; 8][..], Refusal::DatagramUnresolved),
        (STRANGER, adr(STRANGER), &[][..], Refusal::DatagramNoRoom),
    ];
    for (peer, to, p, why) in unsealable {
        assert_eq!(
            a.e.send_datagram(A, peer, 0, &to, None, p, T0, &a.env),
            Sent::Refused(why),
            "{} bytes",
            p.len()
        );
        assert_eq!(std::mem::take(&mut *a.env.refusals.lock().unwrap()), [why]);
    }
    assert!(a.env.take_out().is_empty());
    assert!(a.e.dgq.try_lock().unwrap().is_empty());
    assert_eq!(a.env.started(true), 0);
    assert_eq!(drain_jobs(a.e), 0);
    assert_eq!(a.send_dg(B, &[0x10, 1, 2], T0), Sent::Sent(true));
    let out = a.env.take_out();
    let Some(Packet::Dg { data, .. }) = out.first() else {
        panic!("{out:?}");
    };
    assert_eq!(data[7..11], 1u32.to_le_bytes());
}

#[test]
fn sealing_refuses_what_does_not_fit_and_spends_no_counter() {
    let a = Side::new(test_engine!(with_prs), A);
    install(&a, B);
    let t = a.e.sessions.try_read().unwrap();
    let (_, s) = t.live_for(B).unwrap();
    let mut dg = [0u8; DG_SEND_BUF];
    for p in [&[9; DG_LIMIT_IP - TRAILER + 1][..], &[]] {
        assert_eq!(
            seal::seal_datagram(s, p, Transport::Ip, T0, &mut dg),
            None,
            "{} bytes",
            p.len()
        );
    }
    let mut im = [0u8; IM_BUF];
    let big = [7u8; IM_DATA_MAX + 1];
    assert_eq!(seal::seal_im(s, 3, &big, false, T0, &mut im), None);
    assert!(im.iter().all(|&b| b == 0), "nothing written on refusal");
    let n = seal::seal_im(s, 3, &big[..IM_DATA_MAX], true, T0, &mut im).unwrap();
    assert_eq!(n, IM_DATA_MAX + TRAILER);
    assert_eq!(im[IM_DATA_MAX + 4..IM_DATA_MAX + 8], 1u32.to_le_bytes());
    let n = seal::seal_datagram(s, &[0x10, 1, 2], Transport::Ip, T0, &mut dg).unwrap();
    assert_eq!(n, 3 + TRAILER);
    assert_eq!(dg[7..11], 1u32.to_le_bytes());
}
