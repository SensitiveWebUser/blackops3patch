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
pub mod peer_info;
pub mod prefix;
pub mod presence;
pub mod print;
pub mod reliable_ack;
pub mod reliable_data;
pub mod scratch;
#[cfg(test)]
pub mod scripted;
pub mod vmt;
pub mod voice;
pub mod vouch;
#[cfg(test)]
mod walk_golden;

#[cfg(windows)]
pub mod live;

pub trait GameNet {
    fn sys_checksum(&self, data: &[u8]) -> u16;
}

pub use p2p::P2pVerdict;

/// Host model of `I_stricmp(a, b) == 0`: ASCII folding only, up to the first NUL. Every literal
/// compared against is ASCII, so a non-ASCII difference can only turn a match into a mismatch.
pub fn ascii_stricmp_eq(a: &[u8], b: &[u8]) -> bool {
    let a = until_nul(a);
    let b = until_nul(b);
    a.len() == b.len()
        && a.iter()
            .zip(b.iter())
            .all(|(x, y)| x.eq_ignore_ascii_case(y))
}

pub fn until_nul(s: &[u8]) -> &[u8] {
    match s.iter().position(|&b| b == 0) {
        Some(n) => s.get(..n).unwrap_or(s),
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_stricmp_folds_ascii_only() {
        assert!(ascii_stricmp_eq(b"LobbyType", b"lobbytype"));
        assert!(ascii_stricmp_eq(b"lobbytype\0junk", b"LOBBYTYPE"));
        assert!(!ascii_stricmp_eq(b"lobbytyp", b"lobbytype"));
        assert!(!ascii_stricmp_eq(b"lobbytypes", b"lobbytype"));
        assert!(!ascii_stricmp_eq(b"caf\xc3\xa9", b"CAF\xc3\x89"));
        assert!(ascii_stricmp_eq(b"", b"\0"));
    }

    #[test]
    fn until_nul_stops_at_the_first_nul() {
        assert_eq!(until_nul(b"ab\0cd"), b"ab");
        assert_eq!(until_nul(b"abc"), b"abc");
        assert_eq!(until_nul(b""), b"");
    }
}
