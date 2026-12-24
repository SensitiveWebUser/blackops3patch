// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;

use game_data::layout::lobby_msg_fields::agreement_response::{FIELDS, XUID};

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<u64> {
    if !walk(p, 0, FIELDS) {
        return None;
    }
    Some(p.u64_at(XUID))
}

pub static AGREEMENT_RESPONSE: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_AgreementResponse",
    game_data::addr::LOBBY_AGREEMENT_RESPONSE_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_agreement_response;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::carried_xuid_filter;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_agreement_response(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = AGREEMENT_RESPONSE.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::agreement_response::SIZE },
                    _,
                >(lm, |p| package_parse(p))
                .map(|x| ((), x))
            },
            |(), x| (0..=1).any(|t| crate::net::carried_member::live_session_has_member(t, x)),
            |i| sites::agreement_response(i, &LiveTelemetry),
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
        let mut p = ScriptedPackager::new(&[true, true]).with_xuid(0x0, B);
        assert_eq!(package_parse(&mut p), Some(B));
        assert_eq!(p.log, ["xuid xuid 0x0", "bool agree 0x8"]);
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[false, true]);
        assert_eq!(package_parse(&mut p), None);
        assert_eq!(p.log, ["xuid xuid 0x0"]);
    }

    proptest! {
        #[test]
        fn package_parse_never_panics(results in prop::collection::vec(any::<bool>(), 0..8)) {
            let holds =
                crate::net::scripted::chain_parse_holds(&results, 2, |p| package_parse(p).is_some());
            prop_assert!(holds);
        }
    }
}
