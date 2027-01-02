// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use crate::test_child::{LIMIT, TestChild};
use game_data::addr;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Diagnostics::Debug::{
    EXCEPTION_POINTERS, RaiseException, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};
use windows_sys::Win32::System::Memory::{
    MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READONLY, VirtualAlloc,
};
use windows_sys::Win32::System::Threading::{
    CreateThread, INFINITE, TerminateProcess, WaitForSingleObject,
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
        let m = LoadLibraryA(c"msvcrt.dll".as_ptr().cast());
        let f = GetProcAddress(m, c"_CxxThrowException".as_ptr().cast()).expect("msvcrt throw");
        let f: Throw = core::mem::transmute(f);
        f((&raw mut object).cast(), THROW_INFO.as_ptr().cast())
    }
}

extern "system" fn throwing_gate() -> usize {
    // SAFETY: `bo3p_test_try` is above this call and catches the exception.
    unsafe { cxx_throw() };
    0
}

crate::hooks::tail_jump_detour! {
    fn detour_that_throws() => throwing_gate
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
    crate::mem::raise_access_violation()
}

unsafe extern "system" fn cxx_thread(_: *mut c_void) -> u32 {
    // SAFETY: nothing catches the exception, so `previous_filter` ends the process.
    unsafe { cxx_throw() };
    0
}

unsafe extern "system" fn dotnet_thread(_: *mut c_void) -> u32 {
    // SAFETY: nothing catches the exception, so `previous_filter` ends the process.
    unsafe { dotnet_throw() };
    0
}

unsafe extern "system" fn raised_fault_thread(_: *mut c_void) -> u32 {
    // SAFETY: no arguments are passed.
    unsafe { RaiseException(AV, 0, 0, core::ptr::null()) };
    0
}

unsafe extern "system" fn breakpoint_thread(_: *mut c_void) -> u32 {
    // SAFETY: nothing resumes the breakpoint, so `previous_filter` ends the process.
    unsafe { core::arch::asm!("int3") };
    0
}

/// Runs `body` on a thread without Rust's own catch-all, and waits for it to end.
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
    // SAFETY: 0, or the export, which has this signature.
    let lock = unsafe { fn_at::<Lock>(proc_address(c"ntdll.dll", c"LdrLockLoaderLock")) };
    let mut cookie = 0usize;
    // SAFETY: the disposition may be null and `cookie` is valid.
    let status = unsafe { lock.expect("LdrLockLoaderLock")(0, core::ptr::null_mut(), &mut cookie) };
    assert_eq!(status, 0);
}

const ENDED_BY_PREVIOUS: u32 = 77;

unsafe extern "system" fn previous_filter(_: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: the pseudo-handle of our own process is always valid.
    unsafe { TerminateProcess(GetCurrentProcess(), ENDED_BY_PREVIOUS) };
    0
}

fn set_being_debugged() {
    // SAFETY: the PEB is at gs:[0x60] and its third byte is `BeingDebugged`.
    unsafe {
        core::arch::asm!("mov {p}, gs:[0x60]", "mov byte ptr [{p} + 2], 1", p = out(reg) _);
    }
}

/// Writes `code` at the address `rva` has in a stand-in game, which the first call reserves.
fn plant(rva: game_data::addr::Rva, code: &[u8]) {
    let game = GAME.get_or_init(|| {
        let image = usize::try_from(addr::RETURN_CHECK_BOUND).unwrap();
        // SAFETY: reserves fresh address space.
        let base =
            unsafe { VirtualAlloc(core::ptr::null(), image, MEM_RESERVE, PAGE_EXECUTE_READ) };
        assert!(!base.is_null(), "VirtualAlloc");
        game_data::Game {
            base: base as usize,
            build: None,
        }
    });
    let at = game.addr(rva) as *mut c_void;
    // SAFETY: commits part of the range reserved above, then fills only that part.
    unsafe {
        assert!(!VirtualAlloc(at, code.len(), MEM_COMMIT, PAGE_EXECUTE_READWRITE).is_null());
        core::ptr::copy_nonoverlapping(code.as_ptr(), at.cast(), code.len());
    }
}

fn planted(rva: game_data::addr::Rva) -> usize {
    GAME.get().unwrap().addr(rva)
}

const READ_NULL_RCX: [u8; 5] = [0x48, 0x8B, 0x41, 0x00, 0x90];
const RET: u8 = 0xC3;

/// Passes the stack pointer it was entered with as the fourth argument.
fn jump_to(f: extern "system" fn(u64, u64, u64, *const u64) -> !) -> Vec<u8> {
    let target = (f as usize).to_le_bytes();
    [&[0x49, 0x89, 0xE1, 0x48, 0xB8][..], &target, &[0xFF, 0xE0]].concat()
}

fn recover_planted_faults() {
    use addr::{SCRVM_ERROR, ZBARRIER_ATTACH_WEAPON_CRASH, ZBARRIER_ATTACH_WEAPON_CRASH_RESUME};
    const RETURN_RAX_PLUS_42: [u8; 5] = [0x48, 0x83, 0xC0, 42, RET];
    const RETURN_SAVED_RBX: [u8; 6] = [0x48, 0x8B, 0x44, 0x24, 0x08, RET];
    const RBX: u64 = 119;
    let call = |rva| {
        let got: u64;
        // SAFETY: planted code that uses only `rax` and the caller's home space.
        unsafe {
            core::arch::asm!(
                "push rbx", "mov ebx, {rbx}", "sub rsp, 40", "xor ecx, ecx", "call r10",
                "add rsp, 40", "pop rbx",
                rbx = const RBX, in("r10") planted(rva), lateout("rax") got, clobber_abi("system"),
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

/// Faults with a 16-aligned stack pointer, as inside a game function, and a cleared slot below it.
fn fault_in_a_runtime_error_row() {
    plant(addr::CLIENTFIELD_CSC_CRASH_1, &READ_NULL_RCX);
    // SAFETY: the planted fault, the case under test; it never resumes here.
    unsafe {
        core::arch::asm!(
            "sub rsp, 40", "mov qword ptr [rsp - 16], 0", "xor ecx, ecx", "mov edx, 7",
            "mov r8d, 7", "call r10", "ud2",
            in("r10") planted(addr::CLIENTFIELD_CSC_CRASH_1), options(noreturn),
        );
    }
}

extern "system" fn runtime_error_entered(rcx: u64, rdx: u64, r8: u64, rsp: *const u64) -> ! {
    assert_eq!((rcx, rdx, r8), (1, CLIENTFIELD_MSG.as_ptr() as u64, 0));
    assert_eq!(rsp as usize % 16, 8, "function entry alignment");
    // SAFETY: the live stack pointer this code was entered with.
    let returns_to = unsafe { *rsp };
    assert_eq!(returns_to, runtime_error_returned as *const () as u64);
    std::process::exit(ENTERED);
}

extern "system" fn script_error_resumed(_: u64, _: u64, _: u64, _: *const u64) -> ! {
    std::process::exit(STILL_RUNNING);
}

/// The page above the stack pointer is read-only, and the one below still takes the system's frame.
fn fault_with_a_read_only_home_slot() {
    const PAGE: usize = 0x1000;
    let resumed = jump_to(script_error_resumed);
    plant(addr::SCRVM_ERROR, &[&READ_NULL_RCX[..], &resumed].concat());
    let mut stack = [0u8; 4 * PAGE];
    let top = (stack.as_mut_ptr() as usize + PAGE).next_multiple_of(PAGE);
    // SAFETY: a whole page inside `stack`, which nothing uses again.
    let old = unsafe { crate::mem::protect(top as *const c_void, PAGE, PAGE_READONLY) };
    assert!(old.is_some(), "VirtualProtect");
    // SAFETY: the planted fault, the case under test; it never resumes here.
    unsafe {
        core::arch::asm!(
            "mov rsp, {top}", "xor ecx, ecx", "call r10", "ud2",
            top = in(reg) top, in("r10") planted(addr::SCRVM_ERROR), options(noreturn),
        );
    }
}

/// `None` leaves the system's own call in place.
fn stand_in_for_suspend(case: &str) -> Option<usize> {
    extern "system" fn refuse(_: HANDLE) -> i32 {
        windows_sys::Win32::Foundation::STATUS_ACCESS_DENIED
    }
    extern "system" fn come_back(_: HANDLE) -> i32 {
        0
    }
    match case {
        "suspend-missing" => Some(0),
        "suspend-refused" => Some(refuse as *const () as usize),
        "suspend-resumed" => Some(come_back as *const () as usize),
        _ => None,
    }
}

fn null_read() {
    // SAFETY: a null read, the fault under test; it never resumes.
    unsafe { core::arch::asm!("mov {r}, [{r}]", r = inout(reg) 0u64 => _) };
}

/// Ends this process after 4 seconds, whatever locks are held by then.
fn end_without_any_lock() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        // SAFETY: the pseudo-handle of our own process is always valid.
        unsafe { TerminateProcess(GetCurrentProcess(), STILL_RUNNING as u32) };
    });
}

#[test]
fn child() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    assert!(crate::paths::create_data_dir());
    // SAFETY: a filter of the right signature that lives as long as the process.
    unsafe { SetUnhandledExceptionFilter(Some(previous_filter)) };
    if let Some(nt_suspend_process) = stand_in_for_suspend(&case) {
        let _ = EXC.crash_fns.set(CrashFns {
            nt_suspend_process,
            lock_loader: 0,
            unlock_loader: 0,
        });
    }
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
        "caught-behind-a-detour" => assert!(caught(detour_that_throws)),
        "caught-other" => {
            caught(divide_by_zero);
        }
        "deliberate-fault" => {
            caught(deliberate_fault);
        }
        "fatal-behind-stuck-fatal" => {
            EXC.dump_owner
                .store(super::super::owner_word(2, true), Ordering::SeqCst);
            std::thread::spawn(|| {
                std::thread::sleep(STILL_RUNNING_AFTER);
                std::process::exit(STILL_RUNNING);
            });
            std::fs::write(crate::paths::data_dir().join(FAULTING), []).unwrap();
            null_read();
        }
        "fatal-behind-non-fatal" => {
            EXC.dump_owner
                .store(super::super::owner_word(2, false), Ordering::SeqCst);
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_millis(100));
                EXC.dump_owner.store(0, Ordering::SeqCst);
            });
            null_read();
        }
        "loader-lock-held" => {
            end_without_any_lock();
            let (held, wait) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                hold_loader_lock();
                held.send(()).unwrap();
                std::thread::sleep(LIMIT);
            });
            wait.recv().unwrap();
            crate::mem::raise_access_violation()
        }
        "heap-lock-held" => {
            use windows_sys::Win32::System::Memory::{GetProcessHeap, HeapLock};
            static HELD: core::sync::atomic::AtomicBool =
                core::sync::atomic::AtomicBool::new(false);
            let log = crate::paths::data_dir().join(contracts::files::CRASH_LOG);
            assert!(!log.exists(), "the file is there before any crash");
            end_without_any_lock();
            std::thread::spawn(|| {
                // SAFETY: this process's own heap; the lock is held until the process ends.
                assert_ne!(unsafe { HeapLock(GetProcessHeap()) }, 0);
                HELD.store(true, Ordering::Release);
                std::thread::sleep(LIMIT);
            });
            while !HELD.load(Ordering::Acquire) {
                core::hint::spin_loop();
            }
            null_read();
        }
        "recovered-faults" => recover_planted_faults(),
        "runtime-error-returns" => {
            plant(addr::SCRVM_RUNTIME_ERROR, &[RET]);
            fault_in_a_runtime_error_row();
        }
        "runtime-error-entry" => {
            plant(addr::SCRVM_RUNTIME_ERROR, &jump_to(runtime_error_entered));
            fault_in_a_runtime_error_row();
        }
        "refused-script-store" => fault_with_a_read_only_home_slot(),
        "suspend-missing" | "suspend-refused" | "suspend-resumed" => {
            caught(deliberate_fault);
            std::process::exit(STILL_RUNNING);
        }
        "last-events" => {
            logging::install(crate::log_target());
            logging::detail_event(crate::journal::LOBBY, format_args!("a test event"));
            let mut out = crash_out().unwrap();
            super::super::render_script_fatal(&mut out, &header(), 1, 0, b"test");
            caught(deliberate_fault);
        }
        "script-error" => {
            let log = crate::paths::data_dir().join(contracts::files::CRASH_LOG);
            std::fs::create_dir(&log).unwrap();
            assert!(!record_script_fatal(1, 0, b"lost"), "nothing was written");
            std::fs::remove_dir(&log).unwrap();
            assert!(record_script_fatal(1, 0, b"kept"));
        }
        "own-panic" => {
            crate::panic::install_hook();
            panic!("{OWN_PANIC}");
        }
        "uncaught-cxx" => on_bare_thread(cxx_thread),
        "uncaught-dotnet" => on_bare_thread(dotnet_thread),
        "uncaught-raised-fault" => on_bare_thread(raised_fault_thread),
        "uncaught-breakpoint" => on_bare_thread(breakpoint_thread),
        other => panic!("unknown case {other}"),
    }
}

const AV: u32 = super::super::crash::EXCEPTION_ACCESS_VIOLATION;
const FAULTING: &str = "faulting";
const OWN_PANIC: &str = "a panic of the patch's own";
const STILL_RUNNING: i32 = 78;
const ENTERED: i32 = 79;
const STILL_RUNNING_AFTER: Duration = Duration::from_secs(12);

fn start(case: &str) -> TestChild {
    TestChild::start_in_own_folder(CHILD, CASE, case)
}

fn finish(case: &str) -> (Option<i32>, String) {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = crate::state::locked(&ONE);
    let mut entry_seen: Option<Instant> = None;
    start(case).until(|run| {
        let ended = run.try_wait();
        let log = run.read(contracts::files::CRASH_LOG);
        if let Some(status) = ended {
            return Some((status.code(), log));
        }
        if entry_seen.is_none() && log.contains("\nException: ") {
            entry_seen = Some(Instant::now());
        }
        entry_seen
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
            .then_some((None, log))
    })
}

/// Runs `case` and returns its log, which holds one entry, for `code`.
fn one_entry(case: &str, exit: Option<i32>, code: u32) -> String {
    let (ended, log) = finish(case);
    assert_eq!(ended, exit, "{case}: {log}");
    assert_eq!(log.matches("\nException: ").count(), 1, "{case}: {log}");
    assert!(
        log.contains(&format!("\nException: {code:08X}")),
        "{case}: {log}"
    );
    log
}

#[test]
fn a_fatal_fault_behind_a_stuck_fatal_writer_still_freezes_the_process() {
    let mut run = start("fatal-behind-stuck-fatal");
    run.until(|r| r.data_file(FAULTING).exists().then_some(()));
    std::thread::sleep(STILL_RUNNING_AFTER + Duration::from_secs(4));
    let status = run.try_wait();
    assert!(status.is_none(), "not suspended: {status:?}");
}

#[test]
fn a_script_error_is_called_recorded_only_when_it_was() {
    let (exit, log) = finish("script-error");
    assert_eq!(exit, Some(0), "{log}");
    assert!(
        log.contains("\nScript message: kept") && !log.contains("lost"),
        "{log}"
    );
    let read_only = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let mut out = HandleOut {
        file: std::os::windows::io::AsRawHandle::as_raw_handle(&read_only),
        failed: false,
    };
    out.write(b"");
    assert!(!out.failed);
    out.write(b"x");
    assert!(out.failed);
}

#[test]
fn a_panic_of_the_patch_reaches_the_crash_log() {
    let (exit, log) = finish("own-panic");
    assert!(exit.is_some_and(|code| code != 0), "{exit:?}: {log}");
    let panics: Vec<_> = log.lines().filter(|l| l.starts_with("panic: ")).collect();
    let [line] = panics[..] else {
        panic!("not one panic: {log}");
    };
    let (place, said) = line.split_once(".rs:").unwrap();
    assert!(place.ends_with("throw_tests"), "{line}");
    let (number, said) = said.split_once(": ").unwrap();
    assert!(number.parse::<u32>().is_ok_and(|n| n != 0), "{line}");
    assert_eq!(said.trim_end(), OWN_PANIC);
    assert!(!log.contains("Exception: "), "{log}");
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
fn a_runtime_error_that_returns_is_a_fatal_crash_in_our_own_code() {
    let log = one_entry("runtime-error-returns", None, AV);
    assert!(log.contains("\nModule: child.exe+0x"), "{log}");
}

#[test]
fn a_runtime_error_is_entered_like_a_call() {
    let case = "runtime-error-entry";
    assert_eq!(finish(case), (Some(ENTERED), String::new()), "{case}");
}

#[test]
fn a_script_error_whose_entry_store_is_refused_is_fatal() {
    one_entry("refused-script-store", None, AV);
}

#[test]
fn a_crashed_game_that_cannot_be_suspended_is_ended() {
    for case in ["suspend-missing", "suspend-refused"] {
        one_entry(case, Some(0), AV);
    }
}

#[test]
fn a_crashed_game_that_was_suspended_and_resumed_from_outside_goes_on() {
    one_entry("suspend-resumed", Some(STILL_RUNNING), AV);
}

#[test]
fn crash_and_script_entries_show_the_last_events() {
    let case = "last-events";
    let (exit, log) = finish(case);
    assert_eq!(exit, None, "{case}: {log}");
    let entries: Vec<&str> = log.split_terminator("\r\n\r\n").collect();
    assert_eq!(entries.len(), 2, "{log}");
    for entry in entries {
        let (_, events) = entry.split_once("\r\njust before:\r\n").expect(&log);
        let line = events.lines().next().unwrap();
        assert!(
            line.starts_with("  ") && line.contains(crate::journal::LOBBY),
            "{log}"
        );
        assert!(line.ends_with("a test event"), "{log}");
    }
}

#[test]
fn a_dll_of_windows_is_known_by_the_windows_folder_that_was_recorded() {
    // SAFETY: a NUL-terminated name; ntdll is always loaded.
    let ntdll = unsafe { GetModuleHandleA(c"ntdll.dll".as_ptr().cast()) };
    let mut path = ModuleName::default();
    assert!(module_file_name(ntdll, &mut path));
    let folder = capture_known_modules().windows_dir;
    assert_ne!(folder.len, 0);
    assert!(super::super::crash::is_windows_module(
        path.as_bytes(),
        folder.as_bytes()
    ));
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
fn a_throw_below_a_jumping_detour_reaches_the_handler_above_it() {
    let case = "caught-behind-a-detour";
    assert_eq!(finish(case), (Some(0), String::new()), "{case}");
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
        ("uncaught-raised-fault", AV),
        ("uncaught-breakpoint", 0x8000_0003),
    ] {
        one_entry(case, Some(ENDED_BY_PREVIOUS as i32), code);
    }
}

#[test]
fn another_non_continuable_exception_at_the_dispatcher_stays_fatal() {
    one_entry("caught-other-debugged", None, INTEGER_DIVIDE_BY_ZERO);
}

#[test]
fn a_fatal_fault_behind_a_non_fatal_entry_still_writes_its_own_and_freezes() {
    one_entry("fatal-behind-non-fatal", None, AV);
}

#[test]
fn a_deliberate_fault_is_fatal_even_inside_a_catch_all() {
    one_entry("deliberate-fault", None, AV);
}

#[test]
fn a_fault_while_another_thread_holds_the_loader_lock_is_logged_and_freezes() {
    let log = one_entry("loader-lock-held", None, AV);
    assert!(log.contains("\nModule: child.exe+0x"), "{log}");
    let unchecked = contracts::crashlog::CULPRIT_UNCHECKED;
    assert!(
        log.contains(&format!("\nLikely culprit: {unchecked}")),
        "{log}"
    );
}

#[test]
fn a_fault_while_another_thread_holds_the_heap_creates_the_log_and_freezes() {
    one_entry("heap-lock-held", None, AV);
}
