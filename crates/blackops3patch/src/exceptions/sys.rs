// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_void};
use core::sync::atomic::Ordering;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::os::windows::io::{FromRawHandle as _, IntoRawHandle as _, RawHandle};

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleA};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemWindowsDirectoryW, GetTickCount64};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, Sleep};

use super::dispatcher::{self, CodeMemory};
use super::{
    Claim, CrashEntry, CrashFns, CrashHeader, CrashLog, DebugRegs, Decision, Edits, Fault, Known,
    LineOut, ModuleName, ModuleTable, Regs, StackReader, Statics, ZwContinueFn,
};
use crate::hooks::fn_at;
use crate::paths::{module_at, proc_address};
use crate::protections::CountWhileLogging;
use crate::state::{EXC, GAME};

#[cfg(target_arch = "x86_64")]
const _: () = {
    assert!(core::mem::size_of::<CONTEXT>() == 0x4D0);
    assert!(core::mem::offset_of!(CONTEXT, Dr7) == 0x70);
    assert!(core::mem::offset_of!(CONTEXT, Rip) == 0xF8);
    assert!(core::mem::size_of::<EXCEPTION_RECORD>() == 0x98);
};

static CLIENTFIELD_MSG: &CStr = game_data::exceptions::CLIENTFIELD_DOES_NOT_EXIST;

fn statics() -> Statics {
    Statics {
        empty_string: super::empty_string_ptr(),
        clientfield_msg: CLIENTFIELD_MSG.as_ptr() as u64,
        runtime_error_return: runtime_error_returned as *const () as u64,
    }
}

/// The return address given to the game's script error function. Must fault, never return.
#[unsafe(naked)]
extern "C" fn runtime_error_returned() -> ! {
    core::arch::naked_asm!("xor eax, eax", "mov eax, dword ptr [rax]", "ud2")
}

fn frame(er: &EXCEPTION_RECORD, ctx: &CONTEXT) -> super::Frame {
    let span = |p: u64, len: usize| p..p.saturating_add(len as u64);
    super::Frame {
        rsp: ctx.Rsp,
        live: [
            span(
                core::ptr::from_ref(ctx) as u64,
                core::mem::size_of::<CONTEXT>(),
            ),
            span(
                core::ptr::from_ref(er) as u64,
                core::mem::size_of::<EXCEPTION_RECORD>(),
            ),
        ],
    }
}

struct LiveCode;

impl CodeMemory for LiveCode {
    fn read(&self, addr: u64, out: &mut [u8]) -> bool {
        use game_data::Memory as _;
        usize::try_from(addr).is_ok_and(|a| crate::mem::ProbedMemory.read(a, out).is_ok())
    }

    fn unprotect(&mut self, addr: u64, len: usize) -> Result<u32, u32> {
        // SAFETY: the dispatcher's slot or code in ntdll; a bad range fails instead of faulting.
        unsafe { crate::mem::protect(addr as *const c_void, len, PAGE_EXECUTE_READWRITE) }
            // SAFETY: no preconditions.
            .ok_or_else(|| unsafe { windows_sys::Win32::Foundation::GetLastError() })
    }

    fn reprotect(&mut self, addr: u64, len: usize, old: u32) {
        // SAFETY: the ntdll range `unprotect` just opened; a bad range fails instead of faulting.
        unsafe { crate::mem::protect(addr as *const c_void, len, old) };
    }

    fn write(&mut self, addr: u64, bytes: &[u8]) {
        // SAFETY: called only right after a successful `unprotect` of this mapped ntdll range.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), addr as *mut u8, bytes.len()) };
    }
}

/// Opens the folder only. The file appears with the first entry, see `create_crash_file`.
pub fn prepare_log() {
    use std::os::windows::fs::OpenOptionsExt as _;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_TRAVERSE,
    };
    if EXC.crash_log.get().is_some() {
        return;
    }
    let opened = std::fs::OpenOptions::new()
        .access_mode(FILE_TRAVERSE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(crate::paths::data_dir());
    match opened {
        Ok(f) => {
            let _ = EXC.crash_log.set(CrashLog {
                folder: f.into_raw_handle() as usize,
                name: contracts::files::CRASH_LOG.encode_utf16().collect(),
                file: core::sync::atomic::AtomicUsize::new(0),
            });
        }
        Err(e) => logging::event(
            crate::journal::NOTE,
            format_args!("crashes will not be recorded: the log folder cannot be opened ({e})"),
        ),
    }
}

/// Opens or creates the crash log. Returns its handle, or 0. Must not use the process heap.
fn create_crash_file(folder: usize, wide: &[u16]) -> usize {
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_NON_DIRECTORY_FILE, FILE_OPEN_IF, FILE_SYNCHRONOUS_IO_NONALERT, NtCreateFile,
    };
    use windows_sys::Win32::Foundation::{OBJ_CASE_INSENSITIVE, UNICODE_STRING};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_APPEND_DATA, FILE_ATTRIBUTE_NORMAL, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ, FILE_SHARE_WRITE, SYNCHRONIZE,
    };
    let Ok(bytes) = u16::try_from(core::mem::size_of_val(wide)) else {
        return 0;
    };
    let name = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_ptr().cast_mut(),
    };
    let at = OBJECT_ATTRIBUTES {
        Length: u32::try_from(core::mem::size_of::<OBJECT_ATTRIBUTES>()).unwrap_or(0),
        RootDirectory: folder as HANDLE,
        ObjectName: &name,
        Attributes: OBJ_CASE_INSENSITIVE,
        SecurityDescriptor: core::ptr::null(),
        SecurityQualityOfService: core::ptr::null(),
    };
    let mut file: HANDLE = core::ptr::null_mut();
    // SAFETY: IO_STATUS_BLOCK is plain data; all-zero is a valid value.
    let mut io = unsafe { core::mem::zeroed() };
    // SAFETY: every pointer is to a live local or static; `folder` is never closed.
    let status = unsafe {
        NtCreateFile(
            &mut file,
            FILE_APPEND_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            &at,
            &mut io,
            core::ptr::null(),
            FILE_ATTRIBUTE_NORMAL,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            FILE_OPEN_IF,
            FILE_NON_DIRECTORY_FILE | FILE_SYNCHRONOUS_IO_NONALERT,
            core::ptr::null(),
            0,
        )
    };
    if status >= 0 { file as usize } else { 0 }
}

struct HandleOut {
    file: RawHandle,
    failed: bool,
}

impl LineOut for HandleOut {
    fn write(&mut self, bytes: &[u8]) {
        // SAFETY: the handle from `create_crash_file` is never closed; ManuallyDrop keeps it open.
        let mut f = ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(self.file) });
        self.failed |= f.write_all(bytes).is_err();
    }
}

/// The crash log, opened on first use. Two threads may each open it: it must open for append.
fn crash_out() -> Option<HandleOut> {
    let log = EXC.crash_log.get()?;
    let mut file = log.file.load(Ordering::Acquire);
    if file == 0 {
        file = create_crash_file(log.folder, &log.name);
        log.file.store(file, Ordering::Release);
    }
    (file != 0).then_some(HandleOut {
        file: file as RawHandle,
        failed: false,
    })
}

struct LiveStack;

impl StackReader for LiveStack {
    fn read_u64(&self, addr: u64) -> Option<u64> {
        use game_data::MemoryExt as _;
        let a = usize::try_from(addr).ok()?;
        if crate::mem::is_bad_read_ptr(a) {
            return None;
        }
        crate::mem::ProbedMemory.u64(a).ok()
    }
}

struct LiveModules;

impl ModuleTable for LiveModules {
    fn code_image_base(&self, addr: u64) -> Option<u64> {
        image_region(addr)
            .filter(|m| game_data::memory::executable_protection(m.Protect))
            .map(|m| m.AllocationBase as u64)
    }

    fn file_name(&self, base: u64, out: &mut ModuleName) -> bool {
        crash_module_name(base, out)
    }
}

/// The memory region of a loaded image that holds `addr`, without the loader's lock.
fn image_region(addr: u64) -> Option<MEMORY_BASIC_INFORMATION> {
    crate::mem::region(usize::try_from(addr).ok()?)
        .filter(|m| m.State == MEM_COMMIT && m.Type == MEM_IMAGE)
}

fn image_base(addr: u64) -> u64 {
    image_region(addr).map_or(0, |m| m.AllocationBase as u64)
}

/// Runs `f` with the loader's lock. Returns false, without running it, when the lock stays taken.
fn with_loader_lock(f: impl FnOnce() -> bool) -> bool {
    type Lock = unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32;
    type Unlock = unsafe extern "system" fn(u32, usize) -> i32;
    const TRY_ONLY: u32 = 2;
    const ACQUIRED: u32 = 1;
    const TRIES: u32 = 20;
    let Some(fns) = EXC.crash_fns.get() else {
        return false;
    };
    // SAFETY: 0, or ntdll's LdrLockLoaderLock export.
    let lock = unsafe { fn_at::<Lock>(fns.lock_loader) };
    // SAFETY: 0, or ntdll's LdrUnlockLoaderLock export.
    let unlock = unsafe { fn_at::<Unlock>(fns.unlock_loader) };
    let (Some(lock), Some(unlock)) = (lock, unlock) else {
        return false;
    };
    for _ in 0..TRIES {
        let (mut state, mut cookie) = (0u32, 0usize);
        // SAFETY: both out-pointers are valid.
        let status = unsafe { lock(TRY_ONLY, &mut state, &mut cookie) };
        if status == 0 && state == ACQUIRED {
            let r = f();
            // SAFETY: the cookie is of the lock just taken.
            unsafe { unlock(0, cookie) };
            return r;
        }
        // SAFETY: no preconditions; takes no lock.
        unsafe { Sleep(1) };
    }
    false
}

fn crash_module_name(base: u64, out: &mut ModuleName) -> bool {
    if let Some(k) = KNOWN.get()
        && let Some((_, name)) = k.bases.iter().zip(&k.names).find(|(b, _)| **b == base)
    {
        *out = *name;
        return out.len != 0;
    }
    with_loader_lock(|| module_file_name(base as *mut c_void, out))
}

/// Must not use the process heap: call the wide function, not the ANSI one.
fn module_file_name(base: *mut c_void, out: &mut ModuleName) -> bool {
    let mut wide = [0u16; 260];
    let cap = u32::try_from(wide.len()).unwrap_or(0);
    // SAFETY: the buffer is `cap` units; a non-module address makes the call return 0.
    let n = unsafe { GetModuleFileNameW(base, wide.as_mut_ptr(), cap) };
    whole_path(&wide, usize::try_from(n).unwrap_or(0), out)
}

/// Returns false, with `out` empty, for a path cut by the system or too long for `out`.
fn whole_path(wide: &[u16], n: usize, out: &mut ModuleName) -> bool {
    out.len = 0;
    if n >= wide.len() {
        return false;
    }
    let units = wide.iter().take(n).copied().take_while(|u| *u != 0);
    for c in char::decode_utf16(units) {
        let mut bytes = [0u8; 4];
        let c = c.unwrap_or('?').encode_utf8(&mut bytes).as_bytes();
        let end = out.len.saturating_add(c.len());
        let Some(to) = out.bytes.get_mut(out.len..end) else {
            out.len = 0;
            return false;
        };
        to.copy_from_slice(c);
        out.len = end;
    }
    out.len != 0
}

struct KnownModules {
    bases: [u64; 3],
    names: [ModuleName; 3],
    windows_dir: ModuleName,
}

static KNOWN: std::sync::OnceLock<KnownModules> = std::sync::OnceLock::new();

fn capture_known_modules() -> KnownModules {
    static ANCHOR: u8 = 0;
    let own = module_at(&raw const ANCHOR as usize).map_or(0, |m| m as u64);
    let game = crate::paths::exe_base() as u64;
    // SAFETY: a NUL-terminated name; null when the module is not loaded.
    let proxy = unsafe { GetModuleHandleA(c"dsound.dll".as_ptr().cast()) } as u64;
    let mut windows_dir = ModuleName::default();
    let mut wide = [0u16; 260];
    let cap = u32::try_from(wide.len()).unwrap_or(0);
    // SAFETY: the buffer is `cap` units; the call never writes past them.
    let n = unsafe { GetSystemWindowsDirectoryW(wide.as_mut_ptr(), cap) };
    whole_path(&wide, usize::try_from(n).unwrap_or(0), &mut windows_dir);
    let bases = [game, own, proxy];
    let mut names = [ModuleName::default(); 3];
    for (base, name) in bases.iter().zip(&mut names) {
        if *base != 0 {
            module_file_name(*base as *mut c_void, name);
        }
    }
    KnownModules {
        bases,
        names,
        windows_dir,
    }
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn header() -> CrashHeader {
    CrashHeader {
        version: contracts::version::VERSION_COMMIT,
        time: unix_time(),
    }
}

pub fn install_hook() -> bool {
    let _ = KNOWN.get_or_init(capture_known_modules);
    prepare_log();
    let _ = EXC.crash_fns.set(CrashFns {
        nt_suspend_process: proc_address(c"ntdll", c"NtSuspendProcess"),
        lock_loader: proc_address(c"ntdll", c"LdrLockLoaderLock"),
        unlock_loader: proc_address(c"ntdll", c"LdrUnlockLoaderLock"),
    });
    // SAFETY: 0, or ntdll's ZwContinue export, `NTSTATUS(PCONTEXT, BOOLEAN)`.
    let zw = unsafe { fn_at::<ZwContinueFn>(proc_address(c"ntdll.dll", c"ZwContinue")) };
    let Some(zw) = zw else {
        logging::error!("exceptions: ntdll!ZwContinue not found, exception hook NOT installed");
        return false;
    };
    let _ = EXC.zw_continue.set(zw);

    let d = proc_address(c"ntdll.dll", c"KiUserExceptionDispatcher") as u64;
    let hook = except_hook as *const () as usize as u64;
    let ok = dispatcher::install(&mut LiveCode, d, hook, &mut |a| logging::info!("{a}"));
    if ok {
        install_unhandled_filter();
    }
    ok
}

/// Whether the dispatcher hook and the last-chance filter are still ours, in that order.
#[cfg(any(test, feature = "devdump"))]
pub fn still_in_place() -> (bool, bool) {
    let d = proc_address(c"ntdll.dll", c"KiUserExceptionDispatcher") as u64;
    let hook = except_hook as *const () as usize as u64;
    let ours = unhandled_filter as *const () as usize;
    // SAFETY: a filter of the right signature in this never-unloaded module.
    let filter = unsafe { SetUnhandledExceptionFilter(Some(unhandled_filter)) };
    // SAFETY: puts back the filter that was just read.
    unsafe { SetUnhandledExceptionFilter(filter) };
    (
        dispatcher::still_installed(&LiveCode, d, hook),
        filter.is_some_and(|f| f as usize == ours),
    )
}

fn install_unhandled_filter() {
    EXC.previous_filter.get_or_init(|| {
        // SAFETY: a filter of the right signature in this never-unloaded module.
        unsafe { SetUnhandledExceptionFilter(Some(unhandled_filter)) }.map_or(0, |f| f as usize)
    });
}

unsafe extern "system" fn unhandled_filter(info: *const EXCEPTION_POINTERS) -> i32 {
    type Filter = unsafe extern "system" fn(*const EXCEPTION_POINTERS) -> i32;
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    // SAFETY: null or the system's live pointers, valid for this call.
    if let Some(p) = unsafe { info.as_ref() }
        && !p.ExceptionRecord.is_null()
        && !p.ContextRecord.is_null()
    {
        // SAFETY: both checked non-null; the system keeps them valid for this call.
        let (er, ctx) = unsafe { (&*p.ExceptionRecord, &*p.ContextRecord) };
        if super::log_when_unhandled(er.ExceptionCode as u32, er.ExceptionFlags) {
            crash_branch(er, ctx, false);
        }
    }
    let previous = EXC.previous_filter.get().copied().unwrap_or(0);
    // SAFETY: 0, or the filter the system returned at install, with this signature.
    match unsafe { fn_at::<Filter>(previous) } {
        // SAFETY: the system's own argument.
        Some(f) => unsafe { f(info) },
        None => EXCEPTION_CONTINUE_SEARCH,
    }
}

fn resume(ctx: &mut CONTEXT) {
    if let Some(zw) = EXC.zw_continue.get() {
        // SAFETY: `ctx` is the faulting thread's context handed to us by the dispatcher.
        let _ = unsafe { zw((ctx as *mut CONTEXT).cast(), 0) };
    }
}

fn apply(ctx: &mut CONTEXT, e: Edits) {
    let set = |reg: &mut u64, v: Option<u64>| {
        if let Some(v) = v {
            *reg = v;
        }
    };
    set(&mut ctx.Rax, e.rax);
    set(&mut ctx.Rcx, e.rcx);
    set(&mut ctx.Rdx, e.rdx);
    set(&mut ctx.Rsi, e.rsi);
    set(&mut ctx.R8, e.r8);
    set(&mut ctx.Rip, e.rip);
    set(&mut ctx.Rsp, e.rsp);
}

/// Takes no lock of ours.
pub unsafe extern "system" fn except_hook(er: *mut EXCEPTION_RECORD, ctx: *mut CONTEXT) {
    if er.is_null() || ctx.is_null() {
        return;
    }
    // SAFETY: the dispatcher's live record and context, valid and unaliased for this call.
    let (er, ctx) = unsafe { (&*er, &mut *ctx) };
    let fault = Fault {
        address: er.ExceptionAddress as u64,
        code: er.ExceptionCode as u32,
        flags: er.ExceptionFlags,
    };
    let game = GAME.get();
    match super::classify_opt(game, &fault) {
        Decision::NotHandled => {}
        Decision::Redirect(row) => {
            if let Some(g) = game {
                redirect_branch(g, row, er, ctx);
            }
        }
        Decision::ScriptError => {
            if let Some(g) = game {
                script_branch(g, er, ctx);
            }
        }
        Decision::Dump { fatal } => {
            #[cfg(feature = "devdump")]
            if let Some(mut out) = crash_out() {
                // SAFETY: no preconditions.
                let thread = unsafe { GetCurrentThreadId() };
                super::crash::render_hook_reached(&mut out, fault.address, thread);
            }
            crash_branch(er, ctx, fatal)
        }
    }
}

fn redirect_branch(
    game: &game_data::Game,
    row: super::RedirectRow,
    er: &EXCEPTION_RECORD,
    ctx: &mut CONTEXT,
) {
    let edits = super::redirect_edits(game, row.redirect, &statics(), &frame(er, ctx));
    let pushed = |e: &Edits| match (e.rsp, e.push) {
        (Some(at), Some(value)) => store_u64(at, value),
        _ => true,
    };
    let Some(edits) = edits.filter(pushed) else {
        crash_branch(er, ctx, super::is_fatal(er.ExceptionCode as u32));
        return;
    };
    super::count_recovery(&super::RECOVERY_COUNTERS, row.index);
    super::record_recovery(row.index, &CountWhileLogging);
    apply(ctx, edits);
    resume(ctx);
}

fn script_branch(game: &game_data::Game, er: &EXCEPTION_RECORD, ctx: &mut CONTEXT) {
    let se =
        super::script::script_error(game, &crate::mem::ProbedMemory, ctx.Rip, ctx.Rsp, ctx.Rcx);
    if !store_u64(se.save_rbx_at, ctx.Rbx) {
        crash_branch(er, ctx, super::is_fatal(er.ExceptionCode as u32));
        return;
    }
    ctx.Rip = se.rip;
    super::record_script_error(se.fatal, &CountWhileLogging);
    if se.fatal {
        let message = se.message.as_bytes();
        let recorded = record_script_fatal(ctx.Rcx, se.fs_value, message);
        crate::report::show_fatal_script_error(recorded, message);
        crate::close_game::end_now();
    }
    resume(ctx);
}

/// Whether the whole entry reached `crash.log`.
fn record_script_fatal(instance: u64, fs_value: u64, message: &[u8]) -> bool {
    crash_out().is_some_and(|mut out| {
        super::render_script_fatal(&mut out, &header(), instance, fs_value, message);
        !out.failed
    })
}

/// Returns false, without a fault, when `at` cannot be written.
fn store_u64(at: u64, value: u64) -> bool {
    let Ok(at) = usize::try_from(at) else {
        return false;
    };
    let bytes = value.to_le_bytes();
    let mut written = 0usize;
    // SAFETY: WriteProcessMemory validates the range and fails instead of faulting.
    let ok = unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(
            GetCurrentProcess(),
            at as *const c_void,
            bytes.as_ptr().cast(),
            bytes.len(),
            &mut written,
        )
    };
    ok != 0 && written == bytes.len()
}

const WRITER_WAIT_MS: u64 = 5_000;

fn crash_branch(er: &EXCEPTION_RECORD, ctx: &CONTEXT, fatal: bool) {
    // SAFETY: no preconditions.
    let self_tid = unsafe { GetCurrentThreadId() };
    // SAFETY: no preconditions; reads a shared page, no lock.
    let begun = unsafe { GetTickCount64() };
    let mut wait = || {
        // SAFETY: no preconditions; takes no lock.
        unsafe { Sleep(1) };
        // SAFETY: no preconditions; reads a shared page, no lock.
        unsafe { GetTickCount64() }.wrapping_sub(begun) < WRITER_WAIT_MS
    };
    if super::claim_dump(&EXC.dump_owner, self_tid, fatal, &mut wait) == Claim::Write {
        if let Some(mut out) = crash_out() {
            super::render_crash_start(&mut out, &header(), er.ExceptionCode as u32);
            let entry = crash_entry(er, ctx);
            super::render_crash_details(&mut out, &entry, &LiveStack);
        }
        EXC.dump_owner.store(0, Ordering::SeqCst);
        if fatal {
            super::let_fatal_writer_finish(&EXC.dump_owner, &mut wait);
        }
    }
    if fatal {
        suspend_process();
    }
}

fn crash_entry(er: &EXCEPTION_RECORD, ctx: &CONTEXT) -> CrashEntry {
    let address = er.ExceptionAddress as u64;
    let module_base = image_base(address);
    let mut module = ModuleName::default();
    if module_base != 0 {
        let _ = crash_module_name(module_base, &mut module);
    }
    let game_base = GAME
        .get()
        .map(|g| g.base as u64)
        .or_else(|| KNOWN.get().and_then(|k| k.bases.first().copied()))
        .unwrap_or(0);
    let known = match KNOWN.get() {
        Some(k) => Known {
            bases: k.bases,
            windows_dir: k.windows_dir.as_bytes(),
        },
        None => Known {
            bases: [game_base, 0, 0],
            windows_dir: &[],
        },
    };
    let culprit = super::find_culprit(address, ctx.Rsp, &LiveStack, &LiveModules, &known);
    CrashEntry {
        code: er.ExceptionCode as u32,
        game_base,
        culprit,
        module,
        module_base,
        address,
        regs: Regs {
            rax: ctx.Rax,
            rbx: ctx.Rbx,
            rcx: ctx.Rcx,
            rdx: ctx.Rdx,
            rsi: ctx.Rsi,
            rdi: ctx.Rdi,
            rbp: ctx.Rbp,
            rsp: ctx.Rsp,
            r8: ctx.R8,
            r9: ctx.R9,
            r10: ctx.R10,
            r11: ctx.R11,
            r12: ctx.R12,
            r13: ctx.R13,
            r14: ctx.R14,
            r15: ctx.R15,
            rip: ctx.Rip,
        },
        debug: DebugRegs {
            dr0: ctx.Dr0,
            dr1: ctx.Dr1,
            dr2: ctx.Dr2,
            dr3: ctx.Dr3,
            dr7: ctx.Dr7,
        },
        fired: crate::protections::registry::REGISTRY,
    }
}

/// Returns only if something outside resumed the process. One that cannot be suspended is ended.
fn suspend_process() {
    type NtSuspendProcess = unsafe extern "system" fn(HANDLE) -> i32;
    let f = EXC.crash_fns.get().map_or(0, |f| f.nt_suspend_process);
    // SAFETY: 0, or ntdll's NtSuspendProcess export, `NTSTATUS(HANDLE)`.
    let suspended = unsafe { fn_at::<NtSuspendProcess>(f) }
        // SAFETY: our own pseudo-handle.
        .is_some_and(|f| unsafe { f(GetCurrentProcess()) } >= 0);
    if !suspended {
        crate::close_game::end_now();
    }
}

#[cfg(any(test, feature = "devdump"))]
pub fn write_log_line(line: core::fmt::Arguments<'_>) {
    if let Some(mut out) = crash_out() {
        out.write(format!("{line}\r\n").as_bytes());
    }
}

pub fn write_panic_entry(file: &str, line: u32, msg: core::fmt::Arguments<'_>) {
    if let Some(mut out) = crash_out() {
        super::render_panic_entry(&mut out, &header(), file, line, msg);
    }
}

#[cfg(test)]
mod throw_tests;
