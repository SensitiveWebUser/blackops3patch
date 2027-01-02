// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{Field, rows_end};

pub mod reliable_data {
    use super::Field;
    pub const DATAMASK: usize = 0x0;
    pub const LOBBY_TYPE: usize = 0x4;
    pub const SIZE: usize = 0x8;
    pub const FIELDS: &[Field] = &[
        Field::uint(c"datamask", DATAMASK),
        Field::int(c"lobbytype", LOBBY_TYPE),
    ];
}

pub mod content_relay {
    use super::Field;
    pub const DATAMASK: usize = 0x0;
    pub const LOBBY_TYPE: usize = 0x4;
    pub const SIZE: usize = 0x8;
    pub const FIELDS: &[Field] = &[
        Field::uint(c"datamask", DATAMASK),
        Field::int(c"lobbytype", LOBBY_TYPE),
    ];
}

pub mod peer_info {
    use super::Field;
    pub const LOBBY_TYPE: usize = 0x0;
    pub const CONNECTBIT: usize = 0x4;
    pub const XUID: usize = 0x8;
    pub const SIZE: usize = 0x10;
    pub const FIELDS: &[Field] = &[
        Field::int(c"lobbytype", LOBBY_TYPE),
        Field::int(c"connectbit", CONNECTBIT),
        Field::xuid(c"xuid", XUID),
    ];
}

pub mod agreement_response {
    use super::Field;
    pub const XUID: usize = 0x0;
    pub const AGREE: usize = 0x8;
    pub const SIZE: usize = 0x10;
    pub const FIELDS: &[Field] = &[Field::xuid(c"xuid", XUID), Field::boolean(c"agree", AGREE)];
}

pub mod migrate_test {
    use super::Field;
    pub const LOBBY_TYPE: usize = 0x0;
    pub const XUID: usize = 0x8;
    pub const IS_ACK: usize = 0x10;
    pub const SEQ_OR_COUNT: usize = 0x11;
    pub const TIME_MS: usize = 0x14;
    pub const SIZE: usize = 0x18;
    pub const FIELDS: &[Field] = &[
        Field::int(c"lobbytype", LOBBY_TYPE),
        Field::xuid(c"xuid", XUID),
        Field::boolean(c"isack", IS_ACK),
        Field::int(c"timems", TIME_MS),
        Field::uchar(c"seqorcount", SEQ_OR_COUNT),
    ];
}

pub mod migrate_start {
    use super::Field;
    pub const LOBBY_TYPE: usize = 0x0;
    pub const MIGRATE_TO: usize = 0x8;
    pub const SIZE: usize = 0x10;
    pub const FIELDS: &[Field] = &[
        Field::int(c"lobbytype", LOBBY_TYPE),
        Field::xuid(c"migrateTo", MIGRATE_TO),
    ];
}

pub mod host_disconnect {
    use super::Field;
    pub const LOBBY_TYPE: usize = 0x0;
    pub const XUID: usize = 0x8;
    pub const SIZE: usize = 0x10;
    pub const FIELDS: &[Field] = &[
        Field::int(c"lobbytype", LOBBY_TYPE),
        Field::xuid(c"xuid", XUID),
    ];
}

const _: () = assert!(rows_end(reliable_data::FIELDS).next_multiple_of(8) == reliable_data::SIZE);
const _: () = assert!(rows_end(content_relay::FIELDS).next_multiple_of(8) == content_relay::SIZE);
const _: () = assert!(rows_end(peer_info::FIELDS).next_multiple_of(8) == peer_info::SIZE);
const _: () =
    assert!(rows_end(agreement_response::FIELDS).next_multiple_of(8) == agreement_response::SIZE);
const _: () = assert!(rows_end(migrate_test::FIELDS).next_multiple_of(8) == migrate_test::SIZE);
const _: () = assert!(rows_end(migrate_start::FIELDS).next_multiple_of(8) == migrate_start::SIZE);
const _: () =
    assert!(rows_end(host_disconnect::FIELDS).next_multiple_of(8) == host_disconnect::SIZE);
