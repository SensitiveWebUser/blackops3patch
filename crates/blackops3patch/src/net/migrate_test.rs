// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;

use game_data::layout::lobby_msg_fields::migrate_test::{FIELDS, IS_ACK, LOBBY_TYPE, XUID};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Parsed {
    pub lobby_type: i32,
    pub xuid: u64,
    pub is_ack: bool,
}

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<Parsed> {
    if !walk(p, 0, FIELDS) {
        return None;
    }
    Some(Parsed {
        lobby_type: p.i32_at(LOBBY_TYPE),
        xuid: p.u64_at(XUID),
        is_ack: p.byte(IS_ACK) != 0,
    })
}

pub fn acked(p: Parsed) -> Option<(i32, u64)> {
    p.is_ack.then_some((p.lobby_type, p.xuid))
}

pub static MIGRATE_TEST: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_MigrateTest",
    game_data::addr::LOBBY_MIGRATE_TEST_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_migrate_test;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::carried_xuid_filter;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_migrate_test(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = MIGRATE_TEST.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::migrate_test::SIZE },
                    _,
                >(lm, |p| package_parse(p))
                .and_then(acked)
            },
            crate::net::carried_member::live_client_session_has_member,
            |i| sites::migrate_test(i, &LiveTelemetry),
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
        let mut p = ScriptedPackager::new(&[true; 5])
            .with_int(0x0, 1)
            .with_xuid(0x8, B);
        assert_eq!(
            package_parse(&mut p),
            Some(Parsed {
                lobby_type: 1,
                xuid: B,
                is_ack: false
            })
        );
        assert_eq!(
            p.log,
            [
                "int lobbytype 0x0",
                "xuid xuid 0x8",
                "bool isack 0x10",
                "int timems 0x14",
                "uchar seqorcount 0x11"
            ]
        );
    }

    #[test]
    fn the_ack_flag_is_read_from_its_own_byte() {
        use crate::net::scripted::{Call, FnPackager};
        for (at, want) in [(0x10, true), (0x11, false)] {
            let mut p = FnPackager::new(vec![0u8; 0x18], move |c, out: &mut [u8]| {
                if matches!(c, Call::Bool(..)) {
                    out[at] = 1;
                }
                true
            });
            assert_eq!(package_parse(&mut p).map(|p| p.is_ack), Some(want));
        }
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[true, false, true]);
        assert_eq!(package_parse(&mut p), None);
        assert_eq!(p.log, ["int lobbytype 0x0", "xuid xuid 0x8"]);
    }

    #[test]
    fn only_an_ack_is_judged() {
        let ack = Parsed {
            lobby_type: 1,
            xuid: B,
            is_ack: true,
        };
        assert_eq!(acked(ack), Some((1, B)));
        let request = Parsed {
            is_ack: false,
            ..ack
        };
        assert_eq!(acked(request), None);
    }

    proptest! {
        #[test]
        fn package_parse_never_panics(results in prop::collection::vec(any::<bool>(), 0..8)) {
            let holds =
                crate::net::scripted::chain_parse_holds(&results, 5, |p| package_parse(p).is_some());
            prop_assert!(holds);
        }
    }
}
