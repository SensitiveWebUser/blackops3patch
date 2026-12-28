// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_void};
use core::sync::atomic::Ordering;
use std::io::Write as _;
use std::mem::ManuallyDrop;
use std::os::windows::io::{FromRawHandle as _, IntoRawHandle as _, RawHandle};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, EXCEPTION_POINTERS, EXCEPTION_RECORD, SetUnhandledExceptionFilter,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleA, GetProcAddress,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_IMAGE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemWindowsDirectoryA, GetTickCount64};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenProcess, PROCESS_ALL_ACCESS, Sleep,
};

use super::dispatcher::{self, CodeMemory};
use super::{
    Claim, CrashEntry, CrashFns, CrashHeader, CrashLog, DebugRegs, Decision, Edits, Fault, Known,
    LineOut, ModuleName, ModuleTable, Regs, StackReader, Statics, ZwContinueFn,
};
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

/// Planted as the script-runtime-error rows' return address: reached only if the error function
/// returns, and the frame below cannot be resumed, so it faults into the crash path.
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

fn proc_address(module: &CStr, name: &CStr) -> usize {
    // SAFETY: NUL-terminated strings that outlive the calls; a null module fails, not faults.
    unsafe {
        let m = GetModuleHandleA(module.as_ptr().cast());
        if m.is_null() {
            return 0;
        }
        GetProcAddress(m, name.as_ptr().cast()).map_or(0, |f| f as usize)
    }
}

struct LiveCode;

impl CodeMemory for LiveCode {
    fn read(&self, addr: u64, out: &mut [u8]) -> bool {
        use game_data::Memory as _;
        usize::try_from(addr).is_ok_and(|a| crate::mem::ProbedMemory.read(a, out).is_ok())
    }

    fn unprotect(&mut self, addr: u64, len: usize) -> Result<u32, u32> {
        let mut old = 0u32;
        // SAFETY: VirtualProtect validates the range and fails instead of faulting.
        let ok =
            unsafe { VirtualProtect(addr as *const c_void, len, PAGE_EXECUTE_READWRITE, &mut old) };
        if ok != 0 {
            Ok(old)
        } else {
            // SAFETY: no preconditions.
            Err(unsafe { windows_sys::Win32::Foundation::GetLastError() })
        }
    }

    fn reprotect(&mut self, addr: u64, len: usize, old: u32) {
        let mut ignored = 0u32;
        // SAFETY: as `unprotect`; the result is ignored.
        let _ = unsafe { VirtualProtect(addr as *const c_void, len, old, &mut ignored) };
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

/// Asks the kernel directly: the usual calls use the process heap, whose lock a crash may hold.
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

struct HandleOut(RawHandle);

impl LineOut for HandleOut {
    fn write(&mut self, bytes: &[u8]) {
        // SAFETY: the handle from `create_crash_file` is never closed; ManuallyDrop keeps it open.
        let mut f = ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(self.0) });
        let _ = f.write_all(bytes);
    }
}

/// Two threads that crash at once may each open the file; both handles append to it.
fn crash_out() -> Option<HandleOut> {
    let log = EXC.crash_log.get()?;
    let mut file = log.file.load(Ordering::Acquire);
    if file == 0 {
        file = create_crash_file(log.folder, &log.name);
        log.file.store(file, Ordering::Release);
    }
    (file != 0).then_some(HandleOut(file as RawHandle))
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
        let exec =
            PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
        image_region(addr)
            .filter(|m| m.Protect & exec != 0)
            .map(|m| m.AllocationBase as u64)
    }

    fn file_name(&self, base: u64, out: &mut ModuleName) -> bool {
        crash_module_name(base, out)
    }
}

/// The memory region of a loaded image that holds `addr`, without the loader's lock.
fn image_region(addr: u64) -> Option<MEMORY_BASIC_INFORMATION> {
    // SAFETY: MEMORY_BASIC_INFORMATION is plain data; all-zero is a valid value.
    let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { core::mem::zeroed() };
    let want = core::mem::size_of::<MEMORY_BASIC_INFORMATION>();
    // SAFETY: VirtualQuery fails for addresses it cannot describe; `mbi` is a valid out-buffer.
    let got = unsafe { VirtualQuery(addr as *const c_void, &mut mbi, want) };
    (got == want && mbi.State == MEM_COMMIT && mbi.Type == MEM_IMAGE).then_some(mbi)
}

fn image_base(addr: u64) -> u64 {
    image_region(addr).map_or(0, |m| m.AllocationBase as u64)
}

/// Runs `f` with the loader's lock, or not at all: a stuck thread may hold it for good.
fn with_loader_lock(f: impl FnOnce() -> bool) -> bool {
    type Lock = unsafe extern "system" fn(u32, *mut u32, *mut usize) -> i32;
    type Unlock = unsafe extern "system" fn(u32, usize) -> i32;
    const TRY_ONLY: u32 = 2;
    const ACQUIRED: u32 = 1;
    const TRIES: u32 = 20;
    let Some(fns) = EXC.crash_fns.get() else {
        return false;
    };
    if fns.lock_loader == 0 || fns.unlock_loader == 0 {
        return false;
    }
    for _ in 0..TRIES {
        let (mut state, mut cookie) = (0u32, 0usize);
        // SAFETY: ntdll's LdrLockLoaderLock export, with valid out-pointers.
        let status = unsafe {
            core::mem::transmute::<usize, Lock>(fns.lock_loader)(TRY_ONLY, &mut state, &mut cookie)
        };
        if status == 0 && state == ACQUIRED {
            let r = f();
            // SAFETY: ntdll's LdrUnlockLoaderLock export, with the cookie of the lock just taken.
            unsafe { core::mem::transmute::<usize, Unlock>(fns.unlock_loader)(0, cookie) };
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

/// The wide call fills the buffer directly; the ANSI one would need the process heap.
fn module_file_name(base: *mut c_void, out: &mut ModuleName) -> bool {
    let mut wide = [0u16; 260];
    let cap = u32::try_from(wide.len()).unwrap_or(0);
    // SAFETY: the buffer is `cap` units; a non-module address makes the call return 0.
    let n = unsafe { GetModuleFileNameW(base, wide.as_mut_ptr(), cap) };
    whole_path(&wide, usize::try_from(n).unwrap_or(0), out)
}

/// A path that was cut, by the system or by `out`, is no path: its last part may be a folder.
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
    let mut own: windows_sys::Win32::Foundation::HMODULE = core::ptr::null_mut();
    // SAFETY: FROM_ADDRESS takes our own static; UNCHANGED_REFCOUNT needs no release.
    unsafe {
        windows_sys::Win32::System::LibraryLoader::GetModuleHandleExA(
            windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                | windows_sys::Win32::System::LibraryLoader::GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            (&raw const ANCHOR).cast(),
            &mut own,
        )
    };
    // SAFETY: NUL-terminated names; GetModuleHandleA(NULL) is the process image.
    let (game, proxy) = unsafe {
        (
            GetModuleHandleA(core::ptr::null()) as u64,
            GetModuleHandleA(c"dsound.dll".as_ptr().cast()) as u64,
        )
    };
    let mut windows_dir = ModuleName::default();
    let cap = u32::try_from(windows_dir.bytes.len()).unwrap_or(0);
    // SAFETY: the buffer is `cap` bytes; failure or overflow leaves the folder unknown.
    let n = unsafe { GetSystemWindowsDirectoryA(windows_dir.bytes.as_mut_ptr(), cap) };
    if n < cap {
        windows_dir.len = usize::try_from(n).unwrap_or(0);
    }
    let bases = [game, own as u64, proxy];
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
    let zw = proc_address(c"ntdll.dll", c"ZwContinue");
    if zw == 0 {
        logging::error!("exceptions: ntdll!ZwContinue not found, exception hook NOT installed");
        return false;
    }
    // SAFETY: `zw` is ntdll's ZwContinue export, whose ABI is `NTSTATUS(PCONTEXT, BOOLEAN)`.
    let zw: ZwContinueFn = unsafe { core::mem::transmute::<usize, ZwContinueFn>(zw) };
    let _ = EXC.zw_continue.set(zw);

    let d = proc_address(c"ntdll.dll", c"KiUserExceptionDispatcher") as u64;
    let hook = except_hook as *const () as usize as u64;
    let ok = dispatcher::install(&mut LiveCode, d, hook, &mut |a| logging::info!("{a}"));
    if ok {
        install_unhandled_filter();
    }
    ok
}

/// What a crash would meet now: whether the dispatcher hook and the last-chance filter are ours.
#[cfg(feature = "devdump")]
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
        // SAFETY: just checked; nothing else uses them during the call.
        let (er, ctx) = unsafe { (&*p.ExceptionRecord, &mut *p.ContextRecord) };
        if super::log_when_unhandled(er.ExceptionCode as u32, er.ExceptionFlags) {
            crash_branch(
                er,
                ctx,
                super::crash::stack_len_for(er.ExceptionCode as u32),
                false,
            );
        }
    }
    match EXC.previous_filter.get() {
        Some(&f) if f != 0 => {
            // SAFETY: the filter the system returned at install, with this signature.
            unsafe { core::mem::transmute::<usize, Filter>(f)(info) }
        }
        _ => EXCEPTION_CONTINUE_SEARCH,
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
        Decision::Dump { stack_len, fatal } => {
            #[cfg(feature = "devdump")]
            if let Some(mut out) = crash_out() {
                // SAFETY: no preconditions.
                let thread = unsafe { GetCurrentThreadId() };
                super::crash::render_hook_reached(&mut out, fault.address, thread);
            }
            crash_branch(er, ctx, stack_len, fatal)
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
        (Some(at), Some(value)) => {
            super::script::EntryStore::store_u64(&mut ProbedStore, at, value)
        }
        _ => true,
    };
    let Some(edits) = edits.filter(pushed) else {
        let (stack_len, fatal) = super::dump_for(er.ExceptionCode as u32);
        crash_branch(er, ctx, stack_len, fatal);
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
    if !super::script::emulate_entry_store(&se, ctx.Rbx, &mut ProbedStore) {
        let (stack_len, fatal) = super::dump_for(er.ExceptionCode as u32);
        crash_branch(er, ctx, stack_len, fatal);
        return;
    }
    ctx.Rip = se.rip;
    ctx.Rsp = se.rsp;
    super::record_script_error(se.fatal, &CountWhileLogging);
    if se.fatal {
        if let Some(mut out) = crash_out() {
            super::render_script_fatal(
                &mut out,
                &header(),
                ctx.Rcx,
                se.fs_value,
                se.message.as_bytes(),
            );
        }
        crate::report::show_fatal_script_error();
        crate::close_game::end_now();
    }
    resume(ctx);
}

struct ProbedStore;

impl super::script::EntryStore for ProbedStore {
    fn store_u64(&mut self, at: u64, value: u64) -> bool {
        let Ok(at) = usize::try_from(at) else {
            return false;
        };
        let bytes = value.to_le_bytes();
        let mut written = 0usize;
        // SAFETY: WriteProcessMemory validates the range and fails instead of faulting.
        let ok = unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory(
                windows_sys::Win32::System::Threading::GetCurrentProcess(),
                at as *const c_void,
                bytes.as_ptr().cast(),
                bytes.len(),
                &mut written,
            )
        };
        ok != 0 && written == bytes.len()
    }
}

const WRITER_WAIT_MS: u64 = 5_000;

fn crash_branch(er: &EXCEPTION_RECORD, ctx: &CONTEXT, stack_len: usize, fatal: bool) {
    // SAFETY: no preconditions.
    let self_tid = unsafe { GetCurrentThreadId() };
    // SAFETY: no preconditions; reads a shared page, no lock.
    let begun = unsafe { GetTickCount64() };
    let mut wait = || {
        // SAFETY: no preconditions; takes no lock.
        unsafe { Sleep(1) };
        // SAFETY: as above.
        unsafe { GetTickCount64() }.wrapping_sub(begun) < WRITER_WAIT_MS
    };
    if super::claim_dump(&EXC.dump_owner, self_tid, fatal, &mut wait) == Claim::Write {
        if let Some(mut out) = crash_out() {
            super::render_crash_start(&mut out, &header(), er.ExceptionCode as u32);
            let entry = crash_entry(er, ctx, stack_len);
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

fn crash_entry(er: &EXCEPTION_RECORD, ctx: &CONTEXT, stack_len: usize) -> CrashEntry {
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
        stack_len,
        fired: crate::protections::registry::REGISTRY,
    }
}

fn suspend_process() {
    type NtSuspendProcess = unsafe extern "system" fn(HANDLE) -> i32;
    // SAFETY: no preconditions; a null handle is handled.
    let h = unsafe { OpenProcess(PROCESS_ALL_ACCESS, 0, GetCurrentProcessId()) };
    let f = EXC.crash_fns.get().map_or(0, |f| f.nt_suspend_process);
    if !h.is_null() && f != 0 {
        // SAFETY: `f` is ntdll's NtSuspendProcess export, `NTSTATUS(HANDLE)`.
        unsafe { core::mem::transmute::<usize, NtSuspendProcess>(f)(h) };
    }
    if !h.is_null() {
        // SAFETY: `h` is a handle we opened. Reached in practice only if the suspend failed.
        unsafe { CloseHandle(h) };
    }
}

#[cfg(feature = "devdump")]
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
