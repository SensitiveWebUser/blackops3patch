// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{HashMap, HashSet};

use game_data::addr::{self, Rva};
use game_data::anchors::{
    CRT_FSOPEN, CRT_POPEN, DVAR_SET_WORKER, DW_INSTANT_HANDLE_LOBBY_MESSAGE, HKS_IO_OPEN,
    HKS_IO_POPEN, HKS_IO_REDIRECT, LOBBY_CREATE_CALLER, LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
    TEXT_BREAK_READER, neighbour,
};
use game_data::exceptions::{REDIRECTS, RedirectAction};
use game_data::layout::lobby_vmt;
use game_data::patches::MEMORY_PATCHES;
use game_data::steam::{NETWORKING_IS_P2P_PACKET_AVAILABLE, NETWORKING_READ_P2P_PACKET};

use super::matcher::{Insn, call_setup, call_target, displacement, jmp_target, rip_target, sets};
use super::{Image, Loaded, Site, calls_slot_after_load, function_insns, loaded, skip};

const DW_LOBBY_OBJECT_SIZE: u64 = 0x630;
const READY_DVAR_HASH: u32 = 0xD1EF_F758;
const SHARE_ALL: u64 = 0x40;

#[derive(Clone, Copy)]
enum Proof {
    Names(&'static str),
    Calls(Rva),
    TailJumps(Rva),
    Reads(Rva),
    PassesInRcx(Rva, Rva),
    Registered(&'static str),
    CallsWith(Rva, &'static str, u64),
    FollowedBy(Rva),
    TailJumpsToNaming(&'static str),
    EndsRegistered(&'static str),
    Formatted(&'static str),
}

#[derive(Clone, Copy)]
enum DataProof {
    IsString(&'static str),
    ReadBeside(&'static str),
    DvarHandle(&'static str),
    DvarHandleHash(u32),
    StoredBeside(&'static str, u64),
    ReadWith(Rva),
    Allocates(u64),
    CallSlot(u32),
    VCalls(&'static [usize]),
}

macro_rules! e {
    ($name:ident) => {
        (stringify!($name), addr::$name)
    };
}

fn code_facts() -> Vec<((&'static str, Rva), Proof)> {
    use Proof::{
        Calls, CallsWith, EndsRegistered, FollowedBy, Formatted, Names, PassesInRcx, Reads,
        Registered, TailJumps, TailJumpsToNaming,
    };
    vec![
        (e!(G_CLIENT_COMMAND), Names("follownextalive")),
        (e!(LIVE_SYSTEM_INFO), Names("MENU_SYSINFO_NAT_TYPE_STRICT")),
        (e!(SYS_ERROR), Names("sys_error")),
        (e!(HK_VISUAL_DEBUGGER_SERVE), Names("hkVisualDebugger.cpp")),
        (e!(CINEMATIC_START_PLAYBACK), Names("https://")),
        (e!(HKS_LOADER_C), Names("cpath")),
        (e!(HKS_LOADER_C_ROOT), Names("cpath")),
        (e!(HKS_REQUIRE_C_LOADER), Names("luaopen_")),
        (e!(HKS_LOADER_LUA), Registered("Lua loader")),
        (e!(HKS_LOADER_C), Registered("C loader")),
        (e!(HKS_LOADER_C_ROOT), Registered("All-in-one loader")),
        (
            e!(LIVE_INVITES_ACCEPT_INVITE),
            Names("PLATFORM_DIFFEXE_NOT_FRIEND_NOT_JOINABLE"),
        ),
        (
            e!(LIVE_STEAM_INIT_SERVER),
            Names("PLATFORM_COULDNT_INIT_STEAM_SERVER"),
        ),
        (e!(SCR_ADD_STRING), Names("Internal script stack overflow")),
        (e!(STEAM_GS_CONTEXT_INIT), Names("SteamGameServer012")),
        (e!(UI_COUNT_TEXT_LINES), EndsRegistered("GetNumTextLines")),
        (e!(CON_PRINT_TEXT), Calls(TEXT_BREAK_READER.1)),
        (e!(SCR_ADD_STRING), Calls(addr::SYS_ERROR)),
        (e!(UI_MODEL_ALLOCATE_NODE), Calls(addr::SYS_ERROR)),
        (
            e!(CL_SWITCH_STATE_IDLE_UPDATE),
            Calls(addr::CL_GET_CONFIG_STRING),
        ),
        (e!(CL_STORE_CONFIG_STRING), Calls(addr::QMEMCPY)),
        (
            e!(DW_INSTANT_DISPATCH_MESSAGE),
            Calls(addr::MSG_BEGIN_READING),
        ),
        (
            e!(DW_INSTANT_DISPATCH_MESSAGE),
            Calls(addr::MSG_INIT_READ_ONLY),
        ),
        (
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            Calls(addr::LOBBY_MSG_HANDLE_IM),
        ),
        (DW_INSTANT_HANDLE_LOBBY_MESSAGE, Calls(addr::MSG_READ_DATA)),
        (
            e!(DW_INSTANT_SEND_MESSAGE),
            Calls(addr::DW_INSTANT_DISPATCH_MESSAGE),
        ),
        (e!(G_CLIENT_COMMAND), Calls(addr::CMD_MENU_RESPONSE_F)),
        (
            e!(G_CLIENT_COMMAND),
            Calls(addr::CMD_MENU_RESPONSE_CACHED_F),
        ),
        (e!(G_CLIENT_COMMAND), Calls(addr::I_STRICMP)),
        (e!(G_CLIENT_COMMAND), Calls(addr::SV_CMD_ARGV_BUFFER)),
        (
            e!(CMD_MENU_RESPONSE_CACHED_F),
            Calls(addr::BG_CACHE_GET_EVENT_STRING_NAME_FOR_INDEX),
        ),
        (
            e!(CMD_MENU_RESPONSE_CACHED_F),
            Calls(addr::BG_CACHE_GET_SCRIPT_MENU_NAME_FOR_INDEX),
        ),
        (e!(CMD_MENU_RESPONSE_CACHED_F), Calls(addr::SCR_ADD_STRING)),
        (
            e!(CMD_MENU_RESPONSE_CACHED_F),
            Calls(addr::SCR_EXEC_ENT_THREAD),
        ),
        (e!(CMD_MENU_RESPONSE_CACHED_F), Calls(addr::SCR_FREE_THREAD)),
        (e!(CMD_MENU_RESPONSE_F), Calls(addr::CBUF_ADD_TEXT)),
        (e!(CMD_MENU_RESPONSE_F), Calls(addr::LOBBY_HOST_IS_HOST)),
        (e!(HKS_LOADER_C), Calls(addr::HKS_REQUIRE_C_LOADER)),
        (e!(HKS_LOADER_C_ROOT), Calls(addr::HKS_REQUIRE_C_LOADER)),
        (e!(HKS_LOADER_C_ROOT), Calls(addr::HKS_OBJECT_TO_STRING)),
        (e!(HKS_LOADER_LUA), Calls(addr::HKS_EXPAND_PATH_TEMPLATE)),
        (
            e!(HKS_REQUIRE_C_LOADER),
            Calls(addr::HKS_EXPAND_PATH_TEMPLATE),
        ),
        (e!(HKS_EXPAND_PATH_TEMPLATE), Calls(addr::QMEMCPY)),
        (
            e!(LIVE_SYSTEM_INFO),
            Calls(addr::LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION),
        ),
        (
            e!(LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION),
            Calls(addr::LOBBY_SESSION_GET_SESSION),
        ),
        (
            e!(LIVE_INVITES_SEND_JOIN_INFO),
            Calls(addr::DW_INSTANT_SEND_MESSAGE),
        ),
        (e!(LIVE_INVITES_ACCEPT_INVITE), Calls(addr::CBUF_ADD_TEXT)),
        (
            e!(LIVE_STEAM_INIT_SERVER),
            Calls(addr::STEAM_GS_CONTEXT_INIT),
        ),
        (e!(LIVE_USER_GET_NAME), Calls(addr::LIVE_BASE_USER_GET_NAME)),
        (e!(LIVE_USER_GET_NAME), Calls(addr::MEMSET)),
        (e!(LOBBY_CLIENT_CONTENT_HANDLER), Calls(addr::MEMSET)),
        (
            e!(LOBBY_MSG_RW_PREP_WRITE_MSG),
            Calls(addr::LOBBY_TYPES_GET_MSG_TYPE_NAME),
        ),
        (
            e!(LOBBY_MSG_RW_PRINT_MESSAGE),
            Calls(addr::LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE),
        ),
        (
            e!(LOBBY_MSG_RW_PREP_READ_MSG),
            Calls(addr::LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE),
        ),
        (
            e!(LOBBY_MSG_HANDLE_IM),
            Calls(addr::LOBBY_MSG_RW_PREP_READ_DATA),
        ),
        (
            e!(LOBBY_MSG_RW_PREP_READ_DATA),
            TailJumps(addr::LOBBY_MSG_RW_PREP_READ_MSG),
        ),
        (
            e!(LOBBY_HOST_IS_HOST),
            Calls(addr::LOBBY_SESSION_FOR_TYPE_0D),
        ),
        (
            LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
            Calls(addr::NET_FRAGMENT_SEND),
        ),
        (
            e!(UI_MODEL_GET_MODEL_FROM_PATH_0),
            Calls(addr::UI_MODEL_ALLOCATE_NODE),
        ),
        (
            e!(UI_MODEL_CREATE_MODEL_FROM_PATH),
            Calls(addr::UI_MODEL_ALLOCATE_NODE),
        ),
        (e!(NET_BUNDLE_SEND), Calls(addr::NET_SEND_PACKET)),
        (e!(NET_GET_PACKET), Calls(addr::SYS_VERIFY_PACKET_CHECKSUM)),
        (e!(SYS_VERIFY_PACKET_CHECKSUM), Calls(addr::SYS_CHECKSUM)),
        (e!(SV_EXECUTE_CLIENT_MESSAGE), Calls(addr::SV_DROP_CLIENT)),
        (e!(EXEC_LUA_CMD), Calls(addr::SYS_GET_TLS)),
        (e!(CL_CONNECTIONLESS_CMD), Calls(addr::SYS_GET_TLS)),
        (e!(PARAGON_ICON_IMAGE), Calls(addr::PARAGON_ICON_LOOKUP)),
        (e!(PARAGON_ICON_NAME), Calls(addr::PARAGON_ICON_LOOKUP)),
        (e!(CL_GET_CONFIG_STRING), Reads(addr::CONFIGSTRING_BUFFER)),
        (e!(CL_STORE_CONFIG_STRING), Reads(addr::CONFIGSTRING_BUFFER)),
        (e!(PARAGON_ICON_LOOKUP), Reads(addr::PARAGON_ICON_TABLE)),
        (
            e!(CMD_MENU_RESPONSE_CACHED_F),
            Reads(addr::MENU_RESPONSE_SCRIPT_FN),
        ),
        (
            e!(CMD_MENU_RESPONSE_F),
            Reads(addr::MENU_RESPONSE_SCRIPT_FN),
        ),
        (e!(CMD_MENU_RESPONSE_CACHED_F), Reads(addr::SV_CMD_ARGC)),
        (e!(SV_CMD_ARGV_BUFFER), Reads(addr::SV_CMD_NESTING)),
        (
            e!(LIVE_INVITES_ACCEPT_INVITE),
            Reads(addr::MAIN_THREAD_RAND_TARGET),
        ),
        (
            e!(LIVE_INVITES_JOIN_MESSAGE_ACTION),
            Reads(addr::MAIN_THREAD_RAND_TARGET),
        ),
        (e!(LIVE_BASE_USER_GET_NAME), Reads(addr::NAME_1)),
        (
            e!(LIVE_BASE_USER_GET_NAME),
            Reads(addr::STEAM_FRIENDS_IFACE),
        ),
        (e!(UI_BROWSER_OPEN), Reads(addr::STEAM_FRIENDS_IFACE)),
        (e!(LOBBY_CREATE_AGAIN), Reads(addr::STEAM_MATCHMAKING_IFACE)),
        (
            e!(LIVE_STEAM_INIT_SERVER),
            PassesInRcx(addr::STEAM_GS_CONTEXT_INIT, addr::STEAM_GS_CONTEXT),
        ),
        (
            e!(LIVE_STEAM_INIT_SERVER),
            Reads(addr::STEAM_GS_GET_HSTEAMPIPE_IAT),
        ),
        (
            e!(STEAM_GS_P2P_PUMP),
            Reads(addr::STEAM_GS_NETWORKING_IFACE),
        ),
        (
            e!(LOBBY_JOIN_SOURCE_IP),
            Reads(addr::CONNECT_ADDRESS_STRING),
        ),
        (e!(UI_MODEL_ALLOCATE_NODE), Reads(addr::UI_MODEL_FREE_HEAD)),
        (
            e!(COM_SESSION_MODE_GET_MODE_NAME),
            Reads(addr::DATAMASK_STATE),
        ),
        (
            LOBBY_CREATE_CALLER,
            PassesInRcx(addr::LOBBY_CREATE_AGAIN, addr::LOBBY_CREATE_AGAIN_ARG),
        ),
        (e!(DVAR_NAME_HASH), FollowedBy(addr::DVAR_FIND_VAR)),
        (DVAR_SET_WORKER, Calls(addr::DVAR_NAME_HASH)),
        (DVAR_SET_WORKER, Calls(addr::DVAR_FIND_VAR)),
        (
            e!(DVAR_SET_FROM_STRING_BY_NAME),
            CallsWith(DVAR_SET_WORKER.1, "r8d", 0),
        ),
        (e!(COD_GET_BUILD_TITLE), Formatted("%s - %s%s")),
        (e!(MODS_SUBSCRIBE_UGC), EndsRegistered("Mods_SubscribeUGC")),
        (e!(HKS_PACKAGE_LOADLIB), EndsRegistered("loadlib")),
        (HKS_IO_OPEN, Registered("open")),
        (HKS_IO_OPEN, Calls(addr::HKS_IO_FILE_OPEN)),
        (HKS_IO_REDIRECT, Calls(addr::HKS_IO_FILE_OPEN)),
        (
            e!(HKS_IO_FILE_OPEN),
            CallsWith(CRT_FSOPEN.1, "r8d", SHARE_ALL),
        ),
        (e!(HKS_IO_LINES), Registered("lines")),
        (e!(HKS_IO_LINES), CallsWith(CRT_FSOPEN.1, "r8d", SHARE_ALL)),
        (e!(HKS_PROFILE_MEMORY_STATS), Registered("memorystats")),
        (e!(HKS_PROFILE_GRAPH_HEAP), Registered("graphheap")),
        (CRT_POPEN, Names("cmd.exe")),
        (HKS_IO_POPEN, Registered("popen")),
        (HKS_IO_POPEN, Calls(addr::HKS_IO_PROCESS_OPEN)),
        (e!(HKS_IO_PROCESS_OPEN), Calls(CRT_POPEN.1)),
        (e!(VOICE_PACKET_PROCESS), TailJumpsToNaming("voice.wav")),
        (e!(VOICE_PACKET_DISPATCH), Calls(addr::VOICE_PACKET_PROCESS)),
        (
            e!(LOBBY_MSG_RW_PACKAGE_ARRAY_START),
            FollowedBy(addr::LOBBY_MSG_RW_PACKAGE_ELEMENT),
        ),
    ]
}

fn data_facts() -> Vec<((&'static str, Rva), DataProof)> {
    use DataProof::{
        Allocates, CallSlot, DvarHandle, DvarHandleHash, IsString, ReadBeside, ReadWith,
        StoredBeside, VCalls,
    };
    vec![
        (
            e!(EXE_LOST_RELIABLE_COMMANDS),
            IsString("EXE_LOSTRELIABLECOMMANDS"),
        ),
        (
            e!(COM_ERROR_MESSAGE),
            ReadBeside("Com_Error called within a task success/failure callback"),
        ),
        (e!(USERMAP_NAME), ReadBeside("ModsGlobal.update")),
        (e!(MODS_LOADED_MOD_NAME), ReadBeside("ModsGlobal.update")),
        (e!(DVAR_G_ALLOWVOTE), DvarHandle("g_allowvote")),
        (
            e!(DVAR_UI_ERROR_CALLSTACK_SHIP),
            DvarHandle("ui_error_callstack_ship"),
        ),
        (e!(ARXAN_READY_SIGNAL), DvarHandleHash(READY_DVAR_HASH)),
        (
            e!(S_RUNNING_UI_LEVEL),
            StoredBeside("EXE_DISCONNECTEDFROMOWNLISTENSERVER", 1),
        ),
        (e!(S_RUNNING_UI_LEVEL), ReadWith(addr::ARXAN_READY_SIGNAL)),
        (e!(DW_LOBBY), Allocates(DW_LOBBY_OBJECT_SIZE)),
        (e!(UPDATE_PRELOAD_IDLE_FN), CallSlot(8)),
        (
            e!(STEAM_NETWORKING_IFACE),
            VCalls(&[
                NETWORKING_IS_P2P_PACKET_AVAILABLE,
                NETWORKING_READ_P2P_PACKET,
            ]),
        ),
    ]
}

const PINNED_ELSEWHERE: &[(&str, &str)] = &[
    ("ACTIVE_CLIENT_POOL", LAYOUT),
    ("CG_LOCALIZE_MESSAGE_FORMATTER", CAPS),
    ("CG_PARSE_LUI_NOTIFY", NET_BOUNDS),
    ("CL_CONNECTIONS_PTR", RUNTIME),
    ("CL_CONNECTION_STATE", RUNTIME),
    ("CL_SYSTEM_INFO_SET_RETURN", SERVER_DVARS),
    ("CONFIG_DVAR_TABLE", SERVER_DVARS),
    ("DEMO_ADD_XANIM", LAYOUT),
    ("DEMO_XANIM_COUNT", LAYOUT),
    ("FASTFILE_CHUNK_UNPACK", FASTFILE_CHUNK),
    ("FL_SOME_WEIRD_CHARACTER_INDEX", UI_VALUES),
    ("LIVE_PRESENCE_SERIALIZE", LAYOUT),
    ("LOBBY_AGREEMENT_RESPONSE_HANDLER", HANDLER_TABLES),
    ("LOAD_RESOLVE_ADDRESS", ASSET_STREAM),
    ("LOAD_RESOLVE_ALIAS", ASSET_STREAM),
    ("LOAD_STREAM", ASSET_STREAM),
    ("LOAD_STREAM_BLOCKS", ASSET_STREAM),
    ("LOAD_STREAM_DEFERRED", ASSET_STREAM),
    ("LOAD_STREAM_INDEX", ASSET_STREAM),
    ("LOBBY_CLIENT_DISCONNECT_HANDLER", FIELD_ROWS),
    ("LOBBY_CLIENT_RELIABLE_HANDLER", HANDLER_TABLES),
    ("LOBBY_HOST_DISCONNECT_HANDLER", HANDLER_TABLES),
    ("LOBBY_HOST_REMOVE_MEMBER", REMOVAL),
    ("LOBBY_MIGRATE_START_HANDLER", FIELD_ROWS),
    ("LOBBY_MIGRATE_TEST_HANDLER", FIELD_ROWS),
    ("LOBBY_RELIABLE_REMOVE_RETURN", REMOVAL),
    ("LOBBY_MSG_RW_PACKAGE_BOOL", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_FLOAT", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_GLOB", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_INT", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_SHORT", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_STRING", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_UCHAR", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_UINT", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_UINT64", FIELD_ROWS),
    ("LOBBY_MSG_RW_PACKAGE_XUID", FIELD_ROWS),
    ("LOBBY_PEER_INFO_HANDLER", FIELD_ROWS),
    ("LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM", LAYOUT),
    ("LUA_ENGINE_OPEN_URL", RUNTIME),
    (
        "MSG_MUTABLE_CLIENT_INFO_PACKAGE",
        "the_mutable_client_info_size_covers_every_field_its_packager_writes",
    ),
    ("MSG_READ_BYTE", LAYOUT),
    ("NAME_2", UI_VALUES),
    ("NAME_BUFFER", "the_name_buffer_is_a_member_records_name"),
    ("NET_FRAGMENT_ASSEMBLE", CAPS),
    ("P2P_SEND_INSTANT", CAPS),
    ("SCRVM_ERROR", RUNTIME),
    ("SCRVM_ERROR_MESSAGES", RUNTIME),
    ("SCRVM_FATAL_FLAGS", RUNTIME),
    ("SCRVM_FS", RUNTIME),
    ("SCRVM_RUNTIME_ERROR", RUNTIME),
    ("SCR_GSC_OBJ_LINK", UI_VALUES),
    ("SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING", UI_VALUES),
    (
        "STEAM_APPS_IFACE",
        "swapped_steam_slots_match_the_game_call_sites",
    ),
    (
        "STEAM_P2P_DISPATCH",
        "lobby_message_layouts_agree_with_their_readers",
    ),
    ("SV_SERVER_ID", LAYOUT),
    (
        "SYS_ERROR_REQUESTED_MESSAGE",
        "sys_error_format_buffers_are_the_games",
    ),
    ("S_PLAYER_DATA_PTR", LAYOUT),
    ("UI_DO_MODEL_STRING_REPLACEMENT", UI_VALUES),
    ("UI_MODEL_GET_MODEL_FROM_PATH", UI_VALUES),
    ("USER_DATA", UI_VALUES),
    ("XASSET_POOLS", RUNTIME),
];
const ASSET_STREAM: &str = "asset_stream_layout_agrees_with_the_loader";
const FASTFILE_CHUNK: &str = "fastfile_chunk_layout_agrees_with_the_unpacker_and_the_reader";
const LAYOUT: &str = "layout_offsets_agree_with_the_instructions_that_use_them";
const CAPS: &str = "enforced_size_limits_match_the_game_caps";
const NET_BOUNDS: &str = "net_bounds_and_flags_match_the_game";
const RUNTIME: &str = "runtime_layout_values_agree_with_the_instructions_that_use_them";
const UI_VALUES: &str = "ui_steam_and_lua_values_match_the_game";
const FIELD_ROWS: &str = "field_rows_agree_with_the_readers_that_package_them";
const SERVER_DVARS: &str = "server_dvar_routes_and_the_saved_table_match_the_game";
const REMOVAL: &str = "a_reliable_disconnect_bit_reaches_the_hooked_removal";
const HANDLER_TABLES: &str = "lobby_handler_tables_dispatch_the_pinned_types";

const UNPROVABLE: &[(&str, &str)] = &[(
    "NAME_0",
    "no instruction names it: it lies inside a lobby member record, at no known field",
)];

const TEST_SOURCES: [&str; 7] = [
    include_str!("asset_stream_pins.rs"),
    include_str!("fastfile_chunk_pins.rs"),
    include_str!("../real_image.rs"),
    include_str!("layout_pins.rs"),
    include_str!("net_pins.rs"),
    include_str!("runtime_layout.rs"),
    include_str!("site_pins.rs"),
];

const DVAR_HASH_BASIS: u32 = 0x4B9A_CE2F;
const FNV_PRIME: u32 = 0x0100_0193;

pub(super) fn dvar_hash(name: &str) -> u32 {
    name.bytes().chain([0]).fold(DVAR_HASH_BASIS, |h, c| {
        (h ^ u32::from(c.to_ascii_lowercase())).wrapping_mul(FNV_PRIME)
    })
}

fn refs(list: &[Insn], base: u64, target: Rva) -> bool {
    list.iter()
        .any(|i| rip_target(i) == Some(base + u64::from(target.0)))
}

struct Index {
    copies: HashMap<&'static str, Vec<u32>>,
    sites: HashMap<u32, Vec<u32>>,
    registered: HashMap<&'static str, Vec<u32>>,
}

impl Index {
    fn build(
        img: &Image,
        strings: &[&'static str],
        targets: &[u32],
        tables: &[&'static str],
    ) -> Self {
        let copies: HashMap<_, _> = strings
            .iter()
            .chain(tables)
            .map(|&s| (s, img.cstr_copies(s.as_bytes())))
            .collect();
        let base = img.image_base();
        let registered = tables
            .iter()
            .map(|&name| {
                let fns = copies[name]
                    .iter()
                    .flat_map(|&c| img.qword_slots_in(base + u64::from(c), true))
                    .filter_map(|slot| {
                        let q = img.bytes_at(slot.checked_add(8)?, 8)?;
                        let p = u64::from_le_bytes(<[u8; 8]>::try_from(q).ok()?);
                        u32::try_from(p.checked_sub(base)?).ok()
                    })
                    .collect();
                (name, fns)
            })
            .collect();
        let wanted: HashSet<u32> = copies
            .values()
            .flatten()
            .copied()
            .chain(targets.iter().copied())
            .collect();
        Self {
            copies,
            sites: img.disp32_sites(&wanted),
            registered,
        }
    }

    fn functions_at(&self, img: &Image, target: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .sites
            .get(&target)
            .into_iter()
            .flatten()
            .filter_map(|&d| match img.site(d) {
                Site::Code { chunk, unwind, .. } => {
                    Some(unwind.map_or(chunk.begin, |u| u.root.begin))
                }
                Site::Unverifiable { .. } => None,
            })
            .collect();
        out.dedup();
        out
    }

    fn functions_naming(&self, img: &Image, s: &str) -> Vec<u32> {
        self.copies
            .get(s)
            .into_iter()
            .flatten()
            .flat_map(|&c| self.functions_at(img, c))
            .collect()
    }

    fn any_holds(
        l: &Loaded,
        img: &Image,
        funcs: Vec<u32>,
        holds: impl Fn(&[Insn]) -> bool,
    ) -> bool {
        funcs
            .into_iter()
            .any(|f| function_insns(l, img, f).is_ok_and(|list| holds(&list)))
    }
}

fn puts(setup: &[Insn], dst: &str, imm: u64) -> bool {
    let zeroes = format!("{dst},{dst}");
    sets(setup, dst, imm)
        || (imm == 0
            && setup.iter().any(|i| {
                i.mnemonic() == "xor" && i.text.split_whitespace().nth(1) == Some(zeroes.as_str())
            }))
}

fn has_operands(i: &Insn, mnemonic: &str, ops: &str) -> bool {
    i.mnemonic() == mnemonic && i.text.split_whitespace().nth(1) == Some(ops)
}

fn next_call(list: &[Insn], at: usize) -> Option<usize> {
    (at + 1..list.len()).find(|&j| list.get(j).is_some_and(|i| i.mnemonic() == "call"))
}

fn formats_result(list: &[Insn], base: u64, entry: u32, fmt: &[u64]) -> bool {
    list.iter().enumerate().any(|(at, i)| {
        call_target(i, base) == Some(entry)
            && next_call(list, at).is_some_and(|next| {
                let setup = call_setup(list, next);
                setup.iter().any(|s| has_operands(s, "mov", "rdx,rax"))
                    && setup.iter().any(|s| {
                        s.mnemonic() == "lea"
                            && s.text.contains("rcx,")
                            && rip_target(s).is_some_and(|a| fmt.contains(&a))
                    })
            })
    })
}

fn last_transfer(list: &[Insn], base: u64) -> Option<u32> {
    let own: HashSet<u32> = list.iter().map(|i| i.rva).collect();
    list.iter().rev().find_map(|i| {
        call_target(i, base)
            .or_else(|| jmp_target(i, base))
            .filter(|t| !own.contains(t))
    })
}

fn calls_through_slot(list: &[Insn], base: u64, entry: u32, disp: u32) -> bool {
    let Some(table) = entry.checked_sub(disp) else {
        return false;
    };
    list.iter()
        .filter(|i| i.mnemonic() == "lea" && rip_target(i) == Some(base + u64::from(table)))
        .filter_map(|i| {
            i.text
                .split_whitespace()
                .nth(1)?
                .split_once(',')
                .map(|(r, _)| r)
        })
        .any(|reg| {
            let operand = format!("PTR [{reg}+");
            list.iter().any(|c| {
                c.mnemonic() == "call"
                    && c.text.contains(&operand)
                    && displacement(&c.text) == Some(u64::from(disp))
            })
        })
}

fn code_problem(l: &Loaded, img: &Image, ix: &Index, func: Rva, proof: Proof) -> Option<String> {
    let base = img.image_base();
    if let Proof::Names(s) = proof {
        return (!ix.functions_naming(img, s).contains(&func.0))
            .then(|| format!("does not name {s:?}"));
    }
    match proof {
        Proof::FollowedBy(next) => {
            return (!Index::any_holds(l, img, ix.functions_at(img, func.0), |list| {
                list.iter().enumerate().any(|(at, i)| {
                    call_target(i, base) == Some(func.0)
                        && next_call(list, at)
                            .and_then(|n| list.get(n))
                            .is_some_and(|n| call_target(n, base) == Some(next.0))
                })
            }))
            .then(|| String::from("no caller calls the next entry straight after"));
        }
        Proof::EndsRegistered(name) => {
            let fns = ix.registered.get(name).cloned().unwrap_or_default();
            return (!Index::any_holds(l, img, fns, |list| {
                last_transfer(list, base) == Some(func.0)
            }))
            .then(|| format!("{name:?} does not end here"));
        }
        Proof::Formatted(fmt) => {
            let copies: Vec<u64> = ix
                .copies
                .get(fmt)
                .into_iter()
                .flatten()
                .map(|&c| base + u64::from(c))
                .collect();
            return (!Index::any_holds(l, img, ix.functions_naming(img, fmt), |list| {
                formats_result(list, base, func.0, &copies)
            }))
            .then(|| format!("no call formats its result with {fmt:?}"));
        }
        _ => {}
    }
    if let Proof::Registered(name) = proof {
        let copies = ix.copies.get(name).cloned().unwrap_or_default();
        let named = img
            .qword_slots(base + u64::from(func.0))
            .iter()
            .any(|&slot| {
                slot.checked_sub(8)
                    .and_then(|n| img.bytes_at(n, 8))
                    .and_then(|q| <[u8; 8]>::try_from(q).ok())
                    .map(u64::from_le_bytes)
                    .is_some_and(|p| copies.iter().any(|&c| p == base + u64::from(c)))
            });
        return (!named).then(|| format!("is not listed as {name:?}"));
    }
    let list = match function_insns(l, img, func.0) {
        Ok(list) => list,
        Err(why) => return Some(why),
    };
    let ok = match proof {
        Proof::Names(_)
        | Proof::Registered(_)
        | Proof::FollowedBy(_)
        | Proof::EndsRegistered(_)
        | Proof::Formatted(_) => true,
        Proof::Calls(t) => list.iter().any(|i| call_target(i, base) == Some(t.0)),
        Proof::TailJumps(t) => list.iter().any(|i| jmp_target(i, base) == Some(t.0)),
        Proof::Reads(t) => refs(&list, base, t),
        Proof::PassesInRcx(callee, arg) => list.iter().enumerate().any(|(at, i)| {
            call_target(i, base) == Some(callee.0)
                && call_setup(&list, at).iter().any(|s| {
                    s.mnemonic() == "lea"
                        && s.text.contains("rcx,")
                        && rip_target(s) == Some(base + u64::from(arg.0))
                })
        }),
        Proof::CallsWith(callee, reg, imm) => list.iter().enumerate().any(|(at, i)| {
            call_target(i, base) == Some(callee.0) && puts(call_setup(&list, at), reg, imm)
        }),
        Proof::TailJumpsToNaming(s) => {
            let named = ix.functions_naming(img, s);
            list.iter()
                .any(|i| jmp_target(i, base).is_some_and(|t| named.contains(&t)))
        }
    };
    (!ok).then(|| String::from("no instruction shows it"))
}

fn dvar_handle_problem(
    l: &Loaded,
    img: &Image,
    ix: &Index,
    handle: Rva,
    hash: u32,
) -> Option<String> {
    let base = img.image_base();
    let target = base + u64::from(handle.0);
    for f in ix.functions_at(img, handle.0) {
        let Ok(list) = function_insns(l, img, f) else {
            continue;
        };
        for (s, insn) in list.iter().enumerate() {
            let stores_rax = insn.mnemonic() == "mov"
                && rip_target(insn) == Some(target)
                && insn
                    .text
                    .split('#')
                    .next()
                    .is_some_and(|t| t.trim_end().ends_with(",rax"));
            if !stores_rax {
                continue;
            }
            let Some(c) = (0..s)
                .rev()
                .find(|&j| list.get(j).is_some_and(|i| i.mnemonic() == "call"))
            else {
                continue;
            };
            if sets(call_setup(&list, c), "ecx", u64::from(hash)) {
                return None;
            }
        }
    }
    Some(format!("no stored registration passes hash {hash:#x}"))
}

fn data_problem(
    l: &Loaded,
    img: &Image,
    ix: &Index,
    entry: Rva,
    proof: DataProof,
) -> Option<String> {
    match proof {
        DataProof::IsString(s) => {
            let mut want = s.as_bytes().to_vec();
            want.push(0);
            (img.bytes_at(entry.0, want.len()) != Some(want.as_slice()))
                .then(|| format!("does not hold {s:?}"))
        }
        DataProof::ReadBeside(s) => {
            let base = img.image_base();
            let fns = ix.functions_naming(img, s);
            (!fns
                .iter()
                .any(|&f| function_insns(l, img, f).is_ok_and(|list| refs(&list, base, entry))))
            .then(|| format!("no function naming {s:?} reads it"))
        }
        DataProof::DvarHandle(name) => dvar_handle_problem(l, img, ix, entry, dvar_hash(name)),
        DataProof::DvarHandleHash(hash) => dvar_handle_problem(l, img, ix, entry, hash),
        DataProof::StoredBeside(s, imm) => {
            let target = img.image_base() + u64::from(entry.0);
            let value = format!(",{imm:#x}");
            (!Index::any_holds(l, img, ix.functions_naming(img, s), |list| {
                list.iter().any(|i| {
                    i.mnemonic() == "mov"
                        && rip_target(i) == Some(target)
                        && i.text
                            .split('#')
                            .next()
                            .is_some_and(|t| t.trim_end().ends_with(&value))
                })
            }))
            .then(|| format!("no function naming {s:?} stores {imm:#x} here"))
        }
        DataProof::ReadWith(other) => {
            let base = img.image_base();
            (!Index::any_holds(l, img, ix.functions_at(img, other.0), |list| {
                refs(list, base, entry)
            }))
            .then(|| String::from("no function reading the other entry reads it"))
        }
        DataProof::Allocates(size) => {
            let base = img.image_base();
            (!Index::any_holds(l, img, ix.functions_at(img, entry.0), |list| {
                refs(list, base, entry)
                    && list.iter().enumerate().any(|(at, i)| {
                        i.mnemonic() == "call" && sets(call_setup(list, at), "ecx", size)
                    })
            }))
            .then(|| format!("no function loading it allocates {size:#x} bytes"))
        }
        DataProof::CallSlot(disp) => {
            let base = img.image_base();
            let funcs = entry
                .0
                .checked_sub(disp)
                .map(|t| ix.functions_at(img, t))
                .unwrap_or_default();
            (!Index::any_holds(l, img, funcs, |list| {
                calls_through_slot(list, base, entry.0, disp)
            }))
            .then(|| format!("no call goes through it as slot +{disp:#x}"))
        }
        DataProof::VCalls(slots) => {
            let base = img.image_base();
            (!Index::any_holds(l, img, ix.functions_at(img, entry.0), |list| {
                slots
                    .iter()
                    .all(|&s| calls_slot_after_load(list, base, entry, s))
            }))
            .then(|| format!("no function loading it calls slots {slots:?}"))
        }
    }
}

fn lookups(
    code: &[((&str, Rva), Proof)],
    data: &[((&str, Rva), DataProof)],
) -> (Vec<&'static str>, Vec<u32>, Vec<&'static str>) {
    let mut strings = Vec::new();
    let mut targets = Vec::new();
    let mut tables = Vec::new();
    let both = |r: u32| [r, r + 1];
    for &((_, rva), p) in code {
        match p {
            Proof::Names(s)
            | Proof::Registered(s)
            | Proof::TailJumpsToNaming(s)
            | Proof::Formatted(s) => strings.push(s),
            Proof::EndsRegistered(s) => tables.push(s),
            Proof::FollowedBy(_) => targets.extend(both(rva.0)),
            _ => {}
        }
    }
    for &((_, rva), p) in data {
        match p {
            DataProof::ReadBeside(s) | DataProof::StoredBeside(s, _) => strings.push(s),
            DataProof::DvarHandle(_)
            | DataProof::DvarHandleHash(_)
            | DataProof::Allocates(_)
            | DataProof::VCalls(_) => targets.extend(both(rva.0)),
            DataProof::CallSlot(d) => targets.extend(both(rva.0 - d)),
            DataProof::ReadWith(other) => targets.push(other.0),
            DataProof::IsString(_) => {}
        }
    }
    (strings, targets, tables)
}

fn code_neighbours() -> Vec<(&'static str, Rva, Proof)> {
    use Proof::{CallsWith, EndsRegistered, FollowedBy, Formatted, TailJumpsToNaming};
    vec![
        (
            "the set-by-name sibling",
            neighbour::DVAR_SET_BY_NAME_SIBLING,
            CallsWith(DVAR_SET_WORKER.1, "r8d", 0),
        ),
        (
            "the call before the build title",
            neighbour::BEFORE_BUILD_TITLE,
            Formatted("%s - %s%s"),
        ),
        (
            "HKS_OBJECT_TO_STRING, also called by the binding",
            addr::HKS_OBJECT_TO_STRING,
            EndsRegistered("Mods_SubscribeUGC"),
        ),
        (
            "the opener behind io.popen",
            addr::HKS_IO_PROCESS_OPEN,
            CallsWith(CRT_FSOPEN.1, "r8d", SHARE_ALL),
        ),
        (
            "the int packager",
            addr::LOBBY_MSG_RW_PACKAGE_INT,
            FollowedBy(addr::LOBBY_MSG_RW_PACKAGE_ELEMENT),
        ),
        (
            "the voice handler's client lookup",
            addr::LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM,
            TailJumpsToNaming("voice.wav"),
        ),
    ]
}

fn data_neighbours() -> Vec<(&'static str, Rva, DataProof)> {
    use DataProof::{CallSlot, DvarHandleHash, VCalls};
    vec![
        (
            "the ui_enabled handle registered just before",
            neighbour::UI_ENABLED_HANDLE,
            DvarHandleHash(READY_DVAR_HASH),
        ),
        (
            "the state's enter slot, called through a register",
            Rva(addr::UPDATE_PRELOAD_IDLE_FN.0 - 8),
            CallSlot(0),
        ),
        (
            "the apps interface",
            addr::STEAM_APPS_IFACE,
            VCalls(&[
                NETWORKING_IS_P2P_PACKET_AVAILABLE,
                NETWORKING_READ_P2P_PACKET,
            ]),
        ),
    ]
}

#[test]
fn address_entries_have_identity_proofs() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let code = code_facts();
    let data = data_facts();
    let (mut strings, mut targets, tables) = lookups(&code, &data);
    for (_, rva, p) in code_neighbours() {
        let (s, t, _) = lookups(&[(("", rva), p)], &[]);
        strings.extend(s);
        targets.extend(t);
    }
    for (_, rva, p) in data_neighbours() {
        let (s, t, _) = lookups(&[], &[(("", rva), p)]);
        strings.extend(s);
        targets.extend(t);
    }
    let ix = Index::build(&img, &strings, &targets, &tables);
    let mut bad: Vec<String> = code
        .iter()
        .filter_map(|&((n, rva), p)| {
            code_problem(l, &img, &ix, rva, p).map(|w| format!("{n}: {w}"))
        })
        .chain(data.iter().filter_map(|&((n, rva), p)| {
            data_problem(l, &img, &ix, rva, p).map(|w| format!("{n}: {w}"))
        }))
        .collect();
    let hash_rows = [
        super::Expect {
            func: e!(DVAR_NAME_HASH),
            shows: super::Shows::Imm {
                mnemonic: "xor",
                imm: u64::from(DVAR_HASH_BASIS),
            },
            proves: "the dvar hash basis",
        },
        super::Expect {
            func: e!(DVAR_NAME_HASH),
            shows: super::Shows::Imm {
                mnemonic: "imul",
                imm: u64::from(FNV_PRIME),
            },
            proves: "the dvar hash prime",
        },
    ];
    bad.extend(super::check(l, &img, &hash_rows));
    assert!(
        bad.is_empty(),
        "{} proofs off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    assert!(
        (lobby_vmt::OBJECT_FROM_DW_LOBBY as u64) + 8 <= DW_LOBBY_OBJECT_SIZE,
        "the listener pointer lies outside the lobby object"
    );

    let shift = |r: Rva| Rva(r.0 + 1);
    for (i, &((n, rva), p)) in code.iter().enumerate() {
        let other_subject = code
            .iter()
            .cycle()
            .skip(i + 1)
            .find(|((_, r), _)| *r != rva)
            .map_or(rva, |((_, r), _)| *r);
        let wrong = match p {
            Proof::Names(s) => {
                let other = code
                    .iter()
                    .cycle()
                    .skip(i + 1)
                    .find(|(_, q)| !matches!(q, Proof::Names(t) if *t == s))
                    .map(|((_, r), _)| *r)
                    .unwrap_or(rva);
                (other, Proof::Names(s))
            }
            Proof::Registered(s) => {
                let other = code
                    .iter()
                    .cycle()
                    .skip(i + 1)
                    .find(|(_, q)| matches!(q, Proof::Registered(t) if *t != s))
                    .map(|((_, r), _)| *r)
                    .unwrap_or(rva);
                (other, Proof::Registered(s))
            }
            Proof::Calls(t) => (rva, Proof::Calls(shift(t))),
            Proof::TailJumps(t) => (rva, Proof::TailJumps(shift(t))),
            Proof::Reads(t) => (rva, Proof::Reads(shift(t))),
            Proof::PassesInRcx(c, a) => (rva, Proof::PassesInRcx(c, shift(a))),
            Proof::CallsWith(c, r, v) => (rva, Proof::CallsWith(c, r, v + 1)),
            Proof::FollowedBy(t) => (rva, Proof::FollowedBy(shift(t))),
            Proof::TailJumpsToNaming(_) | Proof::EndsRegistered(_) | Proof::Formatted(_) => {
                (other_subject, p)
            }
        };
        assert!(
            code_problem(l, &img, &ix, wrong.0, wrong.1).is_some(),
            "{n}: a control proof held"
        );
        if matches!(p, Proof::FollowedBy(_)) {
            assert!(
                code_problem(l, &img, &ix, shift(rva), p).is_some(),
                "{n}: a control proof held one byte off"
            );
        }
    }
    for (n, rva, p) in code_neighbours() {
        assert!(
            code_problem(l, &img, &ix, rva, p).is_some(),
            "{n}: the proof held for a neighbour"
        );
    }
    for &((n, rva), p) in &data {
        assert!(
            data_problem(l, &img, &ix, shift(rva), p).is_some(),
            "{n}: a control proof held one byte off"
        );
        let wrong = match p {
            DataProof::DvarHandle(name) => Some((
                rva,
                DataProof::DvarHandleHash(dvar_hash(&format!("{name}x"))),
            )),
            DataProof::DvarHandleHash(h) => Some((rva, DataProof::DvarHandleHash(h ^ 1))),
            DataProof::StoredBeside(s, v) => Some((rva, DataProof::StoredBeside(s, v ^ 1))),
            DataProof::Allocates(size) => Some((rva, DataProof::Allocates(size + 8))),
            DataProof::CallSlot(d) => Some((Rva(rva.0 + 8), DataProof::CallSlot(d + 8))),
            DataProof::IsString(_)
            | DataProof::ReadBeside(_)
            | DataProof::ReadWith(_)
            | DataProof::VCalls(_) => None,
        };
        if let Some((subject, w)) = wrong {
            assert!(
                data_problem(l, &img, &ix, subject, w).is_some(),
                "{n}: a control proof held"
            );
        }
    }
    for (n, rva, p) in data_neighbours() {
        assert!(
            data_problem(l, &img, &ix, rva, p).is_some(),
            "{n}: the proof held for a neighbour"
        );
    }
    let mut off = hash_rows;
    for r in &mut off {
        if let super::Shows::Imm { imm, .. } = &mut r.shows {
            *imm += 1;
        }
    }
    assert_eq!(super::check(l, &img, &off).len(), off.len());
}

fn proved_rvas() -> HashSet<u32> {
    let code = code_facts().into_iter().flat_map(|((_, r), p)| {
        let target = match p {
            Proof::Calls(t)
            | Proof::TailJumps(t)
            | Proof::Reads(t)
            | Proof::CallsWith(t, ..)
            | Proof::FollowedBy(t) => Some(t),
            Proof::PassesInRcx(c, a) => return vec![r, c, a],
            _ => None,
        };
        [Some(r), target].into_iter().flatten().collect()
    });
    let data = data_facts().into_iter().map(|((_, r), _)| r);
    let redirects = REDIRECTS.iter().flat_map(|row| {
        let resume = match row.action {
            RedirectAction::Jump { rip, .. } => Some(rip),
            _ => None,
        };
        row.faults.iter().copied().chain(resume)
    });
    let patches = MEMORY_PATCHES
        .iter()
        .flat_map(|p| [p.protect_at, p.write_at]);
    code.chain(data)
        .chain(redirects)
        .chain(patches)
        .map(|r| r.0)
        .collect()
}

fn names(src: &str, n: &str) -> bool {
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    src.split(|c| !ident(c)).any(|w| w == n)
}

#[test]
fn a_longer_entry_name_does_not_vouch_for_a_shorter_one() {
    assert!(names("f(addr::LOAD_STREAM, 1)", "LOAD_STREAM"));
    assert!(!names("f(addr::LOAD_STREAM_BLOCKS, 1)", "LOAD_STREAM"));
}

#[test]
fn every_address_entry_has_a_proof_or_a_reason() {
    let proved = proved_rvas();
    let named = |n: &str| addr::ALL.iter().find(|e| e.name == n);
    let mut bad = Vec::new();
    for e in addr::ALL {
        let exempt = PINNED_ELSEWHERE.iter().any(|(n, _)| *n == e.name)
            || UNPROVABLE.iter().any(|(n, _)| *n == e.name);
        match (proved.contains(&e.rva.0), exempt) {
            (false, false) => bad.push(format!("{}: no identity proof", e.name)),
            (true, true) => bad.push(format!("{}: proved here, drop its exemption", e.name)),
            _ => {}
        }
    }
    for (n, test) in PINNED_ELSEWHERE {
        let shown = format!("fn {test}()");
        let src = TEST_SOURCES.iter().find(|s| s.contains(&shown));
        if named(n).is_none() || !src.is_some_and(|s| names(s, n)) {
            bad.push(format!("{n}: not an entry `{test}` names"));
        }
    }
    for (n, why) in UNPROVABLE {
        if named(n).is_none() || why.is_empty() {
            bad.push(format!("{n}: not an entry, or no reason"));
        }
    }
    assert!(
        bad.is_empty(),
        "{} entries off:\n{}",
        bad.len(),
        bad.join("\n")
    );
}
