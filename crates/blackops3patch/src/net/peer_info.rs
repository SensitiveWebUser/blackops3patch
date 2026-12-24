// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;

use game_data::layout::lobby_msg_fields::peer_info::{FIELDS, LOBBY_TYPE, XUID};

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<(i32, u64)> {
    if !walk(p, 0, FIELDS) {
        return None;
    }
    Some((p.i32_at(LOBBY_TYPE), p.u64_at(XUID)))
}

pub static PEER_INFO: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_PeerInfo",
    game_data::addr::LOBBY_PEER_INFO_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_peer_info;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::carried_xuid_filter;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_peer_info(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = PEER_INFO.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::peer_info::SIZE },
                    _,
                >(lm, |p| package_parse(p))
            },
            crate::net::carried_member::live_session_has_member,
            |i| sites::peer_info(i, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(controller, from, sender, lm) },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;
    use proptest::prelude::*;

    const B: u64 = 0x0110_0000_0000_0002;

    #[test]
    fn field_order_matches_exe_reader() {
        let mut p = ScriptedPackager::new(&[true, true, true])
            .with_int(0x0, 1)
            .with_int(0x4, 0)
            .with_xuid(0x8, B);
        assert_eq!(package_parse(&mut p), Some((1, B)));
        assert_eq!(
            p.log,
            ["int lobbytype 0x0", "int connectbit 0x4", "xuid xuid 0x8"]
        );
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[true, false, true]);
        assert_eq!(package_parse(&mut p), None);
        assert_eq!(p.log, ["int lobbytype 0x0", "int connectbit 0x4"]);
    }

    proptest! {
        #[test]
        fn package_parse_never_panics(results in prop::collection::vec(any::<bool>(), 0..8)) {
            let holds =
                crate::net::scripted::chain_parse_holds(&results, 3, |p| package_parse(p).is_some());
            prop_assert!(holds);
        }
    }
}
