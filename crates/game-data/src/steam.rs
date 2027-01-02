// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::addr::{self, Rva};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Slot {
    pub iface: Rva,
    pub index: usize,
    pub name: &'static str,
}

pub const SWAP_ORDER: &[Slot] = &[
    Slot {
        iface: addr::STEAM_FRIENDS_IFACE,
        index: 0,
        name: "GetPersonaName",
    },
    Slot {
        iface: addr::STEAM_FRIENDS_IFACE,
        index: 7,
        name: "GetFriendPersonaName",
    },
    Slot {
        iface: addr::STEAM_APPS_IFACE,
        index: 7,
        name: "BIsDlcInstalled",
    },
    Slot {
        iface: addr::STEAM_APPS_IFACE,
        index: 6,
        name: "BIsSubscribedApp",
    },
    Slot {
        iface: addr::STEAM_APPS_IFACE,
        index: 3,
        name: "BIsVACBanned",
    },
    Slot {
        iface: addr::STEAM_APPS_IFACE,
        index: 22,
        name: "GetDlcDownloadProgress",
    },
    Slot {
        iface: addr::STEAM_MATCHMAKING_IFACE,
        index: 27,
        name: "GetLobbyChatEntry",
    },
    Slot {
        iface: addr::STEAM_MATCHMAKING_IFACE,
        index: 13,
        name: "CreateLobby",
    },
    Slot {
        iface: addr::STEAM_NETWORKING_IFACE,
        index: NETWORKING_READ_P2P_PACKET,
        name: "ReadP2PPacket",
    },
    Slot {
        iface: addr::STEAM_NETWORKING_IFACE,
        index: NETWORKING_ACCEPT_P2P_SESSION,
        name: "AcceptP2PSessionWithUser",
    },
];

pub const NETWORKING_IS_P2P_PACKET_AVAILABLE: usize = 1;
pub const NETWORKING_READ_P2P_PACKET: usize = 2;
pub const NETWORKING_ACCEPT_P2P_SESSION: usize = 3;
pub const NETWORKING_GET_P2P_SESSION_STATE: usize = 6;

pub type IsP2pPacketAvailableFn = unsafe extern "system" fn(usize, *mut u32, i32) -> u8;
pub type ReadP2pPacketFn =
    unsafe extern "system" fn(usize, *mut u8, u32, *mut u32, *mut u64, i32) -> u8;

pub mod p2p_session_state {
    pub const SIZE: usize = 0x14;
    pub const CONNECTION_ACTIVE: usize = 0;
    pub const USING_RELAY: usize = 3;
}

pub const FRIENDS_GET_COUNT: usize = 3;
pub const FRIENDS_GET_BY_INDEX: usize = 4;

pub const FRIEND_FLAG_IMMEDIATE: i32 = 4;

pub mod lobby_type {
    pub const FRIENDS_ONLY: i32 = 1;
    pub const PUBLIC: i32 = 2;
}

pub mod mode_content {
    pub const CAMPAIGN: i32 = 366_840;
    pub const MULTIPLAYER: i32 = 366_841;
    pub const ZOMBIES: i32 = 366_842;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr;

    #[test]
    fn ten_slots_in_install_order() {
        let want = [
            (addr::STEAM_FRIENDS_IFACE, 0, "GetPersonaName"),
            (addr::STEAM_FRIENDS_IFACE, 7, "GetFriendPersonaName"),
            (addr::STEAM_APPS_IFACE, 7, "BIsDlcInstalled"),
            (addr::STEAM_APPS_IFACE, 6, "BIsSubscribedApp"),
            (addr::STEAM_APPS_IFACE, 3, "BIsVACBanned"),
            (addr::STEAM_APPS_IFACE, 22, "GetDlcDownloadProgress"),
            (addr::STEAM_MATCHMAKING_IFACE, 27, "GetLobbyChatEntry"),
            (addr::STEAM_MATCHMAKING_IFACE, 13, "CreateLobby"),
            (addr::STEAM_NETWORKING_IFACE, 2, "ReadP2PPacket"),
            (addr::STEAM_NETWORKING_IFACE, 3, "AcceptP2PSessionWithUser"),
        ];
        assert_eq!(SWAP_ORDER.len(), 10);
        for (s, (iface, index, name)) in SWAP_ORDER.iter().zip(want) {
            assert_eq!((s.iface, s.index, s.name), (iface, index, name));
        }
    }

    #[test]
    fn slots_are_byte_offsets_over_eight() {
        assert_eq!(FRIENDS_GET_COUNT * 8, 0x18);
        assert_eq!(FRIENDS_GET_BY_INDEX * 8, 0x20);
    }
}
