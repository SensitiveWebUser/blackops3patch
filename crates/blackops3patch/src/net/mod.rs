// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

pub mod admission;
pub mod agreement_response;
pub mod auth;
pub mod carried_member;
pub mod checksum;
pub mod client_disconnect;
pub mod configstring;
pub mod connectionless;
pub mod content_relay;
pub mod dvar_write;
pub mod gs_p2p;
pub mod host_disconnect;
pub mod info;
pub mod info_response;
pub mod instant;
pub mod invites;
pub mod menu;
pub mod migrate_start;
pub mod migrate_test;
pub mod msg;
pub mod p2p;
pub mod package;
pub mod packager;
pub mod peer_info;
pub mod prep_msg;
pub mod presence;
pub mod print;
pub mod reliable_ack;
pub mod reliable_data;
pub mod scratch;
#[cfg(test)]
pub mod scripted;
pub mod steam_id;
pub mod vmt;
pub mod voice;
pub mod vouch;
#[cfg(test)]
mod walk_golden;

#[cfg(windows)]
pub mod live;

use core::ffi::CStr;

pub use p2p::P2pVerdict;

/// `I_stricmp(a, b) == 0`, with ASCII case folding only.
pub fn same_text(a: &CStr, b: &CStr) -> bool {
    a.to_bytes().eq_ignore_ascii_case(b.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_text_folds_ascii_only() {
        assert!(same_text(c"LobbyType", c"lobbytype"));
        assert!(!same_text(c"lobbytyp", c"lobbytype"));
        assert!(!same_text(c"lobbytypes", c"lobbytype"));
        assert!(!same_text(c"caf\xc3\xa9", c"CAF\xc3\x89"));
        assert!(same_text(c"", c""));
    }
}
