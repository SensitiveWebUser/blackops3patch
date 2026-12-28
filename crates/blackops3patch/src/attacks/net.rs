// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::{Cell, RefCell};
use core::ffi::CStr;
use std::ffi::CString;

use proptest::prelude::*;

use super::fixtures::{self, Client, HOST, Lobby, MEMBER, Msg, Session};
use crate::net::admission::testkit::FakePeers;
use crate::net::admission::{LOBBY_MESSAGE, PeerClass, Peers, admitted};
use crate::net::info::{InfoGame, gate_info_messages};
use crate::net::msg::{LobbyMsgBuf, is_read_package};
use crate::net::p2p::{IM_CBUF_A, IM_DW_CONNECTED, IM_JOIN_REQUEST, IM_LOBBY_MESSAGE, P2pVerdict};
use crate::protections::net::client_reliable_ack::RELIABLE_WINDOW;
use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;
use crate::protections::sites::{self, LobbyMsgInput};
use crate::protections::{CountOnly, Decision};
use game_data::layout::netadr;

fn ieq(a: &CStr, b: &CStr) -> bool {
    crate::net::ascii_stricmp_eq(a.to_bytes(), b.to_bytes())
}

struct Peer {
    prep: Option<i32>,
    safe: i32,
    friend: bool,
    prepped: Cell<usize>,
}

impl InfoGame for Peer {
    fn prep_read_data(&mut self, lm: &mut LobbyMsgBuf, _: &mut [u8]) -> bool {
        self.prepped.set(self.prepped.get() + 1);
        let Some(t) = self.prep else {
            return false;
        };
        *lm = Lobby::reading(t, Msg::default()).buf();
        true
    }
    fn info_response_safe(&mut self, _: &mut LobbyMsgBuf) -> (i32, [u64; 2]) {
        (self.safe, [0; 2])
    }
    fn note_info_response(&mut self, _: u64, _: [u64; 2]) {}
    fn friends_only(&self) -> bool {
        true
    }
    fn note_answered(&mut self, _: u64) {}
}

impl Peers for Peer {
    fn holds(&mut self, class: PeerClass, _: u64) -> bool {
        self.friend && class == PeerClass::Friend
    }
}

const STRANGER: i64 = 0x0110_0001_0000_0009;

fn dispatch_info(prep: Option<i32>, safe: i32, friend: bool) -> (i64, bool, usize) {
    use crate::net::instant::{ImReader, dispatch_instant};
    struct Reader<'a>(&'a [u8], usize);
    impl ImReader for Reader<'_> {
        fn read_byte(&mut self) -> u8 {
            let b = self.0.get(self.1).copied().unwrap_or(0);
            self.1 += 1;
            b
        }
        fn unread(&self) -> u32 {
            (self.0.len() - self.1) as u32
        }
        fn read_data(&mut self, out: &mut [u8]) {
            out.copy_from_slice(&self.0[self.1..self.1 + out.len()]);
        }
    }
    let mut payload = vec![b'1', IM_LOBBY_MESSAGE];
    payload.extend((0u8..0x40).map(|i| i.wrapping_mul(37)));
    let mut g = Peer {
        prep,
        safe,
        friend,
        prepped: Cell::new(0),
    };
    let handled = Cell::new(false);
    let r = dispatch_instant(
        &payload,
        0,
        &mut Reader(&payload, 0),
        |body| gate_info_messages(STRANGER, body, &mut g, &CountOnly),
        |_, _| {
            handled.set(true);
            1
        },
        |_| Decision::Continue,
        &CountOnly,
    );
    (r, handled.get(), g.prepped.get())
}

#[test]
fn net_017_probe_real_shaped_info_request_from_a_stranger_is_unanswered() {
    use game_data::netproto::msg_type::INFO_REQUEST;
    assert_eq!(dispatch_info(Some(INFO_REQUEST), 0, false), (0, false, 1));
    assert_eq!(dispatch_info(Some(INFO_REQUEST), 0, true), (1, true, 1));
}

#[test]
fn net_018_real_shaped_malformed_info_response_never_reaches_handle_im() {
    use game_data::netproto::msg_type::INFO_RESPONSE;
    for rc in 1..=5 {
        assert_eq!(dispatch_info(Some(INFO_RESPONSE), rc, true), (0, false, 1));
    }
    assert_eq!(dispatch_info(Some(INFO_RESPONSE), 0, false), (1, true, 1));
}

#[test]
fn net_016_a_body_the_reader_refuses_never_reaches_handle_im() {
    assert_eq!(dispatch_info(None, 0, true), (0, false, 1));
    assert_eq!(dispatch_info(Some(0x10), 0, false), (1, true, 1));
}

fn p2p(record: &[u8], msg_size: u32, friend: bool) -> P2pVerdict {
    crate::net::p2p::classify_and_report_p2p(
        record,
        msg_size,
        true,
        || friend,
        |i| sites::read_p2p_packet(i, &CountOnly),
        &CountOnly,
    )
}

#[test]
fn net_011_p2p_command_and_join_records_are_dropped() {
    for t in [IM_JOIN_REQUEST, IM_CBUF_A, IM_DW_CONNECTED] {
        for body in [&[][..], &[0u8; 1][..], &[0xFFu8; 1000][..]] {
            let r = fixtures::p2p_record(t, body);
            let size = r.len() as u32;
            assert_eq!(p2p(&r, size, true), P2pVerdict::Drop, "type {t}");
            assert_eq!(p2p(&r, u32::MAX, true), P2pVerdict::Drop, "type {t}");
        }
    }
    let short = fixtures::p2p_record(0x10, &[]);
    assert_eq!(p2p(&short[..5], 0x400, true), P2pVerdict::Drop);
    assert_eq!(p2p(&short, 5, true), P2pVerdict::Drop);
    assert_eq!(p2p(&[], u32::MAX, true), P2pVerdict::Drop);
    assert_eq!(p2p(&short, short.len() as u32, true), P2pVerdict::Pass);
}

#[test]
fn net_012_lobby_message_from_a_stranger_is_dropped() {
    let r = fixtures::p2p_record(IM_LOBBY_MESSAGE, &[0; 32]);
    assert_eq!(p2p(&r, r.len() as u32, false), P2pVerdict::Drop);
    assert_eq!(p2p(&r, r.len() as u32, true), P2pVerdict::Pass);
}

#[test]
fn net_012_lobby_message_from_an_unbound_game_server_is_dropped() {
    const SERVER: u64 = 0x0130_0001_0000_0001;
    let r = fixtures::p2p_record(IM_LOBBY_MESSAGE, &[0; 32]);
    let from_server = |bound: bool| {
        crate::net::p2p::classify_and_report_p2p(
            &r,
            r.len() as u32,
            true,
            || {
                let mut p = FakePeers::holding(&[PeerClass::Friend, PeerClass::Asked]);
                p.held.extend(bound.then_some(PeerClass::BoundServer));
                admitted(SERVER, LOBBY_MESSAGE, &mut p).is_some()
            },
            |_| crate::protections::Decision::Continue,
            &crate::protections::CountOnly,
        )
    };
    assert_eq!(from_server(false), P2pVerdict::Drop);
    assert_eq!(from_server(true), P2pVerdict::Pass);
}

proptest! {
    #[test]
    fn net_011_any_record_is_classified_without_panicking(
        bytes in prop::collection::vec(any::<u8>(), 0..64),
        msg_size in any::<u32>(),
        friend in any::<bool>(),
    ) {
        let v = p2p(&bytes, msg_size, friend);
        if bytes.len() <= fixtures::P2P_TYPE_OFFSET || msg_size <= 5 {
            prop_assert_eq!(v, P2pVerdict::Drop);
        }
        if let Some(&t) = bytes.get(fixtures::P2P_TYPE_OFFSET)
            && msg_size > 5
            && [IM_JOIN_REQUEST, IM_CBUF_A, IM_DW_CONNECTED].contains(&t)
        {
            prop_assert_eq!(v, P2pVerdict::Drop);
        }
    }
}

fn element(lm: &Lobby, original: impl FnOnce() -> i32) -> i32 {
    let b = lm.buf();
    crate::net::package::package_element_filter(
        is_read_package(b.package_type()),
        lm.msg.overflowed != 0,
        original,
        |i| sites::package_element(i, &CountOnly),
    )
}

#[test]
fn net_035_overflowed_read_gets_the_readers_failure() {
    for flag in [1, 0x31, 0x100, u32::MAX] {
        let lm = Lobby::reading(
            0x10,
            Msg {
                overflowed: flag,
                ..Msg::read_only(0, 16)
            },
        );
        assert_eq!(element(&lm, || unreachable!("game reader ran")), 0);
    }
    let writing = Lobby {
        package_type: game_data::layout::PACKAGE_TYPE_WRITE,
        ..Lobby::reading(
            0x10,
            Msg {
                overflowed: 1,
                ..Msg::default()
            },
        )
    };
    assert_eq!(element(&writing, || 1), 1);
}

fn prep_read(msg_type: i32) -> Decision {
    let p = RefCell::new(ScriptedPackager::new(&[]).cleared_for(msg_type));
    sites::prep_read_msg(
        &LobbyMsgInput {
            msg_type,
            packager: &p,
        },
        &CountOnly,
    )
}

#[test]
fn net_040_out_of_range_message_types_are_refused() {
    for t in [-1, i32::MIN, 0x21, 0x25, 0x100, i32::MAX] {
        assert_eq!(prep_read(t), Decision::Block, "type {t:#x}");
    }
}

proptest! {
    #[test]
    fn net_040_any_type_outside_the_table_is_refused(t in any::<i32>()) {
        prop_assume!(!(0..=0x20).contains(&t));
        prop_assert_eq!(prep_read(t), Decision::Block);
    }
}

fn int_field(key: &str, val: i32) -> bool {
    let k = CString::new(key).unwrap();
    crate::net::package::package_filter_int(
        val,
        &k,
        true,
        ieq,
        |i| sites::package_field(i, &CountOnly),
        &CountOnly,
    )
}

fn uint_field(key: &str, val: u32, datamask_state: i32) -> bool {
    let k = CString::new(key).unwrap();
    crate::net::package::package_filter_uint(
        val,
        &k,
        true,
        ieq,
        || datamask_state,
        |i| sites::package_field(i, &CountOnly),
        &CountOnly,
    )
}

#[test]
fn net_034_043_005_006_lying_counts_and_lobby_indices_fail_the_read() {
    let ints: [(&str, i32); 10] = [
        ("membercount", 19),
        ("MEMBERCOUNT", i32::MAX),
        ("clientcount", 19),
        ("votecount", 217),
        ("settingssize", 0xC001),
        ("lobbytype", 2),
        ("LobbyType", -1),
        ("srclobbytype", 3),
        ("destlobbytype", i32::MIN),
        ("targetlobby", 2),
    ];
    for (k, v) in ints {
        assert!(!int_field(k, v), "int {k}={v}");
    }
    let uints: [(&str, u32); 5] = [
        ("membercount", u32::MAX),
        ("clientcount", 19),
        ("lobbytype", 3),
        ("srclobbytype", u32::MAX),
        ("destlobbytype", 3),
    ];
    for (k, v) in uints {
        assert!(!uint_field(k, v, 1), "uint {k}={v}");
    }
    assert!(int_field("membercount", 18));
    assert!(int_field("lobbytype", 1));
}

#[test]
fn net_007_datamask_lies_fail_the_read() {
    assert!(!uint_field("datamask", 0, 1));
    assert!(!uint_field("datamask", 0x200, 0));
    assert!(!uint_field("DataMask", 0xFFFF_FFFF, 0));
    assert!(uint_field("datamask", 0x200, 1));
}

#[test]
fn net_008_nat_type_is_clamped_in_place() {
    for v in [5u8, 0x7F, 0xFF] {
        let mut val = v;
        let ok = crate::net::package::package_filter_uchar(
            &mut val,
            c"nattype",
            true,
            ieq,
            |i| sites::package_field(i, &CountOnly),
            &CountOnly,
        );
        assert!(ok);
        assert_eq!(val, 4);
    }
}

fn host_disconnect(session: &Session, sender: u64, carried: u64) -> (Decision, bool) {
    let ran = Cell::new(false);
    let d = crate::net::host_disconnect::host_disconnect_filter(
        sender,
        || Some((0, carried)),
        |_| session.host(),
        |i| sites::host_disconnect(i, &CountOnly),
        || ran.set(true),
    );
    (d, ran.get())
}

#[test]
fn net_041_member_spoofing_the_host_is_refused() {
    let adr = fixtures::netadr([10, 0, 0, 1], 3074, netadr::TYPE_IP);
    let s = Session::new(HOST, adr, &[HOST, MEMBER]);
    assert_eq!(host_disconnect(&s, MEMBER, HOST), (Decision::Block, false));
    assert_eq!(host_disconnect(&s, 0, HOST), (Decision::Block, false));
    assert_eq!(host_disconnect(&s, HOST, HOST), (Decision::Continue, true));
}

proptest! {
    #[test]
    fn net_041_any_non_host_sender_naming_the_host_is_refused(
        host in 1u64.., sender in any::<u64>(),
    ) {
        prop_assume!(sender != host);
        let s = Session::new(host, [0; netadr::SIZE], &[host]);
        prop_assert_eq!(host_disconnect(&s, sender, host), (Decision::Block, false));
    }
}

fn reliable_ack(c: &Client) -> (Decision, Option<i32>, bool, bool) {
    let clamped = Cell::new(None);
    let (dropped, ran) = (Cell::new(false), Cell::new(false));
    let d = crate::net::reliable_ack::reliable_ack_filter(
        sites::ReliableAckInput {
            sequence: c.sequence(),
            acknowledge: c.acknowledge(),
        },
        |i| sites::client_reliable_ack(i, &CountOnly),
        |s| clamped.set(Some(s)),
        || dropped.set(true),
        || ran.set(true),
    );
    (d, clamped.get(), dropped.get(), ran.get())
}

proptest! {
    #[test]
    fn net_044_ack_ahead_of_the_sequence_drops_the_client(
        seq in any::<i32>(), ahead in 1i32..=i32::MAX,
    ) {
        let c = Client::new(seq, seq.wrapping_add(ahead));
        prop_assert_eq!(reliable_ack(&c), (Decision::Block, Some(seq), true, false));
    }

    #[test]
    fn net_044_ack_inside_the_window_runs_the_handler(
        seq in any::<i32>(), behind in 0..RELIABLE_WINDOW,
    ) {
        let c = Client::new(seq, seq.wrapping_sub(behind));
        prop_assert_eq!(reliable_ack(&c), (Decision::Continue, None, false, true));
    }
}

fn oob(cmd: &[u8], mode: Option<&CStr>) -> bool {
    let c = CString::new(cmd).unwrap();
    crate::net::connectionless::connectionless_allowed(&c, mode, ieq, |i| {
        sites::connectionless_cmd(i, &CountOnly)
    })
}

#[test]
fn net_021_lookalike_commands_are_dropped() {
    for legit in crate::net::connectionless::LEGIT_PACKETS {
        assert!(oob(legit, None));
        let upper = legit.to_ascii_uppercase();
        if upper != legit {
            assert!(!oob(&upper, None));
        }
        for v in [
            [legit, b" "].concat(),
            [b" ", legit].concat(),
            [legit, b"\n"].concat(),
            [legit, legit].concat(),
            [legit, &[0xC0][..]].concat(),
            legit[..legit.len() - 1].to_vec(),
        ] {
            if crate::net::connectionless::LEGIT_PACKETS.contains(&v.as_slice()) {
                continue;
            }
            assert!(!oob(&v, Some(c"CP")), "{}", String::from_utf8_lossy(&v));
        }
    }
    assert!(!oob(&[b'a'; 4096], None));
    assert!(!oob(b"rcon", Some(c"CP")));
    assert!(!oob(b"requeststats", None), "outside campaign");
    assert!(oob(b"requeststats", Some(c"cp")));
}

#[test]
fn net_022_preload_config_strings_are_scrubbed_in_any_case() {
    use crate::net::connectionless::{SCRUB_INDEX, get_config_string, mspreload_match};
    for s in [
        &b"mspreload"[..],
        b"MSPRELOAD",
        b"MsPreLoad;more",
        b"mspreload\xFF",
    ] {
        assert!(mspreload_match(s), "{}", String::from_utf8_lossy(s));
        let i = SCRUB_INDEX;
        let stored = Cell::new(None);
        let _ = get_config_string(
            i,
            false,
            |_| s.to_vec(),
            |r: &Vec<u8>| mspreload_match(r),
            |at| stored.set(Some(at)),
            |c| sites::get_config_string(c, &CountOnly),
            &CountOnly,
        );
        assert_eq!(stored.get(), Some(i));
    }
    assert!(!mspreload_match(b"mspreloa"));
}

proptest! {
    #[test]
    fn net_026_any_presence_count_fits_the_party(word in any::<i32>()) {
        use crate::net::presence::{clamp_presence, presence_serialize};
        use game_data::layout::presence::PARTY_SLOTS;
        let w = presence_serialize(word, |i| sites::presence_serialize(i, &CountOnly));
        prop_assert_eq!(w, Some(clamp_presence(word)));
        let w = clamp_presence(word);
        prop_assert!(((w >> 2) & 0x1F) < PARTY_SLOTS, "count + 1 slots fit");
        prop_assert_eq!(w & !0x7C, word & !0x7C);
    }
}
