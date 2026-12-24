// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{Field, HOST_HEARTBEAT_SIZE, LOBBY_CLIENT_SLOTS, rows_end};

pub const NOMINEES: usize = 0x10;
pub const NOMINEE_STRIDE: usize = 8;
pub const MAX_NOMINEES: usize = LOBBY_CLIENT_SLOTS;

const _: () = assert!(NOMINEES + NOMINEE_STRIDE * MAX_NOMINEES == HOST_HEARTBEAT_SIZE);

pub const HEADER: &[Field] = &[
    Field::int(c"heartbeatnum", 0x0),
    Field::int(c"lobbytype", 0x4),
    Field::int(c"lasthosttimems", 0xC),
];

pub const NOMINEE: &[Field] = &[Field::xuid(c"xuid", 0x0)];

const _: () = assert!(rows_end(HEADER) <= NOMINEES);
const _: () = assert!(rows_end(NOMINEE) <= NOMINEE_STRIDE);
