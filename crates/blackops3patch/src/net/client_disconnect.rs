// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::msg::LobbyMsgFn;

pub static CLIENT_DISCONNECT: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_ClientDisconnect",
    game_data::addr::LOBBY_CLIENT_DISCONNECT_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_client_disconnect;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::carried_xuid_filter;
    use crate::net::host_disconnect::package_parse;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;
    use game_data::layout::lobby_msg_fields::host_disconnect;

    pub unsafe extern "system" fn hk_lobby_client_disconnect(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = CLIENT_DISCONNECT.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<{ host_disconnect::SIZE }, _>(lm, |p| {
                    package_parse(p)
                })
            },
            crate::net::carried_member::live_session_has_member,
            |i| sites::client_disconnect(i, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(controller, from, sender, lm) },
        );
    }
}
