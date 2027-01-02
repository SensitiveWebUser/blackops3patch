// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Rva};
use game_data::anchors::{
    AGREEMENT_RESPONSE_READER, CONTENT_RELAY_READER, HOST_HEARTBEAT_READER,
    INFO_RESPONSE_LOBBY_READER, INFO_RESPONSE_READER, JOIN_PARTY_READER, LOBBY_STATE_GAME_READER,
    LOBBY_STATE_READER, P2P_SESSION_REQUEST, RELIABLE_DATA_READER, TICKET_REQUEST_SENDER,
    TICKET_SENDER, TLS_ARGS_READER,
};
use game_data::layout::{self, Field, FieldKind};

use super::matcher::{
    Insn, Shows, access, call_setup, call_target, direct_target, imm, jmp_target, last_imm,
    last_stored, load_width, off, row, store_width, traced_furthest, via,
};
use super::net_pins::{Call, GLOB_SIZE, Place, row_at};
use super::{
    Image, LEAF_WINDOW, Loaded, call_naming, controls_miss, disasm, function_insns, log2, none_off,
    rows_hold,
};

#[test]
fn lobby_message_layouts_agree_with_their_readers() {
    use Shows::{LeaScaled, LeaTimes, VCall};
    use layout::{host_heartbeat as hb, join_party as jp, lobby_state as ls};
    use layout::{info_response as resp, lobby_msg_fields as frames, p2p_ticket as ticket};
    const TICKET_AT: usize = 0x30;
    image_or_skip!(l, img);
    const { assert!(resp::LOBBY_STRIDE == 5 << 5) };
    let lea = |base, disp| via("lea", base, disp);
    let slots = layout::LOBBY_CLIENT_SLOTS;
    const { assert!(ls::CLIENT18_STRIDE == 9 * 4) };
    let rows = [
        row(
            LOBBY_STATE_READER,
            access("DWORD", ls::CLIENT_COUNT),
            "the client count",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::CLIENTS),
            "the client list",
        ),
        row(
            LOBBY_STATE_READER,
            imm("imul", ls::CLIENT_STRIDE as u64),
            "the client record size",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::MIGRATE_BITS),
            "the field after the 18 clients",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::NOMINEES),
            "the nominee list",
        ),
        row(
            LOBBY_STATE_READER,
            imm("cmp", ls::MAX_NOMINEES as u64),
            "the nominee slots",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            access("DWORD", ls::MAIN_MODE),
            "the main mode read back",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            access("DWORD", ls::LOBBY_MODE),
            "the lobby mode read back",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::VOTE_COUNT),
            "the vote count",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::VOTES),
            "the vote list",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("shl", log2(ls::VOTE_STRIDE)),
            "the vote size",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::PLIST_ID),
            "the field after the 216 votes",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rsi", ls::CLIENTS18),
            "the 18-entry list",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            LeaTimes(9),
            "the 18-entry list's stride (times 9)",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            LeaScaled(4),
            "the 18-entry list's stride (times 4)",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("cmp", slots as u64),
            "the 18-entry list's length",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::SETTINGS_SIZE),
            "the settings size",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::SETTINGS),
            "the settings blob",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("mov", ls::SETTINGS_MAX as u64),
            "the settings blob's buffer size",
        ),
        row(
            HOST_HEARTBEAT_READER,
            lea("r15", hb::NOMINEES),
            "the heartbeat nominee list",
        ),
        row(
            HOST_HEARTBEAT_READER,
            imm("cmp", hb::MAX_NOMINEES as u64),
            "the heartbeat nominee slots",
        ),
        row(
            HOST_HEARTBEAT_READER,
            imm("add", hb::NOMINEE_STRIDE as u64),
            "the nominee size",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rdi", jp::MEMBER_COUNT),
            "the member count",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rsi", jp::MEMBERS),
            "the member list",
        ),
        row(
            JOIN_PARTY_READER,
            imm("shl", log2(jp::MEMBER_STRIDE)),
            "the member size",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rdi", jp::SPLITSCREEN),
            "the field after the 18 members",
        ),
        row(
            TLS_ARGS_READER,
            via("QWORD", "rax", layout::cmd_args::TLS_ARGS),
            "the argument state in the TLS block",
        ),
        row(
            TLS_ARGS_READER,
            access("DWORD", layout::cmd_args::ARGC),
            "argc per nesting level",
        ),
        row(
            TLS_ARGS_READER,
            access("QWORD", layout::cmd_args::ARGV),
            "argv per nesting level",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall(game_data::steam::NETWORKING_IS_P2P_PACKET_AVAILABLE * 8),
            "IsP2PPacketAvailable's slot",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall(game_data::steam::NETWORKING_READ_P2P_PACKET * 8),
            "ReadP2PPacket's slot",
        ),
        row(
            P2P_SESSION_REQUEST,
            access("QWORD", game_data::steam::NETWORKING_ACCEPT_P2P_SESSION * 8),
            "AcceptP2PSessionWithUser's slot",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::KIND_TICKET as u64),
            "the ticket record's kind",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::TICKET_CAP as u64),
            "the ticket's capacity",
        ),
        row(
            TICKET_SENDER,
            via("DWORD", "rsp", TICKET_AT + ticket::LENGTH),
            "the ticket's length",
        ),
        row(
            TICKET_SENDER,
            via("lea", "rsp", TICKET_AT + ticket::TICKET),
            "the ticket",
        ),
        row(
            TICKET_SENDER,
            via("QWORD", "rsp", TICKET_AT + ticket::SENDER),
            "the sender after the ticket",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::RECORD_SIZE as u64),
            "the ticket record's size",
        ),
        row(
            TICKET_REQUEST_SENDER,
            imm("mov", ticket::KIND_REQUEST as u64),
            "the ticket request's kind",
        ),
        row(
            TICKET_REQUEST_SENDER,
            imm("mov", ticket::REQUEST_SIZE as u64),
            "the ticket request's size",
        ),
        row(
            f!(STEAM_P2P_DISPATCH),
            lea("r8", layout::p2p_im::HEADER),
            "the P2P header before the instant message",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            access("DWORD", ls::CLIENT18_VOTE_COUNT),
            "a client's vote count in the 18-entry list",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("cmp", ls::MAX_CLIENT_VOTES as u64),
            "the vote append's per-client cap",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("add", resp::LOBBY0 as u64),
            "the first info-response lobby",
        ),
        row(
            INFO_RESPONSE_READER,
            LeaTimes(resp::LOBBY_STRIDE as u64 >> 5),
            "the info-response lobby stride (times 5)",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("shl", 5),
            "the info-response lobby stride (times 32)",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("cmp", resp::LOBBIES as u64),
            "the info-response lobby count",
        ),
        row(
            INFO_RESPONSE_LOBBY_READER,
            imm("cmp", resp::LOBBY_READS as u64),
            "the per-lobby reader's loop count",
        ),
        row(
            f!(LOBBY_PEER_INFO_HANDLER),
            via(
                "QWORD",
                "rsp",
                HANDLER_FRAME_AT as usize + frames::peer_info::SIZE - 8,
            ),
            "the peer-info frame's last word, cleared",
        ),
        row(
            f!(LOBBY_HOST_DISCONNECT_HANDLER),
            via(
                "QWORD",
                "rsp",
                HANDLER_FRAME_AT as usize + frames::host_disconnect::SIZE - 8,
            ),
            "the host-disconnect frame's last word, cleared",
        ),
    ];
    rows_hold(l, &img, &rows, "lobby-message layout");
    let controls = [
        off(
            LOBBY_STATE_READER,
            imm("imul", ls::CLIENT_STRIDE as u64 + 1),
        ),
        off(LOBBY_STATE_READER, lea("rdi", ls::NOMINEES + 1)),
        off(LOBBY_STATE_GAME_READER, lea("rdi", ls::VOTES + 1)),
        off(LOBBY_STATE_GAME_READER, lea("rsi", ls::CLIENTS18 + 1)),
        row(LOBBY_STATE_GAME_READER, LeaTimes(7), "another stride"),
        off(
            HOST_HEARTBEAT_READER,
            imm("cmp", hb::MAX_NOMINEES as u64 + 1),
        ),
        off(JOIN_PARTY_READER, lea("rdi", jp::SPLITSCREEN + 1)),
        row(
            TLS_ARGS_READER,
            access("QWORD", layout::cmd_args::ARGV + 8),
            "the next slot",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall((game_data::steam::NETWORKING_READ_P2P_PACKET + 1) * 8),
            "the next slot",
        ),
        off(TICKET_SENDER, imm("mov", ticket::RECORD_SIZE as u64 + 1)),
        off(
            f!(STEAM_P2P_DISPATCH),
            lea("r8", layout::p2p_im::HEADER + 1),
        ),
        off(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("cmp", ls::MAX_CLIENT_VOTES as u64 + 1),
        ),
        off(INFO_RESPONSE_READER, imm("add", resp::LOBBY0 as u64 + 1)),
        off(INFO_RESPONSE_READER, imm("cmp", resp::LOBBIES as u64 + 1)),
        off(
            INFO_RESPONSE_LOBBY_READER,
            imm("cmp", resp::LOBBY_READS as u64 + 1),
        ),
        row(
            f!(LOBBY_PEER_INFO_HANDLER),
            via(
                "QWORD",
                "rsp",
                HANDLER_FRAME_AT as usize + frames::peer_info::SIZE,
            ),
            "the word past the frame",
        ),
    ];
    controls_miss(l, &img, &controls);
}

type ReaderRows = ((&'static str, Rva), &'static str, i64, &'static [Field]);
const HANDLER_FRAME_AT: i64 = 0x20;
const MIGRATE_TEST_FRAME_AT: i64 = 0x40;

pub(super) const KEYED_KINDS: [FieldKind; 10] = [
    FieldKind::Int,
    FieldKind::Uint,
    FieldKind::Uchar,
    FieldKind::Bool,
    FieldKind::Short,
    FieldKind::U64,
    FieldKind::Float,
    FieldKind::Xuid,
    FieldKind::String { max: 0 },
    FieldKind::Glob { len: 0 },
];

pub(super) fn packager_of(kind: FieldKind) -> Option<(Rva, Option<i32>)> {
    use FieldKind as K;
    Some(match kind {
        K::Int => (addr::LOBBY_MSG_RW_PACKAGE_INT, None),
        K::Uint => (addr::LOBBY_MSG_RW_PACKAGE_UINT, None),
        K::Uchar => (addr::LOBBY_MSG_RW_PACKAGE_UCHAR, None),
        K::Bool => (addr::LOBBY_MSG_RW_PACKAGE_BOOL, None),
        K::Short => (addr::LOBBY_MSG_RW_PACKAGE_SHORT, None),
        K::U64 => (addr::LOBBY_MSG_RW_PACKAGE_UINT64, None),
        K::Float => (addr::LOBBY_MSG_RW_PACKAGE_FLOAT, None),
        K::Xuid => (addr::LOBBY_MSG_RW_PACKAGE_XUID, None),
        K::String { max } => (addr::LOBBY_MSG_RW_PACKAGE_STRING, Some(max)),
        K::Glob { len } => (addr::LOBBY_MSG_RW_PACKAGE_GLOB, Some(len)),
        K::MutableClientInfo => return None,
    })
}

fn rows_off(
    l: &Loaded,
    img: &Image,
    func: (&str, Rva),
    root: &'static str,
    at: i64,
    rows: &[Field],
) -> Vec<String> {
    let (name, rva) = func;
    let list = match function_insns(l, img, rva.0) {
        Ok(list) => list,
        Err(why) => return vec![format!("{name}: {why}")],
    };
    let mut bad = Vec::new();
    let mut from = 0usize;
    for f in rows {
        let key = f.key.to_bytes();
        let shown = String::from_utf8_lossy(key);
        let Some((pkg, _)) = packager_of(f.kind) else {
            bad.push(format!("{name}: `{shown}` has no keyed packager"));
            continue;
        };
        let Some(i) = call_naming(img, &list, from, key, |t| t == pkg.0) else {
            bad.push(format!(
                "{name}: `{shown}` is not packaged with its kind after the row before"
            ));
            continue;
        };
        from = i + 1;
        let call = Call { at: i, pkg: pkg.0 };
        if let Err(why) = row_at(img, &list, &call, f, Place::Root(root, at)) {
            bad.push(format!("{name}: {why}"));
        }
    }
    bad
}

#[test]
fn field_rows_agree_with_the_readers_that_package_them() {
    use layout::info_response as resp;
    use layout::lobby_msg_fields as frames;
    use layout::lobby_state as ls;
    image_or_skip!(l, img);
    const VALID: &[Field] = &[Field::boolean(c"valid", resp::IS_VALID)];
    let sets: [ReaderRows; 16] = [
        (
            RELIABLE_DATA_READER,
            "rcx",
            0,
            frames::reliable_data::FIELDS,
        ),
        (
            CONTENT_RELAY_READER,
            "rcx",
            0,
            frames::content_relay::FIELDS,
        ),
        (
            f!(LOBBY_PEER_INFO_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::peer_info::FIELDS,
        ),
        (
            f!(LOBBY_HOST_DISCONNECT_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::host_disconnect::FIELDS,
        ),
        (
            f!(LOBBY_CLIENT_DISCONNECT_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::host_disconnect::FIELDS,
        ),
        (
            AGREEMENT_RESPONSE_READER,
            "rsp",
            HANDLER_FRAME_AT,
            frames::agreement_response::FIELDS,
        ),
        (
            f!(LOBBY_MIGRATE_TEST_HANDLER),
            "rsp",
            MIGRATE_TEST_FRAME_AT,
            frames::migrate_test::FIELDS,
        ),
        (
            f!(LOBBY_MIGRATE_START_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::migrate_start::FIELDS,
        ),
        (INFO_RESPONSE_READER, "rcx", 0, resp::HEADER),
        (INFO_RESPONSE_LOBBY_READER, "rcx", 0, VALID),
        (INFO_RESPONSE_LOBBY_READER, "rcx", 0, resp::LOBBY),
        (LOBBY_STATE_READER, "rcx", 0, ls::HEADER),
        (LOBBY_STATE_READER, "rcx", 0, ls::MIGRATION),
        (LOBBY_STATE_GAME_READER, "rcx", 0, ls::GAME_HEADER),
        (
            HOST_HEARTBEAT_READER,
            "rcx",
            0,
            layout::host_heartbeat::HEADER,
        ),
        (JOIN_PARTY_READER, "rcx", 0, layout::join_party::TRAILER),
    ];
    let bad: Vec<String> = sets
        .iter()
        .flat_map(|&(func, root, at, rows)| rows_off(l, &img, func, root, at, rows))
        .collect();
    none_off(&bad, "field rows");
    let moved = [Field::int(
        c"lobbytype",
        frames::reliable_data::LOBBY_TYPE + 1,
    )];
    let rekinded = [Field::uint(c"lobbytype", frames::reliable_data::LOBBY_TYPE)];
    let resized = [Field::string(c"hostname", resp::HOST_NAME, 31)];
    let swapped = [resp::HEADER[1], resp::HEADER[0]];
    for (func, rows) in [
        (RELIABLE_DATA_READER, &moved[..]),
        (RELIABLE_DATA_READER, &rekinded[..]),
        (INFO_RESPONSE_LOBBY_READER, &resized[..]),
        (INFO_RESPONSE_READER, &swapped[..]),
    ] {
        assert!(
            !rows_off(l, &img, func, "rcx", 0, rows).is_empty(),
            "a control matched {}",
            func.0
        );
    }
    let shifted = rows_off(
        l,
        &img,
        f!(LOBBY_PEER_INFO_HANDLER),
        "rsp",
        HANDLER_FRAME_AT + 4,
        frames::peer_info::FIELDS,
    );
    assert_eq!(shifted.len(), frames::peer_info::FIELDS.len());
}

pub(super) fn unnamed_packager_width(l: &Loaded, img: &Image, rva: u32) -> Option<i64> {
    let base = img.image_base();
    let entry: Vec<Insn> = disasm(l, img, rva, LEAF_WINDOW)
        .into_iter()
        .take_while(|i| i.mnemonic() != "int3")
        .collect();
    let read_at = entry.iter().find_map(|i| {
        let m = i.mnemonic();
        let t = direct_target(i, m, base)?;
        let at = entry.iter().position(|x| x.rva == t)?;
        (m.starts_with('j') && m != "jmp" && entry.get(at)?.mnemonic() == "jmp").then_some(at)
    })?;
    let load = load_width(entry.get(..read_at)?, "r8")?;
    let read = jmp_target(entry.get(read_at)?, base)?;
    let body = function_insns(l, img, read).ok()?;
    let ptr = body.iter().find_map(|i| {
        let t = i.text.split_whitespace().nth(1)?;
        t.strip_suffix(",r8").filter(|_| i.mnemonic() == "mov")
    })?;
    (store_width(&body, ptr)? == load).then_some(load)
}

#[test]
fn the_mutable_client_info_size_covers_every_field_its_packager_writes() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let rva = addr::MSG_MUTABLE_CLIENT_INFO_PACKAGE.0;
    let list = function_insns(l, &img, rva).expect("packager");
    let mut ends = Vec::new();
    let mut untraced = Vec::new();
    for (i, insn) in list.iter().enumerate() {
        let m = insn.mnemonic();
        if m.starts_with('j') {
            let inside =
                direct_target(insn, m, base).is_some_and(|t| img.function_of(t) == Some(rva));
            if !inside {
                untraced.push(format!(
                    "{:#x}: `{}` leaves the packager",
                    insn.rva, insn.text
                ));
            }
            continue;
        }
        if m != "call" {
            continue;
        }
        let Some(target) = call_target(insn, base) else {
            untraced.push(format!("{:#x}: indirect call", insn.rva));
            continue;
        };
        let setup = call_setup(&list, i);
        let width = match KEYED_KINDS
            .into_iter()
            .find(|k| packager_of(*k).is_some_and(|(p, _)| p.0 == target))
        {
            Some(FieldKind::String { .. }) => last_imm(setup, "r9d"),
            Some(FieldKind::Glob { .. }) => last_stored(setup, GLOB_SIZE),
            Some(k) => Some(
                Field {
                    key: c"",
                    off: 0,
                    kind: k,
                }
                .width() as i64,
            ),
            None => unnamed_packager_width(l, &img, target),
        };
        let at = traced_furthest(&list, i, "r8", "rcx", base);
        match (at, width) {
            (Some(at), Some(width)) => ends.push(at + width),
            _ => untraced.push(format!(
                "{:#x}: call {target:#x} at {at:?}, {width:?} bytes",
                insn.rva
            )),
        }
    }
    assert!(untraced.is_empty(), "untraced: {untraced:#?}");
    assert!(ends.len() > 40, "only {} fields traced", ends.len());
    let furthest = *ends.iter().max().expect("fields") as usize;
    assert!(
        furthest <= layout::MUTABLE_CLIENT_INFO_SIZE
            && layout::MUTABLE_CLIENT_INFO_SIZE == furthest.next_multiple_of(8),
        "furthest field ends at {furthest:#x}"
    );
}
