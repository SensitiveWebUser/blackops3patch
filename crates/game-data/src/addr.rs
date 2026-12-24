// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::game_build::GameBuild;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rva(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Hook,
    Function,
    Data,
    CodeSite,
    SteamInterface,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Entry {
    pub name: &'static str,
    pub rva: Rva,
    pub kind: Kind,
    pub area: &'static str,
}

macro_rules! address_table {
    ($( $(#[$doc:meta])* $name:ident = $rva:literal, $kind:ident, $area:literal; )*) => {
        $( $(#[$doc])* pub const $name: Rva = Rva($rva); )*
        pub const ALL: &[Entry] = &[
            $( Entry { name: stringify!($name), rva: $name, kind: Kind::$kind, area: $area } ),*
        ];
    };
}

address_table! {
    LOBBY_MSG_RW_PREP_WRITE_MSG = 0x1EE9EA0, Hook, "net";
    LOBBY_MSG_RW_PREP_READ_MSG = 0x1EEB210, Hook, "net";
    LOBBY_TYPES_GET_MSG_TYPE_NAME = 0x1EDF3A0, Hook, "net";
    LOBBY_MSG_RW_PACKAGE_INT = 0x1EE9D20, Hook, "net";
    LOBBY_MSG_RW_PACKAGE_UINT = 0x1EE9DD0, Hook, "net";
    LOBBY_MSG_RW_PACKAGE_UCHAR = 0x1EE9D90, Hook, "net";
    LIVE_STEAM_INIT_SERVER = 0x1EA95C0, Hook, "net";
    CMD_MENU_RESPONSE_F = 0x195F100, Hook, "net";
    CMD_MENU_RESPONSE_CACHED_F = 0x195EFA0, Hook, "net";
    SYS_VERIFY_PACKET_CHECKSUM = 0x211EEE0, Hook, "net";
    LOBBY_MSG_RW_PRINT_MESSAGE = 0x1EEA280, Hook, "net";
    LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE = 0x1EE9FC0, Hook, "net";
    DW_INSTANT_DISPATCH_MESSAGE = 0x143A620, Hook, "net";
    CL_CONNECTIONLESS_CMD = 0x134CD70, Hook, "net";
    LIVE_PRESENCE_SERIALIZE = 0x1E84D90, Hook, "net";
    CL_GET_CONFIG_STRING = 0x1321130, Hook, "net";
    LIVE_INVITES_ACCEPT_INVITE = 0x1E19470, Hook, "net";
    LIVE_INVITES_SEND_JOIN_INFO = 0x1E71DE0, Hook, "net";
    LIVE_INVITES_JOIN_MESSAGE_ACTION = 0x1E71980, Hook, "net";

    NET_SEND_PACKET = 0x22B9240, Hook, "net";
    NET_GET_PACKET = 0x22B9040, Hook, "net";
    NET_FRAGMENT_SEND = 0x211D560, Hook, "net";
    NET_FRAGMENT_ASSEMBLE = 0x211BEB0, Hook, "net";
    NET_BUNDLE_SEND = 0x211D9E0, Hook, "net";
    P2P_SEND_INSTANT = 0x1EA3730, Hook, "net";
    DW_INSTANT_SEND_MESSAGE = 0x143A830, Hook, "net";

    SYS_CHECKSUM = 0x211ED70, Function, "net";
    MSG_READ_BYTE = 0x20FC990, Function, "net";
    MSG_READ_DATA = 0x20FC9F0, Function, "net";
    MSG_INIT_READ_ONLY = 0x20FC550, Function, "net";
    MSG_BEGIN_READING = 0x20FC240, Function, "net";
    LOBBY_MSG_HANDLE_IM = 0x1EE9A70, Function, "net";
    LOBBY_MSG_RW_PREP_READ_DATA = 0x1EE9E30, Function, "net";
    LOBBY_MSG_RW_PACKAGE_ARRAY_START = 0x1EE9BA0, Function, "net";
    LOBBY_MSG_RW_PACKAGE_BOOL = 0x1EE9C20, Function, "net";
    LOBBY_MSG_RW_PACKAGE_ELEMENT = 0x1EE9C60, Function, "net";
    LOBBY_MSG_RW_PACKAGE_FLOAT = 0x1EE9CD0, Function, "net";
    LOBBY_MSG_RW_PACKAGE_GLOB = 0x1EE9CF0, Function, "net";
    LOBBY_MSG_RW_PACKAGE_SHORT = 0x1EE9D40, Function, "net";
    LOBBY_MSG_RW_PACKAGE_STRING = 0x1EE9D60, Function, "net";
    LOBBY_MSG_RW_PACKAGE_UINT64 = 0x1EE9DB0, Function, "net";
    LOBBY_MSG_RW_PACKAGE_XUID = 0x1EE9E10, Function, "net";
    LOBBY_SESSION_GET_SESSION = 0x1EC0F90, Function, "net";
    LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM = 0x1EF38F0, Function, "net";
    LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION = 0x1EBF6E0, Function, "net";
    MSG_MUTABLE_CLIENT_INFO_PACKAGE = 0x1EC7D40, Function, "net";
    I_STRICMP = 0x227C460, Function, "net";
    CBUF_ADD_TEXT = 0x20DF890, Function, "net";
    COM_SESSION_MODE_GET_MODE_NAME = 0x20EA640, Function, "net";
    CL_STORE_CONFIG_STRING = 0x13667E0, Hook, "net";
    SYS_GET_TLS = 0x212AD10, Function, "net";
    LOBBY_HOST_IS_HOST = 0x1ECC700, Function, "net";
    SCR_ADD_STRING = 0x12E9A50, Function, "net";
    SCR_EXEC_ENT_THREAD = 0x1B20280, Function, "net";
    SCR_FREE_THREAD = 0x12EAB70, Function, "net";
    SV_CMD_ARGV_BUFFER = 0x20E2910, Function, "net";
    BG_CACHE_GET_SCRIPT_MENU_NAME_FOR_INDEX = 0xA7DE0, Function, "net";
    BG_CACHE_GET_EVENT_STRING_NAME_FOR_INDEX = 0xA78A0, Function, "net";

    SV_CMD_NESTING = 0x1681BEB0, Data, "net";
    SV_CMD_ARGC = 0x1681BF14, Data, "net";
    SV_SERVER_ID = 0x17679580, Data, "net";
    MENU_RESPONSE_SCRIPT_FN = 0xA5A6810, Data, "net";
    DATAMASK_STATE = 0x1686E874, Data, "net";
    S_RUNNING_UI_LEVEL = 0x1686E99E, Data, "net";
    S_PLAYER_DATA_PTR = 0x3390190, Data, "net";
    ACTIVE_CLIENT_POOL = 0x15B1D790, Data, "net";
    LOBBY_JOIN_SOURCE_IP = 0x1ED9670, Hook, "net";
    CONNECT_ADDRESS_STRING = 0x156CDF10, Data, "net";
    CL_CONNECTION_STATE = 0x5359BC8, Data, "net";
    CL_CONNECTIONS_PTR = 0x5359BB8, Data, "net";
    DW_LOBBY = 0x9B35878, Data, "net";

    STEAM_FRIENDS_IFACE = 0x10B3DC20, SteamInterface, "steam";
    STEAM_MATCHMAKING_IFACE = 0x10B3DC30, SteamInterface, "steam";
    STEAM_APPS_IFACE = 0x10B3DC40, SteamInterface, "steam";
    STEAM_NETWORKING_IFACE = 0x10B3DC50, SteamInterface, "steam";

    COD_GET_BUILD_TITLE = 0x20E2B00, Hook, "game";
    LIVE_SYSTEM_INFO = 0x1E01000, Hook, "game";
    QMEMCPY = 0x2BC47F0, Hook, "game";
    FL_SOME_WEIRD_CHARACTER_INDEX = 0x22C8F90, Hook, "game";
    SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING = 0x221C7D0, Hook, "game";
    UI_DO_MODEL_STRING_REPLACEMENT = 0x1F26D40, Hook, "game";
    UI_MODEL_GET_MODEL_FROM_PATH_0 = 0x200C840, Hook, "game";
    UI_MODEL_GET_MODEL_FROM_PATH = 0x200CEF0, Hook, "game";
    UI_MODEL_CREATE_MODEL_FROM_PATH = 0x200C900, Hook, "game";
    UI_MODEL_ALLOCATE_NODE = 0x200C640, Hook, "game";
    EXEC_LUA_CMD = 0x1EF83A0, Hook, "game";
    LIVE_USER_GET_NAME = 0x1EBAB40, Hook, "game";
    MODS_SUBSCRIBE_UGC = 0x20CAA00, Hook, "game";
    UI_BROWSER_OPEN = 0x1EA4770, Hook, "game";

    LIVE_BASE_USER_GET_NAME = 0x1EA42A0, Function, "game";
    MEMSET = 0x2BC4CF0, Function, "game";
    UI_MODEL_FREE_HEAD = 0x16293150, Data, "game";

    SL_FIX_COM_ERROR_1 = 0x1964766, CodeSite, "game";
    SL_FIX_COM_ERROR_2 = 0x19646A7, CodeSite, "game";
    READGLOB_MOVZX_PROTECT = 0x1EEA632, CodeSite, "game";
    READGLOB_MOVZX_PATCH = 0x1EEA633, CodeSite, "game";
    CMD_TOKENIZE_STRING_INTERNAL_PATCH = 0x20E2381, CodeSite, "game";
    PROCESS_PRIORITY_PATCH_1 = 0x22BBB0D, CodeSite, "game";
    PROCESS_PRIORITY_PATCH_2 = 0x22BBB12, CodeSite, "game";
    MOVZX_PATCH_1 = 0x1F21838, CodeSite, "game";
    MOVZX_PATCH_2 = 0x1CA4C84, CodeSite, "game";

    NAME_0 = 0x15E84638, Data, "install";
    NAME_1 = 0x113A4970, Data, "install";
    NAME_2 = 0x113A48F0, Data, "install";
    USER_DATA = 0x14F344B0, Data, "install";
    NAME_BUFFER = 0x15E056C8, Data, "install";
    UPDATE_PRELOAD_IDLE_FN = 0x32A75A8, Data, "install";
    CL_SWITCH_STATE_IDLE_UPDATE = 0x131E350, Function, "install";
    LOBBY_CREATE_AGAIN = 0x1EA5950, Function, "install";
    LOBBY_CREATE_AGAIN_ARG = 0x113A4A60, Data, "install";
    DVAR_UI_ERROR_CALLSTACK_SHIP = 0x1686ED20, Data, "install";
    DVAR_G_ALLOWVOTE = 0xA0378B8, Data, "install";
    DVAR_SET_FROM_STRING_BY_NAME = 0x226A9E0, Hook, "net";
    DVAR_FIND_VAR = 0x2260120, Function, "net";
    DVAR_NAME_HASH = 0x133DC10, Function, "net";
    CONFIGSTRING_BUFFER = 0x56AA998, Data, "net";
    CL_SYSTEM_INFO_SET_RETURN = 0x1366A43, CodeSite, "net";
    CONFIG_DVAR_TABLE = 0x33C3CD8, Data, "net";
    MAIN_THREAD_RAND_TARGET = 0x11250898, Data, "install";

    KILLCAM_ANIM_CRASH = 0x22D284D, CodeSite, "exceptions";
    KILLCAM_ANIM_CRASH_RESUME = 0x22D31DE, CodeSite, "exceptions";
    ZBARRIER_ATTACH_WEAPON_CRASH = 0x464FEF, CodeSite, "exceptions";
    ZBARRIER_ATTACH_WEAPON_CRASH_RESUME = 0x4651A2, CodeSite, "exceptions";
    ASM_SET_ANIMATION_RATE_CRASH = 0x15E4B7A, CodeSite, "exceptions";
    ASM_SET_ANIMATION_RATE_CRASH_RESUME = 0x15E4BA3, CodeSite, "exceptions";
    ORPHANED_THREAD_CRASH = 0x12EE4EC, CodeSite, "exceptions";
    ORPHANED_THREAD_CRASH_RESUME = 0x12EE5E8, CodeSite, "exceptions";
    CHARACTER_INDEX_CRASH = 0x22C8F9C, CodeSite, "exceptions";
    CHARACTER_INDEX_CRASH_RESUME = 0x22C8FC6, CodeSite, "exceptions";
    LUA_CRASH_1 = 0x1C9F121, CodeSite, "exceptions";
    LUA_CRASH_1_RIP = 0x1C9F2CE, CodeSite, "exceptions";
    LUA_CRASH_2 = 0x221C803, CodeSite, "exceptions";
    LUA_CRASH_3 = 0x221C066, CodeSite, "exceptions";
    LUA_CRASH_4 = 0x2232236, CodeSite, "exceptions";
    REDIRECT_ROW_10_FAULT = 0x1E9DF97, CodeSite, "exceptions";
    REDIRECT_ROW_10_RESUME = 0x1E9E123, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_9 = 0x1A604C4, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_9_RESUME = 0x1A6054B, CodeSite, "exceptions";
    CLIENTFIELD_CRASH_A_1 = 0x133EC1, CodeSite, "exceptions";
    CLIENTFIELD_CRASH_A_2 = 0x133EEB, CodeSite, "exceptions";
    CLIENTFIELD_CRASH_A_RESUME = 0x133F12, CodeSite, "exceptions";
    CLIENTFIELD_CRASH_B = 0x133F31, CodeSite, "exceptions";
    CLIENTFIELD_CRASH_B_RESUME = 0x133F42, CodeSite, "exceptions";
    CLIENTFIELD_CSC_CRASH_1 = 0xC15B80, CodeSite, "exceptions";
    CLIENTFIELD_CSC_CRASH_2 = 0xC15C50, CodeSite, "exceptions";
    CLIENTFIELD_CSC_CRASH_3 = 0xC18CF5, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_1 = 0x1A5F94B, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_2 = 0x1A5FA5E, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_3 = 0x1A5FB5E, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_4 = 0x1A5FBFD, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_5 = 0x1A5FE76, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_6 = 0x1A5FF86, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_7 = 0x1A6003D, CodeSite, "exceptions";
    CLIENTFIELD_GSC_CRASH_8 = 0x1A602C7, CodeSite, "exceptions";
    SCRVM_RUNTIME_ERROR = 0x12EA450, Function, "exceptions";
    ZNS_CRASH = 0x13591F3, CodeSite, "exceptions";
    ZNS_CRASH_RESUME = 0x13591FA, CodeSite, "exceptions";
    CG_GET_ENTITY_IMPACT_TYPE_CRASH = 0x11D2580, CodeSite, "exceptions";
    CG_GET_ENTITY_IMPACT_TYPE_CRASH_RESUME = 0x11D2592, CodeSite, "exceptions";
    DOBJ_GET_BONE_INDEX_CRASH = 0x22C4275, CodeSite, "exceptions";
    DOBJ_GET_BONE_INDEX_CRASH_RESUME = 0x22C433E, CodeSite, "exceptions";
    SCRVM_ERROR = 0x12EA4E0, CodeSite, "exceptions";
    SCRVM_FATAL_FLAGS = 0x512486B, Data, "exceptions";
    SCRVM_ERROR_MESSAGES = 0x5124710, Data, "exceptions";
    SCRVM_FS = 0x513DD30, Data, "exceptions";

    HKS_OBJECT_TO_STRING = 0x1D3EC30, Function, "lua";

    SCR_GSC_OBJ_LINK = 0x12CC320, Hook, "campaign";
    XASSET_POOLS = 0x93883F0, Data, "campaign";

    ARXAN_READY_SIGNAL = 0x1686E948, Data, "arxan";

    LOBBY_HOST_DISCONNECT_HANDLER = 0x1EC5A90, Hook, "net";
    LOBBY_CLIENT_DISCONNECT_HANDLER = 0x1ED2AE0, Hook, "net";
    VOICE_PACKET_PROCESS = 0x22BB0A0, Hook, "net";
    VOICE_PACKET_DISPATCH = 0x1EE54B0, Hook, "net";
    LOBBY_CLIENT_RELIABLE_HANDLER = 0x1ED2BA0, Hook, "net";
    LOBBY_HOST_REMOVE_MEMBER = 0x1ED4CE0, Hook, "net";
    LOBBY_RELIABLE_REMOVE_RETURN = 0x1ED2CAD, CodeSite, "net";
    LOBBY_AGREEMENT_RESPONSE_HANDLER = 0x1ED2A90, Hook, "net";
    LOBBY_MIGRATE_TEST_HANDLER = 0x1EEC8B0, Hook, "net";
    LOBBY_MIGRATE_START_HANDLER = 0x1EEC9A0, Hook, "net";
    LOBBY_PEER_INFO_HANDLER = 0x1ED2FB0, Hook, "net";
    LOBBY_CLIENT_CONTENT_HANDLER = 0x1EC5ED0, Hook, "net";
    LOBBY_SESSION_FOR_TYPE_0D = 0x1ED03E0, Function, "net";
    CG_LOCALIZE_MESSAGE_FORMATTER = 0x814150, Hook, "game";
    CON_PRINT_TEXT = 0x1336D50, Hook, "game";
    UI_COUNT_TEXT_LINES = 0x1F287D0, Hook, "game";
    CG_PARSE_LUI_NOTIFY = 0xF8C070, Hook, "game";
    G_CLIENT_COMMAND = 0x193DFC0, Hook, "game";
    CINEMATIC_START_PLAYBACK = 0x12BE3C0, Hook, "game";
    SV_EXECUTE_CLIENT_MESSAGE = 0x21ED910, Hook, "net";
    SV_DROP_CLIENT = 0x21ED500, Function, "net";
    EXE_LOST_RELIABLE_COMMANDS = 0x2FD1CB8, Data, "net";
    DEMO_ADD_XANIM = 0x1433320, Hook, "game";
    DEMO_XANIM_COUNT = 0x193C0D58, Data, "game";
    LOAD_STREAM = 0x14266F0, Hook, "game";
    LOAD_STREAM_INDEX = 0x9917820, Data, "game";
    LOAD_STREAM_DEFERRED = 0x9917824, Data, "game";
    LOAD_STREAM_BLOCKS = 0x9917828, Data, "game";
    LOAD_RESOLVE_ADDRESS = 0x1426670, Hook, "game";
    LOAD_RESOLVE_ALIAS = 0x1426640, Hook, "game";
    FASTFILE_CHUNK_UNPACK = 0x13EEF20, Hook, "game";
    HKS_PACKAGE_LOADLIB = 0x1D460E0, Hook, "lua";
    HKS_REQUIRE_C_LOADER = 0x1D38470, Hook, "lua";
    HKS_LOADER_LUA = 0x1D285B0, Hook, "lua";
    HKS_LOADER_C = 0x1D293F0, Hook, "lua";
    HKS_LOADER_C_ROOT = 0x1D1C4B0, Hook, "lua";
    HKS_EXPAND_PATH_TEMPLATE = 0x1D39610, Hook, "lua";
    MODS_LOADED_MOD_NAME = 0x1670DDA4, Data, "lua";
    USERMAP_NAME = 0x1675AAA4, Data, "lua";
    HKS_IO_FILE_OPEN = 0x1D3F040, Hook, "lua";
    HKS_IO_LINES = 0x1D24590, Hook, "lua";
    HKS_PROFILE_MEMORY_STATS = 0x1D1DE10, Hook, "lua";
    HKS_PROFILE_GRAPH_HEAP = 0x1D1DEB0, Hook, "lua";
    HKS_IO_PROCESS_OPEN = 0x1D3F100, Hook, "lua";
    LUA_ENGINE_OPEN_URL = 0x1FC6200, Hook, "lua";
    SYS_ERROR = 0x2287930, Hook, "game";
    COM_ERROR_MESSAGE = 0x1686EEE0, Data, "game";
    SYS_ERROR_REQUESTED_MESSAGE = 0x17DF46B0, Data, "game";
    HK_VISUAL_DEBUGGER_SERVE = 0x29E2980, Hook, "game";
    PARAGON_ICON_LOOKUP = 0x13CAD40, Function, "game";
    PARAGON_ICON_TABLE = 0x5776268, Data, "game";
    PARAGON_ICON_IMAGE = 0x13CA5E0, Hook, "game";
    PARAGON_ICON_NAME = 0x13CA620, Hook, "game";
    STEAM_GS_P2P_PUMP = 0x1EAA4C0, Hook, "steam";
    STEAM_GS_CONTEXT = 0x113AF1E0, Data, "steam";
    STEAM_GS_NETWORKING_IFACE = 0x113AF1F8, Data, "steam";
    STEAM_GS_CONTEXT_INIT = 0x1EA90A0, Function, "steam";
    STEAM_GS_GET_HSTEAMPIPE_IAT = 0x1AA6A4BC, Data, "steam";
    STEAM_P2P_DISPATCH = 0x1EA3DB0, Function, "steam";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Game {
    pub base: usize,
    pub build: Option<GameBuild>,
}

impl Game {
    pub fn addr(&self, rva: Rva) -> usize {
        self.base.wrapping_add(rva.0 as usize)
    }
}

pub const RETURN_CHECKED: &[Rva] = &[CG_PARSE_LUI_NOTIFY, G_CLIENT_COMMAND];

pub const REPLACED_RETURN_CHECKED: &[Rva] = &[CMD_MENU_RESPONSE_F];

pub const RETURN_CHECK_BOUND: u32 = 0x2000_0000;

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::game_build::GameBuild::September2026 as SEP;

    #[test]
    fn game_addr_adds_the_rva_to_the_base() {
        let base = 0x7FF6_0000_0000usize;
        let sep = Game {
            base,
            build: Some(SEP),
        };
        assert_eq!(sep.addr(SYS_CHECKSUM), base + 0x211ED70);
        let top = Game {
            base: usize::MAX,
            build: None,
        };
        assert_eq!(top.addr(Rva(1)), 0);
    }

    #[test]
    fn pinned_rvas() {
        #[rustfmt::skip]
        let rows: &[(Rva, u32)] = &[
            (COD_GET_BUILD_TITLE, 0x20E2B00), (LIVE_SYSTEM_INFO, 0x1E01000),
            (QMEMCPY, 0x2BC47F0), (FL_SOME_WEIRD_CHARACTER_INDEX, 0x22C8F90),
            (SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING, 0x221C7D0),
            (UI_DO_MODEL_STRING_REPLACEMENT, 0x1F26D40),
            (LIVE_STEAM_INIT_SERVER, 0x1EA95C0), (UI_MODEL_GET_MODEL_FROM_PATH_0, 0x200C840),
            (UI_MODEL_GET_MODEL_FROM_PATH, 0x200CEF0), (UI_MODEL_CREATE_MODEL_FROM_PATH, 0x200C900),
            (UI_MODEL_ALLOCATE_NODE, 0x200C640), (LOBBY_MSG_RW_PRINT_MESSAGE, 0x1EEA280),
            (LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE, 0x1EE9FC0), (EXEC_LUA_CMD, 0x1EF83A0),
            (LIVE_USER_GET_NAME, 0x1EBAB40), (LIVE_PRESENCE_SERIALIZE, 0x1E84D90),
            (MODS_SUBSCRIBE_UGC, 0x20CAA00), (LIVE_INVITES_ACCEPT_INVITE, 0x1E19470),
            (LIVE_INVITES_SEND_JOIN_INFO, 0x1E71DE0), (LIVE_INVITES_JOIN_MESSAGE_ACTION, 0x1E71980),
            (UI_BROWSER_OPEN, 0x1EA4770),
            (LIVE_BASE_USER_GET_NAME, 0x1EA42A0), (MEMSET, 0x2BC4CF0),
            (COM_SESSION_MODE_GET_MODE_NAME, 0x20EA640), (READGLOB_MOVZX_PATCH, 0x1EEA633),
            (CMD_TOKENIZE_STRING_INTERNAL_PATCH, 0x20E2381), (PROCESS_PRIORITY_PATCH_1, 0x22BBB0D),
            (PROCESS_PRIORITY_PATCH_2, 0x22BBB12), (MOVZX_PATCH_1, 0x1F21838),
            (LOBBY_CREATE_AGAIN, 0x1EA5950),
            (CL_SWITCH_STATE_IDLE_UPDATE, 0x131E350), (UPDATE_PRELOAD_IDLE_FN, 0x32A75A8),
            (S_PLAYER_DATA_PTR, 0x3390190), (NAME_1, 0x113A4970), (NAME_2, 0x113A48F0),
            (NAME_0, 0x15E84638), (USER_DATA, 0x14F344B0), (NAME_BUFFER, 0x15E056C8),
            (S_RUNNING_UI_LEVEL, 0x1686E99E), (STEAM_FRIENDS_IFACE, 0x10B3DC20),
            (STEAM_MATCHMAKING_IFACE, 0x10B3DC30), (STEAM_APPS_IFACE, 0x10B3DC40),
            (STEAM_NETWORKING_IFACE, 0x10B3DC50), (DW_LOBBY, 0x9B35878),
            (UI_MODEL_FREE_HEAD, 0x16293150), (SL_FIX_COM_ERROR_1, 0x1964766),
            (SL_FIX_COM_ERROR_2, 0x19646A7), (MOVZX_PATCH_2, 0x1CA4C84),
            (BG_CACHE_GET_SCRIPT_MENU_NAME_FOR_INDEX, 0xA7DE0),
            (BG_CACHE_GET_EVENT_STRING_NAME_FOR_INDEX, 0xA78A0),
            (LOBBY_CREATE_AGAIN_ARG, 0x113A4A60),
            (LOBBY_MSG_RW_PREP_WRITE_MSG, 0x1EE9EA0), (LOBBY_MSG_RW_PREP_READ_MSG, 0x1EEB210),
            (LOBBY_TYPES_GET_MSG_TYPE_NAME, 0x1EDF3A0), (LOBBY_MSG_RW_PACKAGE_INT, 0x1EE9D20),
            (LOBBY_MSG_RW_PACKAGE_UINT, 0x1EE9DD0), (LOBBY_MSG_RW_PACKAGE_UCHAR, 0x1EE9D90),
            (CMD_MENU_RESPONSE_F, 0x195F100), (CMD_MENU_RESPONSE_CACHED_F, 0x195EFA0),
            (SYS_VERIFY_PACKET_CHECKSUM, 0x211EEE0),
            (DW_INSTANT_DISPATCH_MESSAGE, 0x143A620), (CL_CONNECTIONLESS_CMD, 0x134CD70),
            (CL_GET_CONFIG_STRING, 0x1321130), (SYS_CHECKSUM, 0x211ED70),
            (MSG_READ_BYTE, 0x20FC990), (MSG_READ_DATA, 0x20FC9F0),
            (MSG_INIT_READ_ONLY, 0x20FC550), (MSG_BEGIN_READING, 0x20FC240),
            (LOBBY_MSG_HANDLE_IM, 0x1EE9A70), (LOBBY_MSG_RW_PREP_READ_DATA, 0x1EE9E30),
            (I_STRICMP, 0x227C460),
            (CBUF_ADD_TEXT, 0x20DF890), (CL_STORE_CONFIG_STRING, 0x13667E0),
            (SYS_GET_TLS, 0x212AD10), (MSG_MUTABLE_CLIENT_INFO_PACKAGE, 0x1EC7D40),
            (LOBBY_HOST_IS_HOST, 0x1ECC700), (SCR_ADD_STRING, 0x12E9A50),
            (SCR_EXEC_ENT_THREAD, 0x1B20280), (SCR_FREE_THREAD, 0x12EAB70),
            (SV_CMD_ARGV_BUFFER, 0x20E2910),
            (LOBBY_MSG_RW_PACKAGE_BOOL, 0x1EE9C20),
            (LOBBY_MSG_RW_PACKAGE_FLOAT, 0x1EE9CD0), (LOBBY_MSG_RW_PACKAGE_GLOB, 0x1EE9CF0),
            (LOBBY_MSG_RW_PACKAGE_SHORT, 0x1EE9D40), (LOBBY_MSG_RW_PACKAGE_STRING, 0x1EE9D60),
            (LOBBY_MSG_RW_PACKAGE_UINT64, 0x1EE9DB0), (LOBBY_MSG_RW_PACKAGE_XUID, 0x1EE9E10),
            (LOBBY_MSG_RW_PACKAGE_ARRAY_START, 0x1EE9BA0),
            (LOBBY_MSG_RW_PACKAGE_ELEMENT, 0x1EE9C60),
            (LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION, 0x1EBF6E0),
            (LOBBY_SESSION_GET_SESSION, 0x1EC0F90),
            (LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM, 0x1EF38F0),
            (SV_CMD_NESTING, 0x1681BEB0), (SV_CMD_ARGC, 0x1681BF14),
            (SV_SERVER_ID, 0x17679580), (MENU_RESPONSE_SCRIPT_FN, 0xA5A6810),
            (DATAMASK_STATE, 0x1686E874),
            (READGLOB_MOVZX_PROTECT, 0x1EEA632),
            (KILLCAM_ANIM_CRASH, 0x22D284D), (KILLCAM_ANIM_CRASH_RESUME, 0x22D31DE),
            (ZBARRIER_ATTACH_WEAPON_CRASH, 0x464FEF), (ZBARRIER_ATTACH_WEAPON_CRASH_RESUME, 0x4651A2),
            (ASM_SET_ANIMATION_RATE_CRASH, 0x15E4B7A), (ASM_SET_ANIMATION_RATE_CRASH_RESUME, 0x15E4BA3),
            (ORPHANED_THREAD_CRASH, 0x12EE4EC), (ORPHANED_THREAD_CRASH_RESUME, 0x12EE5E8),
            (CHARACTER_INDEX_CRASH, 0x22C8F9C),
            (CHARACTER_INDEX_CRASH_RESUME, 0x22C8FC6),
            (LUA_CRASH_1, 0x1C9F121), (LUA_CRASH_1_RIP, 0x1C9F2CE),
            (LUA_CRASH_2, 0x221C803), (LUA_CRASH_3, 0x221C066), (LUA_CRASH_4, 0x2232236),
            (REDIRECT_ROW_10_FAULT, 0x1E9DF97), (REDIRECT_ROW_10_RESUME, 0x1E9E123),
            (CLIENTFIELD_GSC_CRASH_9, 0x1A604C4), (CLIENTFIELD_GSC_CRASH_9_RESUME, 0x1A6054B),
            (CLIENTFIELD_CRASH_A_1, 0x133EC1), (CLIENTFIELD_CRASH_A_2, 0x133EEB),
            (CLIENTFIELD_CRASH_A_RESUME, 0x133F12),
            (CLIENTFIELD_CRASH_B, 0x133F31), (CLIENTFIELD_CRASH_B_RESUME, 0x133F42),
            (CLIENTFIELD_CSC_CRASH_1, 0xC15B80), (CLIENTFIELD_CSC_CRASH_2, 0xC15C50),
            (CLIENTFIELD_CSC_CRASH_3, 0xC18CF5),
            (CLIENTFIELD_GSC_CRASH_1, 0x1A5F94B), (CLIENTFIELD_GSC_CRASH_2, 0x1A5FA5E),
            (CLIENTFIELD_GSC_CRASH_3, 0x1A5FB5E), (CLIENTFIELD_GSC_CRASH_4, 0x1A5FBFD),
            (CLIENTFIELD_GSC_CRASH_5, 0x1A5FE76), (CLIENTFIELD_GSC_CRASH_6, 0x1A5FF86),
            (CLIENTFIELD_GSC_CRASH_7, 0x1A6003D), (CLIENTFIELD_GSC_CRASH_8, 0x1A602C7),
            (SCRVM_RUNTIME_ERROR, 0x12EA450),
            (ZNS_CRASH, 0x13591F3), (ZNS_CRASH_RESUME, 0x13591FA),
            (CG_GET_ENTITY_IMPACT_TYPE_CRASH, 0x11D2580),
            (CG_GET_ENTITY_IMPACT_TYPE_CRASH_RESUME, 0x11D2592),
            (DOBJ_GET_BONE_INDEX_CRASH, 0x22C4275), (DOBJ_GET_BONE_INDEX_CRASH_RESUME, 0x22C433E),
            (SCRVM_ERROR, 0x12EA4E0), (SCRVM_FATAL_FLAGS, 0x512486B),
            (SCRVM_ERROR_MESSAGES, 0x5124710), (SCRVM_FS, 0x513DD30),
            (MAIN_THREAD_RAND_TARGET, 0x11250898),
            (HKS_OBJECT_TO_STRING, 0x1D3EC30), (SCR_GSC_OBJ_LINK, 0x12CC320),
            (XASSET_POOLS, 0x93883F0),
            (DVAR_SET_FROM_STRING_BY_NAME, 0x226A9E0),
            (DVAR_FIND_VAR, 0x2260120), (DVAR_NAME_HASH, 0x133DC10),
            (CONFIGSTRING_BUFFER, 0x56AA998),
            (CL_SYSTEM_INFO_SET_RETURN, 0x1366A43), (CONFIG_DVAR_TABLE, 0x33C3CD8),
            (ARXAN_READY_SIGNAL, 0x1686E948),
            (LOBBY_JOIN_SOURCE_IP, 0x1ED9670), (CONNECT_ADDRESS_STRING, 0x156CDF10),
            (CL_CONNECTION_STATE, 0x5359BC8), (CL_CONNECTIONS_PTR, 0x5359BB8),
            (NET_SEND_PACKET, 0x22B9240), (NET_GET_PACKET, 0x22B9040),
            (NET_FRAGMENT_SEND, 0x211D560), (NET_FRAGMENT_ASSEMBLE, 0x211BEB0),
            (NET_BUNDLE_SEND, 0x211D9E0), (P2P_SEND_INSTANT, 0x1EA3730),
            (DW_INSTANT_SEND_MESSAGE, 0x143A830),
            (ACTIVE_CLIENT_POOL, 0x15B1D790), (LOBBY_HOST_DISCONNECT_HANDLER, 0x1EC5A90),
            (LOBBY_CLIENT_DISCONNECT_HANDLER, 0x1ED2AE0), (VOICE_PACKET_PROCESS, 0x22BB0A0),
            (VOICE_PACKET_DISPATCH, 0x1EE54B0),
            (LOBBY_CLIENT_RELIABLE_HANDLER, 0x1ED2BA0), (LOBBY_SESSION_FOR_TYPE_0D, 0x1ED03E0), (LOBBY_PEER_INFO_HANDLER, 0x1ED2FB0), (LOBBY_CLIENT_CONTENT_HANDLER, 0x1EC5ED0),
            (LOBBY_HOST_REMOVE_MEMBER, 0x1ED4CE0), (LOBBY_RELIABLE_REMOVE_RETURN, 0x1ED2CAD),
            (LOBBY_AGREEMENT_RESPONSE_HANDLER, 0x1ED2A90),
            (LOBBY_MIGRATE_TEST_HANDLER, 0x1EEC8B0), (LOBBY_MIGRATE_START_HANDLER, 0x1EEC9A0),
            (SV_EXECUTE_CLIENT_MESSAGE, 0x21ED910), (SV_DROP_CLIENT, 0x21ED500),
            (EXE_LOST_RELIABLE_COMMANDS, 0x2FD1CB8),
            (DVAR_UI_ERROR_CALLSTACK_SHIP, 0x1686ED20), (DVAR_G_ALLOWVOTE, 0xA0378B8),
            (CG_LOCALIZE_MESSAGE_FORMATTER, 0x814150), (CG_PARSE_LUI_NOTIFY, 0xF8C070),
            (CON_PRINT_TEXT, 0x1336D50), (UI_COUNT_TEXT_LINES, 0x1F287D0),
            (G_CLIENT_COMMAND, 0x193DFC0), (CINEMATIC_START_PLAYBACK, 0x12BE3C0),
            (DEMO_ADD_XANIM, 0x1433320), (DEMO_XANIM_COUNT, 0x193C0D58),
            (SYS_ERROR, 0x2287930), (COM_ERROR_MESSAGE, 0x1686EEE0),
            (SYS_ERROR_REQUESTED_MESSAGE, 0x17DF46B0),
            (HK_VISUAL_DEBUGGER_SERVE, 0x29E2980),
            (PARAGON_ICON_LOOKUP, 0x13CAD40), (PARAGON_ICON_TABLE, 0x5776268),
            (PARAGON_ICON_IMAGE, 0x13CA5E0), (PARAGON_ICON_NAME, 0x13CA620),
            (HKS_PACKAGE_LOADLIB, 0x1D460E0), (HKS_REQUIRE_C_LOADER, 0x1D38470),
            (HKS_LOADER_LUA, 0x1D285B0), (HKS_LOADER_C, 0x1D293F0),
            (HKS_LOADER_C_ROOT, 0x1D1C4B0), (HKS_EXPAND_PATH_TEMPLATE, 0x1D39610),
            (MODS_LOADED_MOD_NAME, 0x1670DDA4), (USERMAP_NAME, 0x1675AAA4),
            (LUA_ENGINE_OPEN_URL, 0x1FC6200), (HKS_IO_FILE_OPEN, 0x1D3F040),
            (HKS_IO_LINES, 0x1D24590), (HKS_PROFILE_MEMORY_STATS, 0x1D1DE10),
            (HKS_PROFILE_GRAPH_HEAP, 0x1D1DEB0), (HKS_IO_PROCESS_OPEN, 0x1D3F100),
            (LOAD_STREAM, 0x14266F0), (LOAD_STREAM_INDEX, 0x9917820),
            (LOAD_STREAM_DEFERRED, 0x9917824), (LOAD_STREAM_BLOCKS, 0x9917828),
            (FASTFILE_CHUNK_UNPACK, 0x13EEF20),
            (LOAD_RESOLVE_ADDRESS, 0x1426670), (LOAD_RESOLVE_ALIAS, 0x1426640),
            (STEAM_GS_P2P_PUMP, 0x1EAA4C0), (STEAM_GS_CONTEXT, 0x113AF1E0),
            (STEAM_GS_NETWORKING_IFACE, 0x113AF1F8), (STEAM_GS_CONTEXT_INIT, 0x1EA90A0),
            (STEAM_GS_GET_HSTEAMPIPE_IAT, 0x1AA6A4BC), (STEAM_P2P_DISPATCH, 0x1EA3DB0),
        ];
        for (rva, want) in rows {
            assert_eq!(rva.0, *want, "{:#X}", rva.0);
        }
        assert_eq!(
            rows.len(),
            ALL.len(),
            "a row is listed twice or an entry has none"
        );
        for e in ALL {
            assert!(
                rows.iter().any(|(rva, _)| *rva == e.rva),
                "{} has no pinned row",
                e.name
            );
        }
    }

    #[test]
    fn names_are_unique_and_each_rva_has_one_name() {
        let mut names: Vec<&str> = ALL.iter().map(|e| e.name).collect();
        names.sort_unstable();
        let before = names.len();
        names.dedup();
        assert_eq!(names.len(), before, "a name is declared twice");

        let mut rvas: Vec<u32> = ALL.iter().map(|e| e.rva.0).collect();
        rvas.sort_unstable();
        for w in rvas.windows(2) {
            assert_ne!(w[0], w[1], "RVA {:#X} has two names", w[0]);
        }
    }

    #[test]
    fn every_area_is_a_known_one() {
        const AREAS: &[&str] = &[
            "net",
            "steam",
            "game",
            "exceptions",
            "install",
            "lua",
            "campaign",
            "arxan",
        ];
        for e in ALL {
            assert!(AREAS.contains(&e.area), "{} has area {}", e.name, e.area);
        }
    }

    #[test]
    fn gs_networking_is_the_context_field() {
        assert_eq!(STEAM_GS_NETWORKING_IFACE.0, STEAM_GS_CONTEXT.0 + 0x18);
        assert_ne!(STEAM_GS_NETWORKING_IFACE, STEAM_NETWORKING_IFACE);
    }
}
