// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::msg::LobbyMsgFn;
use crate::net::packager::{Packager, walk};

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
    use crate::net::carried_member::{filter_carried, live_session_has_member};
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;
    use game_data::layout::lobby_msg_fields::agreement_response;

    pub unsafe extern "system" fn hk_lobby_agreement_response(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        // SAFETY: the game's own arguments.
        unsafe {
            filter_carried::<{ agreement_response::SIZE }, _>(
                &AGREEMENT_RESPONSE,
                (controller, from, sender, lm),
                |p| package_parse(p).map(|x| ((), x)),
                |(), x| (0..=1).any(|t| live_session_has_member(t, x)),
                |i| sites::agreement_response(i, &LiveTelemetry),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;

    const B: u64 = 0x0110_0000_0000_0002;

    #[test]
    fn field_order_matches_exe_reader() {
        let mut p = ScriptedPackager::new(&[true, true]).with_xuid(0x0, B);
        assert_eq!(package_parse(&mut p), Some(B));
        assert_eq!(p.log, ["xuid xuid 0x0", "bool agree 0x8"]);
    }
}
