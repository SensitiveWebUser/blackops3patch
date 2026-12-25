// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub mod configstring {
    pub const PRELOAD: i32 = 0xE2B;
}

pub mod msg_type {
    pub const INFO_REQUEST: i32 = 0;
    pub const INFO_RESPONSE: i32 = 1;
    pub const LOBBY_STATE: i32 = 2;
    pub const LOBBY_STATE_GAME: i32 = 3;
    pub const HOST_HEARTBEAT: i32 = 7;
    pub const RELIABLE_DATA: i32 = 0x0D;
    pub const JOIN_PARTY: i32 = 0x10;
    pub const MODIFIED_STATS: i32 = 0x0F;
    pub const AGREEMENT_RESPONSE: i32 = 0x13;
    pub const JOIN_MEMBER_INFO: i32 = 0x15;
    pub const SERVERLIST_INFO: i32 = 0x16;
    pub const MIGRATE_TEST: i32 = 0x19;
    pub const MIGRATE_START: i32 = 0x1B;
    pub const VOICE_PACKET: i32 = 0x1E;
    pub const UNINSPECTED: [i32; 3] = [MODIFIED_STATS, SERVERLIST_INFO, VOICE_PACKET];
    pub const LAST: i32 = 0x20;
}

pub mod lobby_type {
    pub const SESSION_MAX: i64 = 1;
    pub const FIELD_LAST: u32 = 2;
}

pub mod lobby_mode {
    pub const LOBBY: i32 = 0;
    pub const CUSTOM: i32 = 1;
    pub const THEATER: i32 = 2;
    pub const ARENA: i32 = 3;
}

pub const MAIN_MODE_CAMPAIGN: i32 = 0;

pub mod session_mode {
    use core::ffi::CStr;

    pub const CAMPAIGN_ID: i32 = 2;
    pub const CAMPAIGN: &CStr = c"CP";
}

pub mod nat_type {
    pub const UNKNOWN: u8 = 4;
}

pub mod datamask {
    pub const STATE_SHIFT: u32 = 28;
    pub const BIT_9: u32 = 1 << 9;
    pub const DISCONNECT_BIT: u32 = 1 << 2;
    pub const LEADER_ACTIVITY_BIT: u32 = 1 << 3;
    pub const PLATFORM_SESSION_BIT: u32 = 1 << 11;
}

pub mod dvar_flags {
    pub const SYSTEMINFO: u32 = 0x4;
    pub const LATCH: u32 = 0x10;
    pub const ROM: u32 = 0x20;
    pub const INIT: u32 = 0x80;
    pub const CHEAT: u32 = 0x100;
}

pub mod connectionless {
    use core::ffi::CStr;

    pub const SERVER_TO_CLIENT: [&[u8]; 10] = [
        b"connectResponse",
        b"connectResponseMigration",
        b"statusResponse",
        b"error",
        b"disconnect",
        b"print",
        b"steamAuthReq",
        b"keyAuthorize",
        b"loadingnewmap",
        b"fastrestart",
    ];

    pub const CLIENT_ACCEPTS: [&[u8]; 17] = [
        b"connectResponse",
        b"statresponse",
        b"LM",
        b"disconnect",
        b"loadoutResponse",
        b"infoResponse",
        b"statusResponse",
        b"keyAuthorize",
        b"error",
        b"print",
        b"fastrestart",
        b"ping",
        b"pinga",
        b"steamAuthReq",
        b"cfl",
        b"connectResponseMigration",
        b"loadingnewmap",
    ];

    pub const REQUEST_STATS: &CStr = c"requeststats";
    pub const REQUEST_STATS_NL: &CStr = c"requeststats\n";
}

pub mod client_command {
    pub const VIDEO_START: &[u8] = b"video_start";
    pub const VIDEO_START_LOOPED: &[u8] = b"video_start_looped";
}

pub mod menu_response {
    use core::ffi::CStr;

    pub const ARGC: i32 = 4;
    pub const SERVER_ID_ARG: i32 = 1;
    pub const MENU_INDEX_ARG: i32 = 2;
    pub const RESPONSE_ARG: i32 = 3;

    pub const BAD: &CStr = c"bad";
    pub const BAD_SPAWN: &CStr = c"badspawn";
    pub const KILL_SERVER: &CStr = c"killserverpc";
    pub const END_GAME: &CStr = c"endgame";
    pub const END_ROUND: &CStr = c"endround";
    pub const RESTART_LEVEL_ZM: &CStr = c"restart_level_zm";
}

pub mod fragment {
    pub const MARKER: u8 = 0xE0;
    pub const PREFIX: usize = 1 + 8 + 8;
    pub const ENTRY_HDR: usize = 1 + 2 + 4 + 1 + 1 + 2;
    pub const HDR: usize = PREFIX + ENTRY_HDR;
    pub const ENTRY_KIND_MASK: u8 = 0xC0;
    pub const ENTRY_KIND_RECORD: u8 = 0x40;
}

pub mod instant {
    pub const HDR: usize = 2;
}

const _: () = {
    assert!(dvar_flags::LATCH.is_power_of_two() && dvar_flags::CHEAT.is_power_of_two());
    assert!(dvar_flags::SYSTEMINFO.is_power_of_two());
    assert!(datamask::STATE_SHIFT < 32);
    assert!(lobby_type::SESSION_MAX < lobby_type::FIELD_LAST as i64);
    assert!(fragment::ENTRY_KIND_RECORD & !fragment::ENTRY_KIND_MASK == 0);
    assert!(menu_response::RESPONSE_ARG == menu_response::ARGC - 1);
};

#[cfg(test)]
mod tests {
    use super::connectionless::{
        CLIENT_ACCEPTS, REQUEST_STATS, REQUEST_STATS_NL, SERVER_TO_CLIENT,
    };

    #[test]
    fn the_newline_form_is_the_command_plus_a_newline() {
        let mut want = REQUEST_STATS.to_bytes().to_vec();
        want.push(b'\n');
        assert_eq!(REQUEST_STATS_NL.to_bytes(), want);
    }

    #[test]
    fn the_client_accepts_every_server_command() {
        for cmd in SERVER_TO_CLIENT {
            assert!(
                CLIENT_ACCEPTS.contains(&cmd),
                "{}",
                String::from_utf8_lossy(cmd)
            );
        }
    }
}
