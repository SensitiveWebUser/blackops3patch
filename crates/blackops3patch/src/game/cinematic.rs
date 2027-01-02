// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};

use crate::hooks::Hook;

pub type ClientCommandFn = unsafe extern "system" fn(i32);

pub type CinematicStartFn =
    unsafe extern "system" fn(*const c_char, *const c_char, u32, f32, *mut c_void, u32) -> u32;

pub static CLIENT_COMMAND: Hook<ClientCommandFn> =
    Hook::new("hkClientCommand", game_data::addr::G_CLIENT_COMMAND).protective();

pub static CINEMATIC_START: Hook<CinematicStartFn> = Hook::new(
    "hkCinematic_StartPlayback",
    game_data::addr::CINEMATIC_START_PLAYBACK,
)
.protective();

pub const NOT_STARTED: u32 = 0;

#[cfg(windows)]
pub use sys::{hk_cinematic_start_playback, hk_client_command};

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::CStr;

    use crate::protections::sites::{self, VideoInput};
    use crate::protections::{Decision, LiveTelemetry};
    use contracts::conf::until_nul;

    const COMMAND_BUF: usize = 64;

    crate::hooks::tail_jump_detour! {
        // STEAM-020: Videos and cinematics started from a network address.
        /// Jumps to the original: `ClientCommand` must never be called from this DLL.
        pub fn hk_client_command(client_num: i32) => client_command_gate
    }

    extern "system" fn client_command_gate(client_num: i32) -> usize {
        let Some(original) = CLIENT_COMMAND.original() else {
            return 0;
        };
        let mut buf = [0u8; COMMAND_BUF];
        crate::net::live::server_arg(0, &mut buf);
        let input = VideoInput::ClientCommand {
            client_num,
            command: until_nul(&buf),
        };
        if sites::remote_video(&input, &LiveTelemetry) == Decision::Block {
            return 0;
        }
        original as usize
    }

    // STEAM-020: Videos and cinematics started from a network address.
    pub unsafe extern "system" fn hk_cinematic_start_playback(
        name: *const c_char,
        key: *const c_char,
        flags: u32,
        volume: f32,
        callback: *mut c_void,
        id: u32,
    ) -> u32 {
        let Some(original) = CINEMATIC_START.original() else {
            return NOT_STARTED;
        };
        if !name.is_null() {
            // SAFETY: the routine reads `name` as a NUL-terminated string itself.
            let name_bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
            let input = VideoInput::Cinematic {
                name: name_bytes,
                flags,
            };
            if sites::remote_video(&input, &LiveTelemetry) == Decision::Block {
                return NOT_STARTED;
            }
        }
        // SAFETY: trampoline call with the game's own arguments, unchanged.
        unsafe { original(name, key, flags, volume, callback, id) }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::state::locked;
    use std::sync::Mutex;

    type Args = (usize, usize, u32, f32, usize, u32);

    static STARTED: Mutex<Option<Args>> = Mutex::new(None);

    unsafe extern "system" fn start(
        name: *const c_char,
        key: *const c_char,
        flags: u32,
        volume: f32,
        callback: *mut c_void,
        id: u32,
    ) -> u32 {
        let args = (
            name as usize,
            key as usize,
            flags,
            volume,
            callback as usize,
            id,
        );
        *locked(&STARTED) = Some(args);
        7
    }

    #[test]
    fn a_cinematic_from_a_network_address_never_reaches_the_game() {
        const STREAM: u32 = game_data::layout::cinematic::STREAM_FLAG;
        let _serial = crate::protections::recording::serial();
        let _original = CINEMATIC_START.stand_in(start);
        let url = c"https://x/y".as_ptr();
        for (name, flags, starts) in [
            (url, 0, false),
            (url, STREAM, true),
            (c"intro".as_ptr(), 1, true),
            (core::ptr::null(), 2, true),
        ] {
            let (key, callback) = (c"key".as_ptr(), 0x30 as *mut c_void);
            // SAFETY: null or a NUL-terminated name; the fake reads none of its arguments.
            let got = unsafe { hk_cinematic_start_playback(name, key, flags, 0.5, callback, 9) };
            let want = starts.then_some((name as usize, key as usize, flags, 0.5, 0x30, 9));
            assert_eq!(locked(&STARTED).take(), want, "{flags}");
            assert_eq!(got, if starts { 7 } else { NOT_STARTED }, "{flags}");
        }
    }
}
