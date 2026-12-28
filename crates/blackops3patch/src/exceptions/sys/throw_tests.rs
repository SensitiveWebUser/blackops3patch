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

unsafe extern "system" fn raised_fault_thread(_: *mut c_void) -> u32 {
    let code = super::super::crash::EXCEPTION_ACCESS_VIOLATION;
    // SAFETY: no arguments are passed.
    unsafe { RaiseException(code, 0, 0, core::ptr::null()) };
    0
}

unsafe extern "system" fn breakpoint_thread(_: *mut c_void) -> u32 {
    // SAFETY: a breakpoint with nothing to resume it, which is the case under test.
    unsafe { core::arch::asm!("int3") };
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

fn hold_loader_lock() {
    type Lock = unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32;
    let f = proc_address(c"ntdll.dll", c"LdrLockLoaderLock");
    assert_ne!(f, 0);
    let mut cookie = 0usize;
    // SAFETY: the export has this signature; the disposition may be null and `cookie` is valid.
    let status =
        unsafe { core::mem::transmute::<usize, Lock>(f)(0, core::ptr::null_mut(), &mut cookie) };
    assert_eq!(status, 0);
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

/// Plants code at the addresses of a game that is not there, so its faults are real ones.
fn recover_planted_faults() {
    use game_data::addr::{
        SCRVM_ERROR, ZBARRIER_ATTACH_WEAPON_CRASH, ZBARRIER_ATTACH_WEAPON_CRASH_RESUME,
    };
    use windows_sys::Win32::System::Memory::{MEM_RESERVE, VirtualAlloc};
    const READ_NULL_RCX: [u8; 5] = [0x48, 0x8B, 0x41, 0x00, 0x90];
    const RETURN_RAX_PLUS_42: [u8; 5] = [0x48, 0x83, 0xC0, 42, 0xC3];
    const RETURN_SAVED_RBX: [u8; 6] = [0x48, 0x8B, 0x44, 0x24, 0x08, 0xC3];
    const RBX: u64 = 119;
    let image = usize::try_from(game_data::addr::RETURN_CHECK_BOUND).unwrap();
    // SAFETY: reserves fresh address space.
    let base = unsafe { VirtualAlloc(core::ptr::null(), image, MEM_RESERVE, PAGE_EXECUTE_READ) };
    assert!(!base.is_null(), "VirtualAlloc");
    let game = GAME.get_or_init(|| game_data::Game {
        base: base as usize,
        build: None,
    });
    let plant = |rva, code: &[u8]| {
        let at = game.addr(rva) as *mut c_void;
        // SAFETY: commits part of the range reserved above, then fills only that part.
        unsafe {
            assert!(!VirtualAlloc(at, code.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
            core::ptr::copy_nonoverlapping(code.as_ptr(), at.cast(), code.len());
        }
    };
    let call = |rva| {
        let got: u64;
        // SAFETY: planted code that uses only `rax` and the caller's home space.
        unsafe {
            core::arch::asm!(
                "push rbx", "mov ebx, {rbx}", "sub rsp, 40", "xor ecx, ecx", "call r10",
                "add rsp, 40", "pop rbx",
                rbx = const RBX, in("r10") game.addr(rva), lateout("rax") got, clobber_abi("system"),
            );
        }
        got
    };
    plant(ZBARRIER_ATTACH_WEAPON_CRASH, &READ_NULL_RCX);
    plant(ZBARRIER_ATTACH_WEAPON_CRASH_RESUME, &RETURN_RAX_PLUS_42);
    assert_eq!(call(ZBARRIER_ATTACH_WEAPON_CRASH), 42);
    plant(
        SCRVM_ERROR,
        &[&READ_NULL_RCX[..], &RETURN_SAVED_RBX].concat(),
    );
    assert_eq!(call(SCRVM_ERROR), RBX);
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
            std::fs::write(crate::paths::data_dir().join(FAULTING), []).unwrap();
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
        "loader-lock-held" => {
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(4));
                // SAFETY: ends this process, without the loader's lock.
                unsafe { TerminateProcess(GetCurrentProcess(), STILL_RUNNING as u32) };
            });
            let (held, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                hold_loader_lock();
                held.send(()).unwrap();
                std::thread::sleep(LIMIT);
            });
            wait.recv().unwrap();
            crate::mem::raise_access_violation("throw test")
        }
        "heap-lock-held" => {
            use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapLock};
            static HELD: core::sync::atomic::AtomicBool =
                core::sync::atomic::AtomicBool::new(false);
            let log = crate::paths::data_dir().join(contracts::files::CRASH_LOG);
            assert!(!log.exists(), "the file is there before any crash");
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(4));
                // SAFETY: ends this process, without the heap's lock.
                unsafe { TerminateProcess(GetCurrentProcess(), STILL_RUNNING as u32) };
            });
            std::thread::spawn(|| {
                // SAFETY: this process's own heap; the lock is held until the process ends.
                assert_ne!(unsafe { HeapLock(GetProcessHeap()) }, 0);
                HELD.store(true, Ordering::Release);
                std::thread::sleep(LIMIT);
            });
            while !HELD.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
            // SAFETY: a null read, the fault under test; it never resumes.
            unsafe { core::arch::asm!("mov {r}, [{r}]", r = inout(reg) 0u64 => _) };
        }
        "recovered-faults" => recover_planted_faults(),
        "uncaught-cxx" => on_bare_thread(cxx_thread),
        "uncaught-dotnet" => on_bare_thread(dotnet_thread),
        "uncaught-raised-fault" => on_bare_thread(raised_fault_thread),
        "uncaught-breakpoint" => on_bare_thread(breakpoint_thread),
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

const FAULTING: &str = "faulting";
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
    let marker = contracts::files::data_dir(&run.dir).join(FAULTING);
    let begun = Instant::now();
    while !marker.exists() {
        assert!(begun.elapsed() < LIMIT, "the child never faulted");
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(STILL_RUNNING_AFTER + Duration::from_secs(4));
    let status = run.child.try_wait().unwrap();
    assert!(status.is_none(), "not suspended: {status:?}");
}

#[test]
fn every_edit_reaches_its_own_register() {
    let regs = |c: &CONTEXT| [c.Rax, c.Rcx, c.Rdx, c.Rsi, c.R8, c.Rip, c.Rsp];
    // SAFETY: CONTEXT is plain data; all-zero is a valid value.
    let mut ctx: CONTEXT = unsafe { core::mem::zeroed() };
    let edits = Edits {
        rax: Some(1),
        rcx: Some(2),
        rdx: Some(3),
        rsi: Some(4),
        r8: Some(5),
        rip: Some(6),
        rsp: Some(7),
        push: Some(8),
    };
    apply(&mut ctx, edits);
    assert_eq!(regs(&ctx), [1, 2, 3, 4, 5, 6, 7]);
    apply(&mut ctx, Edits::default());
    assert_eq!(regs(&ctx), [1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn known_faults_resume_where_the_table_says() {
    let case = "recovered-faults";
    assert_eq!(finish(case), (Some(0), String::new()), "{case}");
}

#[test]
fn a_cut_module_path_gives_no_name() {
    let name = |path: &str, room: usize| {
        let mut wide: Vec<u16> = path.encode_utf16().collect();
        let n = wide.len();
        wide.resize(n + room, 0);
        let mut out = ModuleName {
            len: 1,
            ..Default::default()
        };
        let whole = whole_path(&wide, n, &mut out);
        assert_eq!(whole, out.len != 0, "{path}");
        whole.then(|| String::from_utf8(out.as_bytes().to_vec()).unwrap())
    };
    let ascii = format!("C:\\{}\\x.dll", "d".repeat(200));
    assert_eq!(name(&ascii, 1), Some(ascii.clone()));
    assert_eq!(name(&ascii, 0), None, "cut by the system");
    let wide = format!("C:\\{}\\x.dll", "\u{6E38}".repeat(90));
    assert_eq!(name(&wide, 1), None, "cut by the buffer");
    assert_eq!(name("", 1), None);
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
        (
            "uncaught-raised-fault",
            super::super::crash::EXCEPTION_ACCESS_VIOLATION,
        ),
        ("uncaught-breakpoint", 0x8000_0003),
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

#[test]
fn a_fault_while_another_thread_holds_the_loader_lock_is_logged_and_freezes() {
    let case = "loader-lock-held";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    assert_one_entry(case, &log, super::super::crash::EXCEPTION_ACCESS_VIOLATION);
    assert!(log.contains("\nModule: child.exe+0x"), "{log}");
    assert!(log.contains("\nLikely culprit: "), "{log}");
}

#[test]
fn a_fault_while_another_thread_holds_the_heap_creates_the_log_and_freezes() {
    let case = "heap-lock-held";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    assert_one_entry(case, &log, super::super::crash::EXCEPTION_ACCESS_VIOLATION);
}
