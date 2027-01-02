// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::CreateWindowExW;

/// Null when this session cannot create windows.
pub fn open_window(class: &str, ex_style: u32, style: u32) -> HWND {
    let class = crate::front::wide(class);
    let null = core::ptr::null_mut();
    // SAFETY: a system class with a NUL-terminated name; every other pointer may be null.
    unsafe {
        CreateWindowExW(
            ex_style,
            class.as_ptr(),
            class.as_ptr(),
            style,
            0,
            0,
            64,
            64,
            null,
            null,
            null,
            null,
        )
    }
}
