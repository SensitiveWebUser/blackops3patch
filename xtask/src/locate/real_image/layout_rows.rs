// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::offset_of;

use game_data::addr;
use game_data::anchors::{
    ACTIVE_CLIENT_LOOKUP, ACTIVE_CLIENT_XUID, LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
    LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX, MEMBER_BY_XUID, MEMBER_VIEW, PLAYER_SLOT_OF_XUID,
    SESSION_HOST_ADR,
};
use game_data::layout::{self, LobbyMsg, MsgT};

use super::matcher::{Shows, access, callee, imm, off, rip, row, via};
use super::{Image, as_u64, controls_miss, rows_hold};

const DG_WIRE_OVERHEAD: usize = 3;

#[test]
fn layout_offsets_agree_with_the_instructions_that_use_them() {
    use Shows::{Access, LeaTimes};
    image_or_skip!(l, img);
    let stride = layout::lobby_session::MEMBER_STRIDE;
    assert!(stride.is_multiple_of(3) && (stride / 3).is_power_of_two());
    let stride_shift = u64::from((stride / 3).trailing_zeros());
    let view_0 = layout::lobby_session::member_view(0).expect("lobby type 0 has a view");
    let view_1 = layout::lobby_session::member_view(1).expect("lobby type 1 has a view");
    let view_step = view_1 - view_0;
    assert!(view_step.is_power_of_two() && view_0.is_multiple_of(view_step));
    assert!(layout::lobby_session::member_view(2).is_none());
    let (view_first, view_shift) = (view_0 / view_step, u64::from(view_step.trailing_zeros()));
    use layout::lobby_session as lobby;
    use layout::player_data as player;
    let rows = [
        row(
            f!(MSG_READ_BYTE),
            Access {
                width: "DWORD",
                disp: offset_of!(MsgT, overflowed),
                imm: Some(1),
            },
            "a 32-bit msg_t.overflowed set to 1",
        ),
        row(
            f!(MSG_INIT_READ_ONLY),
            Access {
                width: "DWORD",
                disp: offset_of!(MsgT, read_only),
                imm: Some(1),
            },
            "a 32-bit msg_t.readOnly set to 1",
        ),
        row(
            f!(MSG_INIT_READ_ONLY),
            access("DWORD", offset_of!(MsgT, maxsize)),
            "msg_t.maxsize",
        ),
        row(
            f!(LOBBY_MSG_RW_PREP_READ_MSG),
            Access {
                width: "DWORD",
                disp: offset_of!(LobbyMsg, package_type),
                imm: Some(layout::PACKAGE_TYPE_READ as u64),
            },
            "LobbyMsg.packageType = read",
        ),
        row(
            f!(LOBBY_MSG_RW_PREP_READ_MSG),
            access("BYTE", offset_of!(LobbyMsg, encode_flags)),
            "LobbyMsg.encodeFlags",
        ),
        row(
            f!(LOBBY_MSG_RW_PREP_WRITE_MSG),
            Access {
                width: "DWORD",
                disp: offset_of!(LobbyMsg, package_type),
                imm: Some(layout::PACKAGE_TYPE_WRITE as u64),
            },
            "LobbyMsg.packageType = write",
        ),
        row(
            f!(LOBBY_MSG_RW_PACKAGE_ELEMENT),
            access("DWORD", offset_of!(LobbyMsg, package_type)),
            "the element reader switching on LobbyMsg.packageType",
        ),
        row(
            f!(LOBBY_MSG_RW_PACKAGE_ELEMENT),
            access("DWORD", offset_of!(MsgT, overflowed)),
            "the element reader testing the 32-bit overflowed field",
        ),
        row(
            f!(LOBBY_HOST_DISCONNECT_HANDLER),
            access("QWORD", layout::lobby_session::HOST_XUID),
            "LobbySession.host xuid",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            access("QWORD", layout::lobby_session::LEADER_XUID_0D),
            "LobbySession.leader xuid",
        ),
        row(
            f!(SV_EXECUTE_CLIENT_MESSAGE),
            callee(access("DWORD", layout::CLIENT_RELIABLE_SEQUENCE)),
            "client_t.reliableSequence",
        ),
        row(
            f!(SV_EXECUTE_CLIENT_MESSAGE),
            callee(access("DWORD", layout::CLIENT_RELIABLE_ACKNOWLEDGE)),
            "client_t.reliableAcknowledge",
        ),
        row(
            f!(DEMO_ADD_XANIM),
            rip(addr::DEMO_XANIM_COUNT, 0),
            "the XAnim count",
        ),
        row(
            f!(DEMO_ADD_XANIM),
            rip(addr::DEMO_XANIM_COUNT, 4),
            "the XAnim records right after the count",
        ),
        row(
            MEMBER_BY_XUID,
            via("lea", "rcx", lobby::MEMBERS),
            "the member array offset",
        ),
        row(
            MEMBER_BY_XUID,
            via("QWORD", "rcx", 0),
            "a member slot's XUID in its first word",
        ),
        row(
            MEMBER_BY_XUID,
            imm("cmp", lobby::MEMBER_SLOTS as u64),
            "the member slot count",
        ),
        row(
            MEMBER_BY_XUID,
            imm("shl", stride_shift),
            "the member slot stride (shift)",
        ),
        row(
            MEMBER_BY_XUID,
            LeaTimes(3),
            "the member slot stride (scale)",
        ),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            via("lea", "r8", lobby::MEMBERS),
            "the member array offset in the slot accessor",
        ),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            imm("shl", stride_shift),
            "the member slot stride (shift) in the slot accessor",
        ),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            LeaTimes(3),
            "the member slot stride (scale) in the slot accessor",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via("QWORD", "rdi", lobby::MEMBER_PTR)),
            "the member record pointer in a slot",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via("DWORD", "rsi", lobby::LOBBY_TYPE)),
            "the session's lobby type selecting the view",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via("BYTE", "rax", 0)),
            "the view's in-lobby byte",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via("DWORD", "rax", lobby::VIEW_NETADR)),
            "the view's netadr start",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via(
                "DWORD",
                "rax",
                lobby::VIEW_NETADR + layout::netadr::SIZE - 4,
            )),
            "the view's netadr end",
        ),
        row(
            MEMBER_VIEW,
            via("lea", "rdi", view_first),
            "the view of lobby type 0",
        ),
        row(MEMBER_VIEW, imm("shl", view_shift), "the view stride"),
        row(
            MEMBER_VIEW,
            imm("cmp", 1),
            "the highest lobby type that has a view",
        ),
        row(
            SESSION_HOST_ADR,
            via("XMMWORD", "rbx", lobby::HOST_ADR),
            "a netadr-sized read at the session's host address",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            rip(addr::ACTIVE_CLIENT_POOL, 0),
            "the member record pool",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            rip(addr::ACTIVE_CLIENT_POOL, layout::active_client::XUID as u32),
            "the XUID of the pool's first record",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("add", layout::active_client::STRIDE as u64),
            "the member record size (walk)",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("imul", layout::active_client::STRIDE as u64),
            "the member record size (index)",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("cmp", layout::active_client::PER_CONTROLLER as u64),
            "the records per controller",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm(
                "imul",
                (layout::active_client::STRIDE * layout::active_client::PER_CONTROLLER) as u64,
            ),
            "the controller block size",
        ),
        row(
            ACTIVE_CLIENT_XUID,
            via("QWORD", "rdi", layout::active_client::XUID),
            "the member record's XUID",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            rip(addr::S_PLAYER_DATA_PTR, 0),
            "the player data table",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            rip(
                addr::S_PLAYER_DATA_PTR,
                (player::CONTROLLERS * player::SLOT_STRIDE) as u32,
            ),
            "the end of the player data table (controller count)",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            imm("add", player::SLOT_STRIDE as u64),
            "the player data slot stride",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            via("QWORD", "rdx", player::XUID),
            "the XUID in a player data slot",
        ),
        row(
            f!(CMD_MENU_RESPONSE_CACHED_F),
            rip(addr::SV_SERVER_ID, 0),
            "the server id global",
        ),
    ];
    rows_hold(l, &img, &rows, "layout");
    let controls = [
        off(MEMBER_BY_XUID, via("lea", "rcx", lobby::MEMBERS + 1)),
        off(MEMBER_BY_XUID, imm("cmp", lobby::MEMBER_SLOTS as u64 + 1)),
        off(MEMBER_BY_XUID, imm("shl", stride_shift + 1)),
        off(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(via("DWORD", "rax", lobby::VIEW_NETADR + 1)),
        ),
        off(MEMBER_VIEW, via("lea", "rdi", view_first + 1)),
        off(
            ACTIVE_CLIENT_LOOKUP,
            imm("imul", layout::active_client::STRIDE as u64 + 1),
        ),
        off(
            ACTIVE_CLIENT_XUID,
            via("QWORD", "rdi", layout::active_client::XUID + 1),
        ),
        off(
            PLAYER_SLOT_OF_XUID,
            imm("add", player::SLOT_STRIDE as u64 + 1),
        ),
    ];
    controls_miss(l, &img, &controls);
}

#[test]
fn enforced_size_limits_match_the_game_caps() {
    image_or_skip!(l, img);
    let wire = |payload: usize| as_u64(payload + DG_WIRE_OVERHEAD);
    let rows = [
        row(
            f!(NET_SEND_PACKET),
            via("lea", "rsp", 0x580),
            "the datagram buffer end",
        ),
        row(
            f!(NET_SEND_PACKET),
            via("lea", "rsp", 0x580 - game_data::caps::DG_SEND_BUF),
            "the datagram buffer size",
        ),
        row(
            f!(NET_SEND_PACKET),
            via("lea", "rbp", 2),
            "the datagram checksum bytes",
        ),
        row(
            f!(NET_SEND_PACKET),
            imm("mov", wire(game_data::caps::DG_LIMIT_IP)),
            "the IP datagram cap",
        ),
        row(
            f!(NET_SEND_PACKET),
            callee(imm("cmp", wire(game_data::caps::DG_LIMIT_DW))),
            "the Demonware datagram cap",
        ),
        row(
            LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
            imm("mov", as_u64(game_data::caps::LOBBY_TRANSPORT_CAP)),
            "the lobby message buffer",
        ),
        row(
            f!(P2P_SEND_INSTANT),
            imm("mov", as_u64(game_data::caps::IM_P2P_CAP)),
            "the P2P instant-message cap",
        ),
        row(
            f!(NET_FRAGMENT_SEND),
            imm("cmp", as_u64(game_data::caps::FRAG_CAP_STOCK)),
            "the fragmented-message cap",
        ),
        row(
            f!(NET_FRAGMENT_SEND),
            imm("mov", as_u64(game_data::caps::FRAG_STOCK)),
            "the stock fragment size on send",
        ),
        row(
            f!(NET_FRAGMENT_ASSEMBLE),
            imm("imul", as_u64(game_data::caps::FRAG_STOCK)),
            "the stock fragment size on reassembly",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            imm("cmp", as_u64(game_data::caps::GS_P2P_BUF)),
            "the game server's P2P read buffer",
        ),
        row(
            f!(PARAGON_ICON_LOOKUP),
            imm("imul", as_u64(game_data::caps::PARAGON_ICON_RECORD)),
            "the paragon icon record size",
        ),
        row(
            f!(CMD_MENU_RESPONSE_F),
            imm("cmp", u64::from(game_data::caps::MAX_MENU_INDEX)),
            "the menu index bound",
        ),
        row(
            f!(CG_LOCALIZE_MESSAGE_FORMATTER),
            imm("cmp", as_u64(game_data::caps::LOCALIZE_DEST_CAP)),
            "the formatter's pre-expansion gate",
        ),
    ];
    rows_hold(l, &img, &rows, "limit");
    let controls = [
        off(
            f!(NET_SEND_PACKET),
            via("lea", "rsp", 0x580 - game_data::caps::DG_SEND_BUF - 1),
        ),
        off(
            f!(NET_SEND_PACKET),
            imm("mov", wire(game_data::caps::DG_LIMIT_IP + 1)),
        ),
        off(
            f!(NET_SEND_PACKET),
            callee(imm("cmp", wire(game_data::caps::DG_LIMIT_DW + 1))),
        ),
        off(
            LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
            imm("mov", as_u64(game_data::caps::LOBBY_TRANSPORT_CAP + 1)),
        ),
    ];
    controls_miss(l, &img, &controls);
}

fn script_records(
    img: &Image,
    stride: usize,
    len_at: usize,
    buffer_at: usize,
) -> Option<Vec<(u64, u32)>> {
    use layout::{gsc, xasset};
    let le = |b: &[u8], at: usize, n: usize| {
        b.get(at..at + n)
            .map(|v| v.iter().rev().fold(0u64, |a, &x| a << 8 | u64::from(x)))
    };
    let entry_at = addr::XASSET_POOLS.0 + (xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE) as u32;
    let entry = img.raw(entry_at, xasset::ENTRY_READ_LEN)?;
    let array = le(entry, xasset::POOL_PTR, 8)?;
    if le(entry, xasset::ITEM_SIZE, 4)? != stride as u64 {
        return None;
    }
    let count = le(entry, xasset::ITEM_COUNT, 4)?;
    if count == 0 || count > u64::from(xasset::MAX_ITEMS) {
        return None;
    }
    let array = u32::try_from(array.checked_sub(img.image_base())?).ok()?;
    let recs = img.raw(array, usize::try_from(count).ok()? * stride)?;
    let mut live = Vec::new();
    for r in recs.chunks_exact(stride) {
        let buffer = le(r, buffer_at, 8)?;
        if buffer == 0 {
            continue;
        }
        let len = u32::try_from(le(r, len_at, 4)?).ok()?;
        if len < gsc::MIN_SIZE {
            return None;
        }
        live.push((buffer, len));
    }
    live.sort_unstable();
    let apart = live
        .windows(2)
        .all(|w| w[0].0 + u64::from(w[0].1) <= w[1].0);
    (!live.is_empty() && apart).then_some(live)
}

#[test]
fn the_script_pool_matches_the_xasset_layout() {
    use layout::xasset::script_parse_tree::{BUFFER, LEN, SIZE};
    image_or_skip!(img);
    assert!(
        script_records(&img, SIZE, LEN, BUFFER).is_some(),
        "the script pool does not read as SIZE-byte records with LEN and BUFFER"
    );
    for (stride, len_at, buffer_at) in [
        (SIZE + 8, LEN, BUFFER),
        (SIZE, LEN + 4, BUFFER),
        (SIZE, LEN, BUFFER - 8),
    ] {
        assert!(
            script_records(&img, stride, len_at, buffer_at).is_none(),
            "control ({stride:#x}, {len_at:#x}, {buffer_at:#x}) read as a pool"
        );
    }
}
