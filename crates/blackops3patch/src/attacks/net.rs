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

struct Checksum;

impl crate::net::GameNet for Checksum {
    fn sys_checksum(&self, body: &[u8]) -> u16 {
        body.iter()
            .fold(7, |a, b| a.wrapping_mul(31).wrapping_add(u16::from(*b)))
    }
}

#[test]
fn net_003_a_packet_with_a_bad_checksum_has_no_length() {
    use crate::net::GameNet;
    use crate::net::checksum::verify_packet_checksum;
    let body = [1u8, 2, 3, 4];
    let mut packet = body.to_vec();
    packet.extend(Checksum.sys_checksum(&body).to_le_bytes());
    assert_eq!(verify_packet_checksum(&packet, &Checksum), 4);
    for i in 0..packet.len() {
        let mut bad = packet.clone();
        bad[i] ^= 0x10;
        assert_eq!(verify_packet_checksum(&bad, &Checksum), -1, "byte {i}");
    }
    for short in [&[][..], &[0]] {
        assert_eq!(verify_packet_checksum(short, &Checksum), -1);
    }
}

#[test]
fn net_009_010_message_printers_and_names_never_follow_the_peer() {
    use crate::net::print::{hk_get_msg_type_name, hk_print_debug_message, hk_print_message};
    // SAFETY: neither replacement reads anything.
    unsafe {
        hk_print_message();
        assert_eq!(hk_print_debug_message(), 0);
    }
    for index in [i32::MIN, -2, 0x21, 0x7FFF_FFFF] {
        // SAFETY: an index outside the table is answered with a static string.
        let name = unsafe { CStr::from_ptr(hk_get_msg_type_name(index)) };
        assert_eq!(name, c"invalid", "{index}");
    }
    assert!(!crate::net::print::msg_type_name_is_invalid(0x20));
}

struct Bytes<'a>(&'a [u8]);

impl crate::net::instant::ImReader for Bytes<'_> {
    fn read_byte(&mut self) -> u8 {
        let Some((first, rest)) = self.0.split_first() else {
            return 0;
        };
        self.0 = rest;
        *first
    }
    fn unread(&self) -> u32 {
        self.0.len() as u32
    }
    fn read_data(&mut self, out: &mut [u8]) {
        let (now, rest) = self.0.split_at(out.len());
        out.copy_from_slice(now);
        self.0 = rest;
    }
}

fn instant(message: &[u8]) -> bool {
    let handled = Cell::new(false);
    let _ = crate::net::instant::dispatch_instant(
        message,
        0,
        &mut Bytes(message),
        |_| false,
        |_, _| {
            handled.set(true);
            1
        },
        |i| sites::instant_dispatch(i, &CountOnly),
        &CountOnly,
    );
    handled.get()
}

#[test]
fn net_013_015_only_a_lobby_message_that_fits_is_handled() {
    let of = |marker: u8, ty: u8, len: usize| {
        let mut m = vec![marker, ty];
        m.resize(len + 2, 0x41);
        instant(&m)
    };
    for ty in 0..=u8::MAX {
        assert_eq!(of(b'1', ty, 8), ty == IM_LOBBY_MESSAGE, "type {ty:#x}");
    }
    assert!(!of(b'2', IM_LOBBY_MESSAGE, 8));
    assert!(of(b'1', IM_LOBBY_MESSAGE, 0x7FF));
    assert!(!of(b'1', IM_LOBBY_MESSAGE, 0x800));
    let claimed = |n| crate::net::instant::payload_extent(false, n);
    assert_eq!((claimed(0x400), claimed(0x401)), (Some(0x400), None));
    assert_eq!(claimed(u32::MAX), None);
}

#[test]
fn net_019_the_direct_handler_does_nothing_and_is_put_back() {
    use crate::net::vmt::{global_instant_message, vmt_slot_needs_reapply};
    // SAFETY: the replacement reads none of its arguments.
    let r = unsafe { global_instant_message(0, MEMBER, core::ptr::null(), 0xDEAD, u32::MAX) };
    assert_eq!(r, 0);
    let (game, ours) = (0x1000, 0x2000);
    assert!(vmt_slot_needs_reapply(game, ours, game));
    assert!(!vmt_slot_needs_reapply(ours, ours, game));
}

#[test]
fn net_020_a_strangers_invite_is_dropped() {
    use crate::net::admission::INVITE;
    use crate::net::invites::invite_allowed;
    let from = |held: &[PeerClass]| {
        invite_allowed(true, || {
            admitted(STRANGER as u64, INVITE, &mut FakePeers::holding(held)).is_some()
        })
    };
    assert!(from(&[PeerClass::Friend]));
    assert!(!from(&[]));
    assert!(!from(&[
        PeerClass::Member,
        PeerClass::Asked,
        PeerClass::Vouched
    ]));
}

struct Menu {
    args: [&'static str; 4],
    host: bool,
    ran: Vec<String>,
}

impl crate::net::menu::MenuGame for Menu {
    fn argc(&self) -> i32 {
        4
    }
    fn server_id(&self) -> i32 {
        77
    }
    fn argv(&self, i: i32, out: &mut [u8; crate::net::menu::BUF]) {
        let s = self.args[i as usize].as_bytes();
        let n = s.len().min(out.len());
        out[..n].copy_from_slice(&s[..n]);
    }
    fn script_menu_name(&self, idx: i32) -> Option<&CStr> {
        assert!(
            (0..=63).contains(&idx),
            "menu index {idx} reached the table"
        );
        Some(c"menu")
    }
    fn event_string(&self, idx: i32) -> Option<&CStr> {
        assert!((0..256).contains(&idx), "event {idx} reached the table");
        Some(c"event")
    }
    fn session_mode(&self) -> Option<&CStr> {
        Some(c"mp")
    }
    fn stricmp_eq(&self, a: &CStr, b: &CStr) -> bool {
        ieq(a, b)
    }
    fn is_host(&self) -> bool {
        self.host
    }
    fn run_script(&mut self, response: &CStr, menu: &CStr) {
        self.ran.push(format!("{response:?} {menu:?}"));
    }
    fn add_command(&mut self, command: &CStr) {
        self.ran.push(format!("command {command:?}"));
    }
}

#[test]
fn net_023_024_025_hostile_menu_responses() {
    use crate::net::menu::{MenuAction, Variant, menu_response_decision};
    let run = |v, args: [&'static str; 4], client| {
        let mut g = Menu {
            args,
            host: true,
            ran: Vec::new(),
        };
        let a = menu_response_decision(
            v,
            client,
            &mut g,
            |i| sites::menu_response(i, &CountOnly),
            &CountOnly,
        );
        (a, g.ran.len())
    };
    assert_eq!(
        run(Variant::Plain, ["mr", "77", "5", "ok"], 3),
        (MenuAction::Script, 1)
    );
    for id in ["76", "", "-1", "99999999999"] {
        assert_eq!(
            run(Variant::Plain, ["mr", id, "5", "ok"], 3),
            (MenuAction::Ignored, 0),
            "server ID {id:?}"
        );
    }
    for index in ["64", "-1", "2147483648", "-99999999999"] {
        let _ = run(Variant::Plain, ["mr", "77", index, "ok"], 3);
        let _ = run(Variant::Cached, ["mr", "77", "5", index], 3);
    }
    let _ = run(Variant::Cached, ["mr", "77", "5", "256"], 3);
    for command in ["endgame", "ENDROUND", "killserverpc", "restart_level_zm"] {
        let member = run(Variant::Plain, ["mr", "77", "5", command], 3);
        assert_eq!(member.0, MenuAction::TempBan(3), "{command}");
        let host = run(Variant::Plain, ["mr", "77", "5", command], 0);
        assert_eq!(host.0, MenuAction::Script, "{command}");
    }
}

#[test]
fn net_027_the_game_server_endpoint_is_never_started() {
    use crate::net::presence::{LIVE_STEAM_INIT_SERVER, hk_live_steam_init_server};
    // SAFETY: the replacement reads nothing.
    unsafe { hk_live_steam_init_server() };
    assert!(LIVE_STEAM_INIT_SERVER.original().is_none());
}

#[test]
fn net_036_037_038_039_hostile_lobby_messages_never_reach_the_reader() {
    use crate::protections::net::lobby_inspect::scripted::{
        hostile_heartbeat, hostile_join_party, hostile_lobby_state,
    };
    use game_data::netproto::msg_type::{
        HOST_HEARTBEAT, JOIN_PARTY, LOBBY_STATE, LOBBY_STATE_GAME,
    };
    let read = |msg_type, p: ScriptedPackager| {
        let p = RefCell::new(p);
        crate::net::prefix::prep_read_msg(
            || true,
            || {
                Lobby::reading(msg_type, Msg::default()).bytes()[..0x44]
                    .try_into()
                    .unwrap()
            },
            |ty, _| {
                sites::prep_read_msg(
                    &LobbyMsgInput {
                        msg_type: ty,
                        packager: &p,
                    },
                    &CountOnly,
                )
            },
        )
    };
    let normal = || {
        let mut p = ScriptedPackager::new(&[true; 512]);
        p.follow_elements = true;
        p
    };
    for (ty, hostile) in [
        (JOIN_PARTY, hostile_join_party as fn() -> ScriptedPackager),
        (LOBBY_STATE, hostile_lobby_state),
        (LOBBY_STATE_GAME, hostile_lobby_state),
        (HOST_HEARTBEAT, hostile_heartbeat),
    ] {
        assert!(!read(ty, hostile()), "hostile {ty:#x}");
        let good = if ty == HOST_HEARTBEAT {
            ScriptedPackager::new(&[true; 3])
        } else {
            normal()
        };
        assert!(read(ty, good), "normal {ty:#x}");
    }
}

#[test]
fn net_046_a_config_string_past_the_arrays_never_reaches_its_index() {
    use crate::net::configstring::store_config_string_filter;
    use crate::protections::net::configstring_index::ConfigStringIndex;
    let stored = |index: i32| {
        let at = Cell::new(None);
        let _ = store_config_string_filter(
            index,
            c"text".as_ptr(),
            |i| {
                crate::protections::check::<ConfigStringIndex>(
                    &crate::protections::registry::NET_046,
                    i,
                    &CountOnly,
                )
            },
            |i, _| {
                at.set(Some(i));
                core::ptr::null()
            },
        );
        at.get()
    };
    assert_eq!((stored(0), stored(3629)), (Some(0), Some(3629)));
    for index in [3630, i32::MAX, -1, i32::MIN] {
        assert_eq!(stored(index), Some(0), "{index}: the game's own refusal");
    }
}

fn enforcing<P: crate::protections::Protection>(i: &P::Input<'_>) -> Decision {
    use crate::protections::{Lock, Mode, Stage, Switch, check};
    let sw = Switch::new(P::ID, Stage::Beta, Mode::Enforce, Lock::Free);
    check::<P>(&sw, i, &CountOnly)
}

#[test]
fn net_047_a_server_cannot_change_a_saved_setting() {
    use crate::net::dvar_write::{dvar_write_filter, origin_of};
    use crate::protections::net::server_dvar::{DvarFlags, ServerDvar, Target};
    const BUFFER: usize = 0x10_0000;
    let wrote = |name: usize, saved| {
        let ran = Cell::new(false);
        dvar_write_filter(
            origin_of(name as *const _, 0, |_| BUFFER),
            || {
                Some(Target {
                    flags: DvarFlags::Known(0),
                    saved,
                })
            },
            enforcing::<ServerDvar>,
            || {
                ran.set(true);
                1
            },
            || 0,
        );
        ran.get()
    };
    assert!(!wrote(BUFFER + 0x10, true), "named by the server");
    assert!(wrote(BUFFER + 0x10, false), "a setting nobody saves");
    assert!(wrote(0x9999, true), "the player's own change");
}

#[test]
fn net_048_051_054_055_056_nobody_acts_for_another_player() {
    use crate::net::carried_member::carried_xuid_filter;
    use crate::protections::net::{
        agreement_response::AgreementResponse, client_disconnect::ClientDisconnect,
        migrate_start::MigrateStart, migrate_test::MigrateTest, peer_info::PeerInfo,
    };
    use crate::protections::sites::CarriedXuidInput;
    const GUEST: u64 = 0x9C3E_5A71_D204_8B6F;
    type Gate = fn(&CarriedXuidInput) -> Decision;
    let ran = |gate: Gate, sender, carried: Option<u64>, member| {
        let ran = Cell::new(false);
        let parse = || carried.map(|x| ((), x));
        let _ = carried_xuid_filter(sender, parse, |(), _| member, gate, || ran.set(true));
        ran.get()
    };
    for gate in [
        enforcing::<ClientDisconnect> as Gate,
        enforcing::<PeerInfo>,
        enforcing::<AgreementResponse>,
        enforcing::<MigrateTest>,
    ] {
        assert!(!ran(gate, MEMBER, Some(HOST), true), "for the host");
        assert!(ran(gate, MEMBER, Some(MEMBER), true), "for themselves");
        assert!(ran(gate, MEMBER, Some(GUEST), true), "for their guest");
        assert!(ran(gate, MEMBER, None, false), "left to the game's reader");
    }
    let gate = enforcing::<MigrateStart>;
    assert!(!ran(gate, MEMBER, Some(STRANGER as u64), false));
    assert!(ran(gate, MEMBER, Some(HOST), true));
    assert!(ran(gate, MEMBER, Some(0), false), "nobody named");
}

#[test]
fn net_050_052_leader_and_host_messages_from_someone_else() {
    use crate::net::content_relay::content_relay_filter;
    use crate::net::reliable_data::reliable_data_filter;
    use crate::protections::net::content_relay::ContentRelay;
    use crate::protections::net::reliable_data::{DISCONNECT_BIT, ReliableData};
    let relayed = |sender| {
        let ran = Cell::new(false);
        let _ = content_relay_filter(
            sender,
            || Some(1),
            |_| HOST,
            enforcing::<ContentRelay>,
            || ran.set(true),
        );
        ran.get()
    };
    assert!(relayed(HOST) && !relayed(MEMBER));
    let removed = |sender| {
        let ran = Cell::new(false);
        let _ = reliable_data_filter(
            sender,
            || Some((DISCONNECT_BIT, 0)),
            |_| HOST,
            enforcing::<ReliableData>,
            false,
            || ran.set(true),
        );
        ran.get()
    };
    assert!(removed(HOST) && !removed(MEMBER));
}

#[test]
fn net_049_053_malformed_voice_is_never_decoded() {
    use crate::net::voice::{packet_input, voice_dispatch_filter, voice_filter};
    use game_data::layout::voice_packet as vp;
    let piece = |length| {
        let ran = Cell::new(false);
        let _ = voice_filter(
            length,
            |i| sites::voice_subpacket(i, &CountOnly),
            || ran.set(true),
        );
        ran.get()
    };
    assert!(piece(1) && !piece(0));
    let packet = |talker: u8, declared: u16, count: u8, pieces: &[u8]| {
        let mut p = [0u8; vp::SIZE];
        p[vp::TALKER] = talker;
        p[vp::SIZE_OF_VOICE_DATA..][..2].copy_from_slice(&declared.to_le_bytes());
        p[vp::NUM_PACKETS] = count;
        p[vp::VOICE_DATA..][..pieces.len()].copy_from_slice(pieces);
        voice_dispatch_filter(
            &packet_input(&p),
            |i| sites::voice_packet(i, &CountOnly),
            || 1,
        )
    };
    assert_eq!(packet(17, 6, 2, &[3, 0, 0, 3, 0, 0]), 1);
    assert_eq!(packet(18, 6, 2, &[3, 0, 0, 3, 0, 0]), 0, "no such player");
    assert_eq!(
        packet(0, 5, 2, &[3, 0, 0, 3, 0, 0]),
        0,
        "past what was sent"
    );
    assert_eq!(packet(0, u16::MAX, u8::MAX, &[0xFF; vp::VOICE_DATA_CAP]), 0);
}

#[test]
fn net_057_a_stranger_gets_no_connection() {
    use crate::net::admission::accept_session;
    let connects = |id: u64, held: &[PeerClass]| {
        let mut p = FakePeers::holding(held);
        accept_session(id, true, &mut p, |i| {
            sites::accept_p2p_session(i, &CountOnly)
        })
        .0
    };
    let stranger = STRANGER as u64;
    assert!(!connects(stranger, &[]));
    assert!(!connects(0x0130_0001_0000_0001, &[PeerClass::Friend]));
    for class in [PeerClass::Friend, PeerClass::Member, PeerClass::Vouched] {
        assert!(connects(stranger, &[class]), "{class:?}");
    }
}

#[test]
fn net_042_rare_message_types_stop_only_when_enforced() {
    use crate::protections::net::unvalidated_lobby_types::UnvalidatedLobbyTypes;
    use game_data::netproto::msg_type::{MODIFIED_STATS, SERVERLIST_INFO, VOICE_PACKET};
    for msg_type in [MODIFIED_STATS, SERVERLIST_INFO, VOICE_PACKET] {
        let p = RefCell::new(ScriptedPackager::new(&[]));
        let i = LobbyMsgInput {
            msg_type,
            packager: &p,
        };
        assert_eq!(enforcing::<UnvalidatedLobbyTypes>(&i), Decision::Block);
        assert_eq!(
            prep_read(msg_type),
            Decision::Continue,
            "observed by default"
        );
    }
}
