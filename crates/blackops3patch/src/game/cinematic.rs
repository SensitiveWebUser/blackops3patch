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

    use crate::hooks::game_fn;
    use crate::net::until_nul;
    use crate::protections::sites::{self, VideoInput};
    use crate::protections::{Decision, LiveTelemetry};
    use game_data::addr;

    type ArgvBufferFn = unsafe extern "system" fn(i32, *mut c_char, i32);

    const COMMAND_BUF: usize = 64;

    crate::hooks::tail_jump_detour! {
        // STEAM-020: Videos and cinematics started from a network address.
        /// `ClientCommand` spins if its return address is outside the image: jump, never call.
        pub fn hk_client_command(client_num: i32) => client_command_gate
    }

    extern "system" fn client_command_gate(client_num: i32) -> usize {
        let Some(original) = CLIENT_COMMAND.original() else {
            return 0;
        };
        let mut buf = [0u8; COMMAND_BUF];
        // SAFETY: SV_CMD_ARGV_BUFFER is `void(int, char*, int)`.
        if let Some(argv) = unsafe { game_fn::<ArgvBufferFn>(addr::SV_CMD_ARGV_BUFFER) } {
            // SAFETY: it writes at most `len` bytes, NUL-terminated, into `buf`.
            unsafe { argv(0, buf.as_mut_ptr().cast(), COMMAND_BUF as i32) };
        }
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
