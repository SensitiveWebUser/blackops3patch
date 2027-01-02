// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::Entry;

macro_rules! row {
    ($m:path, $hook:ident, $detour:ident $(, $gate:expr)*) => {{
        use $m as m;
        static GATE: &[&crate::protections::Switch] = &[$($gate),*];
        #[cfg(windows)]
        {
            super::entry_gated(&m::$hook, m::$detour, GATE)
        }
        #[cfg(not(windows))]
        {
            Entry {
                slot: &m::$hook,
                detour: core::ptr::null_mut(),
                gate: GATE,
            }
        }
    }};
}

// EXC-034: Game hooks that are missing or misplaced.
pub fn all() -> Vec<Entry> {
    vec![
        row!(
            crate::game::campaign_fixes,
            SCR_GSC_OBJ_LINK,
            scr_gsc_obj_link_hook
        ),
        row!(crate::net::prep_msg, PREP_WRITE_MSG, hk_prep_write_msg),
        row!(crate::net::prep_msg, PREP_READ_MSG, hk_prep_read_msg),
        row!(crate::game::misc_hooks, BUILD_TITLE, hk_build_title),
        row!(crate::game::misc_hooks, SYSTEM_INFO, hk_system_info),
        row!(crate::net::print, GET_MSG_TYPE_NAME, hk_get_msg_type_name),
        row!(crate::game::misc_hooks, QMEMCPY, hk_qmemcpy),
        row!(crate::game::misc_hooks, CHARACTER_INDEX, hk_character_index),
        row!(
            crate::game::misc_hooks,
            REPLACE_DIRECTIVE,
            hk_replace_directive
        ),
        row!(crate::net::package, PACKAGE_INT, hk_package_int),
        row!(crate::net::package, PACKAGE_UINT, hk_package_uint),
        row!(crate::net::package, PACKAGE_UCHAR, hk_package_uchar),
        row!(crate::game::misc_hooks, DO_MODEL_STRING, hk_do_model_string),
        row!(crate::game::misc_hooks, CON_PRINT_TEXT, hk_con_print_text),
        row!(
            crate::game::misc_hooks,
            COUNT_TEXT_LINES,
            hk_count_text_lines
        ),
        row!(
            crate::net::presence,
            LIVE_STEAM_INIT_SERVER,
            hk_live_steam_init_server
        ),
        row!(crate::net::menu, CMD_MENU_RESPONSE, hk_cmd_menu_response),
        row!(
            crate::net::menu,
            CMD_MENU_RESPONSE_CACHED,
            hk_cmd_menu_response_cached
        ),
        row!(
            crate::game::misc_hooks,
            GET_MODEL_FROM_PATH_0,
            hk_get_model_from_path_0
        ),
        row!(
            crate::game::misc_hooks,
            GET_MODEL_FROM_PATH,
            hk_get_model_from_path
        ),
        row!(
            crate::game::misc_hooks,
            CREATE_MODEL_FROM_PATH,
            hk_create_model_from_path
        ),
        row!(crate::game::misc_hooks, ALLOCATE_NODE, hk_allocate_node),
        row!(
            crate::net::checksum,
            VERIFY_PACKET_CHECKSUM,
            hk_sys_verify_packet_checksum
        ),
        row!(crate::net::print, PRINT_MESSAGE, hk_print_message),
        row!(
            crate::net::print,
            PRINT_DEBUG_MESSAGE,
            hk_print_debug_message
        ),
        row!(crate::game::misc_hooks, EXEC_LUA_CMD, hk_exec_lua_cmd),
        row!(crate::game::misc_hooks, USER_GET_NAME, hk_user_get_name),
        row!(
            crate::net::instant,
            DW_INSTANT_DISPATCH_MESSAGE,
            hk_dw_instant_dispatch_message
        ),
        row!(
            crate::net::connectionless,
            CL_CONNECTIONLESS_CMD,
            hk_cl_connectionless_cmd
        ),
        row!(
            crate::net::presence,
            LIVE_PRESENCE_SERIALIZE,
            hk_live_presence_serialize
        ),
        row!(
            crate::net::connectionless,
            CL_GET_CONFIG_STRING,
            hk_cl_get_config_string
        ),
        row!(crate::game::misc_hooks, SUBSCRIBE_UGC, hk_subscribe_ugc),
        row!(crate::net::invites, ACCEPT_INVITE, hk_accept_invite),
        row!(crate::net::invites, SEND_JOIN_INFO, hk_send_join_info),
        row!(
            crate::net::invites,
            JOIN_MESSAGE_ACTION,
            hk_join_message_action
        ),
        row!(crate::game::misc_hooks, BROWSER_OPEN, hk_browser_open),
        row!(crate::net::package, PACKAGE_ELEMENT, hk_package_element),
        row!(
            crate::net::host_disconnect,
            HOST_DISCONNECT,
            hk_lobby_host_disconnect
        ),
        row!(
            crate::net::client_disconnect,
            CLIENT_DISCONNECT,
            hk_lobby_client_disconnect,
            &crate::protections::registry::NET_048
        ),
        row!(
            crate::net::reliable_data,
            RELIABLE_DATA,
            hk_lobby_reliable_data,
            &crate::protections::registry::NET_050
        ),
        row!(
            crate::net::reliable_data,
            MEMBER_REMOVE,
            hk_lobby_host_remove_member,
            &crate::protections::registry::NET_050
        ),
        row!(
            crate::net::peer_info,
            PEER_INFO,
            hk_lobby_peer_info,
            &crate::protections::registry::NET_051
        ),
        row!(
            crate::net::content_relay,
            CONTENT_RELAY,
            hk_lobby_client_content,
            &crate::protections::registry::NET_052
        ),
        row!(
            crate::net::agreement_response,
            AGREEMENT_RESPONSE,
            hk_lobby_agreement_response,
            &crate::protections::registry::NET_054
        ),
        row!(
            crate::net::migrate_test,
            MIGRATE_TEST,
            hk_lobby_migrate_test,
            &crate::protections::registry::NET_055
        ),
        row!(
            crate::net::migrate_start,
            MIGRATE_START,
            hk_lobby_migrate_start,
            &crate::protections::registry::NET_056
        ),
        row!(crate::net::voice, VOICE_PROCESS, hk_voice_packet_process),
        row!(crate::net::voice, VOICE_DISPATCH, hk_voice_packet_dispatch),
        row!(
            crate::game::server_command_text,
            LOCALIZE_FORMATTER,
            hk_localize_message_formatter
        ),
        row!(
            crate::game::lui_notify,
            PARSE_LUI_NOTIFY,
            hk_cg_parse_lui_notify
        ),
        row!(crate::game::cinematic, CLIENT_COMMAND, hk_client_command),
        row!(
            crate::game::cinematic,
            CINEMATIC_START,
            hk_cinematic_start_playback
        ),
        row!(
            crate::net::reliable_ack,
            EXECUTE_CLIENT_MESSAGE,
            hk_sv_execute_client_message
        ),
        row!(crate::game::demo_xanim, DEMO_ADD_XANIM, hk_demo_add_xanim),
        row!(
            crate::net::configstring,
            CL_STORE_CONFIG_STRING,
            hk_cl_store_config_string
        ),
        row!(
            crate::net::dvar_write,
            DVAR_SET_FROM_STRING_BY_NAME,
            hk_dvar_set_from_string_by_name,
            &crate::protections::registry::NET_047
        ),
        row!(
            crate::lua::loadlib,
            HKS_PACKAGE_LOADLIB,
            hk_hks_package_loadlib
        ),
        row!(crate::game::sys_error_format, SYS_ERROR, hk_sys_error),
        row!(crate::game::havok, HAVOK_VDB_SERVE, hk_havok_vdb_serve),
        row!(
            crate::game::paragon_icon,
            PARAGON_ICON_IMAGE,
            hk_paragon_icon_get_image
        ),
        row!(
            crate::game::paragon_icon,
            PARAGON_ICON_NAME,
            hk_paragon_icon_get_name
        ),
        row!(
            crate::lua::loadlib,
            HKS_REQUIRE_C_LOADER,
            hk_hks_require_c_loader
        ),
        row!(
            crate::lua::require_loaders,
            LOADER_LUA,
            hk_hks_package_lua_loader
        ),
        row!(
            crate::lua::require_loaders,
            LOADER_C,
            hk_hks_package_c_loader
        ),
        row!(
            crate::lua::require_loaders,
            LOADER_C_ROOT,
            hk_hks_package_c_root_loader
        ),
        row!(
            crate::lua::require_loaders,
            EXPAND_PATH_TEMPLATE,
            hk_hks_expand_path_template
        ),
        row!(crate::lua::open_url, OPEN_URL, hk_engine_open_url),
        row!(
            crate::lua::io_open,
            HKS_IO_FILE_OPEN_HOOK,
            hk_hks_io_file_open
        ),
        row!(crate::lua::io_open, HKS_IO_LINES_HOOK, hk_hks_io_lines),
        row!(
            crate::lua::own_files,
            HKS_PROFILE_MEMORY_STATS_HOOK,
            hk_hks_profile_memory_stats
        ),
        row!(
            crate::lua::own_files,
            HKS_PROFILE_GRAPH_HEAP_HOOK,
            hk_hks_profile_graph_heap
        ),
        row!(
            crate::lua::io_popen,
            HKS_IO_PROCESS_OPEN_HOOK,
            hk_hks_io_process_open,
            &crate::protections::registry::STEAM_036
        ),
        row!(
            crate::game::asset_stream,
            LOAD_STREAM,
            hk_load_stream,
            &crate::protections::registry::STEAM_037
        ),
        row!(
            crate::game::asset_pointer,
            RESOLVE_ADDRESS,
            hk_load_resolve_address,
            &crate::protections::registry::STEAM_040
        ),
        row!(
            crate::game::asset_pointer,
            RESOLVE_ALIAS,
            hk_load_resolve_alias,
            &crate::protections::registry::STEAM_040
        ),
        row!(
            crate::game::fastfile_chunk,
            CHUNK_UNPACK,
            hk_fastfile_chunk_unpack
        ),
        row!(crate::net::gs_p2p, GS_P2P_PUMP, hk_gs_p2p_pump),
        row!(
            crate::net::auth::dedicated,
            CONNECT_WORKER,
            hk_lobby_join_source_ip
        ),
        row!(
            crate::net::auth::datagram,
            NET_SEND_PACKET,
            hk_net_send_packet
        ),
        row!(
            crate::net::auth::datagram,
            NET_GET_PACKET,
            hk_net_get_packet
        ),
        row!(
            crate::net::auth::fragment,
            NET_FRAGMENT_SEND,
            hk_net_fragment_send
        ),
        row!(
            crate::net::auth::fragment,
            NET_FRAGMENT_ASSEMBLE,
            hk_net_fragment_assemble
        ),
        row!(
            crate::net::auth::datagram,
            NET_BUNDLE_SEND,
            hk_net_bundle_send
        ),
        row!(
            crate::net::auth::im,
            DW_INSTANT_SEND,
            hk_dw_instant_send_message
        ),
        row!(crate::net::auth::im, P2P_SEND_INSTANT, hk_p2p_send_instant),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::Switch;
    use crate::protections::registry::{
        NET_047, NET_048, NET_050, NET_051, NET_052, NET_054, NET_055, NET_056, STEAM_036,
        STEAM_037, STEAM_040,
    };
    use game_data::Rva;
    use game_data::addr as a;

    fn names() -> Vec<&'static str> {
        all().iter().map(|e| e.slot.name()).collect()
    }

    #[test]
    fn hook_names_are_unique() {
        let mut v = names();
        let n = v.len();
        v.sort_unstable();
        v.dedup();
        assert_eq!(v.len(), n);
    }

    #[test]
    fn a_gated_hook_is_in_its_protections_checklist_row() {
        use crate::lifecycle::checklist::{NEEDS, Part};
        let mut seen = 0;
        for e in all() {
            for sw in e.gate {
                seen += 1;
                let row = NEEDS.iter().find(|(id, _)| *id == sw.id());
                let hook = Part::Hook(e.slot.name());
                assert!(
                    row.is_some_and(|(_, parts)| parts.contains(&hook)),
                    "{}: {hook:?}",
                    sw.id()
                );
            }
        }
        assert!(seen > 0);
    }

    #[test]
    fn the_creation_order_holds() {
        let have = names();
        assert_eq!(have.first().copied(), Some("hkScr_GscObjLink"));
        const TRANSPORT: [&str; 7] = [
            "hkNET_SendPacket",
            "hkNET_GetPacket",
            "hkNET_FragmentSend",
            "hkNET_FragmentAssemble",
            "hkNET_BundleSend",
            "hkdwInstantSendMessage",
            "hkP2PSendInstant",
        ];
        assert_eq!(
            have.get(have.len() - TRANSPORT.len()..),
            Some(&TRANSPORT[..])
        );
    }

    #[test]
    fn every_hook_targets_its_address() {
        const P: bool = true;
        const N: bool = false;
        let rows: &[(&str, Rva, bool, &[&'static Switch])] = &[
            ("hkScr_GscObjLink", a::SCR_GSC_OBJ_LINK, N, &[]),
            (
                "hkLobbyMsgRW_PrepWriteMsg",
                a::LOBBY_MSG_RW_PREP_WRITE_MSG,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PrepReadMsg",
                a::LOBBY_MSG_RW_PREP_READ_MSG,
                P,
                &[],
            ),
            ("hkCOD_GetBuildTitle", a::COD_GET_BUILD_TITLE, N, &[]),
            ("hkLive_SystemInfo", a::LIVE_SYSTEM_INFO, N, &[]),
            (
                "hkLobbyTypes_GetMsgTypeName",
                a::LOBBY_TYPES_GET_MSG_TYPE_NAME,
                P,
                &[],
            ),
            ("hkqmemcpy", a::QMEMCPY, P, &[]),
            (
                "hkflsomeWeirdCharacterIndex",
                a::FL_SOME_WEIRD_CHARACTER_INDEX,
                P,
                &[],
            ),
            (
                "hkSEH_ReplaceDirectiveInStringWithBinding",
                a::SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PackageInt",
                a::LOBBY_MSG_RW_PACKAGE_INT,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PackageUInt",
                a::LOBBY_MSG_RW_PACKAGE_UINT,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PackageUChar",
                a::LOBBY_MSG_RW_PACKAGE_UCHAR,
                P,
                &[],
            ),
            (
                "hkUI_DoModelStringReplacement",
                a::UI_DO_MODEL_STRING_REPLACEMENT,
                P,
                &[],
            ),
            ("hkCon_PrintText", a::CON_PRINT_TEXT, P, &[]),
            ("hkUI_CountTextLines", a::UI_COUNT_TEXT_LINES, P, &[]),
            ("hkLiveSteam_InitServer", a::LIVE_STEAM_INIT_SERVER, P, &[]),
            ("hkCMD_MenuResponse_f", a::CMD_MENU_RESPONSE_F, P, &[]),
            (
                "hkCMD_MenuResponseCached_f",
                a::CMD_MENU_RESPONSE_CACHED_F,
                P,
                &[],
            ),
            (
                "hkUI_Model_GetModelFromPath_0",
                a::UI_MODEL_GET_MODEL_FROM_PATH_0,
                P,
                &[],
            ),
            (
                "hkUI_Model_GetModelFromPath",
                a::UI_MODEL_GET_MODEL_FROM_PATH,
                P,
                &[],
            ),
            (
                "hkUI_Model_CreateModelFromPath",
                a::UI_MODEL_CREATE_MODEL_FROM_PATH,
                P,
                &[],
            ),
            ("hkUI_Model_AllocateNode", a::UI_MODEL_ALLOCATE_NODE, P, &[]),
            (
                "hkSys_VerifyPacketChecksum",
                a::SYS_VERIFY_PACKET_CHECKSUM,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PrintMessage",
                a::LOBBY_MSG_RW_PRINT_MESSAGE,
                P,
                &[],
            ),
            (
                "hkLobbyMsgRW_PrintDebugMessage",
                a::LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE,
                P,
                &[],
            ),
            ("hkExecLuaCMD", a::EXEC_LUA_CMD, P, &[]),
            ("hkLive_UserGetName", a::LIVE_USER_GET_NAME, N, &[]),
            (
                "hkdwInstantDispatchMessage",
                a::DW_INSTANT_DISPATCH_MESSAGE,
                P,
                &[],
            ),
            ("hkCL_ConnectionlessCMD", a::CL_CONNECTIONLESS_CMD, P, &[]),
            (
                "hkLivePresence_Serialize",
                a::LIVE_PRESENCE_SERIALIZE,
                P,
                &[],
            ),
            ("hkCL_GetConfigString", a::CL_GET_CONFIG_STRING, P, &[]),
            ("hkMods_SubscribeUGC", a::MODS_SUBSCRIBE_UGC, P, &[]),
            (
                "hkLiveInvites_AcceptInvite",
                a::LIVE_INVITES_ACCEPT_INVITE,
                P,
                &[],
            ),
            (
                "hkLiveInvites_SendJoinInfo",
                a::LIVE_INVITES_SEND_JOIN_INFO,
                P,
                &[],
            ),
            (
                "hkLiveInvites_JoinMessageAction",
                a::LIVE_INVITES_JOIN_MESSAGE_ACTION,
                P,
                &[],
            ),
            ("hkUI_BrowserOpen", a::UI_BROWSER_OPEN, P, &[]),
            (
                "hkLobbyMsgRW_PackageElement",
                a::LOBBY_MSG_RW_PACKAGE_ELEMENT,
                P,
                &[],
            ),
            (
                "hkLobbyMsg_HostDisconnect",
                a::LOBBY_HOST_DISCONNECT_HANDLER,
                P,
                &[],
            ),
            (
                "hkLobbyMsg_ClientDisconnect",
                a::LOBBY_CLIENT_DISCONNECT_HANDLER,
                P,
                &[&NET_048],
            ),
            (
                "hkLobbyMsg_ReliableData",
                a::LOBBY_CLIENT_RELIABLE_HANDLER,
                P,
                &[&NET_050],
            ),
            (
                "hkLobbyHost_RemoveMember",
                a::LOBBY_HOST_REMOVE_MEMBER,
                P,
                &[&NET_050],
            ),
            (
                "hkLobbyMsg_PeerInfo",
                a::LOBBY_PEER_INFO_HANDLER,
                P,
                &[&NET_051],
            ),
            (
                "hkLobbyMsg_ClientContent",
                a::LOBBY_CLIENT_CONTENT_HANDLER,
                P,
                &[&NET_052],
            ),
            (
                "hkLobbyMsg_AgreementResponse",
                a::LOBBY_AGREEMENT_RESPONSE_HANDLER,
                P,
                &[&NET_054],
            ),
            (
                "hkLobbyMsg_MigrateTest",
                a::LOBBY_MIGRATE_TEST_HANDLER,
                P,
                &[&NET_055],
            ),
            (
                "hkLobbyMsg_MigrateStart",
                a::LOBBY_MIGRATE_START_HANDLER,
                P,
                &[&NET_056],
            ),
            ("hkVoicePacketProcess", a::VOICE_PACKET_PROCESS, P, &[]),
            ("hkVoicePacketDispatch", a::VOICE_PACKET_DISPATCH, P, &[]),
            (
                "hkCG_LocalizeMessageFormatter",
                a::CG_LOCALIZE_MESSAGE_FORMATTER,
                P,
                &[],
            ),
            ("hkCG_ParseLUINotify", a::CG_PARSE_LUI_NOTIFY, P, &[]),
            ("hkClientCommand", a::G_CLIENT_COMMAND, P, &[]),
            (
                "hkCinematic_StartPlayback",
                a::CINEMATIC_START_PLAYBACK,
                P,
                &[],
            ),
            (
                "hkSV_ExecuteClientMessage",
                a::SV_EXECUTE_CLIENT_MESSAGE,
                P,
                &[],
            ),
            ("hkDemo_AddXAnim", a::DEMO_ADD_XANIM, P, &[]),
            ("hkCL_StoreConfigString", a::CL_STORE_CONFIG_STRING, P, &[]),
            (
                "hkDvar_SetFromStringByName",
                a::DVAR_SET_FROM_STRING_BY_NAME,
                P,
                &[&NET_047],
            ),
            ("hkHks_PackageLoadlib", a::HKS_PACKAGE_LOADLIB, P, &[]),
            ("hkSys_Error", a::SYS_ERROR, P, &[]),
            (
                "hkHavokVisualDebugger_serve",
                a::HK_VISUAL_DEBUGGER_SERVE,
                P,
                &[],
            ),
            ("hkParagonIcon_GetImage", a::PARAGON_ICON_IMAGE, P, &[]),
            ("hkParagonIcon_GetName", a::PARAGON_ICON_NAME, P, &[]),
            ("hkHks_RequireCLoader", a::HKS_REQUIRE_C_LOADER, P, &[]),
            ("hkHks_PackageLuaLoader", a::HKS_LOADER_LUA, P, &[]),
            ("hkHks_PackageCLoader", a::HKS_LOADER_C, P, &[]),
            ("hkHks_PackageCRootLoader", a::HKS_LOADER_C_ROOT, P, &[]),
            (
                "hkHks_ExpandPathTemplate",
                a::HKS_EXPAND_PATH_TEMPLATE,
                P,
                &[],
            ),
            ("hkEngine_OpenURL", a::LUA_ENGINE_OPEN_URL, P, &[]),
            ("hkHks_IoFileOpen", a::HKS_IO_FILE_OPEN, P, &[]),
            ("hkHks_IoLines", a::HKS_IO_LINES, P, &[]),
            (
                "hkHks_ProfileMemoryStats",
                a::HKS_PROFILE_MEMORY_STATS,
                P,
                &[],
            ),
            ("hkHks_ProfileGraphHeap", a::HKS_PROFILE_GRAPH_HEAP, P, &[]),
            (
                "hkHks_IoProcessOpen",
                a::HKS_IO_PROCESS_OPEN,
                P,
                &[&STEAM_036],
            ),
            ("hkLoad_Stream", a::LOAD_STREAM, N, &[&STEAM_037]),
            (
                "hkLoad_ResolveAddress",
                a::LOAD_RESOLVE_ADDRESS,
                N,
                &[&STEAM_040],
            ),
            (
                "hkLoad_ResolveAlias",
                a::LOAD_RESOLVE_ALIAS,
                N,
                &[&STEAM_040],
            ),
            ("hkFastfile_ChunkUnpack", a::FASTFILE_CHUNK_UNPACK, P, &[]),
            ("hkLiveSteam_GsP2pPump", a::STEAM_GS_P2P_PUMP, P, &[]),
            ("hkLobbyJoinSource_IP", a::LOBBY_JOIN_SOURCE_IP, P, &[]),
            ("hkNET_SendPacket", a::NET_SEND_PACKET, P, &[]),
            ("hkNET_GetPacket", a::NET_GET_PACKET, P, &[]),
            ("hkNET_FragmentSend", a::NET_FRAGMENT_SEND, P, &[]),
            ("hkNET_FragmentAssemble", a::NET_FRAGMENT_ASSEMBLE, P, &[]),
            ("hkNET_BundleSend", a::NET_BUNDLE_SEND, P, &[]),
            ("hkdwInstantSendMessage", a::DW_INSTANT_SEND_MESSAGE, P, &[]),
            ("hkP2PSendInstant", a::P2P_SEND_INSTANT, P, &[]),
        ];
        let all = all();
        assert_eq!(all.len(), rows.len());
        for (e, &(name, target, protective, gate)) in all.iter().zip(rows) {
            assert_eq!(e.slot.name(), name);
            assert_eq!(e.slot.target(), target, "{name}");
            assert_eq!(e.slot.protective(), protective, "{name}");
            let same_gate = e.gate.len() == gate.len()
                && e.gate.iter().zip(gate).all(|(h, w)| core::ptr::eq(*h, *w));
            assert!(same_gate, "{name}");
        }
    }

    #[test]
    fn the_hooked_addresses_are_the_ones_marked_as_hooks() {
        let hooks = a::ALL.iter().filter(|e| e.kind == a::Kind::Hook);
        let mut marked: Vec<u32> = hooks.map(|e| e.rva.0).collect();
        let mut hooked: Vec<u32> = all().iter().map(|e| e.slot.target().0).collect();
        marked.sort_unstable();
        hooked.sort_unstable();
        assert_eq!(hooked, marked);
    }

    #[test]
    fn online_set_names_exist_and_are_protective() {
        let all = all();
        let names: Vec<&str> = crate::hooks::online_set().collect();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "a name is listed twice");
        assert!(names.len() > crate::hooks::AUTH_SET.len());
        for name in names {
            let rows: Vec<&Entry> = all.iter().filter(|e| e.slot.name() == name).collect();
            assert_eq!(rows.len(), 1, "{name}");
            let [e] = rows.as_slice() else { unreachable!() };
            assert!(e.slot.protective(), "{name}");
            assert!(e.gate.is_empty(), "{name}");
        }
    }

    #[test]
    fn every_ungated_protective_hook_is_online_or_left_out_on_purpose() {
        const LEFT_OUT: [&str; 17] = [
            "hkUI_CountTextLines",
            "hkLiveSteam_InitServer",
            "hkDemo_AddXAnim",
            "hkHks_PackageLoadlib",
            "hkHavokVisualDebugger_serve",
            "hkHks_RequireCLoader",
            "hkHks_PackageLuaLoader",
            "hkHks_PackageCLoader",
            "hkHks_PackageCRootLoader",
            "hkHks_ExpandPathTemplate",
            "hkEngine_OpenURL",
            "hkHks_IoFileOpen",
            "hkHks_IoLines",
            "hkHks_ProfileMemoryStats",
            "hkHks_ProfileGraphHeap",
            "hkFastfile_ChunkUnpack",
            "hkLobbyJoinSource_IP",
        ];
        let found: Vec<&str> = all()
            .iter()
            .filter(|e| e.slot.protective() && e.gate.is_empty())
            .map(|e| e.slot.name())
            .filter(|name| !crate::hooks::online_set().any(|n| n == *name))
            .collect();
        assert_eq!(found, LEFT_OUT);
    }

    #[test]
    fn only_a_beta_has_a_gated_hook() {
        for e in all() {
            for sw in e.gate {
                assert_eq!(
                    sw.stage(),
                    crate::protections::Stage::Beta,
                    "{}: remove the gate of {} and mark the hook `.protective()`, then add it to \
                     ONLINE_EXTRA when it filters remote input, or else to LEFT_OUT",
                    sw.id(),
                    e.slot.name()
                );
            }
        }
    }

    #[test]
    fn the_connect_worker_is_outside_the_online_set() {
        assert_eq!(
            crate::net::auth::dedicated::INITIATION_SET,
            ["hkLobbyJoinSource_IP"]
        );
        assert!(!crate::hooks::online_set().any(|n| n == "hkLobbyJoinSource_IP"));
    }
}
