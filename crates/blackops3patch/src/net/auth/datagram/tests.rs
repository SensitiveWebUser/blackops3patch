// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use game_data::layout::{MsgT, netadr};
use netauth::addrbook::{AdrKey, Owner, Source};
use netauth::geometry::{SendFrame, Transport, send_frame};
use netauth::handshake::Established;
use netauth::limits::{
    BUNDLE_ENTRY_HDR, BUNDLE_PREFIX, DG_LIMIT_DW, DG_LIMIT_IP, HOLD_MS, OLD_SESSION_GRACE_MS,
    RECV_FAILED_SOURCES, RECV_MAC_REJECT_GLOBAL_MAX, RECV_MAC_REJECT_MAX, RECV_RETRY_MAX, TRAILER,
};
use netauth::session::Kind;
use netauth_engine::adr::{adr_key, answer_netsrc};
use netauth_engine::engine::{Engine, HS_IM_TYPE};
use netauth_engine::locks::{self, held_count};
use netauth_engine::refusal::Refusal;
use netauth_engine::test_engine;
use netauth_engine::testkit::fixture::{self, ACCEPT, Packet, TestEnv, hold};
use netauth_engine::testkit::{A, B, T0, drain_jobs, e0, lock_all};
use proptest::prelude::{Just, Strategy, any};

use super::*;
use crate::net::auth::im::LocalSet;
use crate::net::auth::resolve::{DgGame, JoinHint, TableSnapshot};
use crate::net::auth::testkit::{dropped, label, loopback, steam_id, test_env};

const O: u64 = 0x0110_0001_0000_0099;
const M: u64 = 0x0110_0001_0000_0042;

fn raw(x: u64, ty: u32) -> [u8; NETADR_LEN] {
    fixture::raw(x as u32 | 0x0A00_0000, 3074, ty)
}

fn ip(x: u64) -> [u8; NETADR_LEN] {
    raw(x, netadr::TYPE_IP)
}

fn key(x: u64) -> AdrKey {
    adr_key(&ip(x)).unwrap()
}

type SentDg = ([u8; NETADR_LEN], Vec<u8>);

trait Take {
    fn take_dg(&self) -> Vec<SentDg>;
    fn take_im(&self) -> Vec<(u64, u8, Vec<u8>)>;
    fn fired(&self) -> Vec<PeerAuthClass>;
    fn refused(&self) -> Vec<Refusal>;
}

impl Take for TestEnv {
    fn take_dg(&self) -> Vec<SentDg> {
        let mut dg = Vec::new();
        self.out.lock().unwrap().retain(|p| match p {
            Packet::Dg { adr, data, .. } => {
                dg.push((*adr, data.clone()));
                false
            }
            Packet::Im { .. } => true,
        });
        dg
    }
    fn take_im(&self) -> Vec<(u64, u8, Vec<u8>)> {
        let mut im = Vec::new();
        self.out.lock().unwrap().retain(|p| match p {
            Packet::Im {
                to, im_type, data, ..
            } => {
                im.push((*to, *im_type, data.clone()));
                false
            }
            Packet::Dg { .. } => true,
        });
        im
    }
    fn fired(&self) -> Vec<PeerAuthClass> {
        std::mem::take(&mut *self.fires.lock().unwrap())
    }
    fn refused(&self) -> Vec<Refusal> {
        std::mem::take(&mut *self.refusals.lock().unwrap())
    }
}

#[derive(Default)]
struct Table(Mutex<Vec<(u64, Option<AdrKey>)>>);

impl Table {
    fn set(&self, rows: &[(u64, Option<AdrKey>)]) {
        *self.0.lock().unwrap() = rows.to_vec();
    }
}

impl DgGame for Table {
    fn table_owner(&self, adr: &AdrKey) -> Option<u64> {
        TableSnapshot::from_rows(&self.0.lock().unwrap()).table_owner(adr)
    }
    fn is_member_or_host(&self, xuid: u64) -> bool {
        self.0.lock().unwrap().iter().any(|r| r.0 == xuid)
    }
}

struct Side {
    e: &'static Engine,
    env: TestEnv,
    g: Table,
    hint: JoinHint,
    local: u64,
}

fn never(_: &AdrKey) -> bool {
    false
}

fn nobody_new() -> Option<LocalSet> {
    None
}

fn no_refresh() -> Option<LocalSet> {
    panic!("the local players are not re-read here")
}

impl Side {
    fn new(e: &'static Engine, local: u64) -> Self {
        Side {
            e,
            env: test_env(local),
            g: Table::default(),
            hint: JoinHint::new(),
            local,
        }
    }

    fn cx(&self, now: u64) -> Ctx<'_, TestEnv, Table> {
        Ctx {
            e: self.e,
            env: &self.env,
            g: &self.g,
            hint: &self.hint,
            locals: LocalSet::new([self.local, 0]),
            now_ms: now,
            refresh_locals: &nobody_new,
            exempt: &never,
        }
    }

    fn send_to(&self, to: &[u8; NETADR_LEN], payload: &[u8], now: u64) -> (u32, bool) {
        let called = std::cell::Cell::new(false);
        let r = send_packet(&self.cx(now), 0, to, Some(payload), || {
            called.set(true);
            0xABCD_EF01
        });
        (r, called.get())
    }

    fn wire(&self) -> Vec<u8> {
        let mut d = self.env.take_dg();
        assert_eq!(d.len(), 1, "expected exactly one datagram");
        d.remove(0).1
    }

    fn recv(&self, from: u64, wire: &[u8], now: u64) -> Result<Vec<u8>, Option<PeerAuthClass>> {
        let mut w = wire.to_vec();
        match open_received_in(
            &self.cx(now),
            &ip(from),
            &mut w,
            0,
            &mut RecvCall::default(),
        ) {
            Verdict::Accept(n) => Ok(w[..n].to_vec()),
            Verdict::Reject { retry, .. } => {
                assert!(retry, "both receive branches allow a retry");
                Err(self.env.fired().pop())
            }
            Verdict::Busy => panic!("no lock is held"),
        }
    }

    fn recv_on(&self, to: &Side, now: u64) -> Result<Vec<u8>, Option<PeerAuthClass>> {
        to.recv(self.local, &self.wire(), now)
    }
}

fn open_received_in<G: DgGame>(
    cx: &Ctx<'_, TestEnv, G>,
    from: &[u8; NETADR_LEN],
    wire: &mut [u8],
    netsrc: i32,
    call: &mut RecvCall,
) -> Verdict {
    judge_received(cx, &Arrival::bare(*from, netsrc), Some(wire), call)
}

fn install(side: &Side, peer: u64, il: u32, ip_: u32, send: [u8; 16], recv: [u8; 16]) {
    let est = Established::for_test(peer, il, ip_, [send, recv, [1; 16], [2; 16]]);
    side.e
        .sessions
        .try_lock()
        .unwrap()
        .install(est, 0, Kind::Member, T0)
        .unwrap();
}

fn link(a: &Side, b: &Side, n: u8) {
    let (ia, ib) = (u32::from(n) * 2 + 100, u32::from(n) * 2 + 101);
    install(a, b.local, ia, ib, [n; 16], [n ^ 0x80; 16]);
    install(b, a.local, ib, ia, [n ^ 0x80; 16], [n; 16]);
    prove_ip(a, b.local);
    prove_ip(b, a.local);
}

/// A and B with an open session between them, each on an engine of its own.
macro_rules! linked {
    ($n:expr) => {{
        let (a, b) = (Side::new(test_engine!(), A), Side::new(test_engine!(), B));
        link(&a, &b, $n);
        (a, b)
    }};
}

fn ids_ok(payload: &[u8]) -> bool {
    check_ids(payload, A, &LocalSet::new([B, 0]))
}

fn prove_ip(side: &Side, peer: u64) {
    let mut book = side.e.addr.try_lock().unwrap();
    assert!(book.learn_verified(key(peer), peer, T0));
}

fn tables(a: &Side, b: &Side) {
    a.g.set(&[(b.local, Some(key(b.local)))]);
    b.g.set(&[(a.local, Some(key(a.local)))]);
}

fn payload(n: usize, seed: u8) -> Vec<u8> {
    (0..n)
        .map(|i| (i as u8).wrapping_mul(7) ^ (seed << 1) | 1)
        .collect()
}

#[test]
fn session_datagram_tag_known_answer() {
    let a = Side::new(test_engine!(), A);
    a.g.set(&[(B, Some(key(B)))]);
    let dg_i2r: [u8; 16] = [
        0xbe, 0xce, 0xf3, 0x23, 0x51, 0xfe, 0x8a, 0xd0, 0x8b, 0x77, 0x52, 0x60, 0x30, 0x98, 0xc5,
        0x6d,
    ];
    install(&a, B, 0x1122_3344, 0x5566_7788, dg_i2r, [0; 16]);
    assert_eq!(a.send_to(&ip(B), &[0x10, b'a', b'b', b'c'], T0), (1, false));
    let w = a.wire();
    assert_eq!(&w[..4], &[0x10, b'a', b'b', b'c']);
    assert_eq!(&w[4..8], &0x5566_7788u32.to_le_bytes());
    assert_eq!(&w[8..12], &1u32.to_le_bytes());
    assert_eq!(&w[12..], &0x68f9_918e_c177_696bu64.to_le_bytes());
}

#[test]
fn append_round_trip() {
    let (a, b) = linked!(1);
    tables(&a, &b);
    let p = payload(DG_LIMIT_IP - TRAILER, 3);
    assert_eq!(a.send_to(&ip(B), &p, T0), (1, false));
    let w = a.wire();
    assert_eq!(w.len(), p.len() + TRAILER);
    assert_eq!(b.recv(A, &w, T0), Ok(p));
}

#[test]
fn slack_round_trip_restores_zeros() {
    let (a, b) = linked!(2);
    tables(&a, &b);
    let mut p = payload(DG_LIMIT_IP, 5);
    p[DG_LIMIT_IP - TRAILER..].fill(0);
    assert_eq!(send_frame(&p, Transport::Ip), SendFrame::Slack);
    assert_eq!(a.send_to(&ip(B), &p, T0), (1, false));
    let w = a.wire();
    assert_eq!(w.len(), DG_LIMIT_IP);
    assert_eq!(b.recv(A, &w, T0), Ok(p));
}

#[test]
fn refuse_returns_false_and_never_sends() {
    let (a, b) = linked!(3);
    tables(&a, &b);
    let p = payload(DG_LIMIT_IP - TRAILER + 1, 9);
    assert_eq!(a.send_to(&ip(B), &p, T0), (0, false));
    assert!(a.env.take_dg().is_empty());
    assert_eq!(a.env.refused(), [Refusal::DatagramNoRoom]);
    let r = send_packet(&a.cx(T0), 0, &ip(B), None, || panic!("not stock"));
    assert_eq!(r, 0);
    assert!(a.env.take_dg().is_empty());
}

#[test]
fn oversize_rejected_before_lookup() {
    let a = Side::new(test_engine!(), A);
    let p = payload(DG_LIMIT_IP + 1, 1);
    assert_eq!(a.send_to(&ip(O), &p, T0), (0, false));
    assert_eq!(a.env.refused(), [Refusal::DatagramNoRoom]);
    let b = Side::new(test_engine!(), B);
    assert_eq!(
        b.recv(A, &payload(DG_LIMIT_IP + 1, 2), T0),
        Err(Some(PeerAuthClass::DatagramLength))
    );
    assert_eq!(
        b.recv(A, &payload(TRAILER - 1, 2), T0),
        Err(Some(PeerAuthClass::DatagramLength))
    );
}

#[test]
fn unknown_index_zero_macs() {
    let (a, b) = linked!(4);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(40, 1), T0);
    let mut w = a.wire();
    let n = w.len();
    w[n - 16..n - 12].copy_from_slice(&0x0BAD_1DEAu32.to_le_bytes());
    w[n - 8..].fill(0x5A);
    let mut call = RecvCall::default();
    assert_eq!(
        open_received_in(&b.cx(T0), &ip(A), &mut w, 0, &mut call),
        Verdict::Reject { retry: true }
    );
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramNoSession]);
    assert_eq!(call.macs, 0);
}

#[test]
fn demonware_transport_limit_1251_sealed() {
    let (a, b) = linked!(5);
    let dw = |x| raw(x, netadr::TYPE_DEMONWARE);
    a.g.set(&[(B, adr_key(&dw(B)))]);
    b.g.set(&[(A, adr_key(&dw(A)))]);
    let fits = payload(DG_LIMIT_DW - TRAILER, 7);
    assert_eq!(a.send_to(&dw(B), &fits, T0), (1, false));
    let (to, w) = a.env.take_dg().remove(0);
    assert_eq!(to, dw(B));
    assert_eq!(w.len(), DG_LIMIT_DW);
    let mut wb = w.clone();
    assert_eq!(
        open_received_in(&b.cx(T0), &dw(A), &mut wb, 0, &mut RecvCall::default()),
        Verdict::Accept(fits.len())
    );
    assert_eq!(&wb[..fits.len()], &fits[..]);
    let over = payload(DG_LIMIT_DW - TRAILER + 1, 7);
    assert_eq!(a.send_to(&dw(B), &over, T0), (0, false));
    assert_eq!(send_frame(&over, Transport::Ip), SendFrame::Append);
}

#[test]
fn tampered_rejected() {
    let (a, b) = linked!(6);
    tables(&a, &b);
    let nick = label(b.e, A, 3);
    a.send_to(&ip(B), &payload(64, 1), T0);
    let w = a.wire();
    for i in [0, 10, w.len() - 17, w.len() - 9, w.len() - 1] {
        let mut t = w.clone();
        t[i] ^= 0x01;
        assert!(b.recv(A, &t, T0).is_err(), "flip at {i} accepted");
    }
    let mut t = w.clone();
    t[10] ^= 0x01;
    let _ = dropped(&b.env);
    assert_eq!(b.recv(A, &t, T0), Err(Some(PeerAuthClass::DatagramTag)));
    assert_eq!(dropped(&b.env), [(nick, DropWhy::Tag)]);
    assert_eq!(b.recv(O, &t, T0), Err(Some(PeerAuthClass::DatagramTag)));
    assert_eq!(dropped(&b.env), []);
    assert!(b.recv(A, &w, T0).is_ok());
}

#[test]
fn replay_rejected() {
    let (a, b) = linked!(7);
    tables(&a, &b);
    let nick = label(b.e, A, 4);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let w = a.wire();
    assert!(b.recv(A, &w, T0).is_ok());
    assert_eq!(b.recv(A, &w, T0), Err(Some(PeerAuthClass::DatagramReplay)));
    assert_eq!(dropped(&b.env), [(nick, DropWhy::Replay)]);
}

#[test]
fn datagram_reports_activity() {
    let (a, b) = linked!(7);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let w = a.wire();
    assert!(b.recv(A, &w, T0).is_ok());
    assert!(b.recv(A, &w, T0).is_err());
    assert_eq!(b.env.opens.load(Ordering::Relaxed), 1);
    let everyone = |_: &AdrKey| true;
    let mut cx = b.cx(T0);
    cx.exempt = &everyone;
    let mut ok = payload(20, 1);
    assert_eq!(
        open_received_in(&cx, &ip(A), &mut ok, 0, &mut RecvCall::default()),
        Verdict::Accept(20)
    );
    assert_eq!(b.env.opens.load(Ordering::Relaxed), 1);
}

#[test]
fn old_session_rejected_after_grace() {
    let (a, b) = linked!(8);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let old1 = a.wire();
    a.send_to(&ip(B), &payload(30, 2), T0);
    let old2 = a.wire();
    install(&b, A, 900, 901, [0x33; 16], [0x44; 16]);
    assert!(b.recv(A, &old1, T0 + OLD_SESSION_GRACE_MS).is_ok());
    b.e.sessions
        .try_lock()
        .unwrap()
        .expire(T0 + OLD_SESSION_GRACE_MS + 1);
    assert_eq!(
        b.recv(A, &old2, T0 + OLD_SESSION_GRACE_MS + 1),
        Err(Some(PeerAuthClass::DatagramNoSession))
    );
}

#[test]
fn fragment_src_id_must_be_session_peer() {
    let (a, b) = linked!(9);
    tables(&a, &b);
    a.send_to(&ip(B), &e0(B, A, &payload(40, 1)), T0);
    assert!(b.recv(A, &a.wire(), T0).is_ok());
    a.send_to(&ip(B), &payload(40, 1), T0);
    assert!(b.recv(A, &a.wire(), T0).is_ok());
    a.send_to(&ip(B), &e0(B, M, &payload(40, 1)), T0);
    assert_eq!(
        b.recv(A, &a.wire(), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    a.send_to(&ip(B), &[E0_MARKER, 1, 2, 3], T0);
    assert_eq!(
        b.recv(A, &a.wire(), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    assert!(!ids_ok(&e0(B, 0xDEAD_FA11, &[])));
    assert!(check_ids(&e0(M, A, &[]), A, &LocalSet::new([B, M])));
    assert!(!ids_ok(&e0(0, A, &[])));
}

#[test]
fn join_key() {
    let (a, b) = linked!(10);
    a.g.set(&[(B, Some(key(B)))]);
    let join_record_key = 0x0186_0000_0000_0777;
    a.send_to(&ip(B), &e0(B, A, &payload(30, 1)), T0);
    assert!(b.recv(A, &a.wire(), T0).is_ok());
    for member in [false, true] {
        b.g.set(if member { &[(A, None)][..] } else { &[] });
        a.send_to(&ip(B), &e0(join_record_key, A, &payload(30, 2)), T0);
        assert_eq!(
            b.recv(A, &a.wire(), T0),
            Err(Some(PeerAuthClass::DatagramIdentity))
        );
    }
}

fn steam_auth(cmd: &[u8], claim: u64) -> Vec<u8> {
    let mut p = vec![0xFF; 4];
    p.extend_from_slice(cmd);
    p.push(0);
    p.extend_from_slice(&claim.to_le_bytes());
    p.extend_from_slice(&[0x11, 0x22, 0, 0, 0, 0, 0, 0, 4, 0, 9, 9, 9, 9]);
    p
}

#[test]
fn claimed_xuid_checked() {
    assert!(ids_ok(&steam_auth(b"steamAuth", A)));
    assert!(!ids_ok(&steam_auth(b"steamAuth", O)));
    for cmd in [
        &b"STEAMAUTH"[..],
        b" steamauth",
        b"\t\x01 steamAuth",
        b"steamauth extra words",
    ] {
        assert!(!ids_ok(&steam_auth(cmd, O)), "{cmd:?}");
        assert!(ids_ok(&steam_auth(cmd, A)), "{cmd:?}");
    }
    let mut nl = steam_auth(b"steamauth", O);
    nl[4 + 9] = b'\n';
    assert!(!ids_ok(&nl));
    assert!(ids_ok(&steam_auth(b"getchallenge", O)));
    assert!(ids_ok(&steam_auth(b"steamauthx", O)));
}

#[test]
fn padded_steam_auth_without_terminator_rejected() {
    let mut p = vec![0xFF; 4];
    p.extend_from_slice(b"steamauth");
    p.extend(std::iter::repeat_n(b' ', 1100));
    assert!(!ids_ok(&p));
    p.extend(std::iter::repeat_n(b'x', 8));
    assert!(!ids_ok(&p));
    let mut short = steam_auth(b"steamauth", A);
    short.truncate(4 + 10 + 7);
    assert!(!ids_ok(&short));
    let mut long = vec![0xFF; 4];
    long.extend_from_slice(b"steamauth");
    long.extend(std::iter::repeat_n(b' ', 500));
    long.push(0);
    long.extend_from_slice(&A.to_le_bytes());
    assert!(ids_ok(&long));
    long[4 + 9 + 500 + 1] ^= 1;
    assert!(!ids_ok(&long));
}

#[test]
fn steam_auth_parser_matches_the_server_reader_or_fails_closed() {
    let line = |pad: usize, end: Option<u8>| {
        let mut p = vec![0xFF; 4];
        p.extend_from_slice(b"steamauth");
        p.extend(std::iter::repeat_n(b' ', pad));
        if let Some(e) = end {
            p.push(e);
        }
        p.extend_from_slice(&A.to_le_bytes());
        p
    };
    assert!(ids_ok(&line(0x400 - 10, Some(0))));
    for pad in [0x400 - 9, 0x400, 0x500] {
        assert!(!ids_ok(&line(pad, Some(0))), "{pad}");
        assert!(!ids_ok(&line(pad, Some(b'\n'))), "{pad}");
        assert!(!ids_ok(&line(pad, None)), "{pad}");
    }
    assert!(!ids_ok(&line(300, None)));
    for cmd in [
        &b"\"steamauth\""[..],
        b"steamauth;",
        b"/steamauth",
        b"\"STEAMAUTH",
    ] {
        assert!(!ids_ok(&steam_auth(cmd, A)), "{cmd:?}");
    }
    for cmd in [&b"steamAuthReq"[..], b"connect \"\\name\\x\"", b"getstatus"] {
        assert!(ids_ok(&steam_auth(cmd, O)), "{cmd:?}");
    }
    let mut other = vec![0xFF; 4];
    other.extend_from_slice(b"getstatus");
    other.extend(std::iter::repeat_n(b'x', 0x600));
    assert!(ids_ok(&other));
}

fn oob(rest: &[u8]) -> Vec<u8> {
    [&OOB_MARKER[..], rest].concat()
}

#[test]
fn an_unproven_source_is_held_until_its_peer_answers() {
    let (a, b) = linked!(12);
    let o = Side::new(test_engine!(), O);
    link(&o, &b, 13);
    a.g.set(&[(B, Some(key(B)))]);
    o.g.set(&[(B, Some(key(B)))]);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let first = a.wire();
    assert_eq!(b.recv(0x77, &first, T0), Err(None));
    assert_eq!(b.env.refused(), [Refusal::PathUnverified]);
    b.e.flush(B, T0, &b.env);
    let [(to, challenge)] = <[_; 1]>::try_from(b.env.take_dg()).unwrap();
    assert_eq!(to, ip(0x77));
    assert_eq!(challenge.len(), netauth::limits::CTL_DG);
    o.send_to(&ip(B), &payload(30, 2), T0);
    assert_eq!(b.recv(0x77, &o.wire(), T0), Err(None));
    assert_eq!(owner_of(&b, 0x77), Owner::None);
    assert_eq!(a.recv(B, &challenge, T0), Err(None));
    a.e.flush(A, T0, &a.env);
    let [(to, response)] = <[_; 1]>::try_from(a.env.take_dg()).unwrap();
    assert_eq!(to, ip(B));
    assert_eq!(b.recv(0x77, &response, T0), Err(None));
    assert!(owner_of(&b, 0x77) == Owner::Xuid(A, Source::Verified));
    assert!(b.recv(0x77, &first, T0).is_ok());
    o.send_to(&ip(B), &payload(30, 3), T0);
    assert_eq!(
        b.recv(0x77, &o.wire(), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    assert_eq!(
        b.recv(0x77, &response, T0),
        Err(Some(PeerAuthClass::DatagramReplay))
    );
}

#[test]
fn a_challenge_answers_from_the_net_id_and_to_the_raw_source() {
    let (a, b) = linked!(16);
    a.g.set(&[(B, Some(key(B)))]);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let mut from = ip(0x66);
    from[12] = 2;
    let mut w = a.wire();
    assert_eq!(
        open_received_in(&b.cx(T0), &from, &mut w, 3, &mut RecvCall::default()),
        Verdict::Reject { retry: true }
    );
    b.e.flush(B, T0, &b.env);
    let [(to, c)] = <[_; 1]>::try_from(b.env.take_dg()).unwrap();
    assert_eq!((to, c.len()), (from, netauth::limits::CTL_DG));
    assert_eq!(*b.env.netsrcs.lock().unwrap(), [3]);
}

#[test]
fn marker_shaped_datagrams_cost_two_tags_at_most() {
    let (a, b) = linked!(17);
    tables(&a, &b);
    let mut p = vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 1];
    p.extend_from_slice(&[7; 8]);
    assert_eq!(p.len() + TRAILER, netauth::limits::CTL_DG);
    a.send_to(&ip(B), &p, T0);
    let w = a.wire();
    assert_eq!(w.len(), netauth::limits::CTL_DG);
    let mut call = RecvCall::default();
    let mut good = w.clone();
    assert_eq!(
        open_received_in(&b.cx(T0), &ip(A), &mut good, 0, &mut call),
        Verdict::Accept(p.len())
    );
    assert_eq!(call.macs, 2);
    a.send_to(&ip(B), &p, T0);
    let mut forged = a.wire();
    forged[29] ^= 1;
    let mut call = RecvCall::default();
    assert_eq!(
        open_received_in(&b.cx(T0), &ip(A), &mut forged, 0, &mut call),
        Verdict::Reject { retry: true }
    );
    assert_eq!(call.macs, 2);
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramTag]);
}

fn owner_of(s: &Side, x: u64) -> Owner {
    s.e.addr.try_lock().unwrap().owner(&key(x))
}

#[test]
fn outsider_claims_member_address() {
    let m = Side::new(test_engine!(), M);
    let o = Side::new(test_engine!(), O);
    let b = Side::new(test_engine!(), B);
    link(&m, &b, 14);
    link(&o, &b, 15);
    m.g.set(&[(B, Some(key(B)))]);
    o.g.set(&[(B, Some(key(B)))]);
    let send = |s: &Side, n| {
        s.send_to(&ip(B), &payload(30, n), T0);
        s.wire()
    };
    b.g.set(&[(M, Some(key(M)))]);
    assert_eq!(
        b.recv(M, &send(&o, 1), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    assert!(b.recv(M, &send(&m, 2), T0).is_ok());
    b.g.set(&[]);
    assert!(b.recv(M, &send(&m, 3), T0).is_ok());
    assert_eq!(
        b.recv(M, &send(&o, 4), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    let addr = 0x55;
    assert_eq!(b.recv(addr, &send(&o, 5), T0), Err(None));
    assert_eq!(b.recv(addr, &send(&m, 6), T0), Err(None));
    assert_eq!(owner_of(&b, addr), Owner::None);
    b.g.set(&[(M, Some(key(addr)))]);
    assert!(b.recv(addr, &send(&m, 7), T0).is_ok());
    assert_eq!(
        b.recv(addr, &send(&o, 8), T0),
        Err(Some(PeerAuthClass::DatagramIdentity))
    );
    b.g.set(&[]);
    assert!(b.recv(addr, &send(&m, 9), T0).is_ok());
    assert!(b.e.addr.try_lock().unwrap().owner(&key(addr)) == Owner::Xuid(M, Source::GameTable));
}

#[test]
fn unresolved_refused_with_diag() {
    let a = Side::new(test_engine!(), A);
    assert_eq!(a.send_to(&ip(O), b"\xFF\xFF\xFF\xFFping", T0), (0, false));
    assert_eq!(a.env.refused(), [Refusal::DatagramUnresolved]);
    assert!(a.env.take_dg().is_empty() && a.env.take_im().is_empty());
    let mut cx = a.cx(T0);
    cx.locals = LocalSet::default();
    assert_eq!(send_packet(&cx, 0, &ip(O), Some(b"abc"), || 1), 0);
    assert_eq!(a.env.refused(), [Refusal::DatagramUnresolved]);
}

#[test]
fn nothing_is_received_before_a_player_signs_in() {
    let (a, b) = linked!(48);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let w = a.wire();
    let mut cx = b.cx(T0);
    cx.locals = LocalSet::default();
    let mut call = RecvCall::default();
    assert_eq!(
        open_received_in(&cx, &ip(A), &mut w.clone(), 0, &mut call),
        Verdict::Reject { retry: true }
    );
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramNoSession]);
    assert_eq!(call.macs, 0);
    assert_eq!(b.recv(A, &w, T0), Ok(payload(30, 1)));
}

#[test]
fn loopback_passes_through_untouched() {
    let a = Side::new(test_engine!(), A);
    for ty in [netadr::TYPE_LOOPBACK, 0, 1, 7] {
        let (r, called) = a.send_to(&raw(0, ty), &payload(DG_LIMIT_IP + 100, 1), T0);
        assert_eq!((r, called), (0xABCD_EF01, true));
    }
    assert!(a.env.take_dg().is_empty());
    assert!(a.env.refused().is_empty());
    let mut cx = a.cx(T0);
    let only_o = |k: &AdrKey| *k == key(O);
    cx.exempt = &only_o;
    assert_eq!(send_packet(&cx, 0, &ip(O), None, || 0x55), 0x55);
}

#[test]
fn pending_peer_queues_and_returns_true() {
    let a = Side::new(test_engine!(), A);
    a.g.set(&[(B, Some(key(B)))]);
    assert_eq!(a.send_to(&ip(B), &payload(30, 1), T0), (1, false));
    assert_eq!(a.send_to(&ip(B), &payload(30, 2), T0), (1, false));
    assert!(a.env.take_dg().is_empty());
    assert!(a.e.dgq.try_lock().unwrap().has_peer(B));
}

#[test]
fn no_session_starts_handshake_once() {
    let a = Side::new(test_engine!(), A);
    a.g.set(&[(B, Some(key(B)))]);
    for i in 0..5 {
        assert_eq!(a.send_to(&ip(B), &payload(30, i), T0), (1, false));
    }
    assert_eq!(a.env.started(true), 1);
    assert!(a.e.driver.try_lock().unwrap().initiating(B));
}

fn deliver_hs(from: &Side, to: &Side, now: u64, keep: impl Fn(u8) -> bool) {
    let msgs = from.env.take_im();
    for (peer, ty, data) in msgs {
        assert_eq!((peer, ty), (to.local, HS_IM_TYPE));
        if keep(data[1]) {
            let _ = to.e.on_handshake(to.local, from.local, &data, now, &to.env);
        }
    }
}

#[test]
fn implicit_accept_from_datagram() {
    let (a, b) = (Side::new(test_engine!(), A), Side::new(test_engine!(), B));
    tables(&a, &b);
    assert_eq!(a.send_to(&ip(B), &payload(30, 1), T0), (1, false));
    for _ in 0..8 {
        for s in [&a, &b] {
            drain_jobs(s.e);
            s.e.flush(s.local, T0, &s.env);
        }
        deliver_hs(&a, &b, T0, |_| true);
        deliver_hs(&b, &a, T0, |kind| kind != ACCEPT);
    }
    assert!(b.e.sessions.try_read().unwrap().live_for(A).is_some());
    assert!(a.e.sessions.try_read().unwrap().live_for(B).is_none());
    let _ = b.env.take_dg();
    assert_eq!(b.send_to(&ip(A), &payload(30, 9), T0), (1, false));
    assert_eq!(b.recv_on(&a, T0), Ok(payload(30, 9)));
    assert!(a.e.sessions.try_read().unwrap().live_for(B).is_some());
}

struct Rx {
    buf: Vec<u8>,
    msg: MsgT,
    from: [u8; NETADR_LEN],
    calls: usize,
}

impl Rx {
    fn new() -> Self {
        let mut r = Rx {
            buf: vec![0u8; 0x600],
            msg: MsgT::default(),
            from: [0; NETADR_LEN],
            calls: 0,
        };
        r.msg.data = r.buf.as_mut_ptr() as usize;
        r.msg.maxsize = 0x5FF;
        r
    }

    fn run(&mut self, n: u32, mut judge: impl FnMut(usize, Option<&mut [u8]>) -> Verdict) -> u32 {
        let base = self.buf.as_ptr() as usize;
        let mut i = 0usize;
        let original = |rx: &mut Rx| {
            rx.calls += 1;
            assert_eq!(rx.msg.data, base, "data pointer not restored");
            rx.msg.data = base + 1;
            rx.msg.cursize = n;
            0x7700_0001
        };
        get_packet_loop(
            &mut Port { rx: self, original },
            |w, _| {
                i += 1;
                judge(i, w)
            },
            |_| None,
        )
    }
}

struct Port<'r, F: FnMut(&mut Rx) -> u32> {
    rx: &'r mut Rx,
    original: F,
}

impl<F: FnMut(&mut Rx) -> u32> RecvGame for Port<'_, F> {
    fn msg(&self) -> MsgT {
        self.rx.msg
    }
    fn set_data(&mut self, data: usize) {
        self.rx.msg.data = data;
    }
    fn set_cursize(&mut self, n: u32) {
        self.rx.msg.cursize = n;
    }
    fn set_readcount(&mut self, n: u32) {
        self.rx.msg.readcount = n;
    }
    fn set_target_local_net_id(&mut self, id: i32) {
        self.rx.msg.target_local_net_id = id;
    }
    fn source(&self) -> [u8; NETADR_LEN] {
        self.rx.from
    }
    fn set_source(&mut self, adr: &[u8; NETADR_LEN]) {
        self.rx.from = *adr;
    }
    fn original(&mut self) -> u32 {
        (self.original)(self.rx)
    }
    fn bytes(&mut self, addr: usize, len: usize) -> &mut [u8] {
        let at = addr - self.rx.buf.as_ptr() as usize;
        &mut self.rx.buf[at..at + len]
    }
}

#[test]
fn retry_bounded_and_restores_data_pointer() {
    let mut rx = Rx::new();
    let r = rx.run(40, |_, _| Verdict::Reject { retry: true });
    assert_eq!(r, 0);
    assert_eq!(rx.calls, RECV_RETRY_MAX);
    assert_eq!(rx.msg.data, rx.buf.as_ptr() as usize);
    assert_eq!(rx.msg.cursize, 0);
    let mut rx = Rx::new();
    let r = get_packet_loop(
        &mut Port {
            rx: &mut rx,
            original: |_: &mut Rx| 0x1234_5600,
        },
        |_, _| panic!("nothing to judge"),
        |_| None,
    );
    assert_eq!(r, 0x1234_5600);
}

#[test]
fn a_receive_ends_the_mark_an_earlier_message_left() {
    use crate::net::auth::dedicated;
    let end_of_queue = |rx: &mut Rx| {
        get_packet_loop(
            &mut Port {
                rx,
                original: |_: &mut Rx| 0,
            },
            |_, _| panic!("nothing to judge"),
            |_| None,
        )
    };
    use crate::protections::{Telemetry as _, once::LOBBY_MESSAGE};
    let t = crate::protections::recording::Recording::new();
    let act = || LOBBY_MESSAGE.of(&t).add_to_total();
    dedicated::mark_info_response_only();
    core::mem::forget(LOBBY_MESSAGE.hold());
    act();
    assert!(!dedicated::read_allowed(7));
    assert_eq!(end_of_queue(&mut Rx::new()), 0);
    assert!(dedicated::read_allowed(7));
    LOBBY_MESSAGE.next();
    act();
    assert_eq!(t.total(), 2);
}

struct DgQueue {
    rx: Rx,
    left: std::collections::VecDeque<([u8; NETADR_LEN], Vec<u8>)>,
    reads: usize,
    call: RecvCall,
}

impl DgQueue {
    fn of(d: impl IntoIterator<Item = Vec<u8>>) -> Self {
        Self::from(d.into_iter().map(|d| (ip(A), d)))
    }

    fn from(d: impl IntoIterator<Item = ([u8; NETADR_LEN], Vec<u8>)>) -> Self {
        DgQueue {
            rx: Rx::new(),
            left: d.into_iter().collect(),
            reads: 0,
            call: RecvCall::default(),
        }
    }

    fn recv(&mut self, b: &Side) -> u32 {
        let cx = b.cx(T0);
        self.call = RecvCall::default();
        let (left, reads, call) = (&mut self.left, &mut self.reads, &mut self.call);
        let original = |rx: &mut Rx| {
            *reads += 1;
            let Some((adr, d)) = left.pop_front() else {
                return 0;
            };
            rx.from = adr;
            rx.buf[..d.len()].copy_from_slice(&d);
            rx.msg.cursize = d.len() as u32;
            1
        };
        get_packet_loop(
            &mut Port {
                rx: &mut self.rx,
                original,
            },
            |w, arr| judge_received(&cx, arr, w, call),
            |_| None,
        )
    }
}

fn forged(w: &[u8], i: usize) -> Vec<u8> {
    let mut f = w.to_vec();
    f[1 + i % 20] ^= 0x55;
    f
}

#[test]
fn forgeries_from_one_source_do_not_starve_another() {
    let (a, b) = linked!(8);
    let m = Side::new(test_engine!(), M);
    link(&m, &b, 9);
    b.g.set(&[(A, Some(key(A))), (M, Some(key(M)))]);
    a.g.set(&[(B, Some(key(B)))]);
    let real = payload(30, 9);
    a.send_to(&ip(B), &real, T0);
    let w = a.wire();
    let n = RECV_MAC_REJECT_MAX + 100;
    let mut d: Vec<_> = (0..n).map(|i| (ip(O), forged(&w, i))).collect();
    m.g.set(&[(B, Some(key(B)))]);
    m.send_to(&ip(B), &real, T0);
    d.push((ip(M), m.wire()));
    let mut q = DgQueue::from(d);
    assert_eq!(q.recv(&b), 1);
    assert_eq!(q.reads, n + 1);
    assert_eq!(&q.rx.buf[..real.len()], &real[..]);
    assert_eq!(q.call.macs as usize, RECV_MAC_REJECT_MAX + 1);
    a.send_to(&ip(B), &real, T0);
    let mut d: Vec<_> = (0..n).map(|i| (ip(O), forged(&w, i))).collect();
    d.push((ip(A), a.wire()));
    let mut q = DgQueue::from(d);
    assert_eq!(q.recv(&b), 1);
    assert_eq!(&q.rx.buf[..real.len()], &real[..]);
}

#[test]
fn replays_and_foreign_sources_cost_no_mac() {
    let (a, b) = linked!(10);
    b.g.set(&[(A, Some(key(A))), (M, Some(key(M)))]);
    a.g.set(&[(B, Some(key(B)))]);
    a.send_to(&ip(B), &payload(30, 9), T0);
    let w = a.wire();
    let mut q = DgQueue::of([w.clone()]);
    assert_eq!(q.recv(&b), 1);
    assert_eq!(q.call.macs, 1);
    let _ = b.env.fired();
    a.send_to(&ip(B), &payload(30, 9), T0);
    let fresh = a.wire();
    let mut q = DgQueue::from([(ip(A), w.clone()), (ip(M), forged(&fresh, 3))]);
    assert_eq!(q.recv(&b), 0);
    assert_eq!(q.reads, 3);
    assert_eq!(q.call.macs, 0);
    assert_eq!(
        b.env.fired(),
        [
            PeerAuthClass::DatagramReplay,
            PeerAuthClass::DatagramIdentity
        ]
    );
}

#[test]
fn mac_work_per_call_is_bounded() {
    let (a, b) = linked!(11);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 9), T0);
    let w = a.wire();
    for sources in [
        1usize,
        RECV_FAILED_SOURCES,
        RECV_FAILED_SOURCES + 1,
        RECV_RETRY_MAX,
    ] {
        let d = (0..RECV_RETRY_MAX).map(|i| (ip(0x1000 + (i % sources) as u64), forged(&w, i)));
        let mut q = DgQueue::from(d);
        assert_eq!(q.recv(&b), 0, "{sources}");
        assert_eq!(q.reads, RECV_RETRY_MAX, "{sources}");
        let macs = q.call.macs as usize;
        assert!(macs <= RECV_MAC_REJECT_GLOBAL_MAX, "{sources}: {macs}");
        if sources <= RECV_FAILED_SOURCES {
            assert!(macs < RECV_MAC_REJECT_MAX + sources, "{sources}: {macs}");
        }
    }
}

#[test]
fn recv_call_skips_only_failed_sources_until_the_global_budget() {
    let src = |i: u64| adr_key(&ip(0x2000 + i)).unwrap();
    let mut c = RecvCall::default();
    for _ in 0..RECV_MAC_REJECT_MAX - 1 {
        c.note_fail(src(0));
    }
    assert!(!c.skips(&src(0)));
    c.note_fail(src(0));
    assert!(c.skips(&src(0)));
    assert!(!c.skips(&src(1)));
    for i in 1..=RECV_FAILED_SOURCES as u64 {
        c.note_fail(src(i));
    }
    assert!(c.skips(&src(5)), "listed");
    assert!(
        !c.skips(&src(999)),
        "overflowed, but under the global budget"
    );
    while c.fails < RECV_MAC_REJECT_GLOBAL_MAX {
        c.note_fail(src(999));
    }
    assert!(c.skips(&src(12345)));
}

#[test]
fn real_datagram_after_a_junk_burst_is_delivered() {
    let (a, b) = linked!(7);
    tables(&a, &b);
    let real = payload(30, 9);
    for junk in [1, 1000, RECV_RETRY_MAX - 1] {
        assert_eq!(a.send_to(&ip(B), &real, T0), (1, false));
        let mut q = DgQueue::of((0..junk).map(|i| payload(40, i as u8)).chain([a.wire()]));
        let r = q.recv(&b);
        assert_eq!(r, 1, "junk={junk}");
        assert_eq!(q.reads, junk + 1, "junk={junk}");
        assert_eq!(q.rx.msg.cursize as usize, real.len(), "junk={junk}");
        assert_eq!(&q.rx.buf[..real.len()], &real[..], "junk={junk}");
        assert_eq!(b.env.fired().len(), junk, "junk={junk}");
        assert!(b.env.refused().is_empty());
    }
    let mut q = DgQueue::of((0..RECV_RETRY_MAX + 10).map(|i| payload(40, i as u8)));
    assert_eq!(q.recv(&b), 0);
    assert_eq!(q.reads, RECV_RETRY_MAX);
    assert_eq!(q.left.len(), 10);
}

#[test]
fn retry_disabled_on_unsafe_branch() {
    let mut rx = Rx::new();
    assert_eq!(rx.run(40, |_, _| Verdict::Reject { retry: false }), 0);
    assert_eq!(rx.calls, 1);
    assert_eq!(rx.msg.data, rx.buf.as_ptr() as usize);
}

#[test]
fn first_valid_after_forgeries_delivered() {
    let mut rx = Rx::new();
    let r = rx.run(40, |i, w| {
        assert_eq!(w.map(|w| w.len()), Some(40));
        if i < 4 {
            Verdict::Reject { retry: true }
        } else {
            Verdict::Accept(24)
        }
    });
    assert_eq!(r, 0x7700_0001);
    assert_eq!(rx.calls, 4);
    assert_eq!(rx.msg.data, rx.buf.as_ptr() as usize + 1);
    assert_eq!(rx.msg.cursize, 24);
    let mut rx = Rx::new();
    let mut judged = 0;
    let r = rx.run(0x5FF, |_, w| {
        judged += 1;
        assert!(w.is_none());
        Verdict::Reject { retry: false }
    });
    assert_eq!((r, judged), (0, 1));
    assert_eq!(rx.msg.data, rx.buf.as_ptr() as usize);
    assert_eq!(rx.msg.cursize, 0);
}

#[test]
fn flush_happens_in_send_hook_not_get_packet() {
    let (a, b) = (Side::new(test_engine!(), A), Side::new(test_engine!(), B));
    tables(&a, &b);
    let queued = payload(30, 1);
    assert_eq!(a.send_to(&ip(B), &queued, T0), (1, false));
    assert!(a.env.take_dg().is_empty());
    link(&a, &b, 16);
    let mut junk = payload(40, 3);
    let _ = open_received_in(&a.cx(T0), &ip(B), &mut junk, 0, &mut RecvCall::default());
    assert!(a.env.take_dg().is_empty() && a.env.take_im().is_empty());
    let fresh = payload(30, 2);
    assert_eq!(a.send_to(&ip(B), &fresh, T0), (1, false));
    let sent = a.env.take_dg();
    assert_eq!(sent.len(), 2);
    assert_eq!(b.recv(A, &sent[0].1, T0), Ok(queued));
    assert_eq!(b.recv(A, &sent[1].1, T0), Ok(fresh));
}

fn entry(len: usize, seed: u8) -> Vec<u8> {
    let mut e = vec![0x40 | 3, 1, 0, 7, 0, 0, 0, 0, 1];
    e.extend_from_slice(&(len as u16).to_le_bytes());
    e.extend(payload(len, seed));
    e
}

fn bundle(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut b = e0(B, A, &[]);
    for e in entries {
        b.extend_from_slice(e);
    }
    b
}

fn unsealable() -> Vec<u8> {
    let first = entry(600, 1);
    let rest = 1250 - BUNDLE_PREFIX - first.len() - BUNDLE_ENTRY_HDR;
    let b = bundle(&[first, entry(rest, 2)]);
    assert_eq!(b.len(), 1250);
    assert_eq!(send_frame(&b, Transport::Ip), SendFrame::Refuse);
    b
}

fn malformed() -> Vec<u8> {
    let mut b = bundle(&[entry(600, 1), entry(611, 2)]);
    b[BUNDLE_PREFIX + 9] = 0xFF;
    b[BUNDLE_PREFIX + 10] = 0x7F;
    b
}

struct BundleTx {
    bytes: Vec<u8>,
    exempt: bool,
    exempt_asked: std::cell::Cell<bool>,
    sends: usize,
    passed: std::cell::Cell<usize>,
    pieces: std::cell::RefCell<Vec<(MsgT, Vec<u8>)>>,
    refused: std::cell::RefCell<Vec<Refusal>>,
}

impl BundleTx {
    fn of(bytes: Vec<u8>) -> Self {
        BundleTx {
            bytes,
            exempt: false,
            exempt_asked: Default::default(),
            sends: usize::MAX,
            passed: Default::default(),
            pieces: Default::default(),
            refused: Default::default(),
        }
    }

    fn msg(&self) -> MsgT {
        MsgT {
            data: self.bytes.as_ptr() as usize,
            cursize: self.bytes.len() as u32,
            maxsize: self.bytes.len() as u32 + 7,
            readcount: 3,
            target_local_net_id: 2,
            ..MsgT::default()
        }
    }
}

impl BundleGame for BundleTx {
    fn exempt(&self, _k: &AdrKey) -> bool {
        self.exempt_asked.set(true);
        self.exempt
    }
    fn bytes(&self, addr: usize, len: usize) -> &[u8] {
        let at = addr - self.bytes.as_ptr() as usize;
        &self.bytes[at..at + len]
    }
    fn pass(&self) -> u32 {
        self.passed.set(self.passed.get() + 1);
        0x7700_0001
    }
    fn send_piece(&self, copy: MsgT, piece: &[u8]) -> u32 {
        let mut p = self.pieces.borrow_mut();
        p.push((copy, piece.to_vec()));
        if p.len() <= self.sends {
            0x7700_0001
        } else {
            0x7700_0100
        }
    }
    fn refused(&self, r: Refusal) {
        self.refused.borrow_mut().push(r);
    }
}

#[test]
fn bundle_hook_passes_what_it_need_not_split() {
    type Edit = fn(&mut BundleTx, &mut MsgT, &mut [u8; NETADR_LEN]);
    let cases: [(Edit, &str); 6] = [
        (|_, _, a| *a = loopback(), "no transport"),
        (|t, _, _| t.exempt = true, "exempt"),
        (|_, m, _| m.data = 0, "null data"),
        (|_, m, _| m.maxsize = m.cursize - 1, "cursize past maxsize"),
        (
            |_, m, _| (m.cursize, m.maxsize) = (DG_SEND_BUF as u32 + 1, u32::MAX),
            "past the send buffer",
        ),
        (
            |t, m, _| {
                t.bytes = bundle(&[entry(100, 1)]);
                *m = t.msg();
            },
            "sealable",
        ),
    ];
    for (edit, what) in cases {
        let mut t = BundleTx::of(unsealable());
        let mut m = t.msg();
        let mut adr = ip(B);
        edit(&mut t, &mut m, &mut adr);
        assert_eq!(super::bundle(&adr, m, &t), 0x7700_0001, "{what}");
        assert_eq!(t.passed.get(), 1, "{what}");
        assert!(t.pieces.borrow().is_empty(), "{what}");
        assert!(t.refused.borrow().is_empty(), "{what}");
        assert_eq!(t.exempt_asked.get(), t.exempt, "{what}");
    }
}

#[test]
fn bundle_hook_sends_an_unsealable_bundle_as_pieces() {
    let t = BundleTx::of(unsealable());
    let m = t.msg();
    assert_eq!(super::bundle(&ip(B), m, &t), 1);
    assert_eq!(t.passed.get(), 0);
    let pieces = t.pieces.borrow();
    assert_eq!(pieces.len(), 2);
    let mut joined = Vec::new();
    for (copy, p) in pieces.iter() {
        let len = p.len() as u32;
        let want = MsgT {
            cursize: len,
            maxsize: len,
            ..m
        };
        assert_eq!(*copy, want);
        assert_eq!(p[..BUNDLE_PREFIX], t.bytes[..BUNDLE_PREFIX]);
        assert_ne!(send_frame(p, Transport::Ip), SendFrame::Refuse);
        joined.extend_from_slice(&p[BUNDLE_PREFIX..]);
    }
    assert_eq!(pieces[0].1[BUNDLE_PREFIX..], entry(600, 1)[..]);
    assert_eq!(joined, t.bytes[BUNDLE_PREFIX..]);
    assert!(t.refused.borrow().is_empty());
}

#[test]
fn bundle_hook_splits_for_the_demonware_limit() {
    let first = entry(600, 1);
    let rest = DG_LIMIT_DW - TRAILER + 1 - BUNDLE_PREFIX - first.len() - BUNDLE_ENTRY_HDR;
    let t = BundleTx::of(bundle(&[first, entry(rest, 2), entry(4, 3)]));
    let to = raw(B, netadr::TYPE_DEMONWARE);
    assert_eq!(super::bundle(&to, t.msg(), &t), 1);
    assert_eq!(t.passed.get(), 0);
    let mut joined = Vec::new();
    for (_, p) in t.pieces.borrow().iter() {
        assert_ne!(send_frame(p, Transport::Demonware), SendFrame::Refuse);
        joined.extend_from_slice(&p[BUNDLE_PREFIX..]);
    }
    assert_eq!(joined, t.bytes[BUNDLE_PREFIX..]);
}

#[test]
fn bundle_hook_stops_at_the_first_piece_not_sent() {
    for sends in [0, 1] {
        let mut t = BundleTx::of(unsealable());
        t.sends = sends;
        assert_eq!(super::bundle(&ip(B), t.msg(), &t), 0);
        assert_eq!(t.pieces.borrow().len(), sends + 1);
        assert_eq!(t.passed.get(), 0);
    }
}

#[test]
fn bundle_hook_notes_a_malformed_bundle_and_sends_nothing() {
    let mut not_e0 = unsealable();
    not_e0[0] = 0xFF;
    for b in [malformed(), not_e0] {
        assert_eq!(send_frame(&b, Transport::Ip), SendFrame::Refuse);
        let t = BundleTx::of(b);
        assert_eq!(super::bundle(&ip(B), t.msg(), &t), 0);
        assert_eq!(*t.refused.borrow(), [Refusal::BundleMalformed]);
        assert!(t.pieces.borrow().is_empty());
        assert_eq!(t.passed.get(), 0);
    }
}

#[test]
fn hooks_never_block_under_contention() {
    let (a, b) = linked!(17);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let w = a.wire();
    while_locked(b.e, lock_all, || {
        let mut wb = w.clone();
        assert_eq!(
            open_received_in(&b.cx(T0), &ip(A), &mut wb, 0, &mut RecvCall::default()),
            Verdict::Busy
        );
        let mut queue = DgQueue::of((0..10).map(|_| w.clone()));
        assert_eq!(queue.recv(&b), 0);
        assert_eq!(queue.reads, 1);
        let (r, _) = b.send_to(&ip(A), &payload(30, 2), T0);
        assert_eq!(r, 0);
        assert_eq!(held_count(), 0);
    });
    assert!(b.recv(A, &w, T0).is_ok());
}

#[test]
fn a_busy_control_queue_delays_a_challenge_and_no_send() {
    let (a, b) = linked!(47);
    tables(&a, &b);
    a.send_to(&ip(B), &payload(30, 1), T0);
    assert_eq!(b.recv(0x99, &a.wire(), T0), Err(None));
    let to = |b: &Side| -> Vec<_> { b.env.take_dg().into_iter().map(|d| d.0).collect() };
    while_locked(
        b.e,
        |e| e.ctl.lock_for_test(),
        || {
            assert_eq!(b.send_to(&ip(A), &payload(30, 2), T0), (1, false));
            assert_eq!(to(&b), [ip(A)]);
        },
    );
    b.e.flush(B, T0, &b.env);
    assert_eq!(to(&b), [ip(0x99)]);
}

fn any_netadr() -> impl Strategy<Value = [u8; NETADR_LEN]> {
    let ty = proptest::prop_oneof![
        4 => Just(Some(netadr::TYPE_IP)),
        4 => Just(Some(netadr::TYPE_DEMONWARE)),
        1 => Just(None),
    ];
    (any::<[u8; NETADR_LEN]>(), ty).prop_map(|(mut a, ty)| {
        if let Some(ty) = ty {
            a[0] |= 1;
            a[8..12].copy_from_slice(&ty.to_le_bytes());
        }
        a
    })
}

fn padding() -> impl Strategy<Value = Vec<u8>> {
    let len = proptest::prop_oneof![0..4usize, OOB_LINE_CAP - 12..OOB_LINE_CAP + 4];
    let blank = proptest::sample::select(vec![b' ', b'\t', 1]);
    (len, blank).prop_map(|(n, b)| vec![b; n])
}

/// The first word of the line the server keeps, in lower case, and what follows a line that fits.
fn server_reads(rest: &[u8]) -> (Vec<u8>, Option<&[u8]>) {
    let (line, after) = match rest.iter().position(|b| matches!(b, 0 | b'\n')) {
        Some(end) => (&rest[..end], Some(&rest[end + 1..])),
        None => (rest, None),
    };
    let kept = line.iter().take(OOB_LINE_CAP);
    let word = kept.skip_while(|b| **b <= b' ').take_while(|b| **b > b' ');
    let word = word.map(u8::to_ascii_lowercase).collect();
    (word, after.filter(|_| line.len() < OOB_LINE_CAP))
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2048))]

    #[test]
    fn proptest_a_command_is_read_as_the_server_reads_it_or_fails_closed(
        pad in padding(),
        word in proptest::sample::select(vec![&b""[..], b"connect", b"steamAuth"]),
        rest in proptest::prop_oneof![
            padding(),
            proptest::collection::vec(any::<u8>(), 0..0x600),
        ],
        end in proptest::sample::select(vec![&b""[..], b"\0", b"\n", b"\nanother\0"]),
        id in proptest::sample::select(vec![A, O]),
    ) {
        let p = oob(&[&pad, word, &rest, end, &id.to_le_bytes()].concat());
        let (word, after) = server_reads(&p[4..]);
        if word == b"steamauth" {
            let own = after.is_some_and(|a| a.starts_with(&A.to_le_bytes()));
            proptest::prop_assert!(own || !ids_ok(&p));
        }
        let _ = ids_ok(&p[4..]);
    }
}

proptest::proptest! {
    #[test]
    fn proptest_open_never_panics(
        wire in proptest::collection::vec(proptest::num::u8::ANY, 0..1400),
        from in any_netadr(),
        idx_hit: bool,
    ) {
        let b = Side::new(test_engine!(), B);
        if b.e.sessions.try_read().unwrap().live_for(A).is_none() {
            install(&b, A, 77, 78, [1; 16], [2; 16]);
        }
        b.g.set(&[(A, adr_key(&from))]);
        let mut w = wire;
        let n = w.len();
        if idx_hit && n >= TRAILER {
            w[n - 16..n - 12].copy_from_slice(&77u32.to_le_bytes());
            w[n - 12..n - 8].copy_from_slice(&1u32.to_le_bytes());
        }
        let mut call = RecvCall::default();
        let _ = open_received_in(&b.cx(T0), &from, &mut w, 0, &mut call);
        if idx_hit && adr_key(&from).is_some() && (TRAILER..=DG_RECV_MAX).contains(&n) {
            proptest::prop_assert!(call.macs > 0);
        }
        proptest::prop_assert_eq!(held_count(), 0);
    }

    #[test]
    fn proptest_seal_never_panics(
        payload in proptest::collection::vec(proptest::num::u8::ANY, 0..1400),
        to in any_netadr(),
    ) {
        let a = Side::new(test_engine!(), A);
        if a.e.sessions.try_read().unwrap().live_for(B).is_none() {
            install(&a, B, 87, 88, [1; 16], [2; 16]);
        }
        a.g.set(&[(B, adr_key(&to))]);
        let _ = send_packet(&a.cx(T0), 0, &to, Some(&payload), || 1);
        let sent = a.env.take_dg().len();
        let sealable = transport_of(&to)
            .is_some_and(|t| !payload.is_empty() && send_frame(&payload, t) != SendFrame::Refuse);
        if adr_key(&to).is_some() && sealable && payload[0] != E0_MARKER {
            proptest::prop_assert_eq!(sent, 1);
        }
        proptest::prop_assert_eq!(held_count(), 0);
    }
}

#[test]
fn exempt_source_unsliceable_or_oversize_rejected() {
    let b = Side::new(test_engine!(), B);
    let everyone = |_: &AdrKey| true;
    let mut cx = b.cx(T0);
    cx.exempt = &everyone;
    assert_eq!(
        judge_received(
            &cx,
            &Arrival::bare(ip(A), 0),
            None,
            &mut RecvCall::default()
        ),
        Verdict::Reject { retry: true }
    );
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramLength]);
    let mut big = payload(DG_LIMIT_IP + 1, 1);
    assert_eq!(
        open_received_in(&cx, &ip(A), &mut big, 0, &mut RecvCall::default()),
        Verdict::Reject { retry: true }
    );
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramLength]);
    let mut rx = Rx::new();
    assert_eq!(
        rx.run(0x5FF, |_, w| judge_received(
            &cx,
            &Arrival::bare(ip(A), 0),
            w,
            &mut RecvCall::default()
        )),
        0
    );
    assert_eq!(rx.calls, RECV_RETRY_MAX);
    let mut ok = payload(20, 1);
    assert_eq!(
        open_received_in(&cx, &ip(A), &mut ok, 0, &mut RecvCall::default()),
        Verdict::Accept(20)
    );
}

#[test]
fn an_exempt_server_cannot_send_as_a_player() {
    use crate::net::steam_id::ACCOUNT_GAME_SERVER;
    const SERVER: u64 = steam_id(ACCOUNT_GAME_SERVER, 9);
    let b = Side::new(test_engine!(), B);
    let everyone = |_: &AdrKey| true;
    let mut cx = b.cx(T0);
    cx.exempt = &everyone;
    let judge = |wire: &[u8]| {
        let mut w = wire.to_vec();
        open_received_in(&cx, &ip(O), &mut w, 0, &mut RecvCall::default())
    };
    for player in [A, B, M, O] {
        for body in [&[][..], &[7; 40]] {
            let v = judge(&e0(B, player, body));
            assert_eq!(v, Verdict::Reject { retry: true }, "{player:#x}");
            assert_eq!(b.env.fired(), [PeerAuthClass::DatagramIdentity]);
        }
    }
    let about_a_player = [&payload(20, 1)[..], &A.to_le_bytes()].concat();
    for wire in [
        e0(B, SERVER, &[7; 40]),
        e0(A, SERVER, &[7; 40]),
        e0(B, 0, &[7; 40]),
        about_a_player,
        b"\xFF\xFF\xFF\xFFinfoResponse \\x\\y".to_vec(),
        e0(B, A, &[])[..12].to_vec(),
    ] {
        assert_eq!(judge(&wire), Verdict::Accept(wire.len()), "{wire:x?}");
    }
    assert!(b.env.fired().is_empty());
}

#[test]
fn steady_state_reads_only_the_image_and_caches_locals() {
    use crate::net::auth::resolve::GameTables;
    use game_data::memory::fake::FakeMemory;

    struct Counted<'a, M> {
        mem: &'a M,
        outside: &'a AtomicUsize,
    }
    impl<M: game_data::Memory> game_data::Memory for Counted<'_, M> {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            let r = self.mem.read(addr, out);
            if r.is_err() {
                self.outside.fetch_add(1, Ordering::Relaxed);
            }
            r
        }
    }
    const STEPS: u64 = 200;
    const _: () = assert!(STEPS < LOCALS_TTL_MS);

    let (a, b) = linked!(18);
    const S: usize = 0x10_0000;
    let mut mem = FakeMemory::new();
    mem.map(S - 8, &[0u8; 0x1010]);
    mem.write(
        S + game_data::layout::lobby_session::HOST_XUID,
        &B.to_le_bytes(),
    );
    mem.write(S + game_data::layout::lobby_session::HOST_ADR, &ip(B));
    let image = crate::mem::Bounded {
        inner: mem,
        range: Some((S, S + 0x1000)),
    };
    let probes = AtomicUsize::new(0);
    let outside = AtomicUsize::new(0);
    let counted = Counted {
        mem: &image,
        outside: &outside,
    };
    let cache: TtlCache<LocalSet> = TtlCache::new();
    let hook = |local: u64, now: u64| -> (TableSnapshot, LocalSet) {
        let snap = GameTables {
            mem: &counted,
            sessions: [S, 0],
            pool: 0,
        }
        .snapshot();
        let locals = cache.get(now, || {
            probes.fetch_add(1, Ordering::Relaxed);
            LocalSet::new([local, 0])
        });
        (snap, locals)
    };
    for i in 0..STEPS {
        let now = T0 + i;
        let (g, locals) = hook(A, now);
        let cx = Ctx {
            e: a.e,
            env: &a.env,
            g: &g,
            hint: &a.hint,
            locals,
            now_ms: now,
            refresh_locals: &no_refresh,
            exempt: &never,
        };
        assert_eq!(
            send_packet(&cx, 0, &ip(B), Some(&payload(30, i as u8)), || 0),
            1
        );
        let mut w = a.wire();
        let (g, _) = hook(A, now);
        let cx = Ctx {
            e: b.e,
            env: &b.env,
            g: &g,
            hint: &b.hint,
            locals: LocalSet::new([B, 0]),
            now_ms: now,
            refresh_locals: &no_refresh,
            exempt: &never,
        };
        assert!(matches!(
            open_received_in(&cx, &ip(A), &mut w, 0, &mut RecvCall::default()),
            Verdict::Accept(_)
        ));
    }
    assert_eq!(probes.load(Ordering::Relaxed), 1);
    assert_eq!(outside.load(Ordering::Relaxed), 0);
    let _ = hook(A, T0 + LOCALS_TTL_MS + 1);
    assert_eq!(probes.load(Ordering::Relaxed), 2);
}

#[test]
fn ttl_cache_reads_through_when_busy() {
    let c: TtlCache<u64> = TtlCache::new();
    assert_eq!(c.get(T0, || 1), 1);
    assert_eq!(c.get(T0 + 10, || 2), 1);
    let _g = c.inner.try_lock().unwrap();
    assert_eq!(c.get(T0 + 11, || 3), 3);
}

#[test]
fn new_local_player_found_by_one_fresh_read() {
    let (a, b) = linked!(19);
    tables(&a, &b);
    let reads = AtomicUsize::new(0);
    let fresh = || {
        reads.fetch_add(1, Ordering::Relaxed);
        Some(LocalSet::new([B, M]))
    };
    let mut cx = b.cx(T0);
    cx.refresh_locals = &fresh;
    a.send_to(&ip(B), &e0(M, A, &payload(30, 1)), T0);
    let mut w = a.wire();
    assert!(matches!(
        open_received_in(&cx, &ip(A), &mut w, 0, &mut RecvCall::default()),
        Verdict::Accept(_)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 1);
    a.send_to(&ip(B), &e0(O, A, &payload(30, 2)), T0);
    let mut w = a.wire();
    assert_eq!(
        open_received_in(&cx, &ip(A), &mut w, 0, &mut RecvCall::default()),
        Verdict::Reject { retry: true }
    );
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramIdentity]);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    let mut forged = e0(M, A, &payload(46, 3));
    let n = forged.len();
    forged[n - 16..n - 12].copy_from_slice(&(19u32 * 2 + 101).to_le_bytes());
    let _ = open_received_in(&cx, &ip(A), &mut forged, 0, &mut RecvCall::default());
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramTag]);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    a.send_to(&ip(B), &e0(B, A, &payload(30, 4)), T0);
    let mut w = a.wire();
    assert!(matches!(
        open_received_in(&cx, &ip(A), &mut w, 0, &mut RecvCall::default()),
        Verdict::Accept(_)
    ));
    assert_eq!(reads.load(Ordering::Relaxed), 2);
    b.g.set(&[(A, Some(key(A))), (M, Some(key(M)))]);
    a.send_to(&ip(B), &e0(M, A, &payload(30, 5)), T0);
    let mut w = a.wire();
    let mut call = RecvCall::default();
    let _ = open_received_in(&cx, &ip(M), &mut w, 0, &mut call);
    assert_eq!(b.env.fired(), [PeerAuthClass::DatagramIdentity]);
    assert_eq!((call.macs, reads.load(Ordering::Relaxed)), (0, 2));
}

#[test]
fn ttl_cache_refresh_replaces_the_value() {
    let c: TtlCache<u64> = TtlCache::new();
    assert_eq!(c.get(T0, || 1), 1);
    assert_eq!(c.refresh(T0 + LOCALS_REFRESH_MIN_MS, || 2), Some(2));
    assert_eq!(c.get(T0 + LOCALS_REFRESH_MIN_MS + 1, || 3), 2);
}

#[test]
fn ttl_cache_refresh_is_rate_limited() {
    let c: TtlCache<u64> = TtlCache::new();
    let reads = std::cell::Cell::new(0);
    let load = || {
        reads.set(reads.get() + 1);
        7
    };
    assert_eq!(c.refresh(T0, load), Some(7));
    for dt in 0..LOCALS_REFRESH_MIN_MS {
        assert_eq!(c.refresh(T0 + dt, load), None);
    }
    assert_eq!(reads.get(), 1);
    assert_eq!(c.refresh(T0 + LOCALS_REFRESH_MIN_MS, load), Some(7));
    assert_eq!(reads.get(), 2);
}

struct LocalOnlyFeed {
    items: Vec<([u8; NETADR_LEN], u32, u32)>,
    next: usize,
}

impl LocalOnlyFeed {
    fn new(items: Vec<([u8; NETADR_LEN], u32, u32)>) -> Self {
        Self { items, next: 0 }
    }

    fn run(&mut self, rx: &mut Rx) -> (u32, usize) {
        let base = rx.buf.as_ptr() as usize;
        let mut reads = 0usize;
        let original = |rx: &mut Rx| {
            reads += 1;
            assert_eq!(rx.msg.data, base, "data pointer not restored");
            let Some(&(adr, len, ret)) = self.items.get(self.next) else {
                return 0;
            };
            self.next += 1;
            rx.from = adr;
            rx.msg.data = base + 1;
            rx.msg.cursize = len;
            ret
        };
        let r = get_packet_local_only(&mut Port { rx, original });
        (r, reads)
    }
}

#[test]
fn only_ready_reads_remote_datagrams() {
    use crate::net::auth::AuthMode;
    assert_eq!(recv_route(AuthMode::Ready, true), RecvRoute::Auth);
    for m in [AuthMode::Starting, AuthMode::Unavailable] {
        assert_eq!(recv_route(m, true), RecvRoute::LocalOnly, "{m:?}");
    }
    for m in [AuthMode::Starting, AuthMode::Ready, AuthMode::Unavailable] {
        assert_eq!(recv_route(m, false), RecvRoute::PassThrough, "{m:?}");
    }
}

#[test]
fn unavailable_drops_remote_datagrams_and_keeps_loopback() {
    let mut rx = Rx::new();
    let mut q = LocalOnlyFeed::new(vec![
        (ip(7), 40, 0x7700_0001),
        (raw(8, netadr::TYPE_DEMONWARE), 41, 0x7700_0001),
        (loopback(), 42, 0x7700_0001),
    ]);
    let (r, reads) = q.run(&mut rx);
    assert_eq!((r, reads), (0x7700_0001, 3));
    assert_eq!(rx.msg.cursize, 42);
    assert_eq!(rx.msg.data, rx.buf.as_ptr() as usize + 1);

    let mut rx = Rx::new();
    let before = rx.msg;
    let mut q = LocalOnlyFeed::new(vec![(ip(7), 40, 0x7700_0001), (ip(9), 41, 0x7700_0001)]);
    let (r, reads) = q.run(&mut rx);
    assert_eq!((r, reads), (0, 3));
    assert_eq!(rx.msg, before);

    let mut rx = Rx::new();
    let before = rx.msg;
    let mut q = LocalOnlyFeed::new(vec![
        (raw(5, 9), 40, 0x7700_0001),
        (loopback(), 42, 0x7700_0001),
    ]);
    let (r, reads) = q.run(&mut rx);
    assert_eq!((r, reads), (0, 1));
    assert_eq!(rx.msg, before);

    let mut rx = Rx::new();
    let r = get_packet_local_only(&mut Port {
        rx: &mut rx,
        original: |_: &mut Rx| 0x1234_5600,
    });
    assert_eq!(r, 0x1234_5600);
}

#[test]
fn unavailable_drops_a_remote_datagram_whatever_its_length() {
    let mut rx = Rx::new();
    let mut q = LocalOnlyFeed::new(vec![(ip(7), 0x7FFF_FFFF, 0x7700_0001)]);
    assert_eq!(q.run(&mut rx).0, 0);
    assert_eq!(rx.msg.cursize, 0);
    let mut rx = Rx::new();
    let mut q = LocalOnlyFeed::new(vec![(loopback(), 0x7FFF_FFFF, 0x7700_0001)]);
    assert_eq!(q.run(&mut rx).0, 0x7700_0001);
    assert_eq!(rx.msg.cursize, 0x7FFF_FFFF);
}

#[test]
fn unreadable_msg_is_judged_as_nothing_and_restored() {
    type Set = fn(&mut MsgT, usize);
    let cases: [(Set, &str); 2] = [
        (|m, _| (m.data, m.cursize) = (0, 40), "null data"),
        (
            |m, base| (m.data, m.cursize) = (base + 1, m.maxsize + 1),
            "cursize past maxsize",
        ),
    ];
    for (set, what) in cases {
        let mut rx = Rx::new();
        rx.msg.maxsize = 0x40;
        let base = rx.buf.as_ptr() as usize;
        let mut seen = Vec::new();
        let original = |rx: &mut Rx| {
            set(&mut rx.msg, base);
            1
        };
        let r = get_packet_loop(
            &mut Port {
                rx: &mut rx,
                original,
            },
            |w, _| {
                seen.push(w.is_none());
                Verdict::Reject { retry: false }
            },
            |_| None,
        );
        assert_eq!(r, 0, "{what}");
        assert_eq!(seen, [true], "{what}");
        assert_eq!(rx.msg.data, base, "{what}: data pointer not restored");
        assert_eq!(rx.msg.cursize, 0, "{what}: length not restored");
        assert_eq!(rx.msg.maxsize, 0x40, "{what}");
    }
    const _: () = assert!(
        0x41 <= DG_RECV_MAX,
        "the second case must miss the receive cap"
    );
}

#[test]
fn an_observer_relay_cannot_take_a_proven_address_in_use() {
    let (a, b) = linked!(19);
    a.send_to(&ip(B), &payload(30, 0), T0);
    assert!(b.recv(A, &a.wire(), T0).is_ok());
    a.send_to(&ip(B), &payload(30, 1), T0 + 1);
    let w = a.wire();
    assert_eq!(b.recv(0x99, &w, T0 + 1), Err(None));
    b.e.flush(B, T0 + 1, &b.env);
    let [(to, ch)] = <[_; 1]>::try_from(b.env.take_dg()).unwrap();
    assert_eq!(to, ip(0x99));
    assert!(b.recv(A, &w, T0 + 1).is_ok());
    assert_eq!(a.recv(0x99, &ch, T0 + 5), Err(None));
    a.e.flush(A, T0 + 5, &a.env);
    let out = a.env.take_dg();
    let resp = out.iter().find(|(t, _)| *t == ip(0x99)).unwrap().1.clone();
    b.env.refused();
    assert_eq!(b.recv(0x99, &resp, T0 + 10), Err(None));
    assert_eq!(b.env.refused(), [Refusal::PathInUse]);
    assert_eq!(owner_of(&b, 0x99), Owner::None);
    assert!(owner_of(&b, A) == Owner::Xuid(A, Source::Verified));
    a.send_to(&ip(B), &payload(30, 2), T0 + 20);
    assert!(b.recv(A, &a.wire(), T0 + 20).is_ok());
}

#[test]
fn forged_control_datagrams_from_an_unproven_source_count_in_the_budget() {
    let (a, b) = linked!(18);
    a.g.set(&[(B, Some(key(B)))]);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let _ = b.recv(0x77, &a.wire(), T0);
    b.env.fired();
    let mut p = vec![0xFF, 0xFF, 0xFF, 0xFF, 0, 1];
    p.extend_from_slice(&[7; 8]);
    a.send_to(&ip(B), &p, T0);
    let base = a.wire();
    let mut call = RecvCall::default();
    let n = 5000u32;
    for i in 0..n {
        let mut f = base.clone();
        f[18..22].copy_from_slice(&(1000 + i).to_le_bytes());
        let _ = open_received_in(&b.cx(T0 + 1), &ip(0x99), &mut f, 0, &mut call);
    }
    assert!(call.skips(&key(0x99)));
    assert!(
        call.macs <= 2 * RECV_MAC_REJECT_MAX as u32,
        "{} tags",
        call.macs
    );
    let fired = b.env.fired();
    assert_eq!(fired.len(), n as usize);
    assert!(fired.iter().all(|c| *c == PeerAuthClass::DatagramTag));
}

#[test]
fn an_answer_never_leaves_from_a_net_id_the_game_refuses() {
    assert_eq!([-1, 0, 4, 5, 15].map(answer_netsrc), [0, 0, 4, 0, 0]);
    let (a, b) = linked!(20);
    a.g.set(&[(B, Some(key(B)))]);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let mut w = a.wire();
    let _ = open_received_in(&b.cx(T0), &ip(0x66), &mut w, 9, &mut RecvCall::default());
    b.e.flush(B, T0, &b.env);
    assert_eq!(b.env.take_dg().len(), 1);
    assert_eq!(*b.env.netsrcs.lock().unwrap(), [0]);
}

struct GameRx {
    rx: Rx,
    left: std::collections::VecDeque<([u8; NETADR_LEN], u8, Vec<u8>)>,
    reads: usize,
    lead: usize,
    asked: std::cell::Cell<usize>,
}

type Seen = (MsgT, [u8; NETADR_LEN], Vec<u8>);

impl GameRx {
    fn of(d: impl IntoIterator<Item = ([u8; NETADR_LEN], u8, Vec<u8>)>) -> Self {
        GameRx {
            rx: Rx::new(),
            left: d.into_iter().collect(),
            reads: 0,
            lead: 1,
            asked: std::cell::Cell::new(0),
        }
    }

    fn call(&mut self, side: &Side) -> (u32, Seen) {
        self.call_at(side, T0)
    }

    fn call_at(&mut self, side: &Side, now: u64) -> (u32, Seen) {
        let base = self.rx.buf.as_ptr() as usize;
        let (left, reads, lead) = (&mut self.left, &mut self.reads, self.lead);
        let asked = &self.asked;
        let original = |rx: &mut Rx| {
            *reads += 1;
            assert_eq!(rx.msg.data, base, "data pointer not restored");
            let Some((adr, hdr, d)) = left.pop_front() else {
                return 0;
            };
            rx.from = adr;
            rx.from[12] = hdr & 0xF;
            rx.buf[0] = hdr;
            rx.buf[lead..lead + d.len()].copy_from_slice(&d);
            rx.msg.data = base + lead;
            rx.msg.cursize = d.len() as u32;
            rx.msg.readcount = 1;
            rx.msg.target_local_net_id = i32::from(hdr >> 4);
            1
        };
        let r = receive(
            &mut Port {
                rx: &mut self.rx,
                original,
            },
            side.e,
            || {
                asked.set(asked.get() + 1);
                side.cx(now)
            },
        );
        let mut m = self.rx.msg;
        m.data -= self.rx.buf.as_ptr() as usize;
        let end = m.data + m.cursize as usize;
        let seen = (m, self.rx.from, self.rx.buf[..end].to_vec());
        self.rx.msg.data = self.rx.buf.as_ptr() as usize;
        self.rx.msg.cursize = 0;
        (r, seen)
    }
}

#[test]
fn the_game_tables_are_read_only_for_a_datagram_to_judge() {
    let (a, b) = linked!(43);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    let mut rx = GameRx::of([]);
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!((rx.reads, rx.asked.get()), (1, 0));
    a.send_to(&ip(B), &payload(30, 1), T0);
    rx.left.push_back((ip(A), 0x23, a.wire()));
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 1);
    let asked = rx.asked.get();
    assert!(asked >= 1);
    rx.call(&b);
    assert_eq!(rx.asked.get(), asked + 1);
}

#[test]
fn a_held_datagram_comes_back_through_the_hook_as_it_arrived() {
    let (a, b) = linked!(41);
    let live = Side::new(test_engine!(), B);
    install(
        &live,
        A,
        41 * 2 + 101,
        41 * 2 + 100,
        [41 ^ 0x80; 16],
        [41; 16],
    );
    prove_ip(&live, A);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    let (p1, p2) = (payload(30, 1), payload(40, 2));
    a.send_to(&ip(B), &p1, T0);
    let w1 = a.wire();
    a.send_to(&ip(B), &p2, T0);
    let w2 = a.wire();
    let (r, want) = GameRx::of([(ip(A), 0x23, w1.clone())]).call(&live);
    assert_eq!(r, 1);
    assert_eq!(want.2[1..], p1[..]);
    let mut rx = GameRx::of([(ip(A), 0x23, w1.clone())]);
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 1);
    assert_eq!(b.env.refused(), [Refusal::PathUnverified]);
    b.g.set(&[(A, Some(key(A)))]);
    rx.left.push_back((ip(A), 0x23, w2));
    let reads = rx.reads;
    rx.rx.from = ip(M);
    rx.rx.msg.readcount = 99;
    rx.rx.msg.target_local_net_id = -1;
    rx.rx.buf.fill(0xEE);
    let (r, seen) = rx.call(&b);
    assert_eq!((r, rx.reads), (1, reads));
    assert!(seen == want, "{seen:?}\n{want:?}");
    let (r, seen) = rx.call(&b);
    assert_eq!((r, &seen.2[1..]), (1, &p2[..]));
    assert!(b.env.fired().is_empty());
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 0);
}

#[test]
fn a_held_datagram_never_overruns_the_games_buffer() {
    let (a, b) = linked!(42);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let w = a.wire();
    let mut rx = GameRx::of([(ip(A), 0x01, w.clone())]);
    assert_eq!(rx.call(&b).0, 0);
    b.g.set(&[(A, Some(key(A)))]);
    rx.rx.msg.maxsize = 1 + w.len() as u32;
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 0);
    assert_eq!(
        b.env.refused(),
        [Refusal::PathUnverified, Refusal::HeldStale]
    );
    assert!(b.env.fired().is_empty());
}

#[test]
fn a_datagram_behind_an_unusual_lead_is_never_held() {
    let (a, b) = linked!(49);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let mut rx = GameRx::of([(ip(A), 0x01, a.wire())]);
    rx.lead = LEAD_MAX + 1;
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.env.refused(), [Refusal::PathUnverified]);
    assert!(b.e.hold.try_lock().unwrap().is_empty());
}

fn junk(n: usize) -> impl Iterator<Item = ([u8; NETADR_LEN], u8, Vec<u8>)> {
    std::iter::repeat_n((ip(M), 0x01, payload(40, 3)), n)
}

#[test]
fn held_datagrams_are_looked_for_once_per_proof() {
    let (a, b) = linked!(50);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    a.send_to(&ip(B), &payload(30, 1), T0);
    let mut rx = GameRx::of([(ip(A), 0x01, a.wire())]);
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 1);
    b.e.flush(B, T0, &b.env);
    assert_eq!(b.recv_on(&a, T0), Err(None));
    a.e.flush(A, T0, &a.env);
    let answer = a.wire();
    for n in [1, 1000] {
        rx.left.extend(junk(n));
        let before = locks::writes(locks::LockId::Hold);
        assert_eq!(rx.call(&b).0, 0);
        assert!(rx.left.is_empty());
        let looks = locks::writes(locks::LockId::Hold) - before;
        assert_eq!(looks, 1, "{n} refused datagrams");
    }
    rx.left.extend(junk(5));
    rx.left.push_back((ip(A), 0x01, answer));
    rx.left.extend(junk(5));
    let (r, seen) = rx.call(&b);
    assert_eq!((r, &seen.2[1..]), (1, &payload(30, 1)[..]));
    assert_eq!(rx.left.len(), 5, "handed back before the next read");
}

fn while_locked<G>(
    e: &'static Engine,
    take: impl FnOnce(&'static Engine) -> G + Send + 'static,
    f: impl FnOnce(),
) {
    let _held = hold(move || take(e));
    let _g = locks::game_thread();
    f();
}

fn three_due(ea: &'static Engine, eb: &'static Engine, n: u8) -> (Side, GameRx) {
    let (a, b) = (Side::new(ea, A), Side::new(eb, B));
    link(&a, &b, n);
    a.g.set(&[(B, Some(key(B)))]);
    b.e.addr.try_lock().unwrap().forget(A);
    let mut rx = GameRx::of([]);
    for i in 1..=3 {
        a.send_to(&ip(B), &payload(30, i), T0);
        rx.left.push_back((ip(A), 0x01, a.wire()));
    }
    assert_eq!(rx.call(&b).0, 0);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 3);
    b.g.set(&[(A, Some(key(A)))]);
    (b, rx)
}

#[test]
fn a_busy_lock_loses_no_held_datagram() {
    let (b, mut rx) = three_due(test_engine!(), test_engine!(), 43);
    let e = b.e;
    for _ in 0..2 {
        let _ = b.env.refused();
        while_locked(
            e,
            |e| e.sessions.lock_for_test(),
            || {
                assert_eq!(rx.call(&b).0, 0);
            },
        );
        assert_eq!(b.env.refused(), [Refusal::LockBusy]);
        assert_eq!(e.hold.try_lock().unwrap().len(), 3);
    }
    while_locked(
        e,
        |e| e.addr.lock_for_test(),
        || {
            assert_eq!(rx.call(&b).0, 0);
        },
    );
    while_locked(
        e,
        |e| e.hold.lock_for_test(),
        || {
            assert_eq!(rx.call(&b).0, 0);
        },
    );
    for i in 1..=3 {
        let (r, seen) = rx.call(&b);
        assert_eq!((r, &seen.2[1..]), (1, &payload(30, i)[..]));
    }
    assert_eq!(rx.call(&b).0, 0);
    assert!(e.hold.try_lock().unwrap().is_empty());
    assert!(b.env.fired().is_empty());
}

#[test]
fn a_lock_that_stays_busy_does_not_outlast_the_expiry() {
    for (ea, eb, n, addr) in [
        (test_engine!(), test_engine!(), 44, false),
        (test_engine!(), test_engine!(), 45, true),
    ] {
        let (b, mut rx) = three_due(ea, eb, n);
        let e = b.e;
        let mut run = |at: u64| {
            if addr {
                while_locked(
                    e,
                    |e| e.addr.lock_for_test(),
                    || {
                        assert_eq!(rx.call_at(&b, at).0, 0);
                    },
                );
            } else {
                while_locked(
                    e,
                    |e| e.sessions.lock_for_test(),
                    || {
                        assert_eq!(rx.call_at(&b, at).0, 0);
                    },
                );
            }
            e.hold.try_lock().unwrap().len()
        };
        assert_eq!(run(T0 + HOLD_MS - 1), 3);
        assert_eq!(run(T0 + HOLD_MS), 0);
        let expired = b.env.refused();
        let expired = expired.iter().filter(|r| **r == Refusal::HeldExpired);
        assert_eq!(expired.count(), 3);
        assert_eq!(rx.call_at(&b, T0 + HOLD_MS).0, 0);
    }
}

#[test]
fn a_held_datagram_handed_out_twice_is_delivered_once() {
    let (b, mut rx) = three_due(test_engine!(), test_engine!(), 46);
    let cx = b.cx(T0);
    let mut buf = vec![0u8; 0x5FF];
    let first = {
        let owner = |k: &AdrKey| cx.g.table_owner(k);
        let h = cx.e.next_held(&mut buf, T0, cx.env, &owner).unwrap();
        let lead = usize::from(h.arrival.lead_len);
        let wire = &mut buf[lead..lead + h.len];
        open_received_at(&cx, &h.arrival, wire, &mut RecvCall::default(), true)
    };
    assert_eq!(first, Verdict::Accept(30));
    let _ = b.env.refused();
    let (r, seen) = rx.call(&b);
    assert_eq!((r, &seen.2[1..]), (1, &payload(30, 2)[..]));
    assert_eq!(b.env.refused(), [Refusal::HeldStale]);
    assert_eq!(b.e.hold.try_lock().unwrap().len(), 1);
}

#[cfg(windows)]
mod live_calls {
    use super::*;
    use core::cell::Cell;

    std::thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static PUBLISHED: Cell<usize> = const { Cell::new(0) };
    }

    fn note() -> usize {
        if crate::net::auth::published::is_member_or_host(A).is_some() {
            PUBLISHED.set(PUBLISHED.get() + 1);
        }
        CALLS.set(CALLS.get() + 1);
        CALLS.get()
    }

    unsafe extern "system" fn sent(_: i32, _: i32, _: *const u8, _: *const c_void) -> u32 {
        note();
        1
    }

    unsafe extern "system" fn received(from: *mut c_void, msg: *mut c_void) -> u32 {
        if note() > 2 {
            return 0;
        }
        // SAFETY: the test passes a whole netadr and msg_t.
        unsafe {
            from.cast::<[u8; NETADR_LEN]>().write_unaligned(ip(A));
            (*msg.cast::<MsgT>()).cursize = 40;
        }
        1
    }

    #[test]
    fn the_game_is_never_called_with_a_published_snapshot() {
        let to = loopback();
        let data = payload(30, 1);
        // SAFETY: `to` is a whole netadr, `data` is 30 bytes, and `sent` reads neither.
        let r = unsafe { live::send(sent, 0, 30, data.as_ptr(), to.as_ptr().cast()) };
        assert_eq!((r, CALLS.take(), PUBLISHED.take()), (1, 1, 0));

        let mut rx = Rx::new();
        let (from, msg) = ((&raw mut rx.from).cast(), (&raw mut rx.msg).cast());
        // SAFETY: a whole netadr and a msg_t over a live buffer.
        let r = unsafe { live::get(received, from, msg) };
        assert_eq!((r, CALLS.take(), PUBLISHED.take()), (0, 3, 0));
        assert_eq!(crate::net::auth::published::is_member_or_host(A), None);
    }
}
