// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Rva};
use game_data::anchors::{
    CHARACTER_INDEX_SIBLING, DEMO_XANIM_FIND, DEMO_XANIM_LIST_END, FRIEND_NAME_GETTER,
    GSC_EXPORT_LOOKUP, PLAYER_DATA_BYTE_GETTER, TLS_ARGS_READER, UI_MODEL_POOL_INIT,
    USER_DATA_INIT,
};
use game_data::layout;

use super::matcher::{Insn, Shows, access, imm, off, rip, rip_rva, rip_target, row, shows, via};
use super::{Image, Loaded, controls_miss, function_insns, insns, log2, rows_hold};

fn scaled_access(i: &Insn, scale: usize, disp: usize) -> bool {
    i.text.contains(&format!("*{scale}+{disp:#x}]"))
}

fn shows_scaled(l: &Loaded, img: &Image, func: (&str, Rva), scale: usize, disp: usize) -> bool {
    insns(l, img, func)
        .iter()
        .any(|i| scaled_access(i, scale, disp))
}

#[test]
fn ui_steam_and_lua_values_match_the_game() {
    use Shows::LeaTimes;
    use game_data::caps;
    use layout::{cinematic, gsc, lui_notify, player};
    image_or_skip!(l, img);
    let rsp = |op, disp| via(op, "rsp", disp);
    let hks = caps::HKS_REQUIRE_BUF;
    let rows = [
        row(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::KEY_BINDING_NAME_BUF as u64),
            "the key binding name's buffer",
        ),
        row(
            f!(UI_DO_MODEL_STRING_REPLACEMENT),
            imm("cmp", caps::UI_STRING_INPUT_BUF as u64),
            "the model string's input bound",
        ),
        row(
            f!(UI_MODEL_ALLOCATE_NODE),
            imm("cmp", caps::UI_MODEL_KEY_BUF as u64),
            "the node key bound",
        ),
        row(
            f!(UI_MODEL_GET_MODEL_FROM_PATH_0),
            imm("cmp", caps::UI_MODEL_KEY_BUF as u64),
            "the path key bound (get, first form)",
        ),
        row(
            f!(UI_MODEL_GET_MODEL_FROM_PATH),
            imm("cmp", caps::UI_MODEL_KEY_BUF as u64),
            "the path key bound (get)",
        ),
        row(
            f!(UI_MODEL_CREATE_MODEL_FROM_PATH),
            imm("cmp", caps::UI_MODEL_KEY_BUF as u64),
            "the path key bound (create)",
        ),
        row(
            UI_MODEL_POOL_INIT,
            imm("mov", u64::from(caps::UI_MODEL_POOL_NODES)),
            "the model pool's node count",
        ),
        row(
            f!(DEMO_ADD_XANIM),
            imm("add", caps::DEMO_XANIM_RECORD as u64),
            "the XAnim record size",
        ),
        row(
            DEMO_XANIM_FIND,
            rip(DEMO_XANIM_LIST_END, 0),
            "the object after the XAnim list",
        ),
        row(f!(HKS_LOADER_C), rsp("lea", 0x20), "the C loader's buffer"),
        row(
            f!(HKS_LOADER_C),
            rsp("QWORD", 0x20 + hks),
            "the C loader's cookie after its buffer",
        ),
        row(
            f!(HKS_LOADER_C_ROOT),
            rsp("lea", 0x20),
            "the root loader's buffer",
        ),
        row(
            f!(HKS_LOADER_C_ROOT),
            rsp("QWORD", 0x20 + hks),
            "the root loader's cookie after its buffer",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("lea", 0x20),
            "the Lua loader's name buffer",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("lea", 0x20 + hks),
            "the Lua loader's path buffer after it",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("QWORD", 0x20 + 2 * hks),
            "the Lua loader's cookie after both",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("lea", 0x40),
            "require's name buffer",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("lea", 0x40 + hks),
            "require's path buffer after it",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("QWORD", 0x40 + 2 * hks),
            "require's cookie after both",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            imm("mov", hks as u64),
            "the path buffer size passed to the expander",
        ),
        row(
            f!(CINEMATIC_START_PLAYBACK),
            imm("bts", log2(cinematic::STREAM_FLAG as usize)),
            "the stream flag set for a URL",
        ),
        row(
            f!(PARAGON_ICON_LOOKUP),
            imm("imul", caps::PARAGON_ICON_MODE_STRIDE as u64),
            "the paragon icon mode stride",
        ),
        row(
            CHARACTER_INDEX_SIBLING,
            LeaTimes(3),
            "the character-index slot stride over 8",
        ),
        row(
            f!(CG_PARSE_LUI_NOTIFY),
            imm("cmp", lui_notify::COUNT_TOKEN as u64),
            "the count token's argc check",
        ),
        row(
            f!(CG_PARSE_LUI_NOTIFY),
            via(
                "QWORD",
                "rcx",
                lui_notify::COUNT_TOKEN * layout::cmd_args::ARGV_STRIDE,
            ),
            "the count token's argv entry",
        ),
        row(
            PLAYER_DATA_BYTE_GETTER,
            rip(addr::S_PLAYER_DATA_PTR, 0),
            "the player data table",
        ),
        row(
            PLAYER_DATA_BYTE_GETTER,
            access("BYTE", player::NEXT_FIELD),
            "the byte field after the name's room",
        ),
        row(
            USER_DATA_INIT,
            rip(addr::USER_DATA, 0),
            "the user-data array",
        ),
        row(
            USER_DATA_INIT,
            imm("mov", layout::player_data::CONTROLLERS as u64),
            "one user-data record per controller",
        ),
        row(
            f!(LIVE_BASE_USER_GET_NAME),
            imm("mov", player::PERSONA_NAME_BUF as u64),
            "the persona-name copy's size",
        ),
        row(
            FRIEND_NAME_GETTER,
            rip(addr::NAME_2, 0),
            "the friend persona-name copy",
        ),
        row(
            FRIEND_NAME_GETTER,
            imm("mov", player::PERSONA_NAME_BUF as u64),
            "the friend persona-name copy's size",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            via("DWORD", "rdx", gsc::EXPORT_TABLE_OFFSET),
            "the export table offset",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            via("WORD", "rdx", gsc::EXPORT_COUNT),
            "the export count",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            imm("add", gsc::EXPORT_ENTRY_SIZE as u64),
            "the export entry size",
        ),
    ];
    rows_hold(l, &img, &rows, "UI and Lua");

    use layout::character_index::{SLOT_BASE, SLOT_STRIDE};
    use layout::cmd_args::{ARGC, ARGC_STRIDE, ARGV, ARGV_STRIDE};
    const { assert!(SLOT_STRIDE == 3 * 8, "the slot is `index * 3` scaled by 8") };
    for func in [f!(FL_SOME_WEIRD_CHARACTER_INDEX), CHARACTER_INDEX_SIBLING] {
        assert!(
            shows_scaled(l, &img, func, 8, SLOT_BASE),
            "{}: no slot read at the slot base",
            func.0
        );
    }
    for func in [TLS_ARGS_READER, f!(CG_PARSE_LUI_NOTIFY)] {
        assert!(
            shows_scaled(l, &img, func, ARGC_STRIDE, ARGC),
            "{}: no argc read per nesting level",
            func.0
        );
        assert!(
            shows_scaled(l, &img, func, ARGV_STRIDE, ARGV),
            "{}: no argv read per nesting level",
            func.0
        );
    }

    let base = img.image_base();
    let link = function_insns(l, &img, addr::SCR_GSC_OBJ_LINK.0).expect("the GSC linker");
    let header = link
        .iter()
        .filter(|i| i.mnemonic() == "cmp" && i.text.contains("QWORD PTR [rip"))
        .find_map(|i| rip_rva(i, base))
        .expect("the linker's header compare");
    let want: Vec<u8> = gsc::MAGIC
        .iter()
        .copied()
        .chain([gsc::LINK_VERSION])
        .collect();
    const { assert!(gsc::MAGIC.len() == gsc::VERSION) };
    assert!(
        img.raw(header, want.len()) == Some(&want[..]),
        "the linker's header constant is not MAGIC with LINK_VERSION"
    );
    assert!(
        game_data::campaign::patch_for_version(gsc::LINK_VERSION).is_some(),
        "no campaign patch for the version the linker accepts"
    );

    let controls = [
        off(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::KEY_BINDING_NAME_BUF as u64 + 1),
        ),
        off(
            f!(UI_MODEL_ALLOCATE_NODE),
            imm("cmp", caps::UI_MODEL_KEY_BUF as u64 + 1),
        ),
        off(
            UI_MODEL_POOL_INIT,
            imm("mov", u64::from(caps::UI_MODEL_POOL_NODES) + 1),
        ),
        off(
            f!(DEMO_ADD_XANIM),
            imm("add", caps::DEMO_XANIM_RECORD as u64 + 1),
        ),
        off(DEMO_XANIM_FIND, rip(DEMO_XANIM_LIST_END, 1)),
        off(f!(HKS_LOADER_C), rsp("QWORD", 0x20 + hks + 1)),
        off(f!(HKS_LOADER_LUA), rsp("QWORD", 0x20 + 2 * hks + 1)),
        off(f!(HKS_REQUIRE_C_LOADER), imm("mov", hks as u64 + 1)),
        off(
            f!(CINEMATIC_START_PLAYBACK),
            imm("bts", log2(cinematic::STREAM_FLAG as usize) + 1),
        ),
        off(
            f!(PARAGON_ICON_LOOKUP),
            imm("imul", caps::PARAGON_ICON_MODE_STRIDE as u64 + 1),
        ),
        off(
            f!(CG_PARSE_LUI_NOTIFY),
            imm("cmp", lui_notify::COUNT_TOKEN as u64 + 1),
        ),
        off(
            PLAYER_DATA_BYTE_GETTER,
            access("BYTE", player::NEXT_FIELD + 1),
        ),
        off(
            f!(LIVE_BASE_USER_GET_NAME),
            imm("mov", player::PERSONA_NAME_BUF as u64 + 1),
        ),
        off(GSC_EXPORT_LOOKUP, via("WORD", "rdx", gsc::EXPORT_COUNT + 1)),
        off(
            GSC_EXPORT_LOOKUP,
            imm("add", gsc::EXPORT_ENTRY_SIZE as u64 + 1),
        ),
    ];
    controls_miss(l, &img, &controls);
    assert!(!shows_scaled(
        l,
        &img,
        CHARACTER_INDEX_SIBLING,
        8,
        SLOT_BASE + 1
    ));
    assert!(!shows_scaled(
        l,
        &img,
        TLS_ARGS_READER,
        ARGC_STRIDE,
        ARGC + 1
    ));
    assert!(!shows_scaled(
        l,
        &img,
        TLS_ARGS_READER,
        ARGV_STRIDE * 2,
        ARGV
    ));
}

#[test]
fn the_xanim_list_fills_its_room() {
    use game_data::caps::{DEMO_XANIM_RECORD, DEMO_XANIM_RECORDS};
    let records = addr::DEMO_XANIM_COUNT.0 + 4;
    let end = records + DEMO_XANIM_RECORDS as u32 * DEMO_XANIM_RECORD as u32;
    assert!(
        end <= DEMO_XANIM_LIST_END.0,
        "the list runs into the next object"
    );
    assert!(
        end + DEMO_XANIM_RECORD as u32 > DEMO_XANIM_LIST_END.0,
        "room for another record"
    );
}

const VCALL_WINDOW: usize = 40;

pub(super) fn calls_slot_after_load(list: &[Insn], base: u64, iface: Rva, index: usize) -> bool {
    let global = base + u64::from(iface.0);
    list.iter().enumerate().any(|(at, i)| {
        rip_target(i) == Some(global)
            && list
                .iter()
                .skip(at + 1)
                .take(VCALL_WINDOW)
                .any(|c| shows(c, &Shows::VCall(index * 8), base))
    })
}

#[test]
fn swapped_steam_slots_match_the_game_call_sites() {
    use game_data::anchors::{FRIEND_BY_INDEX_CALLER, STEAM_SLOT_CALLERS};
    use game_data::steam::{FRIENDS_GET_BY_INDEX, FRIENDS_GET_COUNT, SWAP_ORDER};
    image_or_skip!(l, img);
    let base = img.image_base();
    let insns =
        |rva: Rva| function_insns(l, &img, rva.0).unwrap_or_else(|w| panic!("0x{:X}: {w}", rva.0));
    let slot_of = |name: &str| match name {
        "GetFriendCount" => FRIENDS_GET_COUNT,
        _ => {
            SWAP_ORDER
                .iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| panic!("{name} is not swapped"))
                .index
        }
    };
    for (name, rva, iface) in STEAM_SLOT_CALLERS {
        let list = insns(rva);
        let index = slot_of(name);
        assert!(
            calls_slot_after_load(&list, base, iface, index),
            "{name}: no call through slot {index} after the interface load"
        );
        assert!(
            (iface, index + 1) == (addr::STEAM_FRIENDS_IFACE, FRIENDS_GET_BY_INDEX)
                || !calls_slot_after_load(&list, base, iface, index + 1),
            "{name}: control: slot {} matched",
            index + 1
        );
    }
    assert!(calls_slot_after_load(
        &insns(FRIEND_BY_INDEX_CALLER),
        base,
        addr::STEAM_FRIENDS_IFACE,
        FRIENDS_GET_BY_INDEX
    ));
    assert!(
        STEAM_SLOT_CALLERS
            .iter()
            .any(|c| c.2 == addr::STEAM_APPS_IFACE),
        "no call-site row through the apps interface"
    );
}

#[test]
fn every_swapped_slot_has_a_call_site_row() {
    for s in game_data::steam::SWAP_ORDER {
        let rows = game_data::anchors::STEAM_SLOT_CALLERS.iter();
        let ifaces: Vec<Rva> = rows.filter(|c| c.0 == s.name).map(|c| c.2).collect();
        assert!(
            ifaces == [s.iface] || ifaces.is_empty() && s.iface == addr::STEAM_NETWORKING_IFACE,
            "{}: call-site rows {ifaces:?}",
            s.name
        );
    }
}
