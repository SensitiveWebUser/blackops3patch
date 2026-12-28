// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;
use core::mem::{offset_of, size_of};

const _: () = assert!(size_of::<usize>() == 8, "game layouts are x64");

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgT {
    pub overflowed: u32,
    pub read_only: u32,
    pub data: usize,
    pub split_data: usize,
    pub maxsize: u32,
    pub cursize: u32,
    pub split_size: u32,
    pub readcount: u32,
    pub bit: i32,
    pub last_entity_ref: i32,
    pub flush: i32,
    pub target_local_net_id: i32,
}

pub const NETSRC_MAX: i32 = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LobbyMsg {
    pub msg: MsgT,
    pub msg_type: i32,
    pub encode_flags: u8,
    pub package_type: i32,
}

pub const PACKAGE_TYPE_WRITE: i32 = 1;
pub const PACKAGE_TYPE_READ: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Int,
    Uint,
    Uchar,
    Bool,
    Short,
    U64,
    Float,
    Xuid,
    String { max: i32 },
    Glob { len: i32 },
    MutableClientInfo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub key: &'static CStr,
    pub off: usize,
    pub kind: FieldKind,
}

impl Field {
    const fn new(key: &'static CStr, off: usize, kind: FieldKind) -> Self {
        Self { key, off, kind }
    }
    pub const fn int(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Int)
    }
    pub const fn uint(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Uint)
    }
    pub const fn uchar(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Uchar)
    }
    pub const fn boolean(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Bool)
    }
    pub const fn short(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Short)
    }
    pub const fn u64(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::U64)
    }
    pub const fn float(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Float)
    }
    pub const fn xuid(key: &'static CStr, off: usize) -> Self {
        Self::new(key, off, FieldKind::Xuid)
    }
    pub const fn string(key: &'static CStr, off: usize, max: i32) -> Self {
        Self::new(key, off, FieldKind::String { max })
    }
    pub const fn glob(key: &'static CStr, off: usize, len: i32) -> Self {
        Self::new(key, off, FieldKind::Glob { len })
    }
    pub const fn mutable_client_info(off: usize) -> Self {
        Self::new(c"clientinfo", off, FieldKind::MutableClientInfo)
    }

    pub const fn width(&self) -> usize {
        match self.kind {
            FieldKind::Uchar | FieldKind::Bool => 1,
            FieldKind::Short => 2,
            FieldKind::Int | FieldKind::Uint | FieldKind::Float => 4,
            FieldKind::U64 | FieldKind::Xuid => 8,
            FieldKind::String { max: n } | FieldKind::Glob { len: n } => n.unsigned_abs() as usize,
            FieldKind::MutableClientInfo => MUTABLE_CLIENT_INFO_SIZE,
        }
    }
}

pub const fn rows_end(rows: &[Field]) -> usize {
    match rows {
        [] => 0,
        [f, rest @ ..] => {
            let end = f.off.saturating_add(f.width());
            let later = rows_end(rest);
            if end > later { end } else { later }
        }
    }
}

pub mod host_heartbeat;
pub mod info_response;
pub mod instant_message;
pub mod join_party;
pub mod lobby_msg_fields;
pub mod lobby_state;
pub mod voice_packet;

pub const LOBBY_CLIENT_SLOTS: usize = 18;
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
pub const LOBBY_CLIENT_SLOTS_I32: i32 = LOBBY_CLIENT_SLOTS as i32;

pub const MUTABLE_CLIENT_INFO_SIZE: usize = 0x410;

pub const LOBBY_MSG_PAYLOAD_EXTENT: usize = 0x44;

pub const JOIN_PARTY_SIZE: usize = 0x2B8;
pub const LOBBY_STATE_GAME_SIZE: usize = 0x132E0;
pub const LOBBY_STATE_GAME_BLOB: usize = 0x72DC;
const _: () = assert!(LOBBY_STATE_GAME_BLOB + 0xC000 <= LOBBY_STATE_GAME_SIZE);
pub const HOST_HEARTBEAT_SIZE: usize = 0xA0;
pub const LOBBY_SESSION_HOST_XUID: usize = 0x60;

pub const LOBBY_SESSION_0D_LEADER_XUID: usize = 0xE8;

pub const CLIENT_RELIABLE_SEQUENCE: usize = 0x5030;
pub const CLIENT_RELIABLE_ACKNOWLEDGE: usize = 0x5034;

const _: () = {
    assert!(size_of::<MsgT>() == 0x38);
    assert!(offset_of!(MsgT, overflowed) == 0x00);
    assert!(offset_of!(MsgT, read_only) == 0x04);
    assert!(offset_of!(MsgT, data) == 0x08);
    assert!(offset_of!(MsgT, split_data) == 0x10);
    assert!(offset_of!(MsgT, maxsize) == 0x18);
    assert!(offset_of!(MsgT, cursize) == 0x1C);
    assert!(offset_of!(MsgT, split_size) == 0x20);
    assert!(offset_of!(MsgT, readcount) == 0x24);
    assert!(offset_of!(MsgT, bit) == 0x28);
    assert!(offset_of!(MsgT, last_entity_ref) == 0x2C);
    assert!(offset_of!(MsgT, flush) == 0x30);
    assert!(offset_of!(MsgT, target_local_net_id) == 0x34);
    assert!(offset_of!(LobbyMsg, msg) == 0x00);
    assert!(offset_of!(LobbyMsg, msg_type) == 0x38);
    assert!(offset_of!(LobbyMsg, encode_flags) == 0x3C);
    assert!(offset_of!(LobbyMsg, package_type) == 0x40);
    assert!(PACKAGE_TYPE_WRITE == 1 && PACKAGE_TYPE_READ == 2);
    assert!(LOBBY_MSG_PAYLOAD_EXTENT == 0x44);
    assert!(matches!(
        offset_of!(LobbyMsg, package_type).checked_add(size_of::<i32>()),
        Some(LOBBY_MSG_PAYLOAD_EXTENT)
    ));
    assert!(size_of::<LobbyMsg>() == 0x48);
};

pub mod player_data {
    pub const CONTROLLERS: usize = 2;
    pub const SLOT_STRIDE: usize = 8;
    pub const XUID: usize = 0;
}

pub mod lua {
    pub const STATE_TOP: usize = 0x48;
    pub const STATE_BASE: usize = 0x50;
    pub const OBJECT_TYPE_MASK: u32 = 0xF;
    pub const OBJECT_NUMBER: u32 = 3;
    pub const OBJECT_STRING: u32 = 4;
    pub const OBJECT_VALUE: usize = 8;
    pub const STRING_BYTES: usize = 0x14;
}

pub mod gsc {
    pub const MAGIC: [u8; 7] = [0x80, 0x47, 0x53, 0x43, 0x0D, 0x0A, 0x00];
    pub const VERSION: usize = 7;
    pub const EXPORT_TABLE_OFFSET: usize = 0x20;
    pub const FIXUP_TABLE_OFFSET: usize = 0x28;
    pub const EXPORT_COUNT: usize = 0x3A;
    pub const MIN_SIZE: u32 = 0x40;
    pub const MAX_SIZE: u32 = 64 * 1024 * 1024;
    pub const MAX_EXPORTS: u16 = 4096;
    pub const EXPORT_ENTRY_SIZE: usize = 0x14;
    pub const LINK_VERSION: u8 = 0x1C;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct ScriptExport {
        pub checksum: u32,
        pub bytecode_offset: u32,
        pub function_name: u32,
        pub function_namespace: u32,
        pub parameter_flags: u32,
    }

    const _: () = assert!(core::mem::size_of::<ScriptExport>() == EXPORT_ENTRY_SIZE);
}

pub mod xasset {
    pub const POOL_STRIDE: usize = 0x20;
    pub const POOL_PTR: usize = 0;
    pub const ITEM_SIZE: usize = 8;
    pub const ITEM_COUNT: usize = 0xC;
    pub const ENTRY_READ_LEN: usize = ITEM_COUNT + 4;
    pub const SCRIPT_PARSE_TREE: usize = 54;
    pub const MAX_ITEMS: u32 = 4096;

    pub mod script_parse_tree {
        pub const LEN: usize = 8;
        pub const BUFFER: usize = 0x10;
        pub const SIZE: usize = 0x18;
        const _: () = assert!(LEN + 4 <= BUFFER && BUFFER + 8 <= SIZE);
    }

    const _: () = assert!(POOL_PTR + 8 <= ITEM_SIZE);
    const _: () = assert!(ITEM_SIZE + 4 <= ITEM_COUNT);
    const _: () = assert!(ENTRY_READ_LEN <= POOL_STRIDE);
}

pub mod asset_stream {
    pub const BLOCKS: usize = 10;
    pub const BLOCK_STRIDE: usize = 0x10;
    pub const BLOCK_BASE: usize = 0;
    pub const BLOCK_SIZE: usize = 8;
    pub const DEFERRED_MAX: u32 = 0x1000;
    pub const STORED_BLOCK_SHIFT: u32 = 60;
    pub const STORED_OFFSET_MASK: u64 = (1 << STORED_BLOCK_SHIFT) - 1;
    pub const BLOCK_NAMES: [&str; BLOCKS] = [
        "temp",
        "runtime_virtual",
        "runtime_physical",
        "delay_virtual",
        "delay_physical",
        "virtual",
        "physical",
        "streamer_reserve",
        "streamer",
        "memmapped",
    ];

    pub const fn is_filled_by_loads(index: u32) -> bool {
        index <= 6
    }

    pub const fn is_deferred(index: u32) -> bool {
        matches!(index, 3 | 4)
    }

    const _: () = assert!(BLOCK_BASE + 8 <= BLOCK_SIZE && BLOCK_SIZE + 8 <= BLOCK_STRIDE);
}

pub mod fastfile_chunk {
    pub const JOB_PACKING: usize = 0x8;
    pub const JOB_SLOT: usize = 0x10;
    pub const JOB_RING: usize = 0x18;
    pub const RING: i32 = 0x80_0000;
    pub const BUFFER: i32 = 0x40000;
    pub const SOURCE: usize = 0x40020;
    pub const UNPACKED: usize = 0x40028;
    pub const STORED: usize = 0x4002C;
    pub const LEFT: usize = 0x40034;
    pub const SLOT_STRIDE: usize = 0x40080;
}

pub mod scrvm {
    pub const FATAL_FLAG_STRIDE: usize = 35392;
    pub const ERROR_MESSAGE_STRIDE: usize = 0x78;
    pub const FUNCTION_STACK_STRIDE: usize = 4;
    pub const ENTRY_LEN: u64 = 5;
    pub const ENTRY_RBX_SLOT: u64 = 8;
}

pub mod lobby_vmt {
    pub const OBJECT_FROM_DW_LOBBY: usize = 1384;
    pub const COPY_LEN: usize = 51;
    pub const INSTANT_MESSAGE_SLOT: usize = 24;
}

pub mod player {
    use crate::addr::{self, Rva};

    pub const NAME_OFFSET: usize = 8;
    pub const NAME_CAPACITY: usize = 16;
    pub const NEXT_FIELD: usize = 0x28;
    pub const PERSONA_NAME_BUF: usize = 0x80;

    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    pub struct NameSite {
        pub global: Rva,
        pub offset: usize,
        pub capacity: usize,
    }

    pub const NAME_SITES: [NameSite; 5] = [
        NameSite {
            global: addr::USER_DATA,
            offset: NAME_OFFSET,
            capacity: NAME_CAPACITY,
        },
        NameSite {
            global: addr::NAME_BUFFER,
            offset: 0,
            capacity: NAME_CAPACITY,
        },
        NameSite {
            global: addr::NAME_0,
            offset: 0,
            capacity: NAME_CAPACITY,
        },
        NameSite {
            global: addr::NAME_1,
            offset: 0,
            capacity: PERSONA_NAME_BUF,
        },
        NameSite {
            global: addr::NAME_2,
            offset: 0,
            capacity: PERSONA_NAME_BUF,
        },
    ];

    const _: () = assert!(NAME_OFFSET >= 8 && NAME_OFFSET + NAME_CAPACITY <= NEXT_FIELD);
    const _: () = {
        let mut rest: &[NameSite] = &NAME_SITES;
        while let Some((site, tail)) = rest.split_first() {
            assert!(site.capacity >= NAME_CAPACITY);
            rest = tail;
        }
    };
}

pub mod dvar {
    pub const FLAGS: usize = 0x18;
}

pub mod config_dvars {
    pub const STRIDE: usize = 0x18;
    pub const COUNT: usize = 0x3A;
    pub const SIZE: usize = STRIDE * COUNT;
}

pub mod presence {
    pub const COUNT_PTR: usize = 16;
    pub const COUNT_SHIFT: u32 = 2;
    pub const COUNT_FIELD: i32 = 0x1F;
    pub const COUNT_MASK: i32 = COUNT_FIELD << COUNT_SHIFT;
    pub const PARTY_SLOTS: i32 = 18;
    pub const PARTY_SLOT_LEN: usize = 0x11;
}

pub mod p2p_im {
    pub const HEADER: usize = 4;
    pub const TYPE_OFFSET: usize = HEADER + 1;
}

pub mod p2p_ticket {
    pub const KIND_TICKET: u32 = 0x15;
    pub const KIND_REQUEST: u32 = 0x16;
    pub const LENGTH: usize = 4;
    pub const TICKET: usize = 8;
    pub const TICKET_CAP: u32 = 0x400;
    pub const SENDER: usize = 0x408;
    pub const RECORD_SIZE: usize = 0x410;
    pub const REQUEST_SIZE: usize = 0x10;
}

pub mod cmd_args {
    pub const TLS_ARGS: usize = 0x18;
    pub const ARGC: usize = 0x64;
    pub const ARGV: usize = 0x88;
    pub const ARGC_STRIDE: usize = 4;
    pub const ARGV_STRIDE: usize = 8;
}

pub mod netadr {
    pub const SIZE: usize = 0x10;
    pub const IP: usize = 0;
    pub const IP_LEN: usize = 4;
    pub const PORT: usize = 4;
    pub const PORT_LEN: usize = 2;
    pub const TYPE: usize = 8;
    pub const TYPE_LOOPBACK: u32 = 2;
    pub const TYPE_IP: u32 = 3;
    pub const TYPE_DEMONWARE: u32 = 4;
}

pub mod lobby_session {
    pub const HOST_XUID: usize = super::LOBBY_SESSION_HOST_XUID;
    pub const HOST_ADR: usize = 0x88;
    pub const LOBBY_TYPE: usize = 0x4;
    pub const MEMBERS: usize = 0xF8;
    pub const MEMBER_STRIDE: usize = 0x30;
    pub const MEMBER_SLOTS: usize = super::LOBBY_CLIENT_SLOTS;
    pub const MEMBER_PTR: usize = 0x8;
    pub const VIEW_NETADR: usize = 0x4;

    pub const fn member_view(lobby_type: u32) -> Option<usize> {
        match lobby_type {
            0 => Some(0x27 * 0x20),
            1 => Some(0x28 * 0x20),
            _ => None,
        }
    }
}

pub mod active_client {
    pub const STRIDE: usize = 0x29510;
    pub const PER_CONTROLLER: usize = 18;
    pub const CONTROLLERS: usize = super::player_data::CONTROLLERS;
    pub const FIXED_CLIENT_INFO: usize = 0x410;
    pub const FIXED_CLIENT_INFO_XUID: usize = 0x0;
    pub const XUID: usize = FIXED_CLIENT_INFO + FIXED_CLIENT_INFO_XUID;

    pub fn is_record(pool: usize, ptr: usize) -> bool {
        ptr.checked_sub(pool)
            .is_some_and(|off| off % STRIDE == 0 && off / STRIDE < PER_CONTROLLER * CONTROLLERS)
    }
}

pub mod client_connection {
    pub const SERVER_ADR: usize = 0x10;
    pub const CONNECTING: i32 = 4;
    pub const ACTIVE: i32 = 11;
}

pub mod character_index {
    pub const SLOT_STRIDE: usize = 24;
    pub const SLOT_BASE: usize = 56;
}

pub mod lobby_kind {
    pub const TYPE_PRIVATE: i32 = 0;
    pub const TYPE_GAME: i32 = 1;
    pub const MODULE_CLIENT: i32 = 1;
}

pub mod cinematic {
    pub const STREAM_FLAG: u32 = 0x200;
}

pub mod lui_notify {
    pub const COUNT_TOKEN: usize = 2;
    pub const FIXED_TOKENS: i32 = 3;
    const _: () = assert!(FIXED_TOKENS as usize == COUNT_TOKEN + 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn xasset_pool_layout() {
        use xasset::*;
        assert_eq!(
            (POOL_STRIDE, POOL_PTR, ITEM_SIZE, ITEM_COUNT),
            (0x20, 0, 8, 0xC)
        );
        assert_eq!(
            (ENTRY_READ_LEN, SCRIPT_PARSE_TREE, MAX_ITEMS),
            (16, 54, 4096)
        );
        assert_eq!(
            (
                script_parse_tree::LEN,
                script_parse_tree::BUFFER,
                script_parse_tree::SIZE
            ),
            (8, 0x10, 0x18)
        );
    }

    #[test]
    fn lua_and_gsc_constants() {
        assert_eq!(lua::STATE_TOP, 0x48);
        assert_eq!(lua::STATE_BASE, 0x50);
        assert_eq!(gsc::MAGIC, [0x80, 0x47, 0x53, 0x43, 0x0D, 0x0A, 0x00]);
        assert_eq!(gsc::VERSION, 7);
        assert_eq!(gsc::EXPORT_TABLE_OFFSET, 0x20);
        assert_eq!(gsc::FIXUP_TABLE_OFFSET, 0x28);
        assert_eq!(gsc::EXPORT_COUNT, 0x3A);
        assert_eq!((gsc::MIN_SIZE, gsc::MAX_SIZE), (0x40, 64 * 1024 * 1024));
        assert_eq!(gsc::MAX_EXPORTS, 4096);
        assert_eq!(size_of::<gsc::ScriptExport>(), gsc::EXPORT_ENTRY_SIZE);
        assert_eq!(gsc::EXPORT_ENTRY_SIZE, 0x14);
        assert_eq!(offset_of!(gsc::ScriptExport, checksum), 0);
        assert_eq!(offset_of!(gsc::ScriptExport, bytecode_offset), 4);
        assert_eq!(offset_of!(gsc::ScriptExport, function_name), 8);
        assert_eq!(offset_of!(gsc::ScriptExport, function_namespace), 12);
        assert_eq!(offset_of!(gsc::ScriptExport, parameter_flags), 16);
    }

    #[test]
    fn scrvm_and_lobby_vmt_constants() {
        assert_eq!(scrvm::FATAL_FLAG_STRIDE, 35392);
        assert_eq!(scrvm::ERROR_MESSAGE_STRIDE, 0x78);
        assert_eq!(scrvm::FUNCTION_STACK_STRIDE, 4);
        assert_eq!(scrvm::ENTRY_LEN, 5);
        assert_eq!(scrvm::ENTRY_RBX_SLOT, 8);
        assert_eq!(lobby_vmt::OBJECT_FROM_DW_LOBBY, 1384);
        assert_eq!(lobby_vmt::COPY_LEN, 51);
        assert_eq!(lobby_vmt::INSTANT_MESSAGE_SLOT, 24);
        assert_eq!(player::NAME_OFFSET, 8);
        assert_eq!(player::NAME_CAPACITY, 16);
        assert_eq!(dvar::FLAGS, 0x18);
        assert_eq!((config_dvars::STRIDE, config_dvars::COUNT), (24, 58));
        assert_eq!(presence::COUNT_PTR, 16);
        assert_eq!(character_index::SLOT_STRIDE, 24);
        assert_eq!(character_index::SLOT_BASE, 56);
    }

    #[test]
    fn field_widths_and_row_ends() {
        assert_eq!(rows_end(&[]), 0);
        assert_eq!(Field::uchar(c"k", 3).width(), 1);
        assert_eq!(Field::short(c"k", 3).width(), 2);
        assert_eq!(Field::float(c"k", 3).width(), 4);
        assert_eq!(Field::xuid(c"k", 3).width(), 8);
        assert_eq!(Field::string(c"k", 3, 0x20).width(), 0x20);
        assert_eq!(Field::glob(c"k", 3, 37).width(), 37);
        assert_eq!(
            Field::mutable_client_info(0x40).width(),
            MUTABLE_CLIENT_INFO_SIZE
        );
        let rows = [Field::glob(c"a", 0x10, 0x20), Field::int(c"b", 0x4)];
        assert_eq!(rows_end(&rows), 0x30);
        assert_eq!(
            rows_end(info_response::LOBBY),
            info_response::UGC_VERSION + 4
        );
        assert_eq!(rows_end(lobby_state::CLIENT), 0x48C);
    }

    #[test]
    fn the_server_argument_state_has_the_tls_layout() {
        use crate::addr;
        assert_eq!(
            (addr::SV_CMD_ARGC.0 - addr::SV_CMD_NESTING.0) as usize,
            cmd_args::ARGC
        );
    }

    #[test]
    fn steam_area_layout_values() {
        assert_eq!((cmd_args::ARGC_STRIDE, cmd_args::ARGV_STRIDE), (4, 8));
        assert_eq!(
            (
                lobby_kind::TYPE_PRIVATE,
                lobby_kind::TYPE_GAME,
                lobby_kind::MODULE_CLIENT
            ),
            (0, 1, 1)
        );
        assert_eq!(cinematic::STREAM_FLAG, 0x200);
        assert_eq!((lui_notify::COUNT_TOKEN, lui_notify::FIXED_TOKENS), (2, 3));
        assert_eq!(gsc::LINK_VERSION, 0x1C);
        assert_eq!((player::NEXT_FIELD, player::PERSONA_NAME_BUF), (0x28, 0x80));
        let sites: Vec<_> = player::NAME_SITES
            .iter()
            .map(|s| (s.global, s.offset, s.capacity))
            .collect();
        use crate::addr;
        assert_eq!(
            sites,
            [
                (addr::USER_DATA, player::NAME_OFFSET, 16),
                (addr::NAME_BUFFER, 0, 16),
                (addr::NAME_0, 0, 16),
                (addr::NAME_1, 0, 0x80),
                (addr::NAME_2, 0, 0x80),
            ]
        );
    }

    #[test]
    fn client_connection_layout() {
        use client_connection as cc;
        assert_eq!(cc::SERVER_ADR, 0x10);
        assert_eq!((cc::CONNECTING, cc::ACTIVE), (4, 11));
    }

    #[test]
    fn netadr_and_lobby_session_offsets() {
        assert_eq!(netadr::SIZE, 0x10);
        assert_eq!((netadr::IP, netadr::IP_LEN), (0, 4));
        assert_eq!((netadr::PORT, netadr::PORT_LEN), (4, 2));
        assert_eq!(netadr::TYPE, 8);
        assert_eq!(
            (
                netadr::TYPE_LOOPBACK,
                netadr::TYPE_IP,
                netadr::TYPE_DEMONWARE
            ),
            (2, 3, 4)
        );
        const { assert!(netadr::PORT + netadr::PORT_LEN <= netadr::TYPE) };
        const { assert!(netadr::TYPE + 4 <= netadr::SIZE) };
        assert_eq!(lobby_session::HOST_XUID, LOBBY_SESSION_HOST_XUID);
        assert_eq!(lobby_session::HOST_ADR, 0x88);
        assert_eq!(lobby_session::LOBBY_TYPE, 0x4);
        assert_eq!(lobby_session::MEMBERS, 0xF8);
        assert_eq!(lobby_session::MEMBER_STRIDE, 0x30);
        assert_eq!(lobby_session::MEMBER_SLOTS, 18);
        assert_eq!(lobby_session::MEMBER_PTR, 0x8);
        assert_eq!(lobby_session::member_view(0), Some(0x4E0));
        assert_eq!(lobby_session::member_view(1), Some(0x500));
        assert_eq!(lobby_session::member_view(2), None);
        assert_eq!(lobby_session::VIEW_NETADR, 0x4);
    }

    #[test]
    fn active_client_pool_layout() {
        assert_eq!(active_client::STRIDE, 0x29510);
        assert_eq!(active_client::PER_CONTROLLER, 18);
        assert_eq!(
            active_client::STRIDE * active_client::PER_CONTROLLER,
            0x2E_7B20
        );
        assert_eq!(active_client::XUID, 0x410);
        assert!(lobby_session::member_view(1).unwrap() + 0x14 <= active_client::STRIDE);
        let p = 0x100_0000;
        assert!(active_client::is_record(p, p));
        assert!(active_client::is_record(p, p + 35 * active_client::STRIDE));
        assert!(!active_client::is_record(p, p + 36 * active_client::STRIDE));
        assert!(!active_client::is_record(p, p + 8));
        assert!(!active_client::is_record(p, p - active_client::STRIDE));
    }
}
