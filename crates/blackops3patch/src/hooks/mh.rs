// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MhStatus(pub i32);

impl MhStatus {
    pub const OK: Self = Self(0);
    pub const ALREADY_INITIALIZED: Self = Self(1);
}

#[cfg(windows)]
mod sys {
    use core::ffi::c_void;

    extern crate minhook as _;

    unsafe extern "system" {
        pub fn MH_Initialize() -> i32;
        pub fn MH_CreateHook(
            target: *mut c_void,
            detour: *mut c_void,
            original: *mut *mut c_void,
        ) -> i32;
        pub fn MH_EnableHook(target: *mut c_void) -> i32;
    }
}

#[cfg(windows)]
pub fn initialize() -> Result<(), MhStatus> {
    // SAFETY: MH_Initialize has no preconditions and is idempotent (ALREADY_INITIALIZED).
    let s = MhStatus(unsafe { sys::MH_Initialize() });
    if s == MhStatus::OK || s == MhStatus::ALREADY_INITIALIZED {
        Ok(())
    } else {
        Err(s)
    }
}

#[cfg(windows)]
pub struct MinHook;

#[cfg(windows)]
impl super::Engine for MinHook {
    unsafe fn create(
        &mut self,
        target: usize,
        detour: *mut core::ffi::c_void,
    ) -> Result<*mut core::ffi::c_void, MhStatus> {
        let mut original = core::ptr::null_mut();
        // SAFETY: per `Engine::create`'s contract; MinHook writes `original` only on success.
        let s = MhStatus(unsafe { sys::MH_CreateHook(target as *mut _, detour, &mut original) });
        if s == MhStatus::OK {
            Ok(original)
        } else {
            Err(s)
        }
    }

    fn enable_all(&mut self) -> Result<(), MhStatus> {
        // SAFETY: null is MH_ALL_HOOKS.
        let s = MhStatus(unsafe { sys::MH_EnableHook(core::ptr::null_mut()) });
        if s == MhStatus::OK { Ok(()) } else { Err(s) }
    }
}
