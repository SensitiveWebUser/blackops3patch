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
    use crate::net::carried_member::{filter_carried, live_session_has_member};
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
        // SAFETY: the game's own arguments.
        unsafe {
            filter_carried::<{ host_disconnect::SIZE }, _>(
                &CLIENT_DISCONNECT,
                (controller, from, sender, lm),
                |p| package_parse(p),
                live_session_has_member,
                |i| sites::client_disconnect(i, &LiveTelemetry),
            );
        }
    }
}
