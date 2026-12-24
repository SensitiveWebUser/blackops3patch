// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_WRITE, WAIT_OBJECT_0};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
    GetFileInformationByHandle,
};
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;

/// For DLLs loaded by bare name while running; the exe's own imports are covered at link time.
/// Must run before anything loads a DLL. A refusal leaves the usual search order.
pub fn load_dlls_from_system_only() {
    // SAFETY: takes a flag only.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_string(hive: HKEY, sub: &str, name: &str) -> Option<PathBuf> {
    let (sub, name) = (wide(sub), wide(name));
    let mut buf = [0u16; 1024];
    let mut cb = u32::try_from(core::mem::size_of_val(&buf)).ok()?;
    // SAFETY: NUL-terminated inputs outlive the call; `buf` is writable for `cb` bytes.
    let rc = unsafe {
        RegGetValueW(
            hive,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            core::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut cb,
        )
    };
    if rc != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(0);
    let units = buf.get(..n)?;
    (!units.is_empty()).then(|| PathBuf::from(OsString::from_wide(units)))
}

pub fn steam_roots_from_registry() -> Vec<PathBuf> {
    [
        (HKEY_CURRENT_USER, "Software\\Valve\\Steam", "SteamPath"),
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\WOW6432Node\\Valve\\Steam",
            "InstallPath",
        ),
        (HKEY_LOCAL_MACHINE, "SOFTWARE\\Valve\\Steam", "InstallPath"),
    ]
    .into_iter()
    .filter_map(|(hive, sub, name)| reg_string(hive, sub, name))
    .collect()
}

pub fn relaunch_elevated(params: &str) -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let verb = wide("runas");
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let params = wide(params);
    // SAFETY: NUL-terminated strings outlive the call; null hwnd/dir allowed. 1 = SW_SHOWNORMAL.
    let h = unsafe {
        ShellExecuteW(
            core::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            core::ptr::null(),
            1,
        )
    };
    (h as isize) > 32
}

pub fn wait_for_exit(pid: u32, ms: u32) -> bool {
    // SAFETY: plain call; a failure returns a null handle, checked below.
    let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        return true;
    }
    // SAFETY: `h` is a valid process handle opened above with SYNCHRONIZE access.
    let rc = unsafe { WaitForSingleObject(h, ms) };
    // SAFETY: `h` was opened above and is closed exactly once.
    unsafe { CloseHandle(h) };
    rc == WAIT_OBJECT_0
}

/// A token that cannot be read counts as elevated (the stricter rule).
pub fn running_elevated() -> bool {
    let mut token = core::ptr::null_mut();
    // SAFETY: pseudo-handle needs no closing; `token` is a valid out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return true;
    }
    let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0u32;
    let size = u32::try_from(core::mem::size_of::<TOKEN_ELEVATION>()).unwrap_or(0);
    // SAFETY: `token` was opened above with TOKEN_QUERY; `elevation` is writable for `size` bytes.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elevation).cast(),
            size,
            &mut len,
        )
    };
    // SAFETY: `token` was opened above and is closed exactly once.
    unsafe { CloseHandle(token) };
    ok == 0 || elevation.TokenIsElevated != 0
}

pub(crate) const OPEN_NO_FOLLOW: u32 = FILE_FLAG_OPEN_REPARSE_POINT;
pub(crate) const WRITE_AND_DELETE: u32 = GENERIC_WRITE | DELETE;
pub(crate) const ATTRIBUTE_REPARSE_POINT: u32 = FILE_ATTRIBUTE_REPARSE_POINT;

pub(crate) fn link_count(f: &std::fs::File) -> std::io::Result<u32> {
    use std::os::windows::io::AsRawHandle;
    // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is a valid value of a plain C struct.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { core::mem::zeroed() };
    // SAFETY: the handle is open for the life of `f`; `info` is writable and correctly sized.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks)
}
