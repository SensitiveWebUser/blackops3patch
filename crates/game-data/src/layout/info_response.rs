// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{Field, rows_end};

pub const SIZE: usize = 0x150;
pub const NONCE: usize = 0x00;
pub const UI_SCREEN: usize = 0x04;
pub const NAT_TYPE: usize = 0x08;
pub const LOBBY0: usize = 0x10;
pub const LOBBY_STRIDE: usize = 0xA0;
pub const LOBBIES: usize = 2;
pub const LOBBY_READS: usize = 2;
pub const IS_VALID: usize = 0x00;
pub const HOST_XUID: usize = 0x08;
pub const HOST_NAME: usize = 0x10;
pub const SEC_ID: usize = 0x30;
pub const SEC_KEY: usize = 0x38;
pub const ADDR_BUF: usize = 0x49;
pub const NETWORK_MODE: usize = 0x70;
pub const MAIN_MODE: usize = 0x74;
pub const UGC_NAME: usize = 0x78;
pub const UGC_VERSION: usize = 0x98;

const _: () = assert!(LOBBY0 + LOBBY_STRIDE * LOBBIES == SIZE);

pub const HEADER: &[Field] = &[
    Field::uint(c"nonce", NONCE),
    Field::int(c"uiscreen", UI_SCREEN),
    Field::uchar(c"nattype", NAT_TYPE),
];

pub const LOBBY: &[Field] = &[
    Field::xuid(c"hostxuid", HOST_XUID),
    Field::string(c"hostname", HOST_NAME, 32),
    Field::int(c"networkmode", NETWORK_MODE),
    Field::int(c"mainmode", MAIN_MODE),
    Field::glob(c"secid", SEC_ID, 8),
    Field::glob(c"seckey", SEC_KEY, 16),
    Field::glob(c"addrbuff", ADDR_BUF, 37),
    Field::string(c"ugcName", UGC_NAME, 32),
    Field::uint(c"ugcVersion", UGC_VERSION),
];

const _: () = assert!(rows_end(HEADER) <= LOBBY0);
const _: () = assert!(rows_end(LOBBY) <= LOBBY_STRIDE);
