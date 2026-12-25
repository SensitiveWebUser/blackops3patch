// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::netproto::msg_type;

use super::matcher::rip_target;
use super::{Image, function_insns, loaded, skip};

#[test]
fn each_named_message_type_has_its_game_name() {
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
    let name = |t: i32| -> Option<String> {
        let at = table.checked_add(u32::try_from(t).ok()?.checked_mul(8)?)?;
        let p = u64::from_le_bytes(img.bytes_at(at, 8)?.try_into().ok()?);
        let rva = u32::try_from(p.checked_sub(base)?).ok()?;
        let s = img.bytes_at(rva, 64)?;
        let end = s.iter().position(|&b| b == 0)?;
        String::from_utf8(s.get(..end)?.to_vec()).ok()
    };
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
        assert_eq!(name(t).as_deref(), Some(want), "type {t:#x}");
        for off in [t - 1, t + 1] {
            assert_ne!(name(off).as_deref(), Some(want), "control: type {off:#x}");
        }
    }
}
