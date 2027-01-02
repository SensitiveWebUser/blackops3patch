// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char};

use game_data::layout::cmd_args::TLS_ARGS;
use game_data::{MemoryExt, addr};

use crate::hooks::game_fn;
use crate::mem::{DirectMemory, ProbedMemory};
use crate::steam::replace;

type StricmpFn = unsafe extern "system" fn(*const c_char, *const c_char) -> i32;
type ModeNameFn = unsafe extern "system" fn() -> *const c_char;
type SysGetTlsFn = unsafe extern "system" fn() -> usize;
type ArgvBufferFn = unsafe extern "system" fn(i32, *mut c_char, i32);
type SysChecksumFn = unsafe extern "system" fn(*const u8, i32) -> u16;

pub fn stricmp_eq(a: &CStr, b: &CStr) -> bool {
    // SAFETY: I_STRICMP is `int(const char*, const char*)`.
    match unsafe { game_fn::<StricmpFn>(addr::I_STRICMP) } {
        // SAFETY: both arguments are NUL-terminated.
        Some(f) => unsafe { f(a.as_ptr(), b.as_ptr()) == 0 },
        None => super::same_text(a, b),
    }
}

pub fn session_mode() -> Option<&'static CStr> {
    // SAFETY: COM_SESSION_MODE_GET_MODE_NAME is `const char*()`.
    let f = unsafe { game_fn::<ModeNameFn>(addr::COM_SESSION_MODE_GET_MODE_NAME) }?;
    // SAFETY: `f` is COM_SESSION_MODE_GET_MODE_NAME, which takes no arguments.
    let p = unsafe { f() };
    // SAFETY: a non-null result is a static NUL-terminated mode name.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) })
}

/// The calling thread's argument block of the game's tokenizer, and a reader for it.
pub fn command_args() -> Option<(DirectMemory, usize)> {
    // SAFETY: SYS_GET_TLS is `usize()`.
    let tls = unsafe { game_fn::<SysGetTlsFn>(addr::SYS_GET_TLS) }?;
    // SAFETY: a game getter without arguments, called on the game thread that runs the hook.
    let base = unsafe { tls() };
    // SAFETY: the thread's own command state, which the game's handlers read the same way.
    let mem = unsafe { DirectMemory::trusting() };
    let args = mem.ptr(base.wrapping_add(TLS_ARGS)).ok()?;
    Some((mem, args))
}

/// Argument `i` of the server's current command. `out` is left alone on an unknown build.
pub fn server_arg(i: i32, out: &mut [u8]) {
    let Ok(len) = i32::try_from(out.len()) else {
        return;
    };
    // SAFETY: SV_CMD_ARGV_BUFFER is `void(int, char*, int)`.
    if let Some(f) = unsafe { game_fn::<ArgvBufferFn>(addr::SV_CMD_ARGV_BUFFER) } {
        // SAFETY: it writes at most `len` bytes, NUL-terminated, into `out`.
        unsafe { f(i, out.as_mut_ptr().cast(), len) };
    }
}

pub fn now_ms() -> u64 {
    // SAFETY: no preconditions.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

pub fn local_xuid() -> Option<u64> {
    let table = crate::state::GAME.get()?.addr(addr::S_PLAYER_DATA_PTR);
    replace::local_xuid(&ProbedMemory, table)
}

pub fn local_xuids() -> [u64; crate::net::auth::im::LOCAL_CONTROLLERS] {
    use game_data::layout::player_data as pd;
    let mut out = [0u64; crate::net::auth::im::LOCAL_CONTROLLERS];
    let Some(game) = crate::state::GAME.get() else {
        return out;
    };
    let table = game.addr(addr::S_PLAYER_DATA_PTR);
    for (i, x) in out.iter_mut().enumerate() {
        let slot = table.wrapping_add(i.wrapping_mul(pd::SLOT_STRIDE));
        *x = replace::local_xuid(&ProbedMemory, slot).unwrap_or(0);
    }
    out
}

pub fn friends_only() -> bool {
    crate::state::SETTINGS.friends_gate()
}

pub fn is_friend(xuid: u64) -> bool {
    crate::steam::is_friend(xuid)
}

/// Whether `xuid` is the dedicated server the player's `connect` bound.
pub fn is_bound_server(xuid: u64) -> bool {
    crate::net::auth::dedicated::im_bound_server(xuid, |p| {
        crate::net::auth::ENGINE.knows_peer_patient(p)
    })
}

pub fn datamask_state() -> i32 {
    read_game_i32(addr::DATAMASK_STATE)
}

pub(crate) fn read_game_i32(rva: game_data::Rva) -> i32 {
    let Some(game) = crate::state::GAME.get() else {
        return 0;
    };
    // SAFETY: callers pass the address of an `i32` global of the loaded game.
    unsafe { (game.addr(rva) as *const i32).read_unaligned() }
}

pub fn sys_checksum(data: &[u8]) -> Option<u16> {
    let n = i32::try_from(data.len()).ok()?;
    // SAFETY: SYS_CHECKSUM is `u16(const u8*, int)`.
    let f = unsafe { game_fn::<SysChecksumFn>(addr::SYS_CHECKSUM) }?;
    // SAFETY: `data` holds the `n` bytes the function reads.
    Some(unsafe { f(data.as_ptr(), n) })
}
