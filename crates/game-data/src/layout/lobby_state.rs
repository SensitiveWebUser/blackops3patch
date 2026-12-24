// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{
    Field, LOBBY_CLIENT_SLOTS, LOBBY_CLIENT_SLOTS_I32, LOBBY_STATE_GAME_BLOB,
    LOBBY_STATE_GAME_SIZE, rows_end,
};

pub const CLIENT_COUNT: usize = 0x60;
pub const MAIN_MODE: usize = 0x8;
pub const LOBBY_MODE: usize = 0x14;
pub const CLIENTS: usize = 0x68;
pub const CLIENT_STRIDE: usize = 0x490;
pub const CLIENT_MUTABLE: usize = 0x40;
pub const MIGRATE_BITS: usize = 0x5288;
pub const NOMINEES: usize = 0x5290;
pub const NOMINEE_STRIDE: usize = 8;
pub const SESSION_ID: usize = 0x5320;
pub const LOBBY_STATE_END: usize = 0x53C8;
pub const VOTE_COUNT: usize = 0x5454;
pub const VOTES: usize = 0x5458;
pub const VOTE_STRIDE: usize = 0x20;
pub const PLIST_ID: usize = 0x6F58;
pub const CLIENTS18: usize = 0x6F6C;
pub const CLIENT18_STRIDE: usize = 0x24;
pub const CLIENT18_VOTE_COUNT: usize = 0x18;
pub const CP_QUEUED_LEVEL: usize = 0x71F4;
pub const SETTINGS_SIZE: usize = 0x72D8;
pub const SETTINGS: usize = LOBBY_STATE_GAME_BLOB;
pub const SETTINGS_MAX: i32 = 0xC000;

pub const MAX_CLIENTS: i32 = LOBBY_CLIENT_SLOTS_I32;
pub const MAX_NOMINEES: usize = LOBBY_CLIENT_SLOTS;
pub const MAX_VOTES: u32 = 216;
pub const MAX_CLIENT_VOTES: u32 = 12;

const _: () = {
    assert!(CLIENTS + CLIENT_STRIDE * LOBBY_CLIENT_SLOTS == MIGRATE_BITS);
    assert!(NOMINEES + NOMINEE_STRIDE * MAX_NOMINEES == SESSION_ID);
    assert!(VOTES + VOTE_STRIDE * MAX_VOTES as usize == PLIST_ID);
    assert!(CLIENTS18 + CLIENT18_STRIDE * LOBBY_CLIENT_SLOTS == CP_QUEUED_LEVEL);
    assert!(MAX_CLIENT_VOTES as usize * LOBBY_CLIENT_SLOTS == MAX_VOTES as usize);
    assert!(SETTINGS + SETTINGS_MAX as usize <= LOBBY_STATE_GAME_SIZE);
    assert!(SETTINGS_SIZE + 4 <= SETTINGS && VOTE_COUNT + 4 <= SETTINGS);
    assert!(CLIENT_COUNT < SETTINGS && LOBBY_MODE < SETTINGS && MAIN_MODE < SETTINGS);
    assert!(CP_QUEUED_LEVEL <= SETTINGS);
};

pub const HEADER: &[Field] = &[
    Field::int(c"statenum", 0x0),
    Field::int(c"networkmode", 0x4),
    Field::int(c"mainmode", MAIN_MODE),
    Field::int(c"partyprivacy", 0xC),
    Field::int(c"lobbytype", 0x10),
    Field::int(c"lobbymode", LOBBY_MODE),
    Field::int(c"sessionstatus", 0x18),
    Field::int(c"uiscreen", 0x1C),
    Field::uchar(c"leaderactivity", 0x20),
    Field::string(c"key", 0x24, 0x20),
    Field::xuid(c"leader", 0x48),
    Field::xuid(c"platformsession", 0x50),
    Field::int(c"maxclients", 0x58),
    Field::boolean(c"isadvertised", 0x5C),
    Field::int(c"clientcount", CLIENT_COUNT),
    Field::string(c"sessionid", SESSION_ID, 0x40),
    Field::string(c"sessioninfo", 0x5360, 0x40),
    Field::string(c"ugcName", 0x53A0, 0x20),
    Field::uint(c"ugcVersion", 0x53C0),
];

pub const CLIENT: &[Field] = &[
    Field::xuid(c"xuid", 0x0),
    Field::uchar(c"clientNum", 0x8),
    Field::string(c"gamertag", 0x9, 0x20),
    Field::boolean(c"isGuest", 0x29),
    Field::u64(c"lobbyid", 0x30),
    Field::int(c"connectbit", 0x454),
    Field::int(c"score", 0x450),
    Field::glob(c"address", 0x459, 0x25),
    Field::int(c"qport", 0x38),
    Field::uchar(c"band", 0x3C),
    Field::uint(c"netsrc", 0x480),
    Field::uint(c"joinorder", 0x484),
    Field::uint(c"dlcBits", 0x488),
    Field::mutable_client_info(CLIENT_MUTABLE),
];

pub const MIGRATION: &[Field] = &[
    Field::uchar(c"migratebits", MIGRATE_BITS),
    Field::int(c"lasthosttimems", 0x528C),
];

pub const NOMINEE: &[Field] = &[Field::xuid(c"xuid", 0x0)];

pub const TYPE2_TRAILER: &[Field] = &[Field::int(c"plistid", LOBBY_STATE_END)];

pub const GAME_HEADER: &[Field] = &[
    Field::int(c"serverstatus", LOBBY_STATE_END),
    Field::int(c"launchnonce", 0x53CC),
    Field::u64(c"matchhashlow", 0x53D0),
    Field::u64(c"matchhashhigh", 0x53D8),
    Field::int(c"status", 0x5448),
    Field::int(c"statusvalue", 0x544C),
    Field::int(c"gamemode", 0x53E0),
    Field::string(c"gametype", 0x53E4, 0x20),
    Field::string(c"map", 0x5404, 0x20),
    Field::string(c"ugcName", 0x5424, 0x20),
    Field::uint(c"ugcVersion", 0x5444),
];

pub const CAMPAIGN: &[Field] = &[
    Field::string(c"cpqueuedlevel", CP_QUEUED_LEVEL, 0x20),
    Field::boolean(c"movieskipped", 0x7214),
];

pub const VOTE: &[Field] = &[
    Field::short(c"itemtype", 0x8),
    Field::uint(c"item", 0xC),
    Field::short(c"itemgroup", 0x10),
    Field::short(c"attachment", 0x14),
    Field::short(c"votetype", 0x18),
    Field::xuid(c"votexuid", 0x0),
];

pub const CLIENT18_LOBBY: &[Field] = &[
    Field::int(c"team", 0x0),
    Field::int(c"mapvote", 0x4),
    Field::boolean(c"readyup", 0x8),
];
pub const CLIENT18_CUSTOM_HEAD: &[Field] = &[
    Field::int(c"team", 0x0),
    Field::int(c"pregamepos", 0x10),
    Field::int(c"pregamestate", 0xC),
    Field::uint(c"clvotecount", CLIENT18_VOTE_COUNT),
];
pub const CLIENT18_ARENA_HEAD: &[Field] = &[
    Field::int(c"team", 0x0),
    Field::int(c"mapvote", 0x4),
    Field::int(c"pregamepos", 0x10),
    Field::int(c"pregamestate", 0xC),
    Field::uint(c"clvotecount", CLIENT18_VOTE_COUNT),
];
pub const CLIENT18_TAIL: &[Field] = &[
    Field::uint(c"character", 0x1C),
    Field::uint(c"loadout", 0x20),
];

pub const PLIST: &[Field] = &[
    Field::int(c"plistid", PLIST_ID),
    Field::int(c"plistcurr", 0x6F5C),
    Field::glob(c"plistentries", 0x6F60, 8),
];
pub const PLIST_NAV: &[Field] = &[
    Field::uchar(c"plistnext", 0x6F68),
    Field::uchar(c"plistprev", 0x6F69),
    Field::uchar(c"plistprevcount", 0x6F6A),
];

pub const VOTE_COUNT_FIELD: &[Field] = &[Field::int(c"votecount", VOTE_COUNT)];
pub const SETTINGS_SIZE_FIELD: &[Field] = &[Field::int(c"settingssize", SETTINGS_SIZE)];
pub const CUSTOM_TAIL: &[Field] = &[
    Field::int(c"compstate", 0x5450),
    Field::string(c"customname", 0x7294, 0x40),
    Field::boolean(c"customofficial", 0x72D4),
];
pub const ARENA_HEAD: &[Field] = &[
    Field::int(c"compstate", 0x5450),
    Field::int(c"votecount", VOTE_COUNT),
];
pub const THEATER: &[Field] = &[
    Field::string(c"demoname", 0x7215, 0x20),
    Field::u64(c"fileid", 0x7238),
    Field::int(c"filesize", 0x7240),
    Field::boolean(c"isuserfile", 0x7244),
    Field::boolean(c"islivestream", 0x7245),
    Field::int(c"mainmode", 0x7250),
    Field::string(c"demomode", 0x7254, 0x20),
    Field::string(c"filecategory", 0x7274, 0x20),
    Field::xuid(c"authorxuid", 0x7248),
];

const _: () = {
    assert!(rows_end(CLIENT) <= CLIENT_STRIDE);
    assert!(rows_end(NOMINEE) <= NOMINEE_STRIDE);
    assert!(rows_end(VOTE) <= VOTE_STRIDE);
    assert!(rows_end(CLIENT18_LOBBY) <= CLIENT18_STRIDE);
    assert!(rows_end(CLIENT18_ARENA_HEAD) <= CLIENT18_STRIDE);
    assert!(rows_end(CLIENT18_CUSTOM_HEAD) <= CLIENT18_STRIDE);
    assert!(rows_end(CLIENT18_TAIL) <= CLIENT18_STRIDE);
    assert!(rows_end(HEADER) <= LOBBY_STATE_END);
    assert!(rows_end(MIGRATION) <= NOMINEES);
    assert!(rows_end(GAME_HEADER) <= VOTE_COUNT);
    assert!(rows_end(CAMPAIGN) <= SETTINGS && rows_end(PLIST) <= SETTINGS);
    assert!(rows_end(PLIST_NAV) <= SETTINGS && rows_end(CUSTOM_TAIL) <= SETTINGS);
    assert!(rows_end(ARENA_HEAD) <= SETTINGS && rows_end(THEATER) <= SETTINGS);
    assert!(rows_end(SETTINGS_SIZE_FIELD) <= SETTINGS);
};
