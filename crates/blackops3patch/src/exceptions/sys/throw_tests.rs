// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, RaiseException, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::Threading::{
    CreateThread, GetCurrentProcess, INFINITE, TerminateProcess, WaitForSingleObject,
};

const CASE: &str = "BO3P_THROW_CASE";
const CHILD: &str = "exceptions::sys::throw_tests::child";
const INTEGER_DIVIDE_BY_ZERO: u32 = 0xC000_0094;

core::arch::global_asm!(
    ".globl bo3p_test_try",
    ".seh_proc bo3p_test_try",
    "bo3p_test_try:",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    "20:",
    "call rcx",
    "nop",
    "21:",
    "xor eax, eax",
    "jmp 23f",
    "22:",
    "mov eax, 1",
    "23:",
    "add rsp, 40",
    "ret",
    ".seh_handler __C_specific_handler, @except",
    ".seh_handlerdata",
    ".long 1",
    ".long 20b@IMGREL",
    ".long 21b@IMGREL",
    ".long 1",
    ".long 22b@IMGREL",
    ".text",
    ".seh_endproc",
);

unsafe extern "system" {
    fn bo3p_test_try(f: unsafe extern "system" fn()) -> i32;
}

unsafe extern "system" fn cxx_throw() {
    type Throw = unsafe extern "system" fn(*mut c_void, *const c_void) -> !;
    static THROW_INFO: [u32; 8] = [0; 8];
    let mut object = 0u64;
    // SAFETY: NUL-terminated names, and the export has this signature.
    unsafe {
        let m =
            windows_sys::Win32::System::LibraryLoader::LoadLibraryA(c"msvcrt.dll".as_ptr().cast());
        let f = GetProcAddress(m, c"_CxxThrowException".as_ptr().cast()).expect("msvcrt throw");
        let f: Throw = core::mem::transmute(f);
        f((&raw mut object).cast(), THROW_INFO.as_ptr().cast())
    }
}

unsafe extern "system" fn dotnet_throw() {
    // SAFETY: no arguments are passed.
    unsafe {
        RaiseException(
            0xE043_4352,
            super::super::EXCEPTION_NONCONTINUABLE,
            0,
            core::ptr::null(),
        )
    };
}

unsafe extern "system" fn divide_by_zero() {
    let flags = super::super::EXCEPTION_NONCONTINUABLE;
    // SAFETY: no arguments are passed.
    unsafe { RaiseException(INTEGER_DIVIDE_BY_ZERO, flags, 0, core::ptr::null()) };
}

unsafe extern "system" fn deliberate_fault() {
    crate::mem::raise_access_violation("throw test")
}

unsafe extern "system" fn cxx_thread(_: *mut c_void) -> u32 {
    // SAFETY: raises with no frame to catch it, which is the case under test.
    unsafe { cxx_throw() };
    0
}

unsafe extern "system" fn dotnet_thread(_: *mut c_void) -> u32 {
    // SAFETY: raises with no frame to catch it, which is the case under test.
    unsafe { dotnet_throw() };
    0
}

/// Runs `body` on a bare thread: Rust's own threads catch every exception that reaches their base.
fn on_bare_thread(body: unsafe extern "system" fn(*mut c_void) -> u32) {
    let (attributes, argument, id) = (core::ptr::null(), core::ptr::null(), core::ptr::null_mut());
    // SAFETY: `body` has the thread signature and ignores its argument.
    let thread = unsafe { CreateThread(attributes, 0, Some(body), argument, 0, id) };
    assert!(!thread.is_null(), "CreateThread");
    // SAFETY: the handle was just opened and is never closed.
    unsafe { WaitForSingleObject(thread, INFINITE) };
}

const ENDED_BY_PREVIOUS: u32 = 77;

unsafe extern "system" fn previous_filter(_: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: ends this process.
    unsafe { TerminateProcess(GetCurrentProcess(), ENDED_BY_PREVIOUS) };
    0
}

fn set_being_debugged() {
    // SAFETY: the PEB is at gs:[0x60] and its third byte is `BeingDebugged`.
    unsafe {
        core::arch::asm!("mov {p}, gs:[0x60]", "mov byte ptr [{p} + 2], 1", p = out(reg) _);
    }
}

#[test]
fn child() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    assert!(crate::paths::create_data_dir());
    // SAFETY: a filter of the right signature that lives as long as the process.
    unsafe { SetUnhandledExceptionFilter(Some(previous_filter)) };
    assert!(install_hook(), "exception hook");
    let case = case.strip_suffix("-debugged").map_or(case.as_str(), |c| {
        set_being_debugged();
        c
    });
    // SAFETY: each body only raises, and `bo3p_test_try` is a well-formed SEH frame.
    let caught = |f| unsafe { bo3p_test_try(f) } == 1;
    match case {
        "caught-cxx" => assert!(caught(cxx_throw) && caught(cxx_throw)),
        "caught-dotnet" => assert!(caught(dotnet_throw)),
        "caught-other" => {
            caught(divide_by_zero);
        }
        "deliberate-fault" => {
            caught(deliberate_fault);
        }
        "fatal-behind-stuck-fatal" => {
            const OTHER_TID: u64 = 2;
            const FATAL: u64 = 1 << 32;
            EXC.dump_owner.store(OTHER_TID | FATAL, Ordering::SeqCst);
            std::thread::spawn(|| {
                std::thread::sleep(STILL_RUNNING_AFTER);
                std::process::exit(STILL_RUNNING);
            });
            // SAFETY: a null read, the fault under test; it never resumes.
            unsafe { core::arch::asm!("mov {r}, [{r}]", r = inout(reg) 0u64 => _) };
        }
        "fatal-behind-non-fatal" => {
            const OTHER_TID: u64 = 2;
            EXC.dump_owner.store(OTHER_TID, Ordering::SeqCst);
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                EXC.dump_owner.store(0, Ordering::SeqCst);
            });
            // SAFETY: a null read, the fault under test; it never resumes.
            unsafe { core::arch::asm!("mov {r}, [{r}]", r = inout(reg) 0u64 => _) };
        }
        "uncaught-cxx" => on_bare_thread(cxx_thread),
        "uncaught-dotnet" => on_bare_thread(dotnet_thread),
        other => panic!("unknown case {other}"),
    }
}

struct Run {
    child: Child,
    dir: PathBuf,
}

impl Run {
    fn log(&self) -> String {
        let log = contracts::files::data_dir(&self.dir).join(contracts::files::CRASH_LOG);
        std::fs::read_to_string(log).unwrap_or_default()
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn start(case: &str) -> Run {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.with_file_name(format!("throw-{}-{case}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let own: &Path = &dir.join("child.exe");
    std::fs::copy(&exe, own).unwrap();
    let child = Command::new(own)
        .args(["--exact", CHILD, "--nocapture"])
        .env(CASE, case)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    Run { child, dir }
}

const STILL_RUNNING: i32 = 78;
const STILL_RUNNING_AFTER: Duration = Duration::from_secs(12);

const LIMIT: Duration = Duration::from_secs(60);

fn finish(case: &str) -> (Option<i32>, String) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut run = start(case);
    let begun = Instant::now();
    let mut entry_seen: Option<Instant> = None;
    loop {
        if let Some(status) = run.child.try_wait().unwrap() {
            return (status.code(), run.log());
        }
        if entry_seen.is_none() && run.log().contains("\nException: ") {
            entry_seen = Some(Instant::now());
        }
        if entry_seen.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
            return (None, run.log());
        }
        assert!(begun.elapsed() < LIMIT, "{case}: neither ended nor logged");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn assert_one_entry(case: &str, log: &str, code: u32) {
    assert_eq!(log.matches("\nException: ").count(), 1, "{case}: {log}");
    assert!(
        log.contains(&format!("\nException: {code:08X}")),
        "{case}: {log}"
    );
}

#[test]
fn a_fatal_fault_behind_a_stuck_fatal_writer_still_freezes_the_process() {
    let mut run = start("fatal-behind-stuck-fatal");
    std::thread::sleep(STILL_RUNNING_AFTER + Duration::from_secs(4));
    let status = run.child.try_wait().unwrap();
    assert!(status.is_none(), "not suspended: {status:?}");
}

#[test]
fn a_caught_throw_is_left_to_its_handler() {
    for case in ["caught-cxx", "caught-dotnet"] {
        assert_eq!(finish(case), (Some(0), String::new()), "{case}");
    }
}

#[test]
fn a_caught_throw_that_reaches_the_dispatcher_is_left_to_its_handler() {
    for case in ["caught-cxx-debugged", "caught-dotnet-debugged"] {
        assert_eq!(finish(case), (Some(0), String::new()), "{case}");
    }
}

#[test]
fn an_uncaught_throw_is_logged_and_goes_on_to_the_previous_filter() {
    for (case, code) in [
        ("uncaught-cxx", 0xE06D_7363),
        ("uncaught-dotnet", 0xE043_4352),
    ] {
        let (exit, log) = finish(case);
        assert_eq!(exit, Some(ENDED_BY_PREVIOUS as i32), "{case}: {log}");
        assert_one_entry(case, &log, code);
    }
}

#[test]
fn another_non_continuable_exception_at_the_dispatcher_stays_fatal() {
    let case = "caught-other-debugged";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    assert_one_entry(case, &log, INTEGER_DIVIDE_BY_ZERO);
}

#[test]
fn a_fatal_fault_behind_a_non_fatal_entry_still_writes_its_own_and_freezes() {
    let case = "fatal-behind-non-fatal";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    assert_one_entry(case, &log, super::super::crash::EXCEPTION_ACCESS_VIOLATION);
}

#[test]
fn a_deliberate_fault_is_fatal_even_inside_a_catch_all() {
    let case = "deliberate-fault";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    assert_one_entry(case, &log, super::super::crash::EXCEPTION_ACCESS_VIOLATION);
}
