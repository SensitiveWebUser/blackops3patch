// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{Field, JOIN_PARTY_SIZE, LOBBY_CLIENT_SLOTS, LOBBY_CLIENT_SLOTS_I32, rows_end};

pub const MEMBER_COUNT: usize = 0x18;
pub const MEMBERS: usize = 0x20;
pub const MEMBER_STRIDE: usize = 0x20;
pub const SPLITSCREEN: usize = 0x260;
pub const MAX_MEMBERS: i32 = LOBBY_CLIENT_SLOTS_I32;

const _: () = assert!(MEMBERS + MEMBER_STRIDE * LOBBY_CLIENT_SLOTS == SPLITSCREEN);

pub const HEADER: &[Field] = &[
    Field::int(c"targetlobby", 0x0),
    Field::int(c"sourcelobby", 0x4),
    Field::int(c"jointype", 0x8),
    Field::xuid(c"probedxuid", 0x10),
    Field::int(c"playlistid", 0x264),
    Field::int(c"playlistver", 0x268),
    Field::int(c"ffotdver", 0x26C),
    Field::short(c"networkmode", 0x270),
    Field::uint(c"netchecksum", 0x274),
    Field::int(c"protocol", 0x278),
    Field::int(c"changelist", 0x27C),
    Field::int(c"pingband", 0x280),
    Field::uint(c"dlcbits", 0x284),
    Field::u64(c"joinnonce", 0x288),
    Field::uchar(c"chunk", 0x2B1),
    Field::uchar(c"chunk", 0x2B2),
    Field::uchar(c"chunk", 0x2B3),
    Field::boolean(c"isStarterPack", 0x290),
    Field::string(c"password", 0x291, 0x20),
    Field::int(c"membercount", MEMBER_COUNT),
];

pub const MEMBER: &[Field] = &[
    Field::xuid(c"xuid", 0x0),
    Field::u64(c"lobbyid", 0x8),
    Field::float(c"skillrating", 0x10),
    Field::float(c"skillvariance", 0x14),
    Field::uint(c"pprobation", 0x18),
    Field::uint(c"aprobation", 0x1C),
];

pub const TRAILER: &[Field] = &[Field::int(c"splitscreen", SPLITSCREEN)];

const _: () = assert!(rows_end(HEADER) <= JOIN_PARTY_SIZE);
const _: () = assert!(rows_end(MEMBER) <= MEMBER_STRIDE);
const _: () = assert!(rows_end(TRAILER) <= JOIN_PARTY_SIZE);
