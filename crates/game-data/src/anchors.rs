// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::addr::{self, Rva};

pub type Anchor = (&'static str, Rva);

pub const MEMBER_BY_XUID: Anchor = ("lobby member by XUID", Rva(0x1EF3920));
pub const MEMBER_INDEX_BY_XUID: Anchor = ("lobby member index by XUID", Rva(0x1EF3820));
pub const MEMBER_VIEW: Anchor = ("member view accessor", Rva(0x1EF1B80));
pub const SESSION_HOST_ADR: Anchor = ("session host address reader", Rva(0x1EC14B0));
pub const ACTIVE_CLIENT_LOOKUP: Anchor = ("member record lookup", Rva(0x1EF0B60));
pub const MEMBER_RECORD_SETUP: Anchor = ("member record setup", Rva(0x1EF0120));
pub const ACTIVE_CLIENT_XUID: Anchor = ("member record XUID getter", Rva(0x1EF1D30));
pub const PLAYER_SLOT_OF_XUID: Anchor = ("controller of XUID", Rva(0x1EBA340));
pub const LOBBY_CREATE_CALLER: Anchor = ("lobby re-create caller", Rva(0x1EA62A0));
pub const LOCAL_ID_BUILDER: Anchor = ("local controller id builder", Rva(0x1EBABC0));
pub const LOCAL_SIGN_IN: Anchor = ("local controller sign-in", Rva(0x1E72360));
pub const STRING_HASH_64: Anchor = ("64-bit string hash", Rva(0x289E060));

pub const LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX: Anchor =
    ("session client address by index", Rva(0x1EBF600));

pub const LOBBY_STATE_READER: Anchor = ("lobby-state reader", Rva(0x1EC8860));
pub const LOBBY_STATE_GAME_READER: Anchor = ("lobby-state-game reader", Rva(0x1EC8D60));
pub const HOST_HEARTBEAT_READER: Anchor = ("host-heartbeat reader", Rva(0x1EC8770));
pub const JOIN_PARTY_READER: Anchor = ("join-party reader", Rva(0x1ED5700));
pub const P2P_SESSION_REQUEST: Anchor = ("P2P session-request callback", Rva(0x1EA7840));
pub const TICKET_REQUEST_SENDER: Anchor = ("Steam ticket request sender", Rva(0x1EA80D0));
pub const TICKET_SENDER: Anchor = ("Steam ticket sender", Rva(0x1EA8270));
pub const RELIABLE_DATA_READER: Anchor = ("reliable-data reader", Rva(0x1EC8430));
pub const CONTENT_RELAY_READER: Anchor = ("content-relay reader", Rva(0x1EC8320));
pub const AGREEMENT_RESPONSE_READER: Anchor = ("agreement-response reader", Rva(0x1ED9930));
pub const INFO_RESPONSE_READER: Anchor = ("info-response reader", Rva(0x1ED5480));
pub const INFO_RESPONSE_LOBBY_READER: Anchor = ("info-response lobby reader", Rva(0x1ECE5B0));
pub const VOICE_PACKET_READER: Anchor = ("voice-packet reader", Rva(0x1ED5B40));
pub const VOICE_PEER_HANDLER: Anchor = ("peer voice handler", Rva(0x1EECA30));
pub const VOICE_PACKET_SENDER: Anchor = ("voice-packet sender", Rva(0x1EE4A20));

pub const TLS_ARGS_READER: Anchor = ("TLS command-argument reader", Rva(0xA9670));
pub const LUI_NOTIFY_SENDER: Anchor = ("LUI-notify sender", Rva(0x1A62D30));

pub const TEXT_GLYPH_PARSER: Anchor = ("text glyph parser", Rva(0x1F216A0));
pub const TEXT_WRAP_PARSER: Anchor = ("text line-wrap parser", Rva(0x1CA4B60));
pub const TEXT_BREAK_READER: Anchor = ("console line-break reader", Rva(0x1C9ED20));
pub const UI_MODEL_POOL_INIT: Anchor = ("UI model pool init", Rva(0x200D3D0));
pub const DEMO_XANIM_FIND: Anchor = ("demo list lookup after the XAnim list", Rva(0x1432370));
pub const DEMO_XANIM_LIST_END: Rva = Rva(0x193C6D60);
pub const CHARACTER_INDEX_SIBLING: Anchor = ("character-index slot reader", Rva(0x22C8FE0));
pub const PLAYER_DATA_BYTE_GETTER: Anchor = ("player-data byte getter", Rva(0x1EBA470));
pub const USER_DATA_INIT: Anchor = ("user-data array init", Rva(0x2E8FC30));
pub const FRIEND_NAME_GETTER: Anchor = ("friend persona-name getter", Rva(0x1EA3A30));
pub const GSC_EXPORT_LOOKUP: Anchor = ("GSC export lookup", Rva(0x12CC770));
pub const GSC_EXPORT_FINDER: Anchor = ("GSC export finder", Rva(0x12CC110));
pub const MSG_ENTITY_READER: Anchor = ("message entity-index reader", Rva(0x20FCE00));
pub const PLAYER_DATA_GETTER: Anchor = ("player-data getter", Rva(0x1EBA3F0));
pub const PLAYER_DATA_RESET: Anchor = ("player-data reset", Rva(0x1E726A0));
pub const SCRIPT_VM_INIT: Anchor = ("script VM init", Rva(0x12ED870));
pub const LUA_ENUM_REGISTRAR: Anchor = ("Lua enum registrar", Rva(0x1EFA360));
pub const HKS_IO_OPEN: Anchor = ("Lua io.open", Rva(0x1D24FC0));
pub const HKS_IO_REDIRECT: Anchor = ("Lua io.input/io.output worker", Rva(0x1D458A0));
pub const HKS_IO_POPEN: Anchor = ("Lua io.popen", Rva(0x1D270C0));
pub const CRT_POPEN: Anchor = ("C runtime _popen", Rva(0x2BCF1F0));
pub const FASTFILE_LOADER: Anchor = ("fastfile loader", Rva(0x13EF6F0));
pub const FASTFILE_CHUNK_PRODUCER: Anchor = ("fastfile chunk producer", Rva(0x13EE900));
pub const FASTFILE_CHUNK_READER: Anchor = ("fastfile chunk reader", Rva(0x13EEB70));
pub const ASSET_BLOCK_ALLOC: Anchor = ("asset block allocator", Rva(0x141EE30));
pub const ASSET_BLOCK_PUSH: Anchor = ("asset block push", Rva(0x14265A0));
pub const CRT_FSOPEN: Anchor = ("C runtime _fsopen", Rva(0x2BC34E4));

pub const NET_WORKER: Anchor = ("network worker", Rva(0x211DF20));
pub const BUNDLE_FLUSH: Anchor = ("bundle flush", Rva(0x211E580));
pub const RECORD_RECEIVER: Anchor = ("fragment record receiver", Rva(0x211C920));
pub const SV_CONNECTIONLESS: Anchor = ("server connectionless dispatcher", Rva(0x21F72D0));
pub const SV_ASSEMBLED_MESSAGE: Anchor = ("server assembled-message handler", Rva(0x21F7C20));
pub const SV_MESSAGE_PUMP: Anchor = ("server message pump", Rva(0x20F0BB0));
pub const SV_DATAGRAM: Anchor = ("server datagram handler", Rva(0x211B2A0));
pub const SV_SNAPSHOT_SENDER: Anchor = ("server snapshot sender", Rva(0x21FE830));
pub const CL_INPUT_SENDER: Anchor = ("client input sender", Rva(0x1340800));
pub const LOBBY_PUMPS: [Anchor; 4] = [
    ("lobby message pump", Rva(0x1EEB340)),
    ("lobby message pump", Rva(0x1EEB4F0)),
    ("lobby message pump", Rva(0x1EEB6A0)),
    ("lobby message pump", Rva(0x1EEBAD0)),
];
pub const LOBBY_SENDERS: [Anchor; 5] = [
    ("lobby message sender", Rva(0x1EEBDB0)),
    LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
    ("lobby message sender", Rva(0x1EEC1B0)),
    ("lobby message sender", Rva(0x1EEC340)),
    ("lobby message sender", Rva(0x1EEC520)),
];
pub const LOBBY_DISPATCH: Anchor = ("lobby message dispatcher", Rva(0x1EEB860));
pub const LOBBY_OOB_MESSAGE: Anchor = ("out-of-band lobby message handler", Rva(0x1EEBA10));
pub const MSG_INIT: Anchor = ("message initialiser", Rva(0x20FC4C0));
pub const MSG_SHORT_READER: Anchor = ("message 16-bit reader", Rva(0x20FE470));
pub const MSG_SHORT_WRITER: Anchor = ("message 16-bit writer", Rva(0x2119C10));
pub const LOBBY_MSG_TRANSPORT_SEND_TO_ADR: Anchor =
    ("lobby message send to an address", Rva(0x1EEC080));
pub const DW_INSTANT_HANDLE_LOBBY_MESSAGE: Anchor =
    ("instant lobby-message handler", Rva(0x143A7A0));
pub const LINE_READER: Anchor = ("message line reader", Rva(0x20FE680));
pub const FRIENDS_REFRESH: Anchor = ("friends list refresh", Rva(0x1E881B0));

pub const CONNECTION_STATE_GATE: Anchor = ("server-packet state gate", Rva(0x134CBB0));
pub const CONNECTION_ACTIVE: Anchor = ("connection-active test", Rva(0x1359900));
pub const XASSET_POOL_ALLOC: Anchor = ("asset pool allocator", Rva(0x13E9E50));
pub const XASSET_POOL_INIT: Anchor = ("asset pool initialiser", Rva(0x13E9F00));
pub const PRESENCE_PARTY_INIT: Anchor = ("presence party initialiser", Rva(0x1E850B0));

pub const GAMESTATE_READER: Anchor = ("gamestate configstring loop", Rva(0x1364EA0));
pub const CONFIGSTRING_MODIFIED: Anchor = ("configstring-modified handler", Rva(0x1320180));
pub const PRELOAD_READERS: [Anchor; 3] = [
    ("preload configstring reader", Rva(0x131E690)),
    ("preload configstring reader", Rva(0x131E790)),
    ("preload configstring reader", Rva(0x131E890)),
];
pub const DATAMASK_STATE_GETTER: Anchor = ("datamask state getter", Rva(0x20E9DB0));
pub const DVAR_CAN_CHANGE: Anchor = ("dvar can-change check", Rva(0x225B9B0));
pub const DVAR_SET_VARIANT: Anchor = ("dvar set-variant", Rva(0x226C510));
pub const DVAR_SET_WORKER: Anchor = ("dvar set-by-name worker", Rva(0x226AA00));
pub const CL_SYSTEM_INFO_CHANGED: Anchor = ("client system-info reader", Rva(0x13668B0));
pub const SV_CONFIGSTRING_BUILDER: Anchor = ("server configstring builder", Rva(0x21EB880));
pub const DVAR_INFO_STRING: Anchor = ("dvar info-string builder", Rva(0x20F9710));
pub const CONFIG_SAVE: Anchor = ("config-file save at quit", Rva(0x2286B50));
pub const LOBBY_EVENT_HANDLER_CTOR: Anchor = ("lobby event handler constructor", Rva(0x143A400));
pub const LOBBY_IM_DELIVERY: Anchor = ("lobby instant-message delivery", Rva(0x2898C00));
pub const LOBBY_LAST_SLOT_CALLER: Anchor = ("lobby listener's last-slot caller", Rva(0x289A1D0));

pub const STEAM_SLOT_CALLERS: [(&str, Rva, Rva); 9] = [
    (
        "GetPersonaName",
        addr::LIVE_BASE_USER_GET_NAME,
        addr::STEAM_FRIENDS_IFACE,
    ),
    (
        "GetFriendPersonaName",
        FRIEND_NAME_GETTER.1,
        addr::STEAM_FRIENDS_IFACE,
    ),
    ("BIsDlcInstalled", Rva(0x1EA3DE0), addr::STEAM_APPS_IFACE),
    ("BIsSubscribedApp", Rva(0x1EA33D0), addr::STEAM_APPS_IFACE),
    ("BIsVACBanned", Rva(0x1EA48C0), addr::STEAM_APPS_IFACE),
    (
        "GetDlcDownloadProgress",
        Rva(0x20FB930),
        addr::STEAM_APPS_IFACE,
    ),
    (
        "GetLobbyChatEntry",
        Rva(0x1EA6D80),
        addr::STEAM_MATCHMAKING_IFACE,
    ),
    (
        "CreateLobby",
        addr::LOBBY_CREATE_AGAIN,
        addr::STEAM_MATCHMAKING_IFACE,
    ),
    (
        "GetFriendCount",
        FRIENDS_REFRESH.1,
        addr::STEAM_FRIENDS_IFACE,
    ),
];
pub const FRIEND_BY_INDEX_CALLER: Rva = Rva(0x1DEDD40);

pub const MODE_CONTENT_OWNERSHIP: Rva = Rva(0x20F_AFE0);
pub const MODE_CONTENT_LOOKUP: Rva = Rva(0x20F_B8C0);

pub mod neighbour {
    use crate::addr::Rva;

    pub const DVAR_SET_BY_NAME_SIBLING: Rva = Rva(0x226A180);
    pub const BEFORE_BUILD_TITLE: Rva = Rva(0x22BC110);
    pub const UI_ENABLED_HANDLE: Rva = Rva(0x1686_E890);
}
