// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::atomic::Ordering;

use netauth::handshake::{Established, Role, SessionKeys};
use netauth::keys::ClassKey;
use netauth::limits::{
    HS_ACCEPT, HS_CONFIRM, HS_INIT, HS_MAX, HS_REJECT, HS_REPLY, IM_DATA_MAX, IM_HDR, IM_P2P_CAP,
    TRAILER,
};
use netauth::session::Kind;
use netauth_engine::event::DropWhy;
use netauth_engine::refusal::Refusal;
use netauth_engine::test_engine;
use netauth_engine::testkit::fixture::{Packet, TestEnv};
use netauth_engine::testkit::{A, B, T0, drain_jobs};

use super::*;
use crate::net::auth::dedicated;
use crate::net::auth::resolve;
use crate::net::auth::testkit::{dropped, global_dedicated, label, test_env};

const C: u64 = 0x0110_0001_0000_0003;
const LOBBY_IM: u8 = 0x68;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Out {
    to: u64,
    im_type: u8,
    data: Vec<u8>,
}

struct Side {
    e: &'static Engine,
    local: u64,
    locals: LocalSet,
    env: TestEnv,
}

impl Side {
    fn new(e: &'static Engine, local: u64) -> Self {
        Self {
            e,
            local,
            locals: LocalSet::new([local, 0]),
            env: test_env(local),
        }
    }

    fn with_second(mut self, second: u64) -> Self {
        self.locals = LocalSet::new([self.local, second]);
        self
    }

    fn send(&self, to: u64, im_type: u8, data: &[u8], now: u64) -> bool {
        let ok = send_p2p_instant(
            self.e,
            &self.env,
            self.local,
            &self.locals,
            to,
            im_type,
            data,
            now,
        );
        self.sent_ok();
        ok
    }

    fn open(&self, sender: u64, message: &[u8], now: u64) -> ImOpen {
        let r = open_im(
            self.e,
            &self.env,
            self.local,
            &self.locals,
            sender,
            message,
            now,
        );
        self.sent_ok();
        r
    }

    fn pump(&self, now: u64) {
        drain_jobs(self.e);
        self.e.flush(self.local, now, &self.env);
        self.sent_ok();
    }

    fn sent_ok(&self) {
        for p in self.env.out.lock().unwrap().iter() {
            match p {
                Packet::Im { data, .. } => {
                    assert!(data.len() + IM_HDR <= IM_P2P_CAP, "over the P2P cap");
                }
                Packet::Dg { .. } => panic!("an instant-message path sent a datagram"),
            }
        }
    }

    fn take_out(&self) -> Vec<Out> {
        self.sent_ok();
        let sent = self.env.take_out().into_iter();
        sent.filter_map(|p| match p {
            Packet::Im {
                to, im_type, data, ..
            } => Some(Out { to, im_type, data }),
            Packet::Dg { .. } => None,
        })
        .collect()
    }

    fn live(&self, peer: u64) -> bool {
        self.e.sessions.try_read().unwrap().live_for(peer).is_some()
    }

    fn install(&self, peer: u64, idx_local: u32, idx_peer: u32, send: [u8; 16], recv: [u8; 16]) {
        let k = ClassKey::from_bytes;
        let est = Established {
            role: Role::Initiator,
            peer,
            idx_local,
            idx_peer,
            keys: SessionKeys {
                dg_send: k([0xD1; 16]),
                dg_recv: k([0xD2; 16]),
                im_send: k(send),
                im_recv: k(recv),
            },
        };
        let mut t = self.e.sessions.try_lock().unwrap();
        t.install(est, 0, Kind::Member, T0).unwrap();
    }
}

fn link(a: &Side, b: &Side) {
    a.install(b.local, 0x1000_0001, 0x2000_0002, [0xA1; 16], [0xB1; 16]);
    b.install(a.local, 0x2000_0002, 0x1000_0001, [0xB1; 16], [0xA1; 16]);
}

fn frame(o: &Out) -> Vec<u8> {
    let mut m = vec![IM_MARKER, o.im_type];
    m.extend_from_slice(&o.data);
    m
}

type Delivered = Vec<(u64, Vec<u8>)>;

fn settle(a: &Side, b: &Side, now: u64, keep: &dyn Fn(&Out) -> bool) -> (Delivered, Delivered) {
    let mut got = (Vec::new(), Vec::new());
    for _ in 0..64 {
        let mut moved = 0;
        for s in [a, b] {
            s.pump(now);
        }
        for (from, to, sink) in [(a, b, &mut got.1), (b, a, &mut got.0)] {
            for o in from.take_out() {
                moved += 1;
                if !keep(&o) {
                    continue;
                }
                let m = frame(&o);
                match to.open(from.local, &m, now) {
                    ImOpen::Deliver { len } => sink.push((from.local, m[..len].to_vec())),
                    ImOpen::Local => sink.push((from.local, m)),
                    _ => {}
                }
            }
        }
        let idle = [a, b]
            .iter()
            .all(|s| s.e.rings.initiator.is_empty() && s.e.rings.responder.is_empty());
        if moved == 0 && idle {
            return got;
        }
    }
    panic!("did not settle");
}

#[test]
fn p2p_size_boundary() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    let data = vec![0x5A; IM_DATA_MAX];
    assert!(a.send(B, LOBBY_IM, &data, T0));
    let out = a.take_out();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].data.len() + IM_HDR, IM_P2P_CAP);
    assert_eq!(&out[0].data[..IM_DATA_MAX], &data[..]);

    let data = vec![0x5A; IM_DATA_MAX + 1];
    assert!(!a.send(B, LOBBY_IM, &data, T0));
    assert!(a.take_out().is_empty());
    assert_eq!(*a.env.refusals.lock().unwrap(), [Refusal::ImNoRoom]);
}

#[test]
fn info_response_fits_p2p() {
    use game_data::layout::{Field, FieldKind, info_response};
    const T: usize = 1;
    const fn int(w: usize) -> usize {
        T + w
    }
    const fn blob(n: usize) -> usize {
        T + 2 + n
    }
    const fn string(max: usize) -> usize {
        T + max + 1
    }
    const fn array(n: usize, entry: usize) -> usize {
        T + n * (1 + entry) + 1
    }
    const fn fields(rows: &[Field]) -> usize {
        match rows {
            [] => 0,
            [f, rest @ ..] => {
                let n = match f.kind {
                    FieldKind::String { .. } => string(f.width()),
                    FieldKind::Glob { .. } => blob(f.width()),
                    _ => int(f.width()),
                };
                n + fields(rest)
            }
        }
    }
    const ENTRY: usize = int(1) + fields(info_response::LOBBY);
    const LOBBIES: usize = array(
        info_response::LOBBIES,
        array(info_response::LOBBY_READS, ENTRY),
    );
    const INFO_RESPONSE_MAX: usize = fields(info_response::HEADER) + LOBBIES;
    const _: () = assert!(INFO_RESPONSE_MAX + IM_HDR + TRAILER <= IM_P2P_CAP);
    const _: () = assert!(INFO_RESPONSE_MAX <= IM_DATA_MAX);
    assert_eq!(INFO_RESPONSE_MAX + IM_HDR + TRAILER, 698);
}

#[test]
fn handshake_messages_fit_the_carrier() {
    for n in [HS_INIT, HS_REPLY, HS_CONFIRM, HS_ACCEPT, HS_REJECT, HS_MAX] {
        assert!(n + IM_HDR <= IM_P2P_CAP, "{n}");
    }
    let a = Side::new(test_engine!(), A);
    assert!(a.send(B, LOBBY_IM, b"x", T0));
    a.pump(T0);
    let out = a.take_out();
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].im_type, HS_IM_TYPE);
    assert_eq!(out[0].data.len(), HS_INIT);
}

fn hex16(s: &str) -> [u8; 16] {
    let mut k = [0u8; 16];
    for (i, b) in k.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap();
    }
    k
}

#[test]
fn session_im_tag_known_answer() {
    let r = Side::new(test_engine!(), B);
    let im_r2i = hex16("85b77659f4621a6866e62ddbb0c43fdb");
    r.install(A, 0x5566_7788, 0x1122_3344, im_r2i, [0; 16]);
    let t = r.e.sessions.try_read().unwrap();
    t.live_for(A).unwrap().1.set_counters_for_test(0);
    drop(t);
    assert!(r.send(A, 0x68, &[1, 2, 3, 4, 5], T0));
    let out = r.take_out();
    assert_eq!(out.len(), 1);
    let d = &out[0].data;
    assert_eq!(d.len(), 5 + TRAILER);
    assert_eq!(&d[..5], &[1, 2, 3, 4, 5]);
    assert_eq!(&d[5..9], &0x1122_3344u32.to_le_bytes());
    assert_eq!(&d[9..13], &1u32.to_le_bytes());
    assert_eq!(&d[13..21], &0x5702_630c_8630_85e9u64.to_le_bytes());
}

#[test]
fn round_trip() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let out = a.take_out();
    let m = frame(&out[0]);
    assert_eq!(m.len(), 2 + 5 + TRAILER);
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
    assert_eq!(&m[..7], b"1\x68hello");
    assert!(b.env.fires.lock().unwrap().is_empty());
}

#[test]
fn im_reports_activity() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let m = frame(&a.take_out()[0]);
    assert_eq!(b.open(C, &m, T0), ImOpen::Drop(PeerAuthClass::ImIdentity));
    assert_eq!(b.env.opens.load(Ordering::Relaxed), 0);
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
    assert_eq!(b.env.opens.load(Ordering::Relaxed), 1);
}

#[test]
fn sender_must_be_session_peer() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    b.install(C, 0x3000_0003, 0x4000_0004, [0xC1; 16], [0xC2; 16]);
    label(b.e, A, 1);
    label(b.e, C, 2);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let m = frame(&a.take_out()[0]);
    assert_eq!(b.open(C, &m, T0), ImOpen::Drop(PeerAuthClass::ImIdentity));
    assert_eq!(dropped(&b.env), []);
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
}

#[test]
fn unknown_index() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let mut m = frame(&a.take_out()[0]);
    let at = m.len() - TRAILER;
    m[at..at + 4].copy_from_slice(&0x7777_7777u32.to_le_bytes());
    assert_eq!(b.open(A, &m, T0), ImOpen::Drop(PeerAuthClass::ImNoSession));
}

#[test]
fn missing_trailer_dropped() {
    let b = Side::new(test_engine!(), B);
    for m in [
        &b"1\x68\x01\x02"[..],
        &[],
        b"1",
        b"2\x68aaaaaaaaaaaaaaaaaaaaaaaa",
    ] {
        assert_eq!(
            b.open(A, m, T0),
            ImOpen::Drop(PeerAuthClass::ImTrailerMissing),
            "{m:?}"
        );
    }
}

#[test]
fn replay_dropped() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let m = frame(&a.take_out()[0]);
    let nick = label(b.e, A, 3);
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
    assert_eq!(b.open(A, &m, T0), ImOpen::Drop(PeerAuthClass::ImReplay));
    assert_eq!(dropped(&b.env), [(nick, DropWhy::Replay)]);
}

#[test]
fn tampered_dropped() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    assert!(a.send(B, LOBBY_IM, b"hello", T0));
    let m = frame(&a.take_out()[0]);
    let nick = label(b.e, A, 4);
    for at in [1, 2, 6, m.len() - 12, m.len() - 1] {
        let mut t = m.clone();
        t[at] ^= 0x01;
        assert_eq!(
            b.open(A, &t, T0),
            ImOpen::Drop(PeerAuthClass::ImTag),
            "{at}"
        );
        assert_eq!(dropped(&b.env), [(nick, DropWhy::Tag)], "{at}");
    }
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
}

#[test]
fn implicit_accept_from_im() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    assert!(a.send(B, LOBBY_IM, b"first", T0));
    let no_accept = |o: &Out| !(o.im_type == HS_IM_TYPE && o.data.get(1) == Some(&4));
    let (_, got_b) = settle(&a, &b, T0, &no_accept);
    assert!(b.live(A));
    assert!(!a.live(B));
    assert!(got_b.is_empty());
    assert!(b.send(A, LOBBY_IM, b"reply", T0));
    let (got_a, got_b) = settle(&a, &b, T0, &no_accept);
    assert!(a.live(B));
    assert_eq!(got_a, [(B, b"1\x68reply".to_vec())]);
    assert_eq!(got_b, [(A, b"1\x68first".to_vec())]);
}

#[test]
fn local_delivery_unsealed_and_accepted() {
    let a = Side::new(test_engine!(), A);
    assert_eq!(a.open(A, b"1\x68hi", T0), ImOpen::Local);
    assert_eq!(a.open(A, b"x", T0), ImOpen::Local);
    assert_eq!(a.open(A, &[], T0), ImOpen::Local);
    assert!(a.send(A, LOBBY_IM, b"hi", T0));
    assert_eq!(
        a.take_out(),
        [Out {
            to: A,
            im_type: LOBBY_IM,
            data: b"hi".to_vec()
        }]
    );
    assert!(a.env.fires.lock().unwrap().is_empty());
}

#[test]
fn demonware_blocked() {
    let calls = std::cell::RefCell::new(Vec::new());
    let stripped = std::cell::Cell::new(0);
    let r = send_instant(
        &[B, A, C, 0x0110_0001_0000_0009],
        |x| x == A,
        |k| {
            calls.borrow_mut().push(k.to_vec());
            0x1234
        },
        || stripped.set(stripped.get() + 1),
    );
    assert_eq!(r, 0x1234);
    assert_eq!(*calls.borrow(), [vec![A]]);
    assert_eq!(stripped.get(), 1);

    let r = send_instant(
        &[B, C],
        |x| x == A,
        |_| panic!("the original must not run"),
        || stripped.set(stripped.get() + 1),
    );
    assert_eq!(r, 0);
    assert_eq!(stripped.get(), 2);

    let r = send_instant(
        &[A],
        |x| x == A,
        |k| {
            assert_eq!(k, [A]);
            7
        },
        || panic!("nothing was stripped"),
    );
    assert_eq!(r, 7);
    assert_eq!(send_instant(&[], |_| true, |_| panic!(), || panic!()), 0);

    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    assert!(a.send(B, LOBBY_IM, b"x", T0));
    let (got_a, got_b) = settle(&a, &b, T0, &|_| true);
    assert!(got_a.is_empty());
    assert_eq!(got_b, [(A, b"1\x68x".to_vec())]);
}

#[test]
fn demonware_filter_is_bounded() {
    let many = vec![A; LOCAL_RECIPIENTS_MAX + 3];
    let stripped = std::cell::Cell::new(false);
    let r = send_instant(&many, |x| x == A, |k| k.len(), || stripped.set(true));
    assert_eq!(r, LOCAL_RECIPIENTS_MAX);
    assert!(stripped.get());
}

#[test]
fn pending_recipient_queued_returns_true() {
    let a = Side::new(test_engine!(), A);
    assert!(a.send(B, LOBBY_IM, b"wait", T0));
    a.pump(T0);
    let out = a.take_out();
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].to, out[0].im_type), (B, HS_IM_TYPE));
    assert!(a.env.refusals.lock().unwrap().is_empty());
}

#[test]
fn a_send_flushes_the_handshake() {
    let a = Side::new(test_engine!(), A);
    assert!(a.send(B, LOBBY_IM, b"x", T0));
    drain_jobs(a.e);
    assert!(a.take_out().is_empty());
    assert!(a.send(B, LOBBY_IM, b"y", T0));
    let out = a.take_out();
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].im_type, out[0].data.len()), (HS_IM_TYPE, HS_INIT));
}

#[test]
fn handshake_type_never_reaches_the_game() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    assert!(a.send(B, LOBBY_IM, b"x", T0));
    a.pump(T0);
    let init = frame(&a.take_out()[0]);
    assert_eq!(b.open(A, &init, T0), ImOpen::Handshake);
    for m in [
        &[IM_MARKER, HS_IM_TYPE][..],
        &[IM_MARKER, HS_IM_TYPE, 1, 9, 0, 0],
        &[IM_MARKER, HS_IM_TYPE, 0xFF],
    ] {
        assert_eq!(
            b.open(C, m, T0),
            ImOpen::Drop(PeerAuthClass::HandshakeMalformed),
            "{m:?}"
        );
    }
    assert_eq!(
        b.open(B, &init, T0),
        ImOpen::Drop(PeerAuthClass::HandshakeMalformed)
    );
    assert!(!a.send(B, HS_IM_TYPE, b"x", T0));
    assert!(a.take_out().is_empty());
}

#[test]
fn a_vouch_is_read_only_from_an_authenticated_peer_and_never_reaches_the_game() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    let id = C.to_le_bytes();
    let sealed = |body: &[u8]| {
        assert!(matches!(
            a.e.send_im(A, B, VOUCH_IM_TYPE, body, T0, &a.env),
            Sent::Sent(true)
        ));
        frame(&a.take_out()[0])
    };
    let m = sealed(&id);
    assert_eq!(b.open(A, &m, T0), ImOpen::Vouch(C));
    assert_eq!(b.open(A, &m, T0), ImOpen::Drop(PeerAuthClass::ImReplay));
    assert_eq!(b.open(A, &sealed(&id[..7]), T0), ImOpen::Vouch(0));
    let as_lobby = {
        let mut m = sealed(&id);
        m[1] = LOBBY_IM;
        m
    };
    assert_eq!(b.open(A, &as_lobby, T0), ImOpen::Drop(PeerAuthClass::ImTag));
    let bare = [&[IM_MARKER, VOUCH_IM_TYPE][..], &id].concat();
    assert!(matches!(b.open(A, &bare, T0), ImOpen::Drop(_)));
    assert!(matches!(b.open(C, &bare, T0), ImOpen::Drop(_)));
    let len = dispatch_len(Route::Auth(B), 10, |_| ImOpen::Vouch(C));
    assert_eq!(len, None);
    assert!(!a.send(B, VOUCH_IM_TYPE, &id, T0), "never from the game");
    assert!(a.take_out().is_empty());
}

#[test]
fn p2p_failure_is_a_lost_message() {
    let a = Side::new(test_engine!(), A);
    let b = Side::new(test_engine!(), B);
    link(&a, &b);
    a.env.im_ok.store(false, Ordering::Relaxed);
    assert!(!a.send(B, LOBBY_IM, b"lost", T0));
    assert_eq!(a.take_out().len(), 1);
    a.env.im_ok.store(true, Ordering::Relaxed);
    assert!(a.send(B, LOBBY_IM, b"again", T0));
    let m = frame(&a.take_out()[0]);
    assert_eq!(b.open(A, &m, T0), ImOpen::Deliver { len: 7 });
}

proptest::proptest! {
    #[test]
    fn proptest_open_im_never_panics(
        sender in proptest::prop_oneof![
            proptest::strategy::Just(A),
            proptest::strategy::Just(B),
            proptest::num::u64::ANY
        ],
        ty in proptest::prop_oneof![
            proptest::strategy::Just(HS_IM_TYPE),
            proptest::strategy::Just(VOUCH_IM_TYPE),
            proptest::strategy::Just(LOBBY_IM),
            proptest::num::u8::ANY
        ],
        marker: bool,
        body in proptest::collection::vec(proptest::num::u8::ANY, 0..1100),
    ) {
        let b = Side::new(test_engine!(), B);
        let mut m = Vec::with_capacity(body.len() + 2);
        if marker {
            m.push(IM_MARKER);
            m.push(ty);
        }
        m.extend_from_slice(&body);
        let r = b.open(sender, &m, T0);
        if sender == B && !m.starts_with(&[IM_MARKER, HS_IM_TYPE]) {
            proptest::prop_assert_eq!(r, ImOpen::Local);
        } else {
            let reached_game = matches!(r, ImOpen::Deliver { .. } | ImOpen::Local);
            proptest::prop_assert!(!reached_game);
        }
    }
}

const A2: u64 = 0x0110_0001_0000_00A2;

#[test]
fn controller_1_is_local_on_receive() {
    let a = Side::new(test_engine!(), A).with_second(A2);
    assert_eq!(a.open(A2, b"1\x68hi", T0), ImOpen::Local);
    assert_eq!(a.open(A2, b"x", T0), ImOpen::Local);
    assert_eq!(
        a.open(A2, &[IM_MARKER, HS_IM_TYPE, 1, 1, 0, 0], T0),
        ImOpen::Drop(PeerAuthClass::HandshakeMalformed)
    );
    let solo = Side::new(test_engine!(), A);
    assert_eq!(
        solo.open(A2, b"1\x68hi", T0),
        ImOpen::Drop(PeerAuthClass::ImTrailerMissing)
    );
    assert!(!a.locals.contains(0));
}

#[test]
fn controller_1_is_local_on_send() {
    let a = Side::new(test_engine!(), A).with_second(A2);
    assert!(a.send(A2, LOBBY_IM, b"hi", T0));
    assert_eq!(
        a.take_out(),
        [Out {
            to: A2,
            im_type: LOBBY_IM,
            data: b"hi".to_vec()
        }]
    );
    let locals = a.locals;
    let r = send_instant(&[B, A2, A], |x| locals.contains(x), |k| k.len(), || {});
    assert_eq!(r, 2);
}

#[test]
fn local_set_identity_is_the_first_controller() {
    assert_eq!(LocalSet::new([A, A2]).identity(), Some(A));
    assert_eq!(LocalSet::new([0, A2]).identity(), None);
    assert_eq!(LocalSet::default().identity(), None);
    assert!(LocalSet::new([0, A2]).contains(A2));
}

#[test]
fn route_follows_the_mode_and_the_local_player() {
    use crate::net::auth::AuthMode as M;
    let one = LocalSet::new([A, 0]);
    let none = LocalSet::default();
    assert_eq!(route(M::Ready, &one), Route::Auth(A));
    assert_eq!(route(M::Ready, &none), Route::Refuse);
    assert_eq!(route(M::Ready, &LocalSet::new([0, A2])), Route::Refuse);
    for m in [M::Starting, M::Unavailable] {
        assert_eq!(route(m, &one), Route::PassThrough);
        assert_eq!(route(m, &none), Route::PassThrough);
    }
}

#[test]
fn p2p_len_checks_the_cap_before_reading() {
    let max = u32::try_from(IM_P2P_CAP - IM_HDR).unwrap();
    assert_eq!(p2p_len(max, false), Some(IM_P2P_CAP - IM_HDR));
    assert_eq!(p2p_len(max + 1, false), None);
    assert_eq!(p2p_len(u32::MAX, false), None);
    assert_eq!(p2p_len(0, true), Some(0));
    assert_eq!(p2p_len(0, false), Some(0));
    assert_eq!(p2p_len(1, true), None);
}

#[test]
fn dw_count_refuses_more_than_a_lobby_before_reading() {
    let max = u32::try_from(LOCAL_RECIPIENTS_MAX).unwrap();
    assert_eq!(dw_count(max, false), Some(LOCAL_RECIPIENTS_MAX));
    assert_eq!(dw_count(max + 1, false), None);
    assert_eq!(dw_count(max + 1, true), None);
    assert_eq!(dw_count(u32::MAX, false), None);
    assert_eq!(dw_count(3, true), Some(0));
    assert_eq!(dw_count(0, false), Some(0));
}

#[test]
fn decide_dw_forwards_before_ready_and_filters_only_readable_recipients() {
    use crate::net::auth::AuthMode as M;
    let max = u32::try_from(LOCAL_RECIPIENTS_MAX).unwrap();
    for m in [M::Starting, M::Unavailable] {
        for (count, null) in [(0, false), (3, true), (max + 1, false), (u32::MAX, true)] {
            assert_eq!(
                decide_dw(m, count, null),
                DwAction::Forward,
                "{m:?} {count} {null}"
            );
        }
    }
    assert_eq!(decide_dw(M::Ready, 1, false), DwAction::Filter(1));
    assert_eq!(
        decide_dw(M::Ready, max, false),
        DwAction::Filter(LOCAL_RECIPIENTS_MAX)
    );
    assert_eq!(decide_dw(M::Ready, max + 1, false), DwAction::Refuse);
    assert_eq!(decide_dw(M::Ready, max + 1, true), DwAction::Refuse);
    assert_eq!(decide_dw(M::Ready, u32::MAX, false), DwAction::Refuse);
    assert_eq!(decide_dw(M::Ready, 0, false), DwAction::Refuse);
    assert_eq!(decide_dw(M::Ready, 3, true), DwAction::Refuse);
    assert_eq!(
        send_instant(
            &[],
            |_| true,
            |_| panic!("nothing kept"),
            || panic!("nothing dropped")
        ),
        0
    );
}

#[test]
fn decide_p2p_follows_the_route_then_the_cap() {
    let max = u32::try_from(IM_P2P_CAP - IM_HDR).unwrap();
    for (size, null) in [(0, false), (1, true), (max + 1, false), (u32::MAX, true)] {
        assert_eq!(
            decide_p2p(Route::PassThrough, size, null),
            P2pAction::Forward
        );
        assert_eq!(decide_p2p(Route::Refuse, size, null), P2pAction::Refuse);
    }
    let send = |len| P2pAction::Send { local: A, len };
    assert_eq!(
        decide_p2p(Route::Auth(A), max, false),
        send(IM_P2P_CAP - IM_HDR)
    );
    assert_eq!(decide_p2p(Route::Auth(A), 5, false), send(5));
    assert_eq!(decide_p2p(Route::Auth(A), 0, false), send(0));
    assert_eq!(decide_p2p(Route::Auth(A), 0, true), send(0));
    assert_eq!(decide_p2p(Route::Auth(A), 1, true), P2pAction::Refuse);
    assert_eq!(
        decide_p2p(Route::Auth(A), max + 1, false),
        P2pAction::Refuse
    );
    assert_eq!(
        decide_p2p(Route::Auth(A), u32::MAX, false),
        P2pAction::Refuse
    );
}

#[test]
fn dispatch_len_follows_the_route_and_the_open() {
    let never = |_| -> ImOpen { panic!("must not open") };
    assert_eq!(dispatch_len(Route::PassThrough, 40, never), Some(40));
    assert_eq!(dispatch_len(Route::Refuse, 40, never), None);
    let as_a = |r: ImOpen| {
        move |local: u64| {
            assert_eq!(local, A);
            r
        }
    };
    assert_eq!(
        dispatch_len(Route::Auth(A), 40, as_a(ImOpen::Local)),
        Some(40)
    );
    assert_eq!(
        dispatch_len(Route::Auth(A), 40, as_a(ImOpen::Deliver { len: 24 })),
        Some(24)
    );
    assert_eq!(
        dispatch_len(Route::Auth(A), 40, as_a(ImOpen::Deliver { len: 41 })),
        Some(40)
    );
    for r in [
        ImOpen::Handshake,
        ImOpen::Busy,
        ImOpen::Drop(PeerAuthClass::ImTag),
    ] {
        assert_eq!(dispatch_len(Route::Auth(A), 40, as_a(r)), None);
    }
}

#[test]
fn not_ready_drops_remote_im_and_keeps_local() {
    use super::super::AuthMode;
    let locals = LocalSet::new([A, 0]);
    let never = |_| -> ImOpen { panic!("must not open") };
    assert_eq!(
        dispatch_len_for(AuthMode::Unavailable, &locals, A, 40, never),
        Some(40)
    );
    for remote in [B, C, 0, u64::MAX] {
        assert_eq!(
            dispatch_len_for(AuthMode::Unavailable, &locals, remote, 40, never),
            None,
            "{remote:#x}"
        );
    }
    assert_eq!(
        dispatch_len_for(AuthMode::Unavailable, &LocalSet::default(), 0, 40, never),
        None
    );
    assert_eq!(
        dispatch_len_for(AuthMode::Starting, &locals, B, 40, never),
        None
    );
    assert_eq!(
        dispatch_len_for(AuthMode::Starting, &locals, A, 40, never),
        Some(40)
    );
    assert_eq!(
        dispatch_len_for(AuthMode::Ready, &locals, B, 40, |l| {
            assert_eq!(l, A);
            ImOpen::Deliver { len: 24 }
        }),
        Some(24)
    );
}

const SERVER: u64 = (1 << 56) | (dedicated::ACCOUNT_GAME_SERVER << 52) | (1 << 32) | 9;
const SERVER_TEXT: &[u8] = b"10.77.66.57:28960";

fn mark_info_request(to: u64) {
    let hint = resolve::JoinHint::new();
    resolve::on_lobby_msg_write(resolve::MSG_TYPE_INFO_REQUEST);
    resolve::on_p2p_lobby_im(to, resolve::LOBBY_IM_TYPE, &hint, T0);
}

fn raw_to(a: &Side, to: u64) -> Vec<Vec<u8>> {
    a.take_out()
        .into_iter()
        .filter(|o| o.to == to && o.im_type == LOBBY_IM)
        .map(|o| o.data)
        .collect()
}

#[test]
fn exempt_dedicated_server_messages_pass_unsealed() {
    let g = global_dedicated();
    let a = Side::new(test_engine!(), A);
    let response = [IM_MARKER, LOBBY_IM, 5, 6, 7];
    g.retry(|| {
        a.take_out();
        a.env.fires.lock().unwrap().clear();
        if !g.arm(SERVER_TEXT, T0) {
            return false;
        }
        mark_info_request(SERVER);
        let sent = a.send(SERVER, LOBBY_IM, b"info request", T0);
        resolve::reset_writing();
        if raw_to(&a, SERVER) != [b"info request".to_vec()] {
            return false;
        }
        assert!(sent);
        assert!(a.send(SERVER, LOBBY_IM, b"again", T0));
        if raw_to(&a, SERVER) != [b"again".to_vec()] {
            return false;
        }
        let scope = dedicated::DispatchScope::new();
        if a.open(SERVER, &response, T0)
            != (ImOpen::Deliver {
                len: response.len(),
            })
        {
            return false;
        }
        assert!(dedicated::read_allowed(
            game_data::netproto::msg_type::INFO_RESPONSE
        ));
        assert!(!dedicated::read_allowed(0x10));
        drop(scope);
        assert!(dedicated::read_allowed(0x10));
        true
    });
    assert!(a.env.fires.lock().unwrap().is_empty());
    assert_eq!(a.env.opens.load(Ordering::Relaxed), 0);
    assert!(!a.live(SERVER));
}

#[test]
fn the_bound_server_passes_the_read_filter_and_then_opens() {
    let g = global_dedicated();
    let a = Side::new(test_engine!(), A);
    let response = [IM_MARKER, LOBBY_IM, 5, 6, 7];
    let admitted = |sender| dedicated::im_bound_server(sender, |x| a.e.knows_peer_patient(x));
    g.retry(|| {
        a.take_out();
        if !g.arm(SERVER_TEXT, T0) {
            return false;
        }
        let unbound = admitted(SERVER);
        mark_info_request(SERVER);
        a.send(SERVER, LOBBY_IM, b"info request", T0);
        resolve::reset_writing();
        let _scope = dedicated::DispatchScope::new();
        raw_to(&a, SERVER) == [b"info request".to_vec()]
            && !unbound
            && admitted(SERVER)
            && !admitted(SERVER + 1)
            && dedicated::read_allowed(0x10)
            && a.open(SERVER, &response, T0)
                == (ImOpen::Deliver {
                    len: response.len(),
                })
            && !dedicated::read_allowed(0x10)
    });
    dedicated::set_enabled(false);
    assert!(!admitted(SERVER));
}

#[test]
fn a_dedicated_server_hosting_the_lobby_stays_exempt() {
    let g = global_dedicated();
    let a = Side::new(test_engine!(), A);
    a.env.members.lock().unwrap().push(SERVER);
    let response = [IM_MARKER, LOBBY_IM, 5, 6, 7];
    g.retry(|| {
        a.take_out();
        a.env.fires.lock().unwrap().clear();
        if !g.arm(SERVER_TEXT, T0) {
            return false;
        }
        mark_info_request(SERVER);
        a.send(SERVER, LOBBY_IM, b"info request", T0);
        resolve::reset_writing();
        let _scope = dedicated::DispatchScope::new();
        raw_to(&a, SERVER) == [b"info request".to_vec()]
            && a.open(SERVER, &response, T0)
                == (ImOpen::Deliver {
                    len: response.len(),
                })
    });
    assert!(a.env.fires.lock().unwrap().is_empty());
}

#[test]
fn known_game_server_id_is_never_exempt() {
    let g = global_dedicated();
    let a = Side::new(test_engine!(), A);
    let server_adr = netauth::addrbook::AdrKey {
        kind: 3,
        bytes: [9; 12],
    };
    a.e.addr.try_lock().unwrap().learn(
        server_adr,
        SERVER,
        netauth::addrbook::Source::GameTable,
        T0,
    );
    let key = dedicated::parse_connect_text(SERVER_TEXT).unwrap();
    g.retry(|| {
        a.take_out();
        a.env.fires.lock().unwrap().clear();
        if !g.arm(SERVER_TEXT, T0) {
            return false;
        }
        assert_eq!(
            a.open(SERVER, &[IM_MARKER, LOBBY_IM, 1, 2, 3], T0),
            ImOpen::Drop(PeerAuthClass::ImTrailerMissing)
        );
        if !dedicated::exempt(&key) {
            return false;
        }
        mark_info_request(SERVER);
        assert!(
            a.send(SERVER, LOBBY_IM, b"info request", T0),
            "queued for a handshake"
        );
        resolve::reset_writing();
        assert!(raw_to(&a, SERVER).is_empty());
        dedicated::exempt(&key)
    });
    assert_eq!(
        *a.env.fires.lock().unwrap(),
        [PeerAuthClass::ImTrailerMissing]
    );
}
