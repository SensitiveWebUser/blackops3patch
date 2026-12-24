// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;

use game_data::layout::lobby_msg_fields::migrate_start::{FIELDS, LOBBY_TYPE, MIGRATE_TO};

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<(i32, u64)> {
    walk(p, 0, FIELDS).then(|| (p.i32_at(LOBBY_TYPE), p.u64_at(MIGRATE_TO)))
}

pub static MIGRATE_START: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_MigrateStart",
    game_data::addr::LOBBY_MIGRATE_START_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_migrate_start;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::carried_xuid_filter;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_migrate_start(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = MIGRATE_START.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::migrate_start::SIZE },
                    _,
                >(lm, |p| package_parse(p))
            },
            crate::net::carried_member::live_client_session_has_member,
            |i| sites::migrate_start(i, &LiveTelemetry),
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
        let mut p = ScriptedPackager::new(&[true; 2])
            .with_int(0x0, 1)
            .with_xuid(0x8, B);
        assert_eq!(package_parse(&mut p), Some((1, B)));
        assert_eq!(p.log, ["int lobbytype 0x0", "xuid migrateTo 0x8"]);
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[true, false]);
        assert_eq!(package_parse(&mut p), None);
    }

    proptest! {
        #[test]
        fn package_parse_never_panics(results in prop::collection::vec(any::<bool>(), 0..5)) {
            let holds =
                crate::net::scripted::chain_parse_holds(&results, 2, |p| package_parse(p).is_some());
            prop_assert!(holds);
        }
    }
}
