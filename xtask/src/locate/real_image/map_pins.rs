// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Rva};
use game_data::anchors::{
    LUA_ENUM_REGISTRAR, MEMBER_BY_XUID, MEMBER_INDEX_BY_XUID, PLAYER_DATA_GETTER,
    PLAYER_DATA_RESET, SCRIPT_VM_INIT, VOICE_PACKET_READER, VOICE_PACKET_SENDER,
    VOICE_PEER_HANDLER,
};
use game_data::caps;
use game_data::layout::{self, player, voice_packet as voice};
use game_data::netproto::{lobby_type, msg_type, nat_type};

use super::matcher::{
    Insn, call_setup, call_target, negative_imm, operands, rip_target, traced_from,
};
use super::net_pins::handler_table;
use super::{Image, Loaded, disasm, function_insns, insns, loaded, skip};

fn hex(t: &str) -> Option<i64> {
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let v = i64::from_str_radix(t.strip_prefix("0x")?, 16).ok()?;
    Some(if neg { -v } else { v })
}

fn mem(op: &str) -> Option<(&str, i64)> {
    let inner = op.split_once('[')?.1.strip_suffix(']')?;
    match inner.rfind(['+', '-']) {
        Some(i) if inner.get(i + 1..)?.starts_with("0x") => Some((
            inner.get(..i)?,
            hex(inner.get(i..)?.trim_start_matches('+'))?,
        )),
        _ => Some((inner, 0)),
    }
}

pub(super) fn names(img: &Image, i: &Insn, key: &[u8]) -> bool {
    let base = img.image_base();
    let mut want = key.to_vec();
    want.push(0);
    rip_target(i)
        .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
        .and_then(|r| img.bytes_at(r, want.len()))
        == Some(want.as_slice())
}

fn name_room(l: &Loaded, img: &Image) -> Option<(i64, i64)> {
    let base = img.image_base();
    let list = insns(l, img, PLAYER_DATA_RESET);
    let got = list
        .iter()
        .position(|i| call_target(i, base) == Some(PLAYER_DATA_GETTER.1.0))?;
    let next = got
        + 1
        + list
            .get(got + 1..)?
            .iter()
            .position(|i| i.mnemonic() == "call")?;
    let setup = call_setup(&list, next);
    let off = setup.iter().find_map(|i| match operands(&i.text)? {
        ("lea", "rcx", src) => match mem(src)? {
            ("rax", d) => Some(d),
            _ => None,
        },
        _ => None,
    })?;
    let room = setup.iter().find_map(|i| match operands(&i.text)? {
        ("mov", "edx", src) => hex(src),
        _ => None,
    })?;
    let kept = setup.iter().all(|i| {
        operands(&i.text).is_none_or(|(m, d, _)| d != "rax" || matches!(m, "cmp" | "test"))
    });
    kept.then_some((off, room))
}

fn getter_reads_the_table(l: &Loaded, img: &Image) -> bool {
    let base = img.image_base();
    let list = disasm(l, img, PLAYER_DATA_GETTER.1.0, 0x10);
    let want = base + u64::from(addr::S_PLAYER_DATA_PTR.0);
    matches!(
        list.as_slice(),
        [_, lea, load, ret, ..]
            if rip_target(lea) == Some(want)
                && load.text == "mov\trax,QWORD PTR [rcx+rax*8]"
                && ret.mnemonic() == "ret"
    )
}

fn slot_points_at(img: &Image, c: usize, record: u32) -> bool {
    let slot = u32::try_from(c * layout::player_data::SLOT_STRIDE).expect("small");
    let at = addr::S_PLAYER_DATA_PTR.0 + slot;
    img.bytes_at(at, 8)
        .and_then(|b| <[u8; 8]>::try_from(b).ok())
        .map(u64::from_le_bytes)
        == Some(img.image_base() + u64::from(record))
}

#[test]
fn the_player_name_field_matches_the_game() {
    use player::{NAME_CAPACITY, NAME_OFFSET, NAME_SITES, NEXT_FIELD, NameSite, PERSONA_NAME_BUF};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    assert!(getter_reads_the_table(l, &img), "the getter's table");
    assert!(
        slot_points_at(&img, 0, addr::USER_DATA.0),
        "controller 0 is USER_DATA"
    );
    assert!(
        !slot_points_at(&img, 1, addr::USER_DATA.0),
        "control: controller 1"
    );
    let (off, room) = name_room(l, &img).expect("the reset's name copy");
    let as_i = |v: usize| i64::try_from(v).expect("small");
    assert_eq!(off, as_i(NAME_OFFSET), "the name's offset");
    assert_eq!(
        off + room,
        as_i(NEXT_FIELD),
        "the name's room ends at the next field"
    );
    for bad in [NAME_OFFSET - 1, NAME_OFFSET + 1] {
        assert_ne!(off, as_i(bad), "control: offset {bad}");
    }
    let name_bytes = usize::try_from(caps::USER_NAME_CAP - 1).expect("positive");
    assert_eq!(NAME_CAPACITY, name_bytes);
    assert!(as_i(NAME_CAPACITY) <= room);
    for bad in [NAME_CAPACITY - 1, NAME_CAPACITY + 1] {
        assert_ne!(bad, name_bytes, "control: capacity {bad}");
    }
    let site = |global, offset, capacity| NameSite {
        global,
        offset,
        capacity,
    };
    let want = [
        site(addr::USER_DATA, NAME_OFFSET, NAME_CAPACITY),
        site(addr::NAME_BUFFER, 0, NAME_CAPACITY),
        site(addr::NAME_0, 0, NAME_CAPACITY),
        site(addr::NAME_1, 0, PERSONA_NAME_BUF),
        site(addr::NAME_2, 0, PERSONA_NAME_BUF),
    ];
    assert_eq!(NAME_SITES, want);
}

fn reader_struct(list: &[Insn], base: u64, reader: Rva) -> Option<(usize, (String, i64))> {
    let at = list
        .iter()
        .position(|i| call_target(i, base) == Some(reader.0))?;
    let rcx = call_setup(list, at)
        .iter()
        .rev()
        .find_map(|i| match operands(&i.text)? {
            ("lea", "rcx", src) => mem(src).map(|(r, d)| (r.to_owned(), d)),
            _ => None,
        })?;
    Some((at, rcx))
}

fn memset_size(list: &[Insn], base: u64, reader: Rva) -> Option<i64> {
    let (at, slot) = reader_struct(list, base, reader)?;
    list.get(..at)?.iter().enumerate().rev().find_map(|(m, i)| {
        if call_target(i, base) != Some(addr::MEMSET.0) {
            return None;
        }
        let setup = call_setup(list, m);
        let clears = setup.iter().any(|i| match operands(&i.text) {
            Some(("lea", "rcx", src)) => {
                mem(src).is_some_and(|(r, d)| (r, d) == (&*slot.0, slot.1))
            }
            _ => false,
        });
        let size = setup.iter().find_map(|i| match operands(&i.text)? {
            ("mov", "r8d", src) => hex(src),
            _ => None,
        });
        if clears { size } else { None }
    })
}

fn to_cookie(list: &[Insn], base: u64, reader: Rva) -> Option<i64> {
    let (_, (reg, at)) = reader_struct(list, base, reader)?;
    let x = list.iter().position(|i| i.text == "xor\trax,rsp")?;
    let (r, cookie) = match operands(&list.get(x + 1)?.text)? {
        ("mov", dst, "rax") if dst.starts_with("QWORD PTR") => mem(dst)?,
        _ => return None,
    };
    (r == reg).then(|| cookie - at)
}

#[test]
fn lobby_struct_sizes_are_the_read_handlers() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let from_host = handler_table(&img, addr::LOBBY_HOST_DISCONNECT_HANDLER);
    let from_client = handler_table(&img, addr::LOBBY_CLIENT_RELIABLE_HANDLER);
    let handler = |table: &std::collections::HashMap<i64, u32>, t: i32| {
        let h = *table.get(&i64::from(t)).expect("dispatched");
        function_insns(l, &img, h).expect("handler")
    };
    let game = handler(&from_host, msg_type::LOBBY_STATE_GAME);
    let beat = handler(&from_host, msg_type::HOST_HEARTBEAT);
    let join = handler(&from_client, msg_type::JOIN_PARTY);
    let size = |v: usize| Some(i64::try_from(v).expect("small"));
    let (game_r, beat_r, join_r) = (
        super::LOBBY_STATE_GAME_READER.1,
        super::HOST_HEARTBEAT_READER.1,
        super::JOIN_PARTY_READER.1,
    );
    let got = [
        to_cookie(&game, base, game_r),
        memset_size(&beat, base, beat_r),
        to_cookie(&beat, base, beat_r),
        memset_size(&join, base, join_r),
    ];
    let want = [
        layout::LOBBY_STATE_GAME_SIZE,
        layout::HOST_HEARTBEAT_SIZE,
        layout::HOST_HEARTBEAT_SIZE,
        layout::JOIN_PARTY_SIZE,
    ];
    for (g, w) in got.iter().zip(want) {
        assert_eq!(*g, size(w), "a struct size off");
        assert_ne!(*g, size(w + 1), "control: {:#x}", w + 1);
        assert_ne!(*g, size(w - 1), "control: {:#x}", w - 1);
    }
    assert_eq!(memset_size(&beat, base, join_r), None);
    assert_eq!(to_cookie(&game, base, beat_r), None);
}

#[test]
fn the_voice_packet_layout_is_what_its_handlers_reader_and_dispatch_use() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let size = |v: usize| Some(i64::try_from(v).expect("small"));
    let t = i64::from(msg_type::VOICE_PACKET);
    let host = handler_table(&img, addr::LOBBY_CLIENT_RELIABLE_HANDLER);
    let peer = handler_table(&img, VOICE_PEER_HANDLER.1);
    let peer_at = VOICE_PEER_HANDLER.1.0;
    assert_eq!(peer.get(&t), Some(&peer_at), "the peer voice handler");
    let handlers = [*host.get(&t).expect("host voice handler"), peer_at];
    assert_ne!(handlers[0], handlers[1]);
    for h in handlers {
        let list = function_insns(l, &img, h).expect("voice handler");
        assert_eq!(
            memset_size(&list, base, VOICE_PACKET_READER.1),
            size(voice::SIZE),
            "{h:#x}: the voice struct size"
        );
        assert!(
            list.iter()
                .any(|i| call_target(i, base) == Some(addr::VOICE_PACKET_DISPATCH.0)),
            "{h:#x} does not hand the struct to the dispatch"
        );
    }

    let reader = insns(l, &img, VOICE_PACKET_READER);
    let call_naming = |key: &[u8]| {
        (0..reader.len()).find(|&i| {
            call_target(&reader[i], base).is_some()
                && call_setup(&reader, i).iter().any(|s| {
                    rip_target(s)
                        .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
                        .and_then(|r| img.bytes_at(r, key.len()))
                        == Some(key)
                })
        })
    };
    let at = |i: usize| traced_from(&reader, i, "r8", "rcx");
    let declared = call_naming(b"sizeofvoicedata\0").expect("sizeofvoicedata packaged");
    let count = call_naming(b"numpackets\0").expect("numpackets packaged");
    let data = call_naming(b"voicedata\0").expect("voicedata packaged");
    assert_eq!(at(declared), size(voice::SIZE_OF_VOICE_DATA));
    assert_eq!(at(count), size(voice::NUM_PACKETS));
    assert_eq!(at(data), size(voice::VOICE_DATA));
    let declared_by = call_target(&reader[declared], base).expect("direct call");
    assert_eq!(super::unnamed_packager_width(l, &img, declared_by), Some(2));
    assert_eq!(
        call_target(&reader[count], base),
        Some(addr::LOBBY_MSG_RW_PACKAGE_UCHAR.0)
    );
    assert_eq!(
        call_target(&reader[data], base),
        Some(addr::LOBBY_MSG_RW_PACKAGE_GLOB.0)
    );
    let data_setup = call_setup(&reader, data);
    let cap = format!("QWORD PTR [rsp+0x20],{:#x}", voice::VOICE_DATA_CAP);
    assert!(
        data_setup.iter().any(|i| i.text.ends_with(&cap)),
        "the voicedata cap"
    );
    let sized_by = format!("WORD PTR [rdi+{:#x}]", voice::SIZE_OF_VOICE_DATA);
    assert!(
        data_setup
            .iter()
            .any(|i| i.mnemonic() == "movzx" && i.text.ends_with(&sized_by)),
        "the glob is sized by sizeofvoicedata"
    );

    let walk = insns(
        l,
        &img,
        ("VOICE_PACKET_DISPATCH", addr::VOICE_PACKET_DISPATCH),
    );
    let has = |m: &str, end: String| {
        walk.iter()
            .any(|i| i.mnemonic() == m && i.text.ends_with(&end))
    };
    assert!(
        has("mov", String::from("rsi,r8")),
        "the struct is kept in rsi"
    );
    assert!(
        has("movzx", format!("BYTE PTR [rsi+{:#x}]", voice::NUM_PACKETS)),
        "the walk counts numpackets"
    );
    assert!(
        has("lea", format!("r9,[rsi+{:#x}]", voice::VOICE_DATA)),
        "the walk starts at voicedata"
    );
}

#[test]
fn the_voice_talker_is_an_unbounded_client_slot_the_sender_searches_for() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let slots = format!("{:#x}", layout::LOBBY_CLIENT_SLOTS);
    let calls = |list: &[Insn], f: Rva| -> Vec<usize> {
        (0..list.len())
            .filter(|&i| call_target(&list[i], base) == Some(f.0))
            .collect()
    };

    let reader = insns(l, &img, VOICE_PACKET_READER);
    let talker = (0..reader.len())
        .find(|&i| {
            call_target(&reader[i], base).is_some()
                && call_setup(&reader, i)
                    .iter()
                    .any(|s| names(&img, s, b"talker"))
        })
        .expect("talker packaged");
    assert_eq!(
        call_target(&reader[talker], base),
        Some(addr::LOBBY_MSG_RW_PACKAGE_UCHAR.0)
    );
    assert_eq!(
        traced_from(&reader, talker, "r8", "rcx"),
        i64::try_from(voice::TALKER).ok()
    );

    let dispatch = insns(
        l,
        &img,
        ("VOICE_PACKET_DISPATCH", addr::VOICE_PACKET_DISPATCH),
    );
    let lookup = addr::LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM;
    let at = calls(&dispatch, lookup);
    let [at] = at[..] else {
        panic!("one client lookup in the dispatch, got {at:?}");
    };
    let setup = call_setup(&dispatch, at);
    let loads = format!("BYTE PTR [r8+{:#x}]", voice::TALKER);
    assert!(
        setup
            .iter()
            .any(|i| operands(&i.text)
                .is_some_and(|(m, d, s)| m == "movzx" && d == "eax" && s == loads)),
        "the talker is zero-extended"
    );
    assert!(
        setup
            .iter()
            .any(|i| operands(&i.text) == Some(("mov", "edx", "eax"))),
        "the talker is the index"
    );
    assert!(
        !setup.iter().any(|i| i.mnemonic() == "cmp"),
        "the dispatch bounds the talker itself"
    );

    let lookup = insns(l, &img, ("client by number", lookup));
    let end = (0..lookup.len())
        .filter(|&i| lookup[i].mnemonic().starts_with("ret"))
        .nth(1)
        .expect("two returns");
    let compares: Vec<_> = lookup[..end]
        .iter()
        .filter(|i| i.mnemonic() == "cmp")
        .filter_map(|i| operands(&i.text))
        .collect();
    assert!(
        matches!(compares[..], [("cmp", "edx", src)] if negative_imm(src) == Some(1)),
        "the lookup's only bound: {compares:?}"
    );

    let sender = insns(l, &img, VOICE_PACKET_SENDER);
    let member = calls(&sender, MEMBER_BY_XUID.1);
    let index = calls(&sender, MEMBER_INDEX_BY_XUID.1);
    let ([member], [index]) = (&member[..], &index[..]) else {
        panic!("one member and one index search, got {member:?} {index:?}");
    };
    assert!(member < index, "the member is checked first");
    for &i in [member, index] {
        let setup = call_setup(&sender, i);
        for want in [("mov", "rdx", "r12"), ("mov", "rcx", "rdi")] {
            assert!(
                setup.iter().any(|s| operands(&s.text) == Some(want)),
                "the same session and XUID"
            );
        }
    }
    assert!(
        sender[*index + 1..]
            .iter()
            .take(2)
            .filter_map(|i| operands(&i.text))
            .any(|(m, d, s)| m == "mov" && d.starts_with("BYTE PTR [rsp+") && s == "al"),
        "the index is the talker"
    );
    for search in [MEMBER_BY_XUID, MEMBER_INDEX_BY_XUID] {
        assert!(
            insns(l, &img, search)
                .iter()
                .filter_map(|i| operands(&i.text))
                .any(|(m, d, s)| m == "cmp" && d == "eax" && s == slots),
            "{}: searches every client slot",
            search.0
        );
    }
}

fn vm_push_shape(l: &Loaded, img: &Image) -> Option<(i64, i64, i64, i64)> {
    let base = img.image_base();
    let list = function_insns(l, img, addr::SCR_ADD_STRING.0).ok()?;
    let state = list.iter().find_map(|i| match operands(&i.text)? {
        ("lea", _, _) => rip_target(i),
        _ => None,
    })?;
    let state = i64::try_from(state.checked_sub(base)?).ok()?;
    let (top, slot) = list.iter().find_map(|i| match operands(&i.text)? {
        ("add", dst, src) if dst.starts_with("QWORD PTR") => Some((mem(dst)?.1, hex(src)?)),
        _ => None,
    })?;
    let cmp = list.iter().position(|i| match operands(&i.text) {
        Some(("cmp", dst, "rax")) => mem(dst).is_some_and(|(_, d)| d == top),
        _ => false,
    })?;
    let end = match operands(&list.get(cmp.checked_sub(1)?)?.text)? {
        ("mov", "rax", src) => mem(src)?.1,
        _ => return None,
    };
    Some((state, top, end, slot))
}

fn vm_init_value(list: &[Insn], image_reg: &str, field: i64) -> Option<i64> {
    let store = list.iter().position(|i| match operands(&i.text) {
        Some(("mov", dst, "rax")) => mem(dst).is_some_and(|(_, d)| d == field),
        _ => false,
    })?;
    list.get(..store)?
        .iter()
        .rev()
        .find_map(|i| match operands(&i.text)? {
            ("lea", "rax", src) => match mem(src)? {
                (r, d) if r == image_reg => Some(d),
                _ => None,
            },
            _ => None,
        })
}

fn vm_stack_values(l: &Loaded, img: &Image, end_shift: i64) -> Option<i64> {
    let (state, top, end, slot) = vm_push_shape(l, img)?;
    let list = insns(l, img, SCRIPT_VM_INIT);
    let image_reg = list.iter().find_map(|i| match operands(&i.text)? {
        ("lea", r, _) if rip_target(i) == Some(img.image_base()) => Some(r.to_owned()),
        _ => None,
    })?;
    let first = vm_init_value(&list, &image_reg, state + top)?;
    let last = vm_init_value(&list, &image_reg, state + end + end_shift)?;
    let room = last - first;
    (slot > 0 && room % slot == 0).then(|| room / slot)
}

#[test]
fn the_script_vm_stack_matches_the_game() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let values = vm_stack_values(l, &img, 0).expect("the VM's stack bounds");
    let want = i64::from(caps::SCRIPT_VM_STACK_VALUES);
    assert_eq!(values, want);
    for bad in [want - 1, want + 1] {
        assert_ne!(values, bad, "control: {bad:#x}");
    }
    assert_ne!(
        vm_stack_values(l, &img, 8),
        Some(want),
        "control: the next field"
    );
}

pub(super) fn lua_enum(l: &Loaded, img: &Image, key: &[u8]) -> Option<i64> {
    let list = insns(l, img, LUA_ENUM_REGISTRAR);
    let at = list.iter().position(|i| names(img, i, key))?;
    let call = at
        + list
            .get(at..)?
            .iter()
            .position(|i| i.mnemonic() == "call")?;
    list.get(at..call)?
        .iter()
        .find_map(|i| match operands(&i.text)? {
            ("xor", "edx", "edx") => Some(0),
            ("or", "edx", src) if negative_imm(src) == Some(1) => Some(-1),
            ("mov", "edx", src) => hex(src),
            _ => None,
        })
}

fn nat_names(l: &Loaded, img: &Image) -> Vec<(i64, String)> {
    let base = img.image_base();
    let list = insns(
        l,
        img,
        (stringify!(LIVE_SYSTEM_INFO), addr::LIVE_SYSTEM_INFO),
    );
    let prefix = b"MENU_SYSINFO_NAT_TYPE_";
    let name_at = |rva: u32| -> Option<String> {
        let i = list.iter().find(|i| i.rva == rva)?;
        let r = u32::try_from(rip_target(i)?.checked_sub(base)?).ok()?;
        let bytes = img.bytes_at(r, 64)?;
        let s = &bytes[..bytes.iter().position(|&b| b == 0)?];
        (s.starts_with(prefix) && !s.ends_with(b"_LOBBY"))
            .then(|| String::from_utf8_lossy(&s[prefix.len()..]).into_owned())
    };
    for (c, call) in list.iter().enumerate() {
        if call.mnemonic() != "call" {
            continue;
        }
        let mut v = 0;
        let mut out = Vec::new();
        for (k, i) in list.iter().enumerate().skip(c + 1) {
            let target = || {
                let t = hex(i.text.split_whitespace().nth(1)?)?;
                u32::try_from(t.checked_sub(i64::try_from(base).ok()?)?).ok()
            };
            match i.mnemonic() {
                "dec" if i.text == "dec\teax" => v += 1,
                "je" => match target().and_then(name_at) {
                    Some(n) => out.push((v, n)),
                    None => break,
                },
                "jne" => {
                    out.extend(list.get(k + 1).and_then(|n| name_at(n.rva)).map(|n| (v, n)));
                    break;
                }
                _ => break,
            }
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

#[test]
fn lobby_and_nat_type_bounds_match_the_game() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let count = lua_enum(l, &img, b"LOBBY_TYPE_COUNT").expect("LOBBY_TYPE_COUNT");
    let last = lua_enum(l, &img, b"LOBBY_TYPE_LAST").expect("LOBBY_TYPE_LAST");
    let field_last = i64::from(lobby_type::FIELD_LAST);
    assert_eq!(
        count, field_last,
        "FIELD_LAST is the game's LOBBY_TYPE_COUNT"
    );
    assert_eq!(
        last,
        lobby_type::SESSION_MAX,
        "SESSION_MAX is LOBBY_TYPE_LAST"
    );
    assert_ne!(count, field_last + 1, "control");
    assert_ne!(count, field_last - 1, "control");
    assert_eq!(lua_enum(l, &img, b"LOBBY_TYPE_PRIVATE"), Some(0));
    assert_eq!(
        lua_enum(l, &img, b"LOBBY_TYPE_COUNTX"),
        None,
        "control: no such key"
    );
    let named = nat_names(l, &img);
    let want: Vec<(i64, String)> = [(1, "OPEN"), (2, "MODERATE"), (3, "STRICT")]
        .map(|(v, n)| (v, n.to_owned()))
        .into();
    assert_eq!(named, want, "the NAT types the system-info switch names");
    let past = named.iter().map(|n| n.0).max().expect("named") + 1;
    let unknown = i64::from(nat_type::UNKNOWN);
    assert_eq!(unknown, past, "UNKNOWN is one past the highest named type");
    assert_ne!(unknown + 1, past, "control");
    assert_ne!(unknown - 1, past, "control");
}
