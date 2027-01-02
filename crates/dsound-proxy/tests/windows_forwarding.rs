// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![cfg(windows)]
#![allow(clippy::expect_used)]

use core::ffi::c_void;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

use windows_sys::Win32::Foundation::{FreeLibrary, TRUE};
use windows_sys::Win32::System::LibraryLoader::{
    DONT_RESOLVE_DLL_REFERENCES, GetProcAddress, LoadLibraryExW,
};
use windows_sys::core::BOOL;

fn built_proxy() -> Option<PathBuf> {
    let exe = std::env::current_exe().expect("test binary path");
    let mut found: Vec<PathBuf> = Vec::new();
    for dir in exe.ancestors().skip(1).take(5) {
        found.push(dir.join("dsound.dll"));
        let units = dir.join("build").join(env!("CARGO_PKG_NAME"));
        if let Ok(entries) = std::fs::read_dir(units) {
            found.extend(
                entries
                    .flatten()
                    .map(|e| e.path().join("out").join("dsound.dll")),
            );
        }
    }
    found
        .into_iter()
        .filter_map(|p| Some((std::fs::metadata(&p).ok()?.modified().ok()?, p)))
        .max_by_key(|(time, _)| *time)
        .map(|(_, p)| p)
}

const PROXY_COPY: &str = "BO3P_PROXY_COPY";
const SHOWN: &str = "warning box shown once";
const NOT_OURS: &str = "skipped: the system's dsound.dll was loaded";
const NO_WINDOWS: &str = "skipped: this session cannot create windows";

#[test]
fn child_without_the_patch_dll() {
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, LoadLibraryW};
    use windows_sys::Win32::System::Threading::GetCurrentProcessId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DispatchMessageW, FindWindowW, GetWindowThreadProcessId, MSG, PM_REMOVE,
        PeekMessageW, PostMessageW, WM_CLOSE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };
    let Some(dll) = std::env::var_os(PROXY_COPY) else {
        return;
    };
    let wide = |s: &std::ffi::OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    let caption = wide("BlackOps3Patch".as_ref());
    let box_class = wide("#32770".as_ref());
    let find = || {
        // SAFETY: NUL-terminated strings that outlive the call.
        let w = unsafe { FindWindowW(box_class.as_ptr(), caption.as_ptr()) };
        let mut pid = 0u32;
        // SAFETY: a null or stale window only fails; `pid` is a valid out-pointer.
        unsafe { GetWindowThreadProcessId(w, &mut pid) };
        // SAFETY: no preconditions.
        (!w.is_null() && pid == unsafe { GetCurrentProcessId() }).then_some(w)
    };
    let pump = |time: Duration| {
        let until = Instant::now() + time;
        while Instant::now() < until {
            // SAFETY: MSG is plain data; all-zero is a valid value.
            let mut m: MSG = unsafe { core::mem::zeroed() };
            // SAFETY: `m` is a valid out-buffer, dispatched only when filled.
            unsafe {
                while PeekMessageW(&mut m, core::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let begun = Instant::now();
    // SAFETY: a NUL-terminated path; running this DLL's `DllMain` is the point.
    let module = unsafe { LoadLibraryW(wide(&dll).as_ptr()) };
    assert!(!module.is_null(), "the proxy did not load");
    let mut path = [0u16; 1024];
    // SAFETY: a loaded module and a writable buffer of the length passed.
    let n = unsafe { GetModuleFileNameW(module, path.as_mut_ptr(), 1024) } as usize;
    let loaded = std::ffi::OsString::from_wide(&path[..n]);
    if !loaded.eq_ignore_ascii_case(&dll) {
        eprintln!("{NOT_OURS}");
        return;
    }
    assert!(begun.elapsed() < Duration::from_secs(5), "DllMain blocked");
    std::thread::sleep(Duration::from_millis(
        u64::from(dsound::activation::ACTIVATION_DELAY_MS) + 1000,
    ));
    assert!(find().is_none(), "shown before the game has a window");
    let (class, title) = (wide("STATIC".as_ref()), wide("game".as_ref()));
    // SAFETY: a system class; every pointer is valid or null where null is allowed.
    let game = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            0,
            0,
            100,
            100,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null(),
        )
    };
    if game.is_null() {
        assert!(std::env::var_os("CI").is_none(), "no window station");
        eprintln!("{NO_WINDOWS}");
        return;
    }
    let shown = loop {
        if let Some(w) = find() {
            break w;
        }
        assert!(begun.elapsed() < Duration::from_secs(30), "no warning box");
        pump(Duration::from_millis(50));
    };
    // SAFETY: a window of this process; the message carries no pointers.
    unsafe { PostMessageW(shown, WM_CLOSE, 0, 0) };
    pump(Duration::from_secs(2));
    assert!(find().is_none(), "shown again");
    println!("{SHOWN}");
}

#[test]
fn a_missing_patch_dll_is_shown_to_the_player_once() {
    let Some(dll) = built_proxy() else {
        assert!(std::env::var_os("CI").is_none(), "no built dsound.dll");
        eprintln!("skipped: no built dsound.dll found near the test binary");
        return;
    };
    let dir = std::env::temp_dir().join(format!("bo3p-proxy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let copy = dir.join("dsound.dll");
    std::fs::copy(dll, &copy).unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_without_the_patch_dll", "--nocapture"])
        .env(PROXY_COPY, &copy)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    print!("{text}");
    let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    let files = left.len();
    let _ = std::fs::remove_dir_all(&dir);
    if text.contains(NOT_OURS) {
        assert!(std::env::var_os("CI").is_none(), "{text}");
        eprintln!("skipped: the warning box was NOT tested, the system's dsound.dll was loaded");
        return;
    }
    assert!(out.status.success(), "{text}");
    assert_eq!(files, 1, "the loader wrote a file");
    if !text.contains(SHOWN) {
        assert!(text.contains(NO_WINDOWS), "{text}");
        eprintln!("skipped: the warning box was NOT tested");
    }
}

#[test]
fn the_built_dll_exports_every_forwarder() {
    let Some(dll) = built_proxy() else {
        assert!(
            std::env::var_os("CI").is_none(),
            "no built dsound.dll near {:?}",
            std::env::current_exe()
        );
        eprintln!("skipped: no built dsound.dll found near the test binary");
        return;
    };
    let wide: Vec<u16> = dll.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: NUL-terminated path; DONT_RESOLVE_DLL_REFERENCES runs no code of the proxy.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            core::ptr::null_mut(),
            DONT_RESOLVE_DLL_REFERENCES,
        )
    };
    assert!(!module.is_null(), "could not map the built dsound.dll");
    for (ordinal, name) in contracts::exports::DSOUND_EXPORTS {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: `module` is a mapped image; `c` is NUL-terminated.
        let proc = unsafe { GetProcAddress(module, c.as_ptr().cast()) };
        assert!(proc.is_some(), "{name} is not exported by dsound.dll");
        let by_ordinal = usize::from(ordinal) as *const u8;
        // SAFETY: `module` is a mapped image; an ordinal is never dereferenced.
        let at_ordinal = unsafe { GetProcAddress(module, by_ordinal) };
        assert_eq!(
            at_ordinal.map(|f| f as usize),
            proc.map(|f| f as usize),
            "ordinal {ordinal} is not {name}"
        );
    }
    // SAFETY: `module` is a mapped image; the name is NUL-terminated.
    let dll_main = unsafe { GetProcAddress(module, c"DllMain".as_ptr().cast()) };
    assert!(dll_main.is_none(), "DllMain is exported");
    // SAFETY: the handle LoadLibraryExW returned; nothing of the module is in use.
    unsafe { FreeLibrary(module) };
}

unsafe extern "system" fn count_device(
    _guid: *mut c_void,
    _description: *const u16,
    _module: *const u16,
    context: *mut c_void,
) -> BOOL {
    // SAFETY: `context` is the `&mut u32` the test passed and outlives the enumeration call.
    unsafe { *context.cast::<u32>() += 1 };
    TRUE
}

#[test]
fn direct_sound_enumerate_w_forwards_to_the_system_dll() {
    const DS_OK: i32 = 0;
    let mut devices = 0u32;
    let callback: unsafe extern "system" fn(
        *mut c_void,
        *const u16,
        *const u16,
        *mut c_void,
    ) -> BOOL = count_device;
    // SAFETY: the forwarder passes a valid callback and context unchanged to the system export.
    let hr = unsafe {
        dsound::forwarders::DirectSoundEnumerateW(
            callback as *mut c_void,
            (&raw mut devices).cast(),
        )
    };
    assert_eq!(
        hr, DS_OK,
        "DirectSoundEnumerateW returned {hr:#010X} ({devices} device(s))"
    );
}
