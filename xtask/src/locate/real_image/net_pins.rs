// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashMap;

use game_data::addr::{self, Rva};
use game_data::anchors::{
    AGREEMENT_RESPONSE_READER, CL_SYSTEM_INFO_CHANGED, CONFIG_SAVE, CONFIGSTRING_MODIFIED,
    DATAMASK_STATE_GETTER, DVAR_CAN_CHANGE, DVAR_INFO_STRING, DVAR_SET_VARIANT, GAMESTATE_READER,
    LOBBY_EVENT_HANDLER_CTOR, LOBBY_IM_DELIVERY, LOBBY_LAST_SLOT_CALLER, PRELOAD_READERS,
    SV_CONFIGSTRING_BUILDER,
};
use game_data::caps;
use game_data::layout::{self, Field, FieldKind, lobby_state as ls};
use game_data::netproto::{
    self, connectionless, datamask, dvar_flags, lobby_mode, msg_type, session_mode,
};

use super::matcher::{
    Expect, Insn, Shows, call_setup, call_target, jmp_target, operands, rip_target, sets,
    traced_from,
};
use super::{
    HOST_HEARTBEAT_READER, Image, JOIN_PARTY_READER, LOBBY_STATE_GAME_READER, LOBBY_STATE_READER,
    Loaded, RELIABLE_DATA_READER, check, function_insns, loaded, packager_of, skip,
};

const LOBBY_EVENT_HANDLER_CLASS: &[u8] = b".?AVdwLobbyEventHandler@@";
const THUNK_LEN: usize = 8;

fn rows_hold(l: &Loaded, img: &Image, rows: &[Expect], what: &str) {
    let bad = check(l, img, rows);
    assert!(
        bad.is_empty(),
        "{} {what} rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

fn controls_miss(l: &Loaded, img: &Image, controls: &[Expect]) {
    for c in controls {
        assert_eq!(
            check(l, img, core::slice::from_ref(c)).len(),
            1,
            "a control row matched {}",
            c.func.0
        );
    }
}

fn imm(
    func: (&'static str, Rva),
    mnemonic: &'static str,
    imm: u64,
    proves: &'static str,
) -> Expect {
    Expect {
        func,
        shows: Shows::Imm { mnemonic, imm },
        proves,
    }
}

fn off(func: (&'static str, Rva), mnemonic: &'static str, v: u64) -> Expect {
    imm(func, mnemonic, v, "off by one")
}

fn u(v: i32) -> u64 {
    u64::try_from(v).expect("a non-negative game value")
}

#[test]
fn net_bounds_and_flags_match_the_game() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let event_max = u64::from(caps::EVENT_STRING_COUNT - 1);
    let cs = u(caps::CONFIGSTRINGS);
    let cs_buf = caps::CONFIGSTRING_BUFFER_LEN as u64;
    let session = u64::try_from(netproto::lobby_type::SESSION_MAX).expect("non-negative");
    let preload = u(netproto::configstring::PRELOAD);
    let bit = |b: u32| u64::from(b.trailing_zeros());
    let mut rows = vec![
        imm(
            f!(CG_PARSE_LUI_NOTIFY),
            "cmp",
            event_max,
            "the event-string index bound",
        ),
        imm(
            GAMESTATE_READER,
            "cmp",
            cs,
            "the configstring count (gamestate loop)",
        ),
        imm(
            CONFIGSTRING_MODIFIED,
            "cmp",
            cs - 1,
            "the last configstring index",
        ),
        imm(
            f!(CL_STORE_CONFIG_STRING),
            "cmp",
            cs_buf,
            "the configstring string buffer",
        ),
        imm(
            f!(LOBBY_SESSION_GET_SESSION),
            "cmp",
            session,
            "the last lobby type with a session",
        ),
        imm(
            f!(CL_SWITCH_STATE_IDLE_UPDATE),
            "mov",
            preload,
            "the preload configstring",
        ),
        imm(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            "test",
            u64::from(datamask::DISCONNECT_BIT),
            "the disconnect bit",
        ),
        imm(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            "test",
            u64::from(datamask::LEADER_ACTIVITY_BIT),
            "the leader-activity bit",
        ),
        imm(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            "bt",
            bit(datamask::PLATFORM_SESSION_BIT),
            "the platform-session bit",
        ),
        Expect {
            func: RELIABLE_DATA_READER,
            shows: Shows::Access {
                width: "DWORD",
                disp: layout::lobby_msg_fields::reliable_data::DATAMASK,
                imm: Some(u64::from(datamask::BIT_9)),
            },
            proves: "the datamask bit that gates a section",
        },
        Expect {
            func: DATAMASK_STATE_GETTER,
            shows: Shows::Rip {
                target: addr::DATAMASK_STATE,
                plus: 0,
            },
            proves: "the datamask state global",
        },
        imm(
            DATAMASK_STATE_GETTER,
            "shl",
            u64::from(datamask::STATE_SHIFT),
            "the state nibble",
        ),
        imm(
            DATAMASK_STATE_GETTER,
            "sar",
            u64::from(datamask::STATE_SHIFT),
            "the state's sign",
        ),
        Expect {
            func: DVAR_CAN_CHANGE,
            shows: Shows::Via {
                op: "DWORD",
                base: "rdi",
                disp: layout::dvar::FLAGS,
            },
            proves: "the dvar flags offset",
        },
        imm(
            DVAR_CAN_CHANGE,
            "test",
            u64::from(dvar_flags::ROM),
            "the read-only flag",
        ),
        imm(
            DVAR_CAN_CHANGE,
            "bt",
            bit(dvar_flags::CHEAT),
            "the cheat flag",
        ),
        Expect {
            func: DVAR_SET_VARIANT,
            shows: Shows::Access {
                width: "BYTE",
                disp: layout::dvar::FLAGS,
                imm: Some(u64::from(dvar_flags::LATCH)),
            },
            proves: "the latched flag",
        },
        Expect {
            func: f!(P2P_SEND_INSTANT),
            shows: Shows::Via {
                op: "lea",
                base: "r9",
                disp: netproto::instant::HDR,
            },
            proves: "the instant-message header the sender adds to the size",
        },
    ];
    rows.extend(PRELOAD_READERS.map(|r| imm(r, "mov", preload, "the preload configstring")));
    rows_hold(l, &img, &rows, "net bound");
    let mut controls = vec![
        off(f!(CG_PARSE_LUI_NOTIFY), "cmp", event_max + 1),
        off(f!(CG_PARSE_LUI_NOTIFY), "cmp", event_max - 1),
        off(GAMESTATE_READER, "cmp", cs + 1),
        off(GAMESTATE_READER, "cmp", cs - 1),
        off(CONFIGSTRING_MODIFIED, "cmp", cs + 1),
        off(f!(CL_STORE_CONFIG_STRING), "cmp", cs_buf + 1),
        off(f!(LOBBY_SESSION_GET_SESSION), "cmp", session + 1),
        off(f!(CL_SWITCH_STATE_IDLE_UPDATE), "mov", preload + 1),
        off(f!(CL_SWITCH_STATE_IDLE_UPDATE), "mov", preload - 1),
        off(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            "test",
            u64::from(datamask::LEADER_ACTIVITY_BIT << 1),
        ),
        off(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            "bt",
            bit(datamask::PLATFORM_SESSION_BIT) + 1,
        ),
        off(
            DATAMASK_STATE_GETTER,
            "shl",
            u64::from(datamask::STATE_SHIFT) - 1,
        ),
        off(DVAR_CAN_CHANGE, "test", u64::from(dvar_flags::ROM << 1)),
        off(DVAR_CAN_CHANGE, "bt", bit(dvar_flags::CHEAT) + 1),
        Expect {
            func: RELIABLE_DATA_READER,
            shows: Shows::Access {
                width: "DWORD",
                disp: layout::lobby_msg_fields::reliable_data::DATAMASK + 4,
                imm: Some(u64::from(datamask::BIT_9)),
            },
            proves: "off by one",
        },
        Expect {
            func: DVAR_SET_VARIANT,
            shows: Shows::Access {
                width: "BYTE",
                disp: layout::dvar::FLAGS,
                imm: Some(u64::from(dvar_flags::LATCH >> 1)),
            },
            proves: "off by one",
        },
        Expect {
            func: f!(P2P_SEND_INSTANT),
            shows: Shows::Via {
                op: "lea",
                base: "r9",
                disp: netproto::instant::HDR + 1,
            },
            proves: "off by one",
        },
    ];
    controls.extend(PRELOAD_READERS.map(|r| off(r, "mov", preload + 1)));
    controls_miss(l, &img, &controls);
    let list = function_insns(l, &img, DVAR_CAN_CHANGE.1.0).expect("dvar check");
    let sign_test = list
        .windows(2)
        .any(|w| w[0].text == "test\tal,al" && w[1].mnemonic() == "jns");
    assert!(
        sign_test,
        "no `test al,al; jns` for the write-protected flag"
    );
    assert_eq!(dvar_flags::INIT, 1 << 7);
    assert!(caps::RELIABLE_COMMANDS.cast_unsigned().is_power_of_two());
    assert!(reliable_window(l, &img, caps::RELIABLE_COMMANDS));
    assert!(!reliable_window(l, &img, caps::RELIABLE_COMMANDS * 2));
    assert!(!reliable_window(l, &img, caps::RELIABLE_COMMANDS / 2));
}

const SYSTEM_INFO_INDEX: u64 = 1;

#[test]
fn server_dvar_routes_and_the_saved_table_match_the_game() {
    use layout::config_dvars;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let insns = |r: Rva| function_insns(l, &img, r.0).expect("a function");
    let calls = |list: &[Insn], to: Rva| -> Vec<usize> {
        (0..list.len())
            .filter(|&i| call_target(&list[i], base) == Some(to.0))
            .collect()
    };

    let client = insns(CL_SYSTEM_INFO_CHANGED.1);
    let sets_at = calls(&client, addr::DVAR_SET_FROM_STRING_BY_NAME);
    assert_eq!(sets_at.len(), 1, "one setter call on the system-info route");
    let set = sets_at[0];
    assert_eq!(client[set + 1].rva, addr::CL_SYSTEM_INFO_SET_RETURN.0);
    let read = calls(&client, addr::CL_GET_CONFIG_STRING);
    assert_eq!(read.len(), 1);
    assert!(read[0] < set && sets(call_setup(&client, read[0]), "ecx", SYSTEM_INFO_INDEX));

    let server = insns(SV_CONFIGSTRING_BUILDER.1);
    let built = calls(&server, DVAR_INFO_STRING.1);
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
            imm(CONFIG_SAVE, "add", stride, "the saved table's row size"),
            imm(CONFIG_SAVE, "cmp", count, "the saved table's row count"),
        ],
        "saved-dvar",
    );
    controls_miss(
        l,
        &img,
        &[
            off(CONFIG_SAVE, "add", stride + 8),
            off(CONFIG_SAVE, "cmp", count + 1),
            off(CONFIG_SAVE, "cmp", count - 1),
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

pub(super) fn section_of<'a>(img: &'a Image, rva: u32) -> (u32, &'a [u8]) {
    let (s, _) = img.section_at(rva).expect("a section");
    let len = s.virtual_size.min(s.raw_size);
    let bytes = img
        .bytes_at(s.virtual_address, len as usize)
        .expect("section bytes");
    (s.virtual_address, bytes)
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes.get(at..at.checked_add(8)?)?.try_into().ok()?,
    ))
}

pub(super) fn handler_table(img: &Image, anchor: Rva) -> HashMap<i64, u32> {
    let base = img.image_base();
    let (start, rdata) = section_of(img, addr::EXE_LOST_RELIABLE_COMMANDS.0);
    let code = |p: u64| {
        u32::try_from(p.checked_sub(base)?)
            .ok()
            .filter(|&r| img.section_at(r).is_some_and(|(_, exec)| exec))
    };
    let entry = |at: usize| -> Option<(i64, u32)> {
        let t = u64_at(rdata, at)?;
        (t < 0x100).then_some(())?;
        Some((t as i64, code(u64_at(rdata, at + 8)?)?))
    };
    let want = base + u64::from(anchor.0);
    let hits: Vec<usize> = (8..rdata.len().saturating_sub(8))
        .step_by(8)
        .filter(|&o| u64_at(rdata, o) == Some(want) && entry(o - 8).is_some())
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "{:#x} is in {} handler tables",
        anchor.0,
        hits.len()
    );
    let mut first = hits[0] - 8;
    while first >= 16 && entry(first - 16).is_some() {
        first -= 16;
    }
    let mut out = HashMap::new();
    let mut at = first;
    while let Some((t, h)) = entry(at) {
        assert!(
            out.insert(t, h).is_none(),
            "type {t:#x} twice at {:#x}",
            start as usize + at
        );
        at += 16;
    }
    out
}

fn calls(l: &Loaded, img: &Image, func: u32, target: Rva) -> bool {
    let base = img.image_base();
    function_insns(l, img, func)
        .is_ok_and(|list| list.iter().any(|i| call_target(i, base) == Some(target.0)))
}

#[test]
fn lobby_handler_tables_dispatch_the_pinned_types() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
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
    img.require_supported().expect("not the supported build");
    let list = function_insns(l, &img, addr::LOBBY_CLIENT_RELIABLE_HANDLER.0).expect("handler");
    let base = img.image_base();
    let removal = Some(addr::LOBBY_HOST_REMOVE_MEMBER.0);
    assert_eq!(
        first_call_for_bit(&list, datamask::DISCONNECT_BIT, base),
        removal
    );
    let other = first_call_for_bit(&list, datamask::LEADER_ACTIVITY_BIT, base);
    assert!(other.is_some() && other != removal);
    let calls: Vec<usize> = (0..list.len())
        .filter(|&i| call_target(&list[i], base) == removal)
        .collect();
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
    let hex = |t: &str| i64::from_str_radix(t.strip_prefix("0x")?, 16).ok();
    let frame = list
        .iter()
        .find_map(|i| hex(i.text.strip_prefix("mov\teax,")?))
        .ok_or("no frame size")?;
    let call = list
        .iter()
        .position(|i| call_target(i, base) == Some(LOBBY_STATE_READER.1.0))
        .ok_or("the reader is not called")?;
    let s = traced_from(&list, call, "rcx", "rsp").ok_or("struct not on the stack")?;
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

#[test]
fn the_message_type_name_table_ends_at_the_last_type() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let list = function_insns(l, &img, addr::LOBBY_TYPES_GET_MSG_TYPE_NAME.0).expect("getter");
    let table = list
        .iter()
        .find(|i| i.text.starts_with("lea\trcx,[rip+"))
        .and_then(rip_target)
        .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
        .expect("the getter's table");
    let name = |i: i32| {
        let at = table + u32::try_from(i).expect("index") * 8;
        let p = u64::from_le_bytes(img.bytes_at(at, 8).expect("entry").try_into().expect("8"));
        let rva = u32::try_from(p.saturating_sub(base))
            .ok()
            .filter(|_| p != 0)?;
        let s = img.bytes_at(rva, 1)?;
        (s[0] != 0).then_some(rva)
    };
    for t in 0..=msg_type::LAST {
        assert!(name(t).is_some(), "type {t:#x} has no name");
    }
    assert!(
        name(msg_type::LAST + 1).is_none(),
        "the table names a type past the last"
    );
}

#[test]
fn lobby_listener_vtable_matches_the_copy() {
    use layout::lobby_vmt;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let ctor = function_insns(l, &img, LOBBY_EVENT_HANDLER_CTOR.1.0).expect("constructor");
    let vtable = ctor
        .iter()
        .filter(|i| i.text.starts_with("lea\trax,[rip+"))
        .find_map(rip_target)
        .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
        .expect("the constructor's vtable");
    let slot = |i: usize| {
        let at = vtable + u32::try_from(i * 8).expect("slot");
        Some(u64::from_le_bytes(img.bytes_at(at, 8)?.try_into().ok()?))
    };
    let col = img
        .bytes_at(vtable - 8, 8)
        .map(|b| u64::from_le_bytes(b.try_into().expect("8")))
        .and_then(|p| u32::try_from(p.checked_sub(base)?).ok());
    let td = col
        .and_then(|c| img.bytes_at(c + 12, 4))
        .map(|b| u32::from_le_bytes(b.try_into().expect("4")))
        .expect("type descriptor");
    let class = img
        .bytes_at(td + 16, LOBBY_EVENT_HANDLER_CLASS.len() + 1)
        .expect("class name");
    assert_eq!(
        &class[..LOBBY_EVENT_HANDLER_CLASS.len()],
        LOBBY_EVENT_HANDLER_CLASS
    );
    assert_eq!(class[LOBBY_EVENT_HANDLER_CLASS.len()], 0);
    let code = |p: u64| {
        u32::try_from(p.checked_sub(base)?)
            .ok()
            .filter(|&r| img.section_at(r).is_some_and(|(_, exec)| exec))
    };
    let len = (0..)
        .take_while(|&i| slot(i).and_then(code).is_some())
        .count();
    assert_eq!(len, lobby_vmt::COPY_LEN, "vtable entries");
    let tail_jumps_to_dispatch = |i: usize| {
        let Some(t) = slot(i).and_then(code) else {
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
    let via = |func, disp| Expect {
        func,
        shows: Shows::Access {
            width: "QWORD",
            disp,
            imm: None,
        },
        proves: "the listener's offset in the lobby object",
    };
    let vcall = |func, slot: usize| Expect {
        func,
        shows: Shows::VCall(slot * 8),
        proves: "a listener slot the game calls",
    };
    let obj = lobby_vmt::OBJECT_FROM_DW_LOBBY;
    rows_hold(
        l,
        &img,
        &[
            via(LOBBY_IM_DELIVERY, obj),
            vcall(LOBBY_IM_DELIVERY, im),
            via(LOBBY_LAST_SLOT_CALLER, obj),
            vcall(LOBBY_LAST_SLOT_CALLER, lobby_vmt::COPY_LEN - 1),
        ],
        "lobby listener",
    );
    controls_miss(
        l,
        &img,
        &[
            via(LOBBY_IM_DELIVERY, obj + 8),
            vcall(LOBBY_IM_DELIVERY, im + 1),
            vcall(LOBBY_LAST_SLOT_CALLER, lobby_vmt::COPY_LEN),
        ],
    );
}

#[test]
fn server_commands_are_strings_the_game_knows() {
    image_or_skip!(img);
    img.require_supported().expect("not the supported build");
    let (_, rdata) = section_of(&img, addr::EXE_LOST_RELIABLE_COMMANDS.0);
    let known = |cmd: &[u8]| {
        let mut needle = vec![0];
        needle.extend_from_slice(cmd);
        needle.push(0);
        rdata.windows(needle.len()).any(|w| w == needle.as_slice())
    };
    for cmd in connectionless::SERVER_TO_CLIENT {
        assert!(
            known(cmd),
            "`{}` is not a game string",
            String::from_utf8_lossy(cmd)
        );
    }
    assert!(!known(b"connectResponseX"), "control matched");
}

#[test]
fn the_mode_name_getter_names_campaign_cp() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let list = function_insns(l, &img, addr::COM_SESSION_MODE_GET_MODE_NAME.0).expect("getter");
    let cases = mode_cases(&list, "ecx", base);
    let name = |mode: i32| {
        let at = cases.iter().find(|c| c.0 == i64::from(mode))?.1;
        let insn = list
            .get(at)
            .filter(|i| i.text.starts_with("lea\trax,[rip+"))?;
        let rva = u32::try_from(rip_target(insn)?.checked_sub(base)?).ok()?;
        let want = session_mode::CAMPAIGN.to_bytes_with_nul();
        img.bytes_at(rva, want.len()).map(|b| b == want)
    };
    assert_eq!(name(session_mode::CAMPAIGN_ID), Some(true));
    for other in (0..=2).filter(|&m| m != session_mode::CAMPAIGN_ID) {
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
    let target = |i: &Insn| {
        let t = i.text.split_whitespace().nth(1)?.strip_prefix("0x")?;
        let rva = u64::from_str_radix(t, 16).ok()?;
        at(u32::try_from(rva.checked_sub(base)?).ok()?)
    };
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
    let kinds = [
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
    let mut pkgs: Vec<u32> = kinds
        .iter()
        .filter_map(|k| packager_of(*k))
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

fn slot_of(list: &[Insn], at: usize, reg: &str) -> Option<(String, i64)> {
    let (mut reg, mut acc, mut before) = (reg.to_owned(), 0i64, at);
    loop {
        let found = (0..before).rev().find_map(|j| {
            let (m, dst, src) = operands(&list.get(j)?.text)?;
            (dst == reg && !matches!(m, "cmp" | "test")).then_some((j, m, src))
        });
        let Some((j, m, src)) = found else {
            return Some((reg, acc));
        };
        match m {
            "mov" if src.chars().all(|c| c.is_ascii_alphanumeric()) && !src.starts_with("0x") => {
                reg = src.to_owned();
            }
            "lea" => {
                let inner = src.strip_prefix('[')?.strip_suffix(']')?;
                if inner.contains("rip") {
                    return None;
                }
                if inner.contains('*') {
                    return match inner.rsplit_once('+') {
                        Some((idx, d)) if d.starts_with("0x") && idx.contains('*') => Some((
                            idx.to_owned(),
                            acc.checked_add(i64::from_str_radix(&d[2..], 16).ok()?)?,
                        )),
                        _ => Some((inner.to_owned(), acc)),
                    };
                }
                let (b, d) = match inner.split_once('+') {
                    Some((b, d)) => (b, i64::from_str_radix(d.strip_prefix("0x")?, 16).ok()?),
                    None => match inner.split_once('-') {
                        Some((b, d)) => (b, -i64::from_str_radix(d.strip_prefix("0x")?, 16).ok()?),
                        None => (inner, 0),
                    },
                };
                reg = b.to_owned();
                acc = acc.checked_add(d)?;
            }
            _ => return Some((reg, acc)),
        }
        before = j;
    }
}

type Steps<'a> = &'a [(&'a [Field], Place)];

#[derive(Clone, Copy)]
enum Place {
    Root(&'static str, i64),
    Slot(usize),
    Frame(&'static str, i64),
}

fn row_at(img: &Image, list: &[Insn], c: &Call, f: &Field, place: Place) -> Result<(), String> {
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
    if f.kind != FieldKind::MutableClientInfo {
        let key = f.key.to_bytes_with_nul();
        let named = setup.iter().any(|i| {
            rip_target(i)
                .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
                .and_then(|r| img.bytes_at(r, key.len()))
                == Some(key)
        });
        if !named {
            return Err(format!("`{shown}`: another key"));
        }
    }
    if let Some(n) = size
        && !sets(setup, "r9d", u64::from(n.unsigned_abs()))
    {
        return Err(format!("`{shown}`: not {n} bytes"));
    }
    let want = i64::try_from(f.off).expect("offset");
    match place {
        Place::Root(root, at) => {
            let got = traced_from(list, c.at, reg, root);
            (got == Some(at + want))
                .then_some(())
                .ok_or(format!("`{shown}` at {got:?}, not {:#x}", at + want))
        }
        Place::Slot(array) => match slot_of(list, c.at, reg) {
            Some((_, got)) if got == want || got == want + array as i64 => Ok(()),
            got => Err(format!("`{shown}` at {got:?}, not slot + {want:#x}")),
        },
        Place::Frame(frame, at) => match slot_of(list, c.at, reg) {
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
            let r = slot_of(list, c.at, reg).map(|s| s.0);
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

fn settings_glob(img: &Image, list: &[Insn]) -> Result<usize, String> {
    let base = img.image_base();
    let cap = format!("mov\tQWORD PTR [rsp+0x20],{:#x}", ls::SETTINGS_MAX);
    package_calls(list, base)
        .iter()
        .filter(|c| c.pkg == addr::LOBBY_MSG_RW_PACKAGE_GLOB.0)
        .find(|c| {
            call_setup(list, c.at).iter().any(|i| i.text == cap)
                && traced_from(list, c.at, "r8", "rcx") == i64::try_from(ls::SETTINGS).ok()
        })
        .map(|c| c.at)
        .ok_or("no settings glob at its offset and cap".to_owned())
}

#[test]
fn per_slot_and_per_mode_rows_agree_with_the_readers() {
    use Place::{Root, Slot};
    use layout::{host_heartbeat as hb, join_party as jp};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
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
    assert!(
        bad.is_empty(),
        "{} row sets off:\n{}",
        bad.len(),
        bad.join("\n")
    );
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
    assert_eq!(
        ls::MAX_CLIENTS as usize,
        (ls::MIGRATE_BITS - ls::CLIENTS) / ls::CLIENT_STRIDE
    );
    assert_eq!(
        ls::MAX_VOTES as usize,
        (ls::PLIST_ID - ls::VOTES) / ls::VOTE_STRIDE
    );
    assert_eq!(
        jp::MAX_MEMBERS as usize,
        (jp::SPLITSCREEN - jp::MEMBERS) / jp::MEMBER_STRIDE
    );
}
