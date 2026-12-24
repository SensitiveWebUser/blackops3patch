// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::activation::{self, ActivationOs};
use crate::attach::{self, AttachOs};
use crate::real::{RealOs, Resolver};
use crate::{MAX_PATH, proxy_log};
use contracts::files::PATCH_DLL;
use core::ffi::{CStr, c_void};
use std::borrow::Cow;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Once, OnceLock};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HINSTANCE, HMODULE, HWND, LPARAM, TRUE,
};
use windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringA;
use windows_sys::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleFileNameW,
    GetModuleHandleExW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW, LoadLibraryW,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemDirectoryW, GetTickCount};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::Win32::System::Threading::{CreateThread, GetCurrentProcessId, Sleep};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, MB_ICONERROR, MB_OK, MB_SETFOREGROUND,
    MB_TOPMOST, MessageBoxW,
};
use windows_sys::core::BOOL;

static SELF_MODULE: AtomicUsize = AtomicUsize::new(0);
static RESOLVER: Resolver = Resolver::new();
static PANIC_HOOK: Once = Once::new();

fn self_module() -> HMODULE {
    SELF_MODULE.load(Ordering::Acquire) as HMODULE
}

fn module_path() -> Vec<u16> {
    let mut buf = [0u16; MAX_PATH];
    // SAFETY: `buf` is a writable buffer of exactly the length passed.
    let len = unsafe { GetModuleFileNameW(self_module(), buf.as_mut_ptr(), MAX_PATH as u32) };
    buf.get(..len as usize)
        .map_or_else(Vec::new, <[u16]>::to_vec)
}

fn log_path() -> Option<Cow<'static, Path>> {
    static LOG_PATH: OnceLock<PathBuf> = OnceLock::new();
    if let Some(cached) = LOG_PATH.get() {
        return Some(Cow::Borrowed(cached));
    }
    let built =
        crate::log_file_path(&module_path()).map(|w| PathBuf::from(OsString::from_wide(&w)))?;
    if self_module().is_null() {
        return Some(Cow::Owned(built));
    }
    Some(Cow::Borrowed(LOG_PATH.get_or_init(|| built)))
}

fn log(line: &str) {
    if let Some(path) = log_path() {
        proxy_log::append(&path, line);
    }
}

fn with_nul<T: Copy + Default>(s: &[T]) -> Vec<T> {
    let mut v = Vec::with_capacity(s.len().saturating_add(1));
    v.extend_from_slice(s);
    v.push(T::default());
    v
}

fn wide_nul(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}

fn load_library(path: &[u16]) -> Result<HMODULE, u32> {
    let path = with_nul(path);
    // SAFETY: `path` is NUL-terminated and outlives the call.
    let module = unsafe { LoadLibraryW(path.as_ptr()) };
    nonnull_or_last_error(module)
}

/// `LoadLibraryExW` from the application directory; the system directory is added only for the
/// DLL's own imports (it is admin-writable only).
fn load_library_app_dir(name: &[u16]) -> Result<HMODULE, u32> {
    let name = with_nul(name);
    // SAFETY: `name` is NUL-terminated and outlives the call; the reserved file handle is null.
    let module = unsafe {
        LoadLibraryExW(
            name.as_ptr(),
            core::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    nonnull_or_last_error(module)
}

/// Called straight after the load, so nothing in between can overwrite the last error.
#[inline(always)]
fn nonnull_or_last_error(module: HMODULE) -> Result<HMODULE, u32> {
    if module.is_null() {
        // SAFETY: no preconditions.
        Err(unsafe { GetLastError() })
    } else {
        Ok(module)
    }
}

fn get_proc(module: HMODULE, name: &CStr) -> Option<usize> {
    // SAFETY: `module` is a loaded module handle and `name` is NUL-terminated.
    let proc = unsafe { GetProcAddress(module, name.as_ptr().cast()) };
    proc.map(|f| f as usize)
}

struct Attach;

impl AttachOs for Attach {
    fn create_data_dir(&mut self) {
        if let Some(w) = crate::data_dir_path(&module_path()) {
            let _ = std::fs::create_dir(PathBuf::from(OsString::from_wide(&w)));
        }
    }
    fn log_size(&mut self) -> Option<u64> {
        log_path().and_then(|p| proxy_log::size(&p))
    }
    fn truncate_log(&mut self) {
        if let Some(p) = log_path() {
            proxy_log::truncate(&p);
        }
    }
    fn log(&mut self, line: &str) {
        log(line);
    }
    fn process_id(&mut self) -> u32 {
        // SAFETY: no preconditions.
        unsafe { GetCurrentProcessId() }
    }
    fn tick_count(&mut self) -> u32 {
        // SAFETY: no preconditions.
        unsafe { GetTickCount() }
    }
    fn pin_self(&mut self) -> bool {
        let mut pinned: HMODULE = core::ptr::null_mut();
        let address = dll_main as *const () as *const u16;
        // SAFETY: FROM_ADDRESS takes an address in this module; `pinned` is a valid out-pointer.
        unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN,
                address,
                &mut pinned,
            ) != 0
        }
    }
    fn module_path(&mut self) -> Vec<u16> {
        module_path()
    }
    fn load_library(&mut self, path: &[u16]) -> Result<(), u32> {
        load_library(path).map(|_| ())
    }
    fn load_library_app_dir(&mut self, name: &[u16]) -> Result<(), u32> {
        load_library_app_dir(name).map(|_| ())
    }
    fn output_debug_string(&mut self, text: &str) {
        let bytes = with_nul(text.as_bytes());
        // SAFETY: `bytes` is NUL-terminated and outlives the call.
        unsafe { OutputDebugStringA(bytes.as_ptr()) };
    }
    fn spawn_activation(&mut self) -> Result<(), u32> {
        spawn(activation_thread)
    }
    fn spawn_warning(&mut self) -> Result<(), u32> {
        spawn(warning_thread)
    }
}

fn spawn(entry: unsafe extern "system" fn(*mut c_void) -> u32) -> Result<(), u32> {
    // SAFETY: `entry` matches LPTHREAD_START_ROUTINE; null attrs/thread id allowed.
    let thread = unsafe {
        CreateThread(
            core::ptr::null(),
            0,
            Some(entry),
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
        )
    };
    if thread.is_null() {
        // SAFETY: no preconditions.
        return Err(unsafe { GetLastError() });
    }
    // SAFETY: `thread` is a handle we own and close exactly once.
    unsafe { CloseHandle(thread) };
    Ok(())
}

struct Activation {
    patch: HMODULE,
}

impl ActivationOs for Activation {
    type Proc = usize;
    fn patch_loaded(&mut self) -> bool {
        let name = wide_nul(PATCH_DLL);
        // SAFETY: `name` is NUL-terminated and outlives the call.
        self.patch = unsafe { GetModuleHandleW(name.as_ptr()) };
        !self.patch.is_null()
    }
    fn has_visible_window(&mut self) -> bool {
        process_has_visible_window()
    }
    fn sleep(&mut self, ms: u32) {
        // SAFETY: no preconditions.
        unsafe { Sleep(ms) };
    }
    fn log(&mut self, line: &str) {
        log(line);
    }
    fn resolve(&mut self, name: &str) -> Option<usize> {
        let name = std::ffi::CString::new(name).ok()?;
        get_proc(self.patch, &name)
    }
    fn call_activate(&mut self, proc: usize) {
        // SAFETY: `proc` is the non-null `blackops3patch_activate`, an `extern "C" fn()`.
        let f = unsafe { core::mem::transmute::<usize, extern "C" fn()>(proc) };
        f();
    }
    fn show_not_protected(&mut self) {
        let text = wide_nul(activation::NOT_PROTECTED_TEXT);
        let caption = wide_nul(activation::NOT_PROTECTED_CAPTION);
        let flags = MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND;
        // SAFETY: both strings are NUL-terminated and outlive the call; a null owner is allowed.
        unsafe {
            MessageBoxW(
                core::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                flags,
            )
        };
    }
}

unsafe extern "system" fn activation_thread(_: *mut c_void) -> u32 {
    activation::activate(&mut Activation {
        patch: core::ptr::null_mut(),
    });
    0
}

unsafe extern "system" fn warning_thread(_: *mut c_void) -> u32 {
    activation::warn_not_protected(&mut Activation {
        patch: core::ptr::null_mut(),
    });
    0
}

fn process_has_visible_window() -> bool {
    unsafe extern "system" fn callback(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let mut pid = 0u32;
        // SAFETY: `hwnd` comes from EnumWindows; `pid` is a valid out-pointer.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        // SAFETY: no preconditions.
        let ours = pid == unsafe { GetCurrentProcessId() };
        // SAFETY: `hwnd` comes from EnumWindows.
        if ours && unsafe { IsWindowVisible(hwnd) } != 0 {
            // SAFETY: `lparam` points at `found` below, alive for the synchronous EnumWindows.
            unsafe { *(lparam as *mut bool) = true };
            return 0;
        }
        TRUE
    }
    let mut found = false;
    // SAFETY: the callback only writes through `lparam`, which points at `found` for this call.
    unsafe { EnumWindows(Some(callback), &mut found as *mut bool as LPARAM) };
    found
}

struct Real;

impl RealOs for Real {
    fn system_directory(&mut self) -> ([u16; MAX_PATH], u32) {
        let mut buf = [0u16; MAX_PATH];
        // SAFETY: `buf` is writable for exactly the length passed.
        let len = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), MAX_PATH as u32) };
        (buf, len)
    }
    fn load_library(&mut self, path: &[u16]) -> Option<usize> {
        load_library(path).ok().map(|m| m as usize)
    }
    fn get_proc(&mut self, module: usize, name: &CStr) -> Option<usize> {
        get_proc(module as HMODULE, name)
    }
    fn log(&mut self, line: &str) {
        log(line);
    }
}

pub(crate) fn real_proc(name: &'static CStr) -> Option<usize> {
    RESOLVER.real_proc(&mut Real, name)
}

fn install_panic_hook() {
    PANIC_HOOK.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let (file, line) = info.location().map_or(("?", 0), |l| (l.file(), l.line()));
            let msg = info.payload_as_str().unwrap_or("<non-string payload>");
            log(&crate::panic_line(file, line, msg));
        }));
    });
}

core::arch::global_asm!(
    ".pushsection .text,\"xr\"",
    ".globl DllMain",
    "DllMain:",
    "jmp {dll_main}",
    ".popsection",
    dll_main = sym dll_main,
);

/// Returns TRUE for every reason; no `DLL_PROCESS_DETACH` work (`ExitProcess` can kill a thread
/// holding the lock) and no `DisableThreadLibraryCalls`.
unsafe extern "system" fn dll_main(module: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        SELF_MODULE.store(module as usize, Ordering::Release);
        install_panic_hook();
        attach::attach(&mut Attach);
    }
    TRUE
}
