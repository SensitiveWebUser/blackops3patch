// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::msg::LobbyMsgFn;
use crate::net::packager::{Packager, walk};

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
    use crate::net::carried_member::{filter_carried, live_session_has_member};
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;
    use game_data::layout::lobby_msg_fields::peer_info;

    pub unsafe extern "system" fn hk_lobby_peer_info(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        // SAFETY: the game's own arguments.
        unsafe {
            filter_carried::<{ peer_info::SIZE }, _>(
                &PEER_INFO,
                (controller, from, sender, lm),
                |p| package_parse(p),
                live_session_has_member,
                |i| sites::peer_info(i, &LiveTelemetry),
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
}
