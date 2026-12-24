// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::hint::black_box;
use std::time::Instant;

use crate::cpace::{Mode, Scalar32};
use crate::geometry::{
    BUNDLE_MAX_PIECES, EntryRange, SendFrame, Transport, compact, expand, expanded_len, frame_into,
    send_frame, split_bundle,
};
use crate::handshake::{Established, HsMsg, Role, SessionKeys, initiator_start, respond};
use crate::keys::ClassKey;
use crate::limits::{
    BUNDLE_ENTRY_HDR, DG_LIMIT_IP, DG_SEND_BUF, IM_DATA_MAX, LOBBY_MEMBERS_MAX, TRAILER,
};
use crate::session::{Class, Kind, SessionTable};
use crate::trailer::{self, Ad, Trailer};
use game_data::caps::LOBBY_TRANSPORT_CAP;

const DG_BUDGET_NS: f64 = 2000.0;
const DG_DEBUG_BOUND_NS: f64 = 50_000.0;
const DG_OPEN_MACS_MAX: f64 = 1.6;

const ROUNDS: u32 = 5;

fn time(name: &str, iters: u32, mut f: impl FnMut()) -> f64 {
    for _ in 0..iters / 10 {
        f();
    }
    let per_round = (iters / ROUNDS).max(1);
    let mut best = f64::MAX;
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..per_round {
            f();
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    let per_ns = best * 1e9 / f64::from(per_round);
    println!("{name:<32} {per_ns:>10.1} ns/call");
    per_ns
}

fn budget(name: &str, per_ns: f64) {
    let bound = if cfg!(debug_assertions) {
        DG_DEBUG_BOUND_NS
    } else {
        DG_BUDGET_NS
    };
    assert!(per_ns <= bound, "{name}: {per_ns:.1} ns over {bound} ns");
}

const LOCAL: u64 = 0x0110_0001_0000_0001;

fn peer(i: u32) -> u64 {
    LOCAL + 1 + u64::from(i)
}

fn idx_local(i: u32) -> u32 {
    1000 + 2 * i
}

fn idx_peer(i: u32) -> u32 {
    1001 + 2 * i
}

fn tables() -> (SessionTable, SessionTable) {
    let (mut a, mut b) = (SessionTable::new(), SessionTable::new());
    for i in 0..LOBBY_MEMBERS_MAX as u32 {
        let k = |x: u8| ClassKey::from_bytes([x ^ i as u8; 16]);
        let est = |role, idx_l, idx_p, peer, keys| Established {
            role,
            peer,
            idx_local: idx_l,
            idx_peer: idx_p,
            keys,
        };
        let ka = SessionKeys {
            dg_send: k(1),
            dg_recv: k(2),
            im_send: k(3),
            im_recv: k(4),
        };
        let kb = SessionKeys {
            dg_send: k(2),
            dg_recv: k(1),
            im_send: k(4),
            im_recv: k(3),
        };
        let p = peer(i);
        a.install(
            est(Role::Initiator, idx_local(i), idx_peer(i), p, ka),
            0,
            Kind::Member,
            1,
        )
        .unwrap();
        b.install(
            est(Role::Responder, idx_peer(i), idx_local(i), p, kb),
            0,
            Kind::Member,
            1,
        )
        .unwrap();
    }
    (a, b)
}

fn body() -> Vec<u8> {
    (0..DG_LIMIT_IP - TRAILER)
        .map(|i| (i as u8).wrapping_mul(13) | 1)
        .collect()
}

fn seal_one(t: &SessionTable, p: u64, body: &[u8], out: &mut [u8; DG_SEND_BUF]) -> usize {
    let (_, s) = t.live_for(p).unwrap();
    let c = s.next_counter(Class::Datagram).unwrap();
    let hdr = body[0];
    let tr = trailer::seal(
        s.send_key(Class::Datagram),
        Ad::Datagram { hdr },
        s.idx_peer(),
        c,
        &body[1..],
    )
    .unwrap();
    frame_into(body, SendFrame::Append, Transport::Ip, &tr.to_bytes(), out).unwrap()
}

fn sealed_wires(batch: usize, body: &[u8]) -> (SessionTable, Vec<Vec<u8>>) {
    let (a, b) = tables();
    let mut out = [0u8; DG_SEND_BUF];
    let wires = (0..batch)
        .map(|i| {
            let n = seal_one(
                &a,
                peer(i as u32 % LOBBY_MEMBERS_MAX as u32),
                body,
                &mut out,
            );
            out[..n].to_vec()
        })
        .collect();
    (b, wires)
}

fn open_one(t: &mut SessionTable, wire: &[u8]) -> bool {
    let Some((tr, body)) = Trailer::from_tail(wire) else {
        return false;
    };
    let Some((r, s)) = t.by_index(tr.idx) else {
        return false;
    };
    let ok = trailer::open(
        s.recv_key(Class::Datagram),
        Ad::Datagram { hdr: body[0] },
        &tr,
        &body[1..],
    )
    .is_ok()
        && s.replay_ok(Class::Datagram, tr.value());
    ok && t.commit(r, Class::Datagram, tr.value(), 2)
}

#[test]
fn bench_dg_seal_1253() {
    let (a, _) = tables();
    let body = body();
    let mut out = [0u8; DG_SEND_BUF];
    assert_eq!(send_frame(&body, Transport::Ip), SendFrame::Append);
    let mut i = 0u32;
    let ns = time("dg_seal_1253", 200_000, || {
        let p = peer(i % LOBBY_MEMBERS_MAX as u32);
        i = i.wrapping_add(1);
        black_box(seal_one(&a, p, black_box(&body), &mut out));
    });
    assert_eq!(seal_one(&a, peer(0), &body, &mut out), DG_LIMIT_IP);
    budget("dg_seal_1253", ns);
}

#[test]
fn bench_dg_open_1253() {
    const BATCH: usize = 4096;
    let body = body();
    let mut best = f64::MAX;
    for _ in 0..8 {
        let (mut b, wires) = sealed_wires(BATCH, &body);
        let start = Instant::now();
        for w in &wires {
            assert!(open_one(&mut b, black_box(w)));
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    let ns = best * 1e9 / BATCH as f64;
    println!("{:<32} {ns:>10.1} ns/call", "dg_open_1253");
    budget("dg_open_1253", ns);
}

#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "a timed ratio: release only, which `cargo xtask test` runs"
)]
fn bench_dg_open_costs_about_one_mac() {
    const BATCH: usize = 1024;
    let body = body();
    let key = ClassKey::from_bytes([9; 16]);
    let (mut best_open, mut best_mac) = (f64::MAX, f64::MAX);
    for _ in 0..7 {
        let (mut b, wires) = sealed_wires(BATCH, &body);
        let start = Instant::now();
        for w in &wires {
            assert!(open_one(&mut b, black_box(w)));
        }
        best_open = best_open.min(start.elapsed().as_secs_f64());
        let start = Instant::now();
        for i in 0..BATCH as u32 {
            black_box(crate::mac::mac(
                &key,
                &[&i.to_le_bytes(), black_box(&body[1..])],
            ));
        }
        best_mac = best_mac.min(start.elapsed().as_secs_f64());
    }
    let ratio = best_open / best_mac;
    println!("{:<32} {ratio:>10.2} MACs/open", "dg_open_vs_mac");
    assert!(ratio <= DG_OPEN_MACS_MAX, "an open costs {ratio:.2} MACs");
}

#[test]
fn bench_dg_open_unknown_index() {
    let (_, mut b) = tables();
    let mut wire = body();
    let mut i = 0u32;
    let ns = time("dg_open_unknown_index", 1_000_000, || {
        i = i.wrapping_add(1);
        let tr = Trailer {
            idx: (1 << 24) | i,
            counter: 1,
            tag: 0,
        };
        let n = wire.len();
        wire[n - TRAILER..].copy_from_slice(&tr.to_bytes());
        assert!(!open_one(&mut b, black_box(&wire)));
    });
    budget("dg_open_unknown_index", ns);
}

#[test]
#[ignore = "benchmark"]
fn bench_im_seal_1006() {
    let (a, _) = tables();
    let data: Vec<u8> = (0..IM_DATA_MAX).map(|i| i as u8).collect();
    let mut buf = vec![0u8; IM_DATA_MAX + TRAILER];
    time("im_seal_1006", 200_000, || {
        let (_, s) = a.live_for(peer(3)).unwrap();
        let c = s.next_counter(Class::Instant).unwrap();
        let tr = trailer::seal(
            s.send_key(Class::Instant),
            Ad::Instant { im_type: 0x68 },
            s.idx_peer(),
            c,
            black_box(&data),
        )
        .unwrap();
        buf[..IM_DATA_MAX].copy_from_slice(&data);
        buf[IM_DATA_MAX..].copy_from_slice(&tr.to_bytes());
        black_box(&buf);
    });
}

#[test]
#[ignore = "benchmark"]
fn bench_expand_compact_0x20000() {
    let msg: Vec<u8> = (0..LOBBY_TRANSPORT_CAP).map(|i| (i % 251) as u8).collect();
    let e = expanded_len(msg.len()).unwrap();
    let mut scratch = vec![0u8; e];
    let mut back = vec![0u8; msg.len()];
    time("expand_compact_0x20000", 2_000, || {
        assert_eq!(expand(black_box(&msg), &mut scratch), Some(e));
        assert_eq!(compact(black_box(&scratch), e, &mut back), Ok(msg.len()));
    });
    assert_eq!(back, msg);
}

#[test]
#[ignore = "benchmark"]
fn bench_bundle_split_1250() {
    fn push_entry(b: &mut Vec<u8>, len: usize, fill: u8) {
        let mut hdr = [0u8; BUNDLE_ENTRY_HDR];
        hdr[0] = 0x41;
        hdr[BUNDLE_ENTRY_HDR - 2..].copy_from_slice(&(len as u16).to_le_bytes());
        b.extend_from_slice(&hdr);
        b.extend(core::iter::repeat_n(fill, len));
    }
    let mut b = vec![crate::geometry::E0_MARKER];
    b.extend_from_slice(&peer(0).to_le_bytes());
    b.extend_from_slice(&LOCAL.to_le_bytes());
    while b.len() + BUNDLE_ENTRY_HDR + 50 <= 1250 {
        push_entry(&mut b, 50, 0x5A);
    }
    let pad = 1250 - b.len() - BUNDLE_ENTRY_HDR;
    push_entry(&mut b, pad, 0x5B);
    assert_eq!(b.len(), 1250);
    let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
    time("bundle_split_1250", 200_000, || {
        assert_eq!(split_bundle(black_box(&b), Transport::Ip, &mut out), Ok(2));
    });
}

fn scalar(n: u8) -> Scalar32 {
    Scalar32::from_random([n; 32])
}

#[test]
#[ignore = "benchmark"]
fn bench_cpace_initiator_jobs() {
    let (_, init) = initiator_start(LOCAL, peer(0), 7, Mode::Password, b"pw", scalar(1));
    let (reply, _) = respond(peer(0), LOCAL, &init, 9, Mode::Password, b"pw", scalar(2)).unwrap();
    time("cpace_initiator_jobs (2)", 2_000, || {
        let (st, m) = initiator_start(LOCAL, peer(0), 7, Mode::Password, b"pw", scalar(1));
        black_box(m);
        let (confirm, _) = st.on_reply(black_box(&reply)).ok().unwrap();
        assert!(matches!(confirm, HsMsg::Confirm { .. }));
    });
}

#[test]
#[ignore = "benchmark"]
fn bench_cpace_responder_job() {
    let (_, init) = initiator_start(LOCAL, peer(0), 7, Mode::Password, b"pw", scalar(1));
    time("cpace_responder_job", 2_000, || {
        let r = respond(
            peer(0),
            LOCAL,
            black_box(&init),
            9,
            Mode::Password,
            b"pw",
            scalar(2),
        );
        black_box(r.ok().unwrap());
    });
}

#[test]
fn bench_dg_path_control() {
    use crate::addrbook::AdrKey;
    use crate::path::{self, Ctl, PathKey};
    let k = ClassKey::from_bytes([5; 16]);
    let pk = PathKey::from_bytes([6; 16]);
    let adr = AdrKey {
        kind: 3,
        bytes: [1; 12],
    };
    let now = 1_000_000;
    let tok = path::token(&pk, peer(0), &adr, now);
    let wire = path::seal(&k, 7, 1, Ctl::Response, &tok).unwrap();
    let per = time("path control open + token", 20_000, || {
        let c = path::classify(black_box(&wire)).unwrap();
        assert!(path::open(&k, &c).is_ok());
        black_box(path::token_ok(&pk, peer(0), &adr, now + 10_000, &c.token));
    });
    budget("bench_dg_path_control", per);
}
