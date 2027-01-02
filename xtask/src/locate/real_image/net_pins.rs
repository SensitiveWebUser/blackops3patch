// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::offset_of;
use std::collections::HashMap;

use game_data::addr::{self, Rva};
use game_data::anchors::{
    AGREEMENT_RESPONSE_READER, CL_INPUT_SENDER, CL_SYSTEM_INFO_CHANGED, CONFIG_SAVE,
    CONFIGSTRING_MODIFIED, DATAMASK_STATE_GETTER, DVAR_CAN_CHANGE, DVAR_INFO_STRING,
    DVAR_SET_VARIANT, GAMESTATE_READER, HOST_HEARTBEAT_READER, JOIN_PARTY_READER, LOBBY_DISPATCH,
    LOBBY_EVENT_HANDLER_CTOR, LOBBY_IM_DELIVERY, LOBBY_LAST_SLOT_CALLER, LOBBY_OOB_MESSAGE,
    LOBBY_PUMPS, LOBBY_SENDERS, LOBBY_STATE_GAME_READER, LOBBY_STATE_READER, MSG_INIT,
    MSG_SHORT_READER, MSG_SHORT_WRITER, PRELOAD_READERS, RELIABLE_DATA_READER,
    SV_ASSEMBLED_MESSAGE, SV_CONFIGSTRING_BUILDER, SV_CONNECTIONLESS, SV_DATAGRAM, SV_MESSAGE_PUMP,
    SV_SNAPSHOT_SENDER,
};
use game_data::caps;
use game_data::layout::{self, Field, FieldKind, lobby_state as ls};
use game_data::netproto::{self, datamask, dvar_flags, lobby_mode, msg_type, session_mode};

use super::matcher::tests::insns as insns_of;
use super::matcher::{
    Insn, Shows, access, call_from, call_setup, call_target, calls_to, direct_target, hex, imm,
    jmp_target, last_fixed, last_imm, last_put, last_stored, lea_rva, low_reg, negative_imm, off,
    operands, rip, rip_target, row, sets, slot_of, stack_argument, traced_from, via,
};
use super::message_layouts::{KEYED_KINDS, packager_of};
use super::{
    Image, Loaded, callers, controls_miss, function_insns, insns, is_handed, none_off, rows_hold,
};

const LOBBY_EVENT_HANDLER_CLASS: &[u8] = b".?AVdwLobbyEventHandler@@";
const THUNK_LEN: usize = 8;

fn u(v: i32) -> u64 {
    u64::try_from(v).expect("a non-negative game value")
}

#[test]
fn net_bounds_and_flags_match_the_game() {
    image_or_skip!(l, img);
    let cs = u(caps::CONFIGSTRINGS);
    let cs_buf = caps::CONFIGSTRING_BUFFER_LEN as u64;
    let session = u64::try_from(netproto::lobby_type::SESSION_MAX).expect("non-negative");
    let preload = u(netproto::configstring::PRELOAD);
    let bit = |b: u32| u64::from(b.trailing_zeros());
    let mut rows = vec![
        row(
            GAMESTATE_READER,
            imm("cmp", cs),
            "the configstring count (gamestate loop)",
        ),
        row(
            CONFIGSTRING_MODIFIED,
            imm("cmp", cs - 1),
            "the last configstring index",
        ),
        row(
            f!(CL_STORE_CONFIG_STRING),
            imm("cmp", cs_buf),
            "the configstring string buffer",
        ),
        row(
            f!(LOBBY_SESSION_GET_SESSION),
            imm("cmp", session),
            "the last lobby type with a session",
        ),
        row(
            f!(CL_SWITCH_STATE_IDLE_UPDATE),
            imm("mov", preload),
            "the preload configstring",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("test", u64::from(datamask::DISCONNECT_BIT)),
            "the disconnect bit",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("test", u64::from(datamask::LEADER_ACTIVITY_BIT)),
            "the leader-activity bit",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("bt", bit(datamask::PLATFORM_SESSION_BIT)),
            "the platform-session bit",
        ),
        row(
            RELIABLE_DATA_READER,
            Shows::Access {
                width: "DWORD",
                disp: layout::lobby_msg_fields::reliable_data::DATAMASK,
                imm: Some(u64::from(datamask::BIT_9)),
            },
            "the datamask bit that gates a section",
        ),
        row(
            DATAMASK_STATE_GETTER,
            rip(addr::DATAMASK_STATE, 0),
            "the datamask state global",
        ),
        row(
            DATAMASK_STATE_GETTER,
            imm("shl", u64::from(datamask::STATE_SHIFT)),
            "the state nibble",
        ),
        row(
            DATAMASK_STATE_GETTER,
            imm("sar", u64::from(datamask::STATE_SHIFT)),
            "the state's sign",
        ),
        row(
            DVAR_CAN_CHANGE,
            via("DWORD", "rdi", layout::dvar::FLAGS),
            "the dvar flags offset",
        ),
        row(
            DVAR_CAN_CHANGE,
            imm("test", u64::from(dvar_flags::ROM)),
            "the read-only flag",
        ),
        row(
            DVAR_CAN_CHANGE,
            imm("bt", bit(dvar_flags::CHEAT)),
            "the cheat flag",
        ),
        row(
            DVAR_SET_VARIANT,
            Shows::Access {
                width: "BYTE",
                disp: layout::dvar::FLAGS,
                imm: Some(u64::from(dvar_flags::LATCH)),
            },
            "the latched flag",
        ),
        row(
            f!(P2P_SEND_INSTANT),
            via("lea", "r9", netproto::instant::HDR),
            "the instant-message header the sender adds to the size",
        ),
    ];
    rows.extend(PRELOAD_READERS.map(|r| row(r, imm("mov", preload), "the preload configstring")));
    rows_hold(l, &img, &rows, "net bound");
    let mut controls = vec![
        off(GAMESTATE_READER, imm("cmp", cs + 1)),
        off(GAMESTATE_READER, imm("cmp", cs - 1)),
        off(CONFIGSTRING_MODIFIED, imm("cmp", cs + 1)),
        off(f!(CL_STORE_CONFIG_STRING), imm("cmp", cs_buf + 1)),
        off(f!(LOBBY_SESSION_GET_SESSION), imm("cmp", session + 1)),
        off(f!(CL_SWITCH_STATE_IDLE_UPDATE), imm("mov", preload + 1)),
        off(f!(CL_SWITCH_STATE_IDLE_UPDATE), imm("mov", preload - 1)),
        off(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("test", u64::from(datamask::LEADER_ACTIVITY_BIT << 1)),
        ),
        off(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("bt", bit(datamask::PLATFORM_SESSION_BIT) + 1),
        ),
        off(
            DATAMASK_STATE_GETTER,
            imm("shl", u64::from(datamask::STATE_SHIFT) - 1),
        ),
        off(
            DVAR_CAN_CHANGE,
            imm("test", u64::from(dvar_flags::ROM << 1)),
        ),
        off(DVAR_CAN_CHANGE, imm("bt", bit(dvar_flags::CHEAT) + 1)),
        off(
            RELIABLE_DATA_READER,
            Shows::Access {
                width: "DWORD",
                disp: layout::lobby_msg_fields::reliable_data::DATAMASK + 4,
                imm: Some(u64::from(datamask::BIT_9)),
            },
        ),
        off(
            DVAR_SET_VARIANT,
            Shows::Access {
                width: "BYTE",
                disp: layout::dvar::FLAGS,
                imm: Some(u64::from(dvar_flags::LATCH >> 1)),
            },
        ),
        off(
            f!(P2P_SEND_INSTANT),
            via("lea", "r9", netproto::instant::HDR + 1),
        ),
    ];
    controls.extend(PRELOAD_READERS.map(|r| off(r, imm("mov", preload + 1))));
    controls_miss(l, &img, &controls);
    let list = function_insns(l, &img, DVAR_CAN_CHANGE.1.0).expect("dvar check");
    let sign_test = list
        .windows(2)
        .any(|w| w[0].text == "test\tal,al" && w[1].mnemonic() == "jns");
    assert!(
        sign_test,
        "no `test al,al; jns` for the write-protected flag"
    );
    const { assert!(dvar_flags::INIT == 1 << 7) };
    const { assert!(caps::RELIABLE_COMMANDS.cast_unsigned().is_power_of_two()) };
    assert!(reliable_window(l, &img, caps::RELIABLE_COMMANDS));
    assert!(!reliable_window(l, &img, caps::RELIABLE_COMMANDS * 2));
    assert!(!reliable_window(l, &img, caps::RELIABLE_COMMANDS / 2));
}

const SYSTEM_INFO_INDEX: u64 = 1;

#[test]
fn server_dvar_routes_and_the_saved_table_match_the_game() {
    use layout::config_dvars;
    image_or_skip!(l, img);
    let base = img.image_base();
    let insns = |r: Rva| function_insns(l, &img, r.0).expect("a function");

    let client = insns(CL_SYSTEM_INFO_CHANGED.1);
    let sets_at = calls_to(&client, addr::DVAR_SET_FROM_STRING_BY_NAME, base);
    assert_eq!(sets_at.len(), 1, "one setter call on the system-info route");
    let set = sets_at[0];
    assert_eq!(client[set + 1].rva, addr::CL_SYSTEM_INFO_SET_RETURN.0);
    let read = calls_to(&client, addr::CL_GET_CONFIG_STRING, base);
    assert_eq!(read.len(), 1);
    assert!(read[0] < set && sets(call_setup(&client, read[0]), "ecx", SYSTEM_INFO_INDEX));

    let server = insns(SV_CONFIGSTRING_BUILDER.1);
    let built = calls_to(&server, DVAR_INFO_STRING.1, base);
    assert_eq!(built.len(), 1);
    let add = u64::from(dvar_flags::SYSTEMINFO) - SYSTEM_INFO_INDEX;
    let by_index = |add: u64| {
        let setup = &server[built[0].saturating_sub(3)..built[0]];
        setup[0].text == format!("cmp\trdi,{SYSTEM_INFO_INDEX:#x}")
            && setup[1].mnemonic() == "jne"
            && setup[2].text == format!("lea\tecx,[rdi+{add:#x}]")
    };
    assert!(by_index(add), "the system-info flag");
    assert!(!by_index(add + 1), "a control flag matched");

    let save = insns(CONFIG_SAVE.1);
    let loads = |t: Rva| {
        save.iter()
            .any(|i| i.mnemonic() == "lea" && rip_target(i) == Some(base + u64::from(t.0)))
    };
    assert!(loads(addr::CONFIG_DVAR_TABLE));
    assert!(!loads(Rva(addr::CONFIG_DVAR_TABLE.0 + 8)));
    let file = img.cstr_copies(b"config.ini");
    assert!(file.iter().any(|&f| loads(Rva(f))), "the config file name");
    let looks_up = save.iter().filter_map(|i| call_target(i, base)).any(|t| {
        function_insns(l, &img, t).is_ok_and(|c| {
            c.first()
                .is_some_and(|i| jmp_target(i, base) == Some(addr::DVAR_FIND_VAR.0))
        })
    });
    assert!(looks_up, "the save looks dvars up by hash");
    let (stride, count) = (config_dvars::STRIDE as u64, config_dvars::COUNT as u64);
    rows_hold(
        l,
        &img,
        &[
            row(
                CONFIG_SAVE,
                imm("add", stride),
                "the saved table's row size",
            ),
            row(
                CONFIG_SAVE,
                imm("cmp", count),
                "the saved table's row count",
            ),
        ],
        "saved-dvar",
    );
    controls_miss(
        l,
        &img,
        &[
            off(CONFIG_SAVE, imm("add", stride + 8)),
            off(CONFIG_SAVE, imm("cmp", count + 1)),
            off(CONFIG_SAVE, imm("cmp", count - 1)),
        ],
    );
}

fn reliable_window(l: &Loaded, img: &Image, window: i32) -> bool {
    let base = img.image_base();
    let ack = format!("+{:#x}]", layout::CLIENT_RELIABLE_ACKNOWLEDGE);
    let (cmp, mask) = (
        format!("cmp\teax,{:#x}", window),
        format!(",{:#x}", window - 1),
    );
    let outer = function_insns(l, img, addr::SV_EXECUTE_CLIENT_MESSAGE.0).expect("routine");
    outer
        .iter()
        .filter_map(|i| call_target(i, base))
        .filter_map(|c| function_insns(l, img, c).ok())
        .any(|list| {
            let compared = list
                .windows(2)
                .any(|w| w[0].mnemonic() == "sub" && w[0].text.ends_with(&ack) && w[1].text == cmp);
            let masked = list.windows(4).any(|w| {
                w[0].text.ends_with(&ack)
                    && w[1..]
                        .iter()
                        .any(|i| i.mnemonic() == "and" && i.text.ends_with(&mask))
            });
            compared && masked
        })
}

/// Where the game's read-only data holds `s` as a whole string.
pub(super) fn game_strings(img: &Image, s: &[u8]) -> Vec<u32> {
    let mut at = img.cstr_copies(s);
    at.retain(|r| r.checked_sub(1).and_then(|before| img.raw(before, 1)) == Some(&[0]));
    at
}

/// The function that the pointer at `slot` holds.
fn code_at(img: &Image, slot: u32) -> Option<u32> {
    img.ptr_at(slot)
        .filter(|&r| img.section_at(r).is_some_and(|(_, exec)| exec))
}

/// The handler of each message type in the one table that lists `anchor`.
pub(super) fn handler_table(img: &Image, anchor: Rva) -> HashMap<i64, u32> {
    let entry = |at: u32| -> Option<(i64, u32)> {
        let t = i64::from_le_bytes(img.raw(at, 8)?.try_into().ok()?);
        (0..0x100).contains(&t).then_some(())?;
        Some((t, code_at(img, at.checked_add(8)?)?))
    };
    let back = |at: u32, n: u32| at.checked_sub(n).filter(|&to| entry(to).is_some());
    let slots = img.qword_slots(img.image_base() + u64::from(anchor.0));
    let hits: Vec<u32> = slots.into_iter().filter_map(|s| back(s, 8)).collect();
    let [mut first] = hits[..] else {
        panic!("{:#x} is in {} handler tables", anchor.0, hits.len());
    };
    while let Some(before) = back(first, 16) {
        first = before;
    }
    let mut out = HashMap::new();
    for (t, h) in (first..).step_by(16).map_while(entry) {
        let twice = out.insert(t, h).is_some();
        assert!(!twice, "type {t:#x} twice in the table at {first:#x}");
    }
    out
}

fn calls(l: &Loaded, img: &Image, func: u32, target: Rva) -> bool {
    let base = img.image_base();
    function_insns(l, img, func).is_ok_and(|list| !calls_to(&list, target, base).is_empty())
}

#[test]
fn lobby_handler_tables_dispatch_the_pinned_types() {
    image_or_skip!(l, img);
    let from_host = handler_table(&img, addr::LOBBY_HOST_DISCONNECT_HANDLER);
    let from_client = handler_table(&img, addr::LOBBY_CLIENT_RELIABLE_HANDLER);
    let reader = |table: &HashMap<i64, u32>, t: i32, r: (&str, Rva)| {
        table
            .get(&i64::from(t))
            .is_some_and(|&h| calls(l, &img, h, r.1))
    };
    let pinned = [
        (&from_host, msg_type::LOBBY_STATE, LOBBY_STATE_READER),
        (
            &from_host,
            msg_type::LOBBY_STATE_GAME,
            LOBBY_STATE_GAME_READER,
        ),
        (&from_host, msg_type::HOST_HEARTBEAT, HOST_HEARTBEAT_READER),
        (&from_client, msg_type::JOIN_PARTY, JOIN_PARTY_READER),
    ];
    for (table, t, r) in pinned {
        assert!(
            reader(table, t, r),
            "type {t:#x} is not read by the {}",
            r.0
        );
        assert!(
            !reader(table, t + 1, r),
            "control: type {:#x} reads the {}",
            t + 1,
            r.0
        );
    }
    assert_eq!(
        from_client.get(&i64::from(msg_type::RELIABLE_DATA)),
        Some(&addr::LOBBY_CLIENT_RELIABLE_HANDLER.0)
    );
    assert_ne!(
        from_client.get(&i64::from(msg_type::RELIABLE_DATA + 1)),
        Some(&addr::LOBBY_CLIENT_RELIABLE_HANDLER.0)
    );
    let agreement = addr::LOBBY_AGREEMENT_RESPONSE_HANDLER.0;
    assert_eq!(
        from_client.get(&i64::from(msg_type::AGREEMENT_RESPONSE)),
        Some(&agreement)
    );
    let through = |h: u32| {
        function_insns(l, &img, h).is_ok_and(|list| {
            list.iter()
                .filter_map(|i| call_target(i, img.image_base()))
                .any(|c| calls(l, &img, c, AGREEMENT_RESPONSE_READER.1))
        })
    };
    assert!(through(agreement));
    assert!(!through(addr::LOBBY_CLIENT_DISCONNECT_HANDLER.0));
    let from_peer = handler_table(&img, addr::LOBBY_MIGRATE_TEST_HANDLER);
    assert_eq!(
        from_peer.get(&i64::from(msg_type::MIGRATE_TEST)),
        Some(&addr::LOBBY_MIGRATE_TEST_HANDLER.0)
    );
    assert_eq!(
        from_peer.get(&i64::from(msg_type::MIGRATE_START)),
        Some(&addr::LOBBY_MIGRATE_START_HANDLER.0)
    );
    for t in [msg_type::MIGRATE_TEST, msg_type::MIGRATE_START] {
        assert!(!from_client.contains_key(&i64::from(t)));
    }
    for t in msg_type::UNINSPECTED {
        assert!(
            from_client.contains_key(&i64::from(t)),
            "type {t:#x} is not dispatched"
        );
    }
    let last = from_host
        .keys()
        .chain(from_client.keys())
        .copied()
        .max()
        .expect("types");
    assert!(last <= i64::from(msg_type::LAST));
    let type2 = *from_host
        .get(&i64::from(msg_type::LOBBY_STATE))
        .expect("type 2");
    assert_eq!(
        type2_trailer(l, &img, type2, lobby_mode::ARENA, ls::TYPE2_TRAILER),
        Ok(())
    );
    assert!(type2_trailer(l, &img, type2, lobby_mode::ARENA + 1, ls::TYPE2_TRAILER).is_err());
    let moved = [Field::int(c"plistid", ls::LOBBY_STATE_END + 4)];
    assert!(type2_trailer(l, &img, type2, lobby_mode::ARENA, &moved).is_err());
}

fn first_call_for_bit(list: &[Insn], bit: u32, base: u64) -> Option<u32> {
    let test = format!("test\tdil,{bit:#x}");
    let at = list.iter().position(|i| i.text == test)?;
    list.get(at..)?.iter().find_map(|i| call_target(i, base))
}

#[test]
fn a_reliable_disconnect_bit_reaches_the_hooked_removal() {
    image_or_skip!(l, img);
    let list = function_insns(l, &img, addr::LOBBY_CLIENT_RELIABLE_HANDLER.0).expect("handler");
    let base = img.image_base();
    let removal = Some(addr::LOBBY_HOST_REMOVE_MEMBER.0);
    assert_eq!(
        first_call_for_bit(&list, datamask::DISCONNECT_BIT, base),
        removal
    );
    let other = first_call_for_bit(&list, datamask::LEADER_ACTIVITY_BIT, base);
    assert!(other.is_some() && other != removal);
    let calls = calls_to(&list, addr::LOBBY_HOST_REMOVE_MEMBER, base);
    assert_eq!(calls.len(), 1, "one call site to recognise");
    assert_eq!(list[calls[0] + 1].rva, addr::LOBBY_RELIABLE_REMOVE_RETURN.0);
}

fn type2_trailer(
    l: &Loaded,
    img: &Image,
    func: u32,
    mode: i32,
    rows: &[Field],
) -> Result<(), String> {
    let base = img.image_base();
    let list = function_insns(l, img, func)?;
    let frame = list
        .iter()
        .find_map(|i| hex(i.text.strip_prefix("mov\teax,")?))
        .ok_or("no frame size")?;
    let call = call_from(&list, 0, LOBBY_STATE_READER.1, base).ok_or("the reader is not called")?;
    let s = traced_from(&list, call, "rcx", "rsp", base).ok_or("struct not on the stack")?;
    let s = usize::try_from(s).map_err(|e| e.to_string())?;
    let mode_cmp = Shows::Access {
        width: "DWORD",
        disp: s + ls::LOBBY_MODE,
        imm: Some(u64::try_from(mode).map_err(|e| e.to_string())?),
    };
    if !list[call..]
        .iter()
        .any(|i| super::matcher::shows(i, &mode_cmp, base))
    {
        return Err(format!("no lobbymode compare with {mode}"));
    }
    script(
        img,
        &list,
        call + 1,
        &[(rows, Place::Frame("rsp", s as i64 - frame))],
    )
}

/// The name the game's table gives each message type; `None` where it has none.
fn message_type_names<'a>(l: &Loaded, img: &'a Image) -> impl Fn(i32) -> Option<&'a [u8]> {
    let base = img.image_base();
    let list = function_insns(l, img, addr::LOBBY_TYPES_GET_MSG_TYPE_NAME.0).expect("getter");
    let table = lea_rva(&list, "rcx", base).expect("the getter's table");
    move |t| {
        let at = table.checked_add(u32::try_from(t).ok()?.checked_mul(8)?)?;
        img.c_str(img.ptr_at(at)?).filter(|name| !name.is_empty())
    }
}

#[test]
fn the_message_type_name_table_ends_at_the_last_type() {
    image_or_skip!(l, img);
    let name = message_type_names(l, &img);
    for t in 0..=msg_type::LAST {
        assert!(name(t).is_some(), "type {t:#x} has no name");
    }
    assert!(
        name(msg_type::LAST + 1).is_none(),
        "the table names a type past the last"
    );
}

#[test]
fn each_named_message_type_has_its_game_name() {
    image_or_skip!(l, img);
    let name = message_type_names(l, &img);
    let named = [
        (msg_type::INFO_REQUEST, "InfoRequest"),
        (msg_type::INFO_RESPONSE, "InfoResponse"),
        (msg_type::LOBBY_STATE, "StatePrivate"),
        (msg_type::LOBBY_STATE_GAME, "StateGame"),
        (msg_type::HOST_HEARTBEAT, "HostHeartbeat"),
        (msg_type::RELIABLE_DATA, "ClientReliableData"),
        (msg_type::JOIN_PARTY, "JoinLobby"),
        (msg_type::JOIN_MEMBER_INFO, "JoinMemberInfo"),
        (msg_type::MODIFIED_STATS, "ClientStatsModified"),
        (msg_type::SERVERLIST_INFO, "ServerlistInfo"),
        (msg_type::VOICE_PACKET, "VoicePacket"),
    ];
    for (t, want) in named {
        assert_eq!(name(t), Some(want.as_bytes()), "type {t:#x}");
        for off in [t - 1, t + 1] {
            assert_ne!(name(off), Some(want.as_bytes()), "control: type {off:#x}");
        }
    }
}

#[test]
fn lobby_listener_vtable_matches_the_copy() {
    use layout::lobby_vmt;
    image_or_skip!(l, img);
    let base = img.image_base();
    let ctor = function_insns(l, &img, LOBBY_EVENT_HANDLER_CTOR.1.0).expect("constructor");
    let vtable = lea_rva(&ctor, "rax", base).expect("the constructor's vtable");
    let code_in_slot = |i: usize| code_at(&img, vtable + u32::try_from(i * 8).expect("slot"));
    let td = img
        .ptr_at(vtable - 8)
        .and_then(|c| img.raw(c + 12, 4))
        .map(|b| u32::from_le_bytes(b.try_into().expect("4")))
        .expect("type descriptor");
    assert_eq!(img.c_str(td + 16), Some(LOBBY_EVENT_HANDLER_CLASS));
    let len = (0..).take_while(|&i| code_in_slot(i).is_some()).count();
    assert_eq!(len, lobby_vmt::COPY_LEN, "vtable entries");
    let tail_jumps_to_dispatch = |i: usize| {
        let Some(t) = code_in_slot(i) else {
            return false;
        };
        super::disasm(l, &img, t, 0x40)
            .iter()
            .take(THUNK_LEN)
            .any(|i| jmp_target(i, base) == Some(addr::DW_INSTANT_DISPATCH_MESSAGE.0))
    };
    let im = lobby_vmt::INSTANT_MESSAGE_SLOT;
    assert!(
        tail_jumps_to_dispatch(im),
        "slot {im} is not the instant-message route"
    );
    assert!(!tail_jumps_to_dispatch(im - 1) && !tail_jumps_to_dispatch(im + 1));
    let listener = |func, disp| {
        row(
            func,
            access("QWORD", disp),
            "the listener's offset in the lobby object",
        )
    };
    let vcall = |func, slot: usize| {
        row(
            func,
            Shows::VCall(slot * 8),
            "a listener slot the game calls",
        )
    };
    let obj = lobby_vmt::OBJECT_FROM_DW_LOBBY;
    rows_hold(
        l,
        &img,
        &[
            listener(LOBBY_IM_DELIVERY, obj),
            vcall(LOBBY_IM_DELIVERY, im),
            listener(LOBBY_LAST_SLOT_CALLER, obj),
            vcall(LOBBY_LAST_SLOT_CALLER, lobby_vmt::COPY_LEN - 1),
        ],
        "lobby listener",
    );
    controls_miss(
        l,
        &img,
        &[
            listener(LOBBY_IM_DELIVERY, obj + 8),
            vcall(LOBBY_IM_DELIVERY, im + 1),
            vcall(LOBBY_LAST_SLOT_CALLER, lobby_vmt::COPY_LEN),
        ],
    );
}

#[test]
fn the_mode_name_getter_names_campaign_cp() {
    const CAMPAIGN_ID: i32 = 2;
    image_or_skip!(l, img);
    let base = img.image_base();
    let list = function_insns(l, &img, addr::COM_SESSION_MODE_GET_MODE_NAME.0).expect("getter");
    let cases = mode_cases(&list, "ecx", base);
    let name = |mode: i32| {
        let at = cases.iter().find(|c| c.0 == i64::from(mode))?.1;
        let want = session_mode::CAMPAIGN.to_bytes_with_nul();
        let named = lea_rva(list.get(at..=at)?, "rax", base)?;
        img.raw(named, want.len()).map(|b| b == want)
    };
    assert_eq!(name(CAMPAIGN_ID), Some(true));
    for other in (0..=2).filter(|&m| m != CAMPAIGN_ID) {
        assert_eq!(name(other), Some(false), "mode {other} also named campaign");
    }
}

fn mode_cases(list: &[Insn], reg: &str, base: u64) -> Vec<(i64, usize)> {
    let test = format!("test\t{reg},{reg}");
    let dec = format!("dec\t{reg}");
    let Some(start) = list.iter().position(|i| i.text == test) else {
        return Vec::new();
    };
    let at = |rva: u32| list.iter().position(|i| i.rva == rva);
    let target = |i: &Insn| at(direct_target(i, i.mnemonic(), base)?);
    let mut out = Vec::new();
    let mut v = 0i64;
    let mut i = start + 1;
    while let Some(insn) = list.get(i) {
        match insn.mnemonic() {
            "je" => out.extend(target(insn).map(|t| (v, t))),
            "jne" => {
                out.push((v, i + 1));
                break;
            }
            _ if insn.text == dec => v += 1,
            _ => break,
        }
        i += 1;
    }
    out
}

pub(super) struct Call {
    pub(super) at: usize,
    pub(super) pkg: u32,
}

pub(super) fn package_calls(list: &[Insn], base: u64) -> Vec<Call> {
    let mut pkgs: Vec<u32> = KEYED_KINDS
        .into_iter()
        .filter_map(packager_of)
        .map(|p| p.0.0)
        .collect();
    pkgs.push(addr::MSG_MUTABLE_CLIENT_INFO_PACKAGE.0);
    list.iter()
        .enumerate()
        .filter_map(|(at, i)| {
            let pkg = call_target(i, base)?;
            pkgs.contains(&pkg).then_some(Call { at, pkg })
        })
        .collect()
}

type Steps<'a> = &'a [(&'a [Field], Place)];

#[derive(Clone, Copy)]
pub(super) enum Place {
    Root(&'static str, i64),
    Slot(usize),
    Frame(&'static str, i64),
}

/// Whether the call `c` packages the field `f` with its kind, key and size, at its place.
pub(super) fn row_at(
    img: &Image,
    list: &[Insn],
    c: &Call,
    f: &Field,
    place: Place,
) -> Result<(), String> {
    let base = img.image_base();
    let shown = String::from_utf8_lossy(f.key.to_bytes()).into_owned();
    let (pkg, size, reg) = match f.kind {
        FieldKind::MutableClientInfo => (addr::MSG_MUTABLE_CLIENT_INFO_PACKAGE.0, None, "rcx"),
        k => {
            let (p, n) = packager_of(k).expect("a keyed kind");
            (p.0, n, "r8")
        }
    };
    if c.pkg != pkg {
        return Err(format!("`{shown}`: another packager"));
    }
    let setup = call_setup(list, c.at);
    if f.kind != FieldKind::MutableClientInfo && !is_handed(img, setup, f.key.to_bytes()) {
        return Err(format!("`{shown}`: another key"));
    }
    if let Some(n) = size
        && !sets(setup, "r9d", u64::from(n.unsigned_abs()))
    {
        return Err(format!("`{shown}`: not {n} bytes"));
    }
    let want = i64::try_from(f.off).expect("offset");
    match place {
        Place::Root(root, at) => {
            let got = traced_from(list, c.at, reg, root, base);
            (got == Some(at + want))
                .then_some(())
                .ok_or(format!("`{shown}` at {got:?}, not {:#x}", at + want))
        }
        Place::Slot(array) => match slot_of(list, c.at, reg, base) {
            Some((_, got)) if got == want || got == want + array as i64 => Ok(()),
            got => Err(format!("`{shown}` at {got:?}, not slot + {want:#x}")),
        },
        Place::Frame(frame, at) => match slot_of(list, c.at, reg, base) {
            Some((r, got)) if r == frame && got == at + want => Ok(()),
            got => Err(format!(
                "`{shown}` at {got:?}, not {frame} + {:#x}",
                at + want
            )),
        },
    }
}

fn run_at(
    img: &Image,
    list: &[Insn],
    calls: &[Call],
    from: usize,
    rows: &[Field],
    place: Place,
) -> Result<usize, String> {
    let mut slot_reg = None;
    for (k, f) in rows.iter().enumerate() {
        let c = calls.get(from + k).ok_or("past the last package call")?;
        row_at(img, list, c, f, place)?;
        if let Place::Slot(_) = place {
            let reg = if f.kind == FieldKind::MutableClientInfo {
                "rcx"
            } else {
                "r8"
            };
            let r = slot_of(list, c.at, reg, img.image_base()).map(|s| s.0);
            if *slot_reg.get_or_insert(r.clone()) != r {
                return Err("rows off different slot pointers".to_owned());
            }
        }
    }
    Ok(from + rows.len())
}

const FIND: usize = usize::MAX;

fn script(
    img: &Image,
    list: &[Insn],
    start: usize,
    steps: &[(&[Field], Place)],
) -> Result<(), String> {
    let base = img.image_base();
    let calls = package_calls(list, base);
    let mut from = if start == FIND {
        let (rows, place) = steps.first().ok_or("no steps")?;
        (0..calls.len())
            .find(|&s| run_at(img, list, &calls, s, rows, *place).is_ok())
            .ok_or("the first rows are packaged nowhere")?
    } else {
        calls
            .iter()
            .position(|c| c.at >= start)
            .ok_or("no package call after the start")?
    };
    for (rows, place) in steps {
        from = run_at(img, list, &calls, from, rows, *place)?;
    }
    Ok(())
}

pub(super) const GLOB_SIZE: &str = "QWORD PTR [rsp+0x20]";

fn settings_glob(img: &Image, list: &[Insn]) -> Result<usize, String> {
    let base = img.image_base();
    let cap = Some(i64::from(ls::SETTINGS_MAX));
    package_calls(list, base)
        .iter()
        .filter(|c| c.pkg == addr::LOBBY_MSG_RW_PACKAGE_GLOB.0)
        .find(|c| {
            last_stored(call_setup(list, c.at), GLOB_SIZE) == cap
                && traced_from(list, c.at, "r8", "rcx", base) == i64::try_from(ls::SETTINGS).ok()
        })
        .map(|c| c.at)
        .ok_or("no settings glob at its offset and cap".to_owned())
}

#[test]
fn per_slot_and_per_mode_rows_agree_with_the_readers() {
    use Place::{Root, Slot};
    use layout::{host_heartbeat as hb, join_party as jp};
    image_or_skip!(l, img);
    let root = Root("rcx", 0);
    let base = img.image_base();
    let load = |f: (&str, Rva)| function_insns(l, &img, f.1.0).expect("reader");
    let state = load(LOBBY_STATE_READER);
    let game = load(LOBBY_STATE_GAME_READER);
    let join = load(JOIN_PARTY_READER);
    let beat = load(HOST_HEARTBEAT_READER);
    let mut bad = Vec::new();
    let run = |name: &str, list: &[Insn], start: usize, steps: &[(&[Field], Place)]| {
        script(&img, list, start, steps)
            .err()
            .map(|why| format!("{name}: {why}"))
    };
    bad.extend(run(
        "lobby state",
        &state,
        0,
        &[
            (ls::HEADER, root),
            (ls::CLIENT, Slot(ls::CLIENTS)),
            (ls::MIGRATION, root),
            (ls::NOMINEE, Slot(ls::NOMINEES)),
        ],
    ));
    bad.extend(run(
        "join party",
        &join,
        FIND,
        &[(jp::MEMBER, Slot(jp::MEMBERS)), (jp::TRAILER, root)],
    ));
    bad.extend(run(
        "host heartbeat",
        &beat,
        0,
        &[(hb::HEADER, root), (hb::NOMINEE, Slot(hb::NOMINEES))],
    ));
    let main_mode = Shows::Access {
        width: "DWORD",
        disp: ls::MAIN_MODE,
        imm: Some(u(netproto::MAIN_MODE_CAMPAIGN)),
    };
    match game
        .iter()
        .position(|i| super::matcher::shows(i, &main_mode, base))
    {
        Some(at) => bad.extend(run("campaign", &game, at, &[(ls::CAMPAIGN, root)])),
        None => bad.push("no campaign main-mode compare".to_owned()),
    }
    let mode_load = format!("mov\tecx,DWORD PTR [rdi+{:#x}]", ls::LOBBY_MODE);
    let switch = game.iter().position(|i| i.text == mode_load);
    let cases = switch.map_or_else(Vec::new, |s| mode_cases(&game[s..], "ecx", base));
    let case = |m: i32| {
        cases
            .iter()
            .find(|c| c.0 == i64::from(m))
            .map(|c| c.1 + switch.unwrap_or(0))
    };
    let c18 = Slot(ls::CLIENTS18);
    let modes: [(i32, Steps); 4] = [
        (
            lobby_mode::LOBBY,
            &[
                (ls::CLIENT18_LOBBY, c18),
                (ls::PLIST, root),
                (ls::PLIST_NAV, root),
            ],
        ),
        (
            lobby_mode::CUSTOM,
            &[
                (ls::VOTE_COUNT_FIELD, root),
                (ls::VOTE, Slot(ls::VOTES)),
                (ls::CLIENT18_CUSTOM_HEAD, c18),
                (ls::CLIENT18_TAIL, c18),
                (ls::SETTINGS_SIZE_FIELD, root),
            ],
        ),
        (lobby_mode::THEATER, &[(ls::THEATER, root)]),
        (
            lobby_mode::ARENA,
            &[
                (ls::ARENA_HEAD, root),
                (ls::VOTE, Slot(ls::VOTES)),
                (ls::CLIENT18_ARENA_HEAD, c18),
                (ls::CLIENT18_TAIL, c18),
                (ls::PLIST, root),
            ],
        ),
    ];
    for (m, steps) in modes {
        match case(m) {
            Some(at) => bad.extend(run("lobby mode", &game, at, steps)),
            None => bad.push(format!("no case for lobby mode {m}")),
        }
    }
    assert_eq!(cases.len(), modes.len(), "lobby modes {cases:?}");
    let glob = settings_glob(&img, &game);
    match &glob {
        Ok(at) => bad.extend(run(
            "custom tail",
            &game,
            at + 1,
            &[(ls::CUSTOM_TAIL, root), (ls::PLIST, root)],
        )),
        Err(why) => bad.push(why.clone()),
    }
    none_off(&bad, "row sets");
    let moved = [Field::xuid(c"xuid", 8)];
    let nominees = Slot(hb::NOMINEES);
    assert!(script(&img, &beat, 0, &[(hb::HEADER, root), (&moved, nominees)]).is_err());
    let theater = case(lobby_mode::THEATER).expect("theater");
    assert!(script(&img, &game, theater, &[(ls::ARENA_HEAD, root)]).is_err());
    let shifted = Root("rcx", 4);
    let members = Slot(jp::MEMBERS);
    let steps = [(jp::MEMBER, members), (jp::TRAILER, shifted)];
    assert!(script(&img, &join, FIND, &steps).is_err());
    let after_glob = glob.expect("settings glob") + 1;
    let tail = |off: usize| {
        let mut rows = ls::CUSTOM_TAIL.to_vec();
        rows[off].off += 1;
        script(&img, &game, after_glob, &[(&rows, root)]).is_err()
    };
    assert!(
        (0..ls::CUSTOM_TAIL.len()).all(tail),
        "a moved custom-tail row matched"
    );
    let mut wider = ls::CUSTOM_TAIL.to_vec();
    for f in &mut wider {
        if let FieldKind::String { max } = &mut f.kind {
            *max += 1;
        }
    }
    assert!(script(&img, &game, after_glob, &[(&wider, root)]).is_err());
    assert!(script(&img, &game, after_glob, &[(ls::ARENA_HEAD, root)]).is_err());
}

fn from_functions(calls: &[(u32, usize)]) -> Vec<u32> {
    let mut of: Vec<u32> = calls.iter().map(|c| c.0).collect();
    of.dedup();
    of
}

#[test]
fn the_assembler_names_the_sender_of_every_lobby_message() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let dispatched = callers(l, &img, LOBBY_DISPATCH.1);
    let mut want: Vec<u32> = LOBBY_PUMPS.iter().map(|p| p.1.0).collect();
    want.push(LOBBY_OOB_MESSAGE.1.0);
    want.sort_unstable();
    let found: Vec<u32> = dispatched.iter().map(|c| c.0).collect();
    assert_eq!(found, want, "each pump once, and the out-of-band command");
    for (func, at) in dispatched {
        let list = function_insns(l, &img, func).expect("a caller");
        let setup = call_setup(&list, at);
        if func == LOBBY_OOB_MESSAGE.1.0 {
            assert!(last_put(setup, "r8").is_some_and(|(m, dst, src)| {
                (m, dst) == ("or", "r8") && negative_imm(src) == Some(1)
            }));
            continue;
        }
        let sender = stack_argument(setup, "r8");
        assert!(sender.is_some(), "{func:#x}");
        let assembled = calls_to(&list, addr::NET_FRAGMENT_ASSEMBLE, base);
        assert_eq!(assembled.len(), 2, "{func:#x}");
        for a in assembled {
            let setup = call_setup(&list, a);
            assert_eq!(stack_argument(setup, "r9"), sender, "{func:#x}");
            assert_ne!(stack_argument(setup, "r8"), sender, "control");
        }
    }
    let oob = from_functions(&callers(l, &img, LOBBY_OOB_MESSAGE.1));
    assert_eq!(oob, [addr::CL_CONNECTIONLESS_CMD.0]);
}

#[test]
fn both_lobby_message_readers_end_in_the_hooked_one() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let ends_in_it = |f: Rva| {
        function_insns(l, &img, f.0).is_ok_and(|list| {
            list.iter()
                .any(|i| jmp_target(i, base) == Some(addr::LOBBY_MSG_RW_PREP_READ_MSG.0))
        })
    };
    let dispatch = insns(l, &img, LOBBY_DISPATCH);
    let called = dispatch.iter().filter_map(|i| call_target(i, base));
    assert_eq!(called.filter(|&t| ends_in_it(Rva(t))).count(), 1);
    assert!(ends_in_it(addr::LOBBY_MSG_RW_PREP_READ_DATA));
    assert!(!ends_in_it(addr::LOBBY_MSG_HANDLE_IM), "control");
}

const LOBBY_PROTOCOL: i64 = 0x4864;

/// Whether what `list[at]` assembled is dispatched only when its first 16 bits are `protocol`.
fn demands_protocol(list: &[Insn], at: usize, protocol: i64, base: u64) -> bool {
    let call = |to: Rva| call_from(list, at, to, base);
    let (Some(read), Some(sent)) = (call(MSG_SHORT_READER.1), call(LOBBY_DISPATCH.1)) else {
        return false;
    };
    let compared = operands(&list[read + 1].text).is_some_and(|(m, got, want)| {
        (m, got) == ("cmp", "ax") && last_imm(&list[..read], &low_reg(want)) == Some(protocol)
    });
    let to = |k: usize, mnemonic: &str| {
        let target = direct_target(&list[k], mnemonic, base)?;
        list.iter().position(|i| i.rva == target)
    };
    let accepted = to(read + 2, "je").filter(|a| (read + 3..=sent).contains(a));
    compared
        && accepted.is_some_and(|a| {
            let block = a..=sent;
            let mut others = (0..list.len()).filter(|k| *k != read + 2 && !block.contains(k));
            let enters = |k: usize| to(k, list[k].mnemonic()).is_some_and(|t| block.contains(&t));
            list[a - 1].mnemonic() == "jmp" && !others.any(enters)
        })
}

/// Whether each message that `list` sends starts with the 16-bit `protocol`.
fn starts_with_protocol(list: &[Insn], protocol: i64, base: u64) -> bool {
    let data = i64::try_from(offset_of!(layout::MsgT, data)).expect("an offset");
    let slot = |at: usize, reg: &str| stack_argument(call_setup(list, at), reg);
    let mut from = 0;
    let mut sends = calls_to(list, addr::NET_FRAGMENT_SEND, base).into_iter();
    sends.all(|send| {
        let msg = slot(send, "r9").map(|(frame, at)| (frame, at - data));
        let uses = |at: &usize| {
            let to = call_target(&list[*at], base);
            to.is_some_and(|to| to != MSG_INIT.1.0) && slot(*at, "rcx") == msg
        };
        let first = (from..send).find(uses);
        from = send + 1;
        msg.is_some()
            && first.is_some_and(|at| {
                call_target(&list[at], base) == Some(MSG_SHORT_WRITER.1.0)
                    && last_fixed(call_setup(list, at), "edx") == Some(protocol)
            })
    })
}

#[test]
fn a_lobby_dispatch_is_reached_only_through_the_protocol_check() {
    let demands = |skip: &str| {
        let texts = [
            "mov    r15d,0x4864",
            skip,
            &format!("call   {:#x}", MSG_SHORT_READER.1.0),
            "cmp    ax,r15w",
            "je     0x16",
            "jmp    0x18",
            "xor    ebx,ebx",
            &format!("call   {:#x}", LOBBY_DISPATCH.1.0),
            "jne    0x11",
        ];
        demands_protocol(&insns_of(&texts), 1, LOBBY_PROTOCOL, 0)
    };
    assert!(demands("jne    0x18"));
    assert!(!demands("jne    0x16"));
    assert!(!demands("jne    0x17"));
}

#[test]
fn a_lobby_message_starts_with_what_is_written_first() {
    let send = |first: &str, second: &str| {
        let write = format!("call   {:#x}", MSG_SHORT_WRITER.1.0);
        let texts = [
            "lea    rcx,[rsp+0x60]",
            &format!("call   {:#x}", MSG_INIT.1.0),
            "lea    rcx,[rsp+0x60]",
            first,
            &write,
            "lea    rcx,[rsp+0x60]",
            second,
            &write,
            "mov    r9,QWORD PTR [rsp+0x68]",
            &format!("call   {:#x}", addr::NET_FRAGMENT_SEND.0),
        ];
        starts_with_protocol(&insns_of(&texts), LOBBY_PROTOCOL, 0)
    };
    assert!(send("mov    edx,0x4864", "mov    edx,0x1"));
    assert!(!send("mov    edx,0x1", "mov    edx,0x4864"));
    assert!(!send("mov    edx,esi", "mov    edx,0x4864"));
}

#[test]
fn only_player_input_uses_the_server_channel() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let channel = |(func, at): (u32, usize)| {
        let list = function_insns(l, &img, func).expect("a caller");
        last_fixed(call_setup(&list, at), "edx")
    };
    let sends = callers(l, &img, addr::NET_FRAGMENT_SEND);
    assert_eq!(sends.len(), 8);
    let senders = LOBBY_SENDERS.into_iter();
    let mut want: Vec<u32> = senders
        .chain([CL_INPUT_SENDER, SV_SNAPSHOT_SENDER])
        .map(|f| f.1.0)
        .collect();
    want.sort_unstable();
    assert_eq!(from_functions(&sends), want);
    let of = |f: (&str, Rva)| -> Vec<_> {
        let hits = sends.iter().filter(|c| c.0 == f.1.0);
        hits.map(|c| channel(*c)).collect()
    };
    assert_eq!(of(CL_INPUT_SENDER), [Some(1)]);
    assert_eq!(of(SV_SNAPSHOT_SENDER), [Some(0)]);
    for f in LOBBY_SENDERS {
        assert!(of(f).iter().all(Option::is_none), "the caller's channel");
        let list = insns(l, &img, f);
        let starts = |p| starts_with_protocol(&list, p, base);
        assert!(starts(LOBBY_PROTOCOL), "{:#x}", f.1.0);
        assert!(!starts(LOBBY_PROTOCOL + 1), "control");
    }

    let server = callers(l, &img, SV_ASSEMBLED_MESSAGE.1);
    assert_eq!(from_functions(&server), [SV_MESSAGE_PUMP.1.0]);
    let assembled = callers(l, &img, addr::NET_FRAGMENT_ASSEMBLE);
    let pumped = assembled.iter().filter(|c| c.0 == SV_MESSAGE_PUMP.1.0);
    assert_eq!(
        pumped.map(|c| channel(*c)).collect::<Vec<_>>(),
        [Some(1); 2]
    );
    let commands = from_functions(&callers(l, &img, SV_CONNECTIONLESS.1));
    assert_eq!(commands, [SV_DATAGRAM.1.0, SV_ASSEMBLED_MESSAGE.1.0]);

    for pump in LOBBY_PUMPS {
        let list = insns(l, &img, pump);
        let first = assembled
            .iter()
            .find(|c| c.0 == pump.1.0)
            .expect("a pump")
            .1;
        let demands = |at, p| demands_protocol(&list, at, p, base);
        assert!(demands(first, LOBBY_PROTOCOL), "{:#x}", pump.1.0);
        assert!(!demands(first, LOBBY_PROTOCOL + 1), "control");
        assert!(!demands(list.len() - 1, LOBBY_PROTOCOL), "control");
    }
}
