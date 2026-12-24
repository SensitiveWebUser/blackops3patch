// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;

pub type ParseLuiNotifyFn = unsafe extern "system" fn(i32);

pub static PARSE_LUI_NOTIFY: Hook<ParseLuiNotifyFn> =
    Hook::new("hkCG_ParseLUINotify", game_data::addr::CG_PARSE_LUI_NOTIFY).protective();

#[cfg(windows)]
pub use sys::hk_cg_parse_lui_notify;

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::{CStr, c_char};
    use std::sync::Mutex;

    use crate::hooks::game_fn;
    use crate::net::connectionless::SysGetTlsFn;
    use crate::net::menu::msvc_atoi;
    use crate::protections::sites::{self, LuiNotifyInput};
    use crate::protections::steam::lui_notify_rate::{TokenBucket, admit};
    use crate::protections::{Decision, LiveTelemetry};
    use game_data::addr;
    use game_data::layout::cmd_args;
    use game_data::layout::lui_notify::COUNT_TOKEN;

    static BUCKET: Mutex<TokenBucket> = Mutex::new(TokenBucket::new());

    fn within_rate(argc: i32, count: i32, len: usize) -> bool {
        let now = crate::net::live::now_ms();
        let shape_enforced =
            crate::protections::registry::STEAM_019.mode() == crate::protections::Mode::Enforce;
        BUCKET.try_lock().map_or(true, |mut b| {
            admit(&mut b, now, argc, count, len, shape_enforced)
        })
    }

    fn shape() -> (i32, i32, usize) {
        // SAFETY: SYS_GET_TLS is `usize()`.
        let Some(tls) = (unsafe { game_fn::<SysGetTlsFn>(addr::SYS_GET_TLS) }) else {
            return (0, 0, 0);
        };
        // SAFETY: the game's command state at the handler's offsets; tokens are NUL-terminated.
        unsafe {
            let args = (tls().wrapping_add(cmd_args::TLS_ARGS) as *const usize).read_unaligned();
            let nesting = (args as *const i32).read_unaligned() as isize as usize;
            let argc = (args
                .wrapping_add(cmd_args::ARGC)
                .wrapping_add(cmd_args::ARGC_STRIDE.wrapping_mul(nesting))
                as *const i32)
                .read_unaligned();
            let argv = (args
                .wrapping_add(cmd_args::ARGV)
                .wrapping_add(cmd_args::ARGV_STRIDE.wrapping_mul(nesting))
                as *const usize)
                .read_unaligned() as *const *const c_char;
            let token = |i: usize| -> &[u8] {
                let p = argv.wrapping_add(i).read_unaligned();
                if p.is_null() {
                    b""
                } else {
                    CStr::from_ptr(p).to_bytes()
                }
            };
            let n = usize::try_from(argc).unwrap_or(0);
            let len = (0..n)
                .map(|i| token(i).len())
                .fold(n.saturating_sub(1), usize::saturating_add);
            let count = if n > COUNT_TOKEN {
                msvc_atoi(token(COUNT_TOKEN))
            } else {
                0
            };
            (argc, count, len)
        }
    }

    crate::hooks::tail_jump_detour! {
        // STEAM-019: Host menu events with an impossible argument count.
        // STEAM-034: Floods of host menu events.
        /// `CG_ParseLUINotify` spins if its return address is outside the image: jump, never call.
        pub fn hk_cg_parse_lui_notify(local_client: i32) => lui_notify_gate
    }

    extern "system" fn lui_notify_gate(_local_client: i32) -> usize {
        let Some(original) = PARSE_LUI_NOTIFY.original() else {
            return 0;
        };
        let (argc, count, len) = shape();
        let input = LuiNotifyInput {
            argc,
            count,
            len,
            within_rate: within_rate(argc, count, len),
        };
        if sites::lui_notify(&input, &LiveTelemetry) == Decision::Block {
            return 0;
        }
        original as usize
    }
}
