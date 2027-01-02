// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::cmd_args::ARGV_STRIDE;
use game_data::layout::lui_notify::COUNT_TOKEN;
use game_data::{Memory, MemoryExt, Unreadable};

use crate::hooks::Hook;
use crate::net::connectionless::arg_frame;
use crate::net::menu::msvc_atoi;

pub type ParseLuiNotifyFn = unsafe extern "system" fn(i32);

pub static PARSE_LUI_NOTIFY: Hook<ParseLuiNotifyFn> =
    Hook::new("hkCG_ParseLUINotify", game_data::addr::CG_PARSE_LUI_NOTIFY).protective();

/// The current command's argument count, its count token's value and its length with one separator
/// between tokens. `text` reads the string at a token's address.
pub fn shape<'a>(
    mem: &impl Memory,
    args: usize,
    text: impl Fn(usize) -> &'a [u8],
) -> Result<(i32, i32, usize), Unreadable> {
    let (argc, argv) = arg_frame(mem, args)?;
    let Some(argv) = argv else {
        return Ok((argc, 0, 0));
    };
    let n = usize::try_from(argc).unwrap_or(0);
    let mut count = 0;
    let mut len = n.saturating_sub(1);
    for i in 0..n {
        let token = match mem.ptr(argv.wrapping_add(i.wrapping_mul(ARGV_STRIDE)))? {
            0 => b"",
            p => text(p),
        };
        if i == COUNT_TOKEN {
            count = msvc_atoi(token);
        }
        len = len.saturating_add(token.len());
    }
    Ok((argc, count, len))
}

#[cfg(windows)]
pub use sys::hk_cg_parse_lui_notify;

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::CStr;
    use std::sync::Mutex;

    use crate::protections::sites::{self, LuiNotifyInput};
    use crate::protections::steam::lui_notify_rate::{TokenBucket, admit};
    use crate::protections::{Decision, LiveTelemetry};

    static BUCKET: Mutex<TokenBucket> = Mutex::new(TokenBucket::new());

    fn within_rate(argc: i32, count: i32, len: usize) -> bool {
        let now = crate::net::live::now_ms();
        BUCKET
            .try_lock()
            .map_or(true, |mut b| admit(&mut b, now, argc, count, len))
    }

    fn current_shape() -> Option<(i32, i32, usize)> {
        let (mem, args) = crate::net::live::command_args()?;
        // SAFETY: tokens are NUL-terminated strings of the game's tokenizer.
        let text = |p: usize| unsafe { CStr::from_ptr(p as *const _) }.to_bytes();
        shape(&mem, args, text).ok()
    }

    crate::hooks::tail_jump_detour! {
        // STEAM-019: Host menu events with an impossible argument count.
        // STEAM-034: Floods of host menu events.
        /// Jumps to the original: `CG_ParseLUINotify` must never be called from this DLL.
        pub fn hk_cg_parse_lui_notify(local_client: i32) => lui_notify_gate
    }

    extern "system" fn lui_notify_gate(_local_client: i32) -> usize {
        let Some(original) = PARSE_LUI_NOTIFY.original() else {
            return 0;
        };
        let (argc, count, len) = current_shape().unwrap_or_default();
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

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::layout::cmd_args::{ARGC, ARGC_STRIDE, ARGV};
    use game_data::memory::fake::FakeMemory;

    const ARGS: usize = 0x1000;
    const LIST: usize = 0x2000;
    const TEXTS: [&[u8]; 6] = [b"", b"D", b"5", b"2", b"1", b"-20"];

    fn command(nesting: usize, argc: i32, tokens: &[usize]) -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(ARGS, &(nesting as i32).to_le_bytes());
        m.map(ARGS + ARGC + ARGC_STRIDE * nesting, &argc.to_le_bytes());
        m.map(ARGS + ARGV + ARGV_STRIDE * nesting, &LIST.to_le_bytes());
        let list: Vec<u8> = tokens.iter().flat_map(|t| t.to_le_bytes()).collect();
        m.map(LIST, &list);
        m
    }

    fn read(m: &FakeMemory) -> Result<(i32, i32, usize), Unreadable> {
        shape(m, ARGS, |p| TEXTS[p])
    }

    #[test]
    fn the_shape_is_read_at_the_current_nesting() {
        for nesting in [0, 1, 3] {
            let m = command(nesting, 5, &[1, 2, 3, 4, 5]);
            assert_eq!(read(&m), Ok((5, 2, "D 5 2 1 -20".len())), "{nesting}");
        }
    }

    #[test]
    fn no_arguments_give_an_empty_shape_without_reading_the_list() {
        for argc in [0, -1, i32::MIN] {
            let mut m = FakeMemory::new();
            m.map(ARGS, &0i32.to_le_bytes());
            m.map(ARGS + ARGC, &argc.to_le_bytes());
            assert_eq!(read(&m), Ok((argc, 0, 0)));
        }
    }

    #[test]
    fn a_command_without_a_count_token_counts_zero() {
        assert_eq!(read(&command(0, 1, &[1])), Ok((1, 0, 1)));
        assert_eq!(read(&command(0, 2, &[1, 3])), Ok((2, 0, 3)));
        assert_eq!(read(&command(0, 3, &[1, 2, 3])), Ok((3, 2, 5)));
    }

    #[test]
    fn a_null_token_is_empty_text() {
        assert_eq!(read(&command(0, 3, &[1, 2, 0])), Ok((3, 0, 4)));
        assert_eq!(read(&command(0, 4, &[0, 0, 3, 0])), Ok((4, 2, 4)));
    }

    #[test]
    fn a_token_list_that_ends_early_gives_no_shape() {
        assert!(read(&command(0, 3, &[1, 2])).is_err());
    }
}
