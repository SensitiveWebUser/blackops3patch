// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg(windows)]
mod sys {
    use crate::state::LIFECYCLE;
    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::{HINSTANCE, TRUE};
    use windows_sys::core::BOOL;

    /// # Safety
    /// Callable from any thread except from inside `DllMain`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn blackops3patch_activate() {
        crate::panic::install_hook();
        #[cfg(not(feature = "devdump"))]
        crate::lifecycle::run_patching(&LIFECYCLE, &crate::lifecycle::live::Live);
        #[cfg(feature = "devdump")]
        crate::devdump::live::activate(&LIFECYCLE, &crate::lifecycle::live::Live);
    }

    #[allow(non_snake_case)]
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllMain(
        _module: HINSTANCE,
        _reason: u32,
        _reserved: *mut c_void,
    ) -> BOOL {
        TRUE
    }
}
