// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char};

use game_data::addr;

use super::GameNet;
use crate::hooks::game_fn;

type StricmpFn = unsafe extern "system" fn(*const c_char, *const c_char) -> i32;
type ModeNameFn = unsafe extern "system" fn() -> *const c_char;
type SysChecksumFn = super::checksum::SysChecksumFn;

pub fn stricmp_eq(a: &CStr, b: &CStr) -> bool {
    // SAFETY: I_STRICMP is `int(const char*, const char*)`.
    match unsafe { game_fn::<StricmpFn>(addr::I_STRICMP) } {
        // SAFETY: both arguments are NUL-terminated.
        Some(f) => unsafe { f(a.as_ptr(), b.as_ptr()) == 0 },
        None => super::ascii_stricmp_eq(a.to_bytes(), b.to_bytes()),
    }
}

pub fn session_mode() -> Option<&'static CStr> {
    // SAFETY: COM_SESSION_MODE_GET_MODE_NAME is `const char*()`.
    let f = unsafe { game_fn::<ModeNameFn>(addr::COM_SESSION_MODE_GET_MODE_NAME) }?;
    // SAFETY: game call without arguments.
    let p = unsafe { f() };
    // SAFETY: a static mode-name string, or null.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) })
}

pub fn now_ms() -> u64 {
    // SAFETY: no preconditions.
    unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() }
}

pub fn local_xuid() -> Option<u64> {
    local_xuids().first().copied().filter(|x| *x != 0)
}

pub fn local_xuids() -> [u64; crate::net::auth::im::LOCAL_CONTROLLERS] {
    use game_data::MemoryExt;
    use game_data::layout::player_data as pd;
    let mut out = [0u64; crate::net::auth::im::LOCAL_CONTROLLERS];
    let Some(game) = crate::state::GAME.get() else {
        return out;
    };
    let mem = crate::mem::ProbedMemory;
    let table = game.addr(addr::S_PLAYER_DATA_PTR);
    for (i, x) in out.iter_mut().enumerate() {
        let slot = table.wrapping_add(i.wrapping_mul(pd::SLOT_STRIDE));
        *x = match mem.ptr(slot) {
            Ok(p) if p != 0 => mem.u64(p.wrapping_add(pd::XUID)).unwrap_or(0),
            _ => 0,
        };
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
    // SAFETY: a game data global, read directly.
    unsafe { (game.addr(rva) as *const i32).read_unaligned() }
}

pub struct LiveGame;

impl GameNet for LiveGame {
    fn sys_checksum(&self, data: &[u8]) -> u16 {
        let Ok(n) = i32::try_from(data.len()) else {
            return 0;
        };
        // SAFETY: SYS_CHECKSUM is `u16(const u8*, int)`.
        match unsafe { game_fn::<SysChecksumFn>(addr::SYS_CHECKSUM) } {
            // SAFETY: `data` is the received payload minus its checksum word.
            Some(f) => unsafe { f(data.as_ptr(), n) },
            None => 0,
        }
    }
}
