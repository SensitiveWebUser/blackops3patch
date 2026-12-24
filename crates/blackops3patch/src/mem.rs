// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::{Memory, Unreadable};

pub struct ProbedMemory;

#[cfg(windows)]
impl Memory for ProbedMemory {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
        let mut got = 0usize;
        // SAFETY: ReadProcessMemory validates the source and fails instead of faulting.
        let ok = unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory(
                windows_sys::Win32::System::Threading::GetCurrentProcess(),
                addr as *const core::ffi::c_void,
                out.as_mut_ptr().cast(),
                out.len(),
                &mut got,
            )
        };
        if ok != 0 && got == out.len() {
            Ok(())
        } else {
            Err(Unreadable { addr })
        }
    }
}

#[cfg(not(windows))]
impl Memory for ProbedMemory {
    fn read(&self, addr: usize, _out: &mut [u8]) -> Result<(), Unreadable> {
        Err(Unreadable { addr })
    }
}

pub struct DirectMemory {
    _p: (),
}

impl DirectMemory {
    /// # Safety
    /// Every address later passed to `read` must be readable for the requested length.
    pub unsafe fn trusting() -> Self {
        Self { _p: () }
    }
}

impl Memory for DirectMemory {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
        // SAFETY: `trusting()`'s contract makes the source readable; `out` is a distinct buffer.
        unsafe { core::ptr::copy_nonoverlapping(addr as *const u8, out.as_mut_ptr(), out.len()) };
        Ok(())
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, VirtualProtect, VirtualQuery,
    };

    /// # Safety
    /// Memory of this process the caller may re-protect.
    pub unsafe fn unprotect(at: usize, len: usize) -> Option<u32> {
        let mut old = 0u32;
        // SAFETY: forwarded; VirtualProtect validates the range and fails instead of faulting.
        let ok = unsafe { VirtualProtect(at as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) };
        (ok != 0).then_some(old)
    }

    /// # Safety
    /// As `unprotect`.
    pub unsafe fn reprotect(at: usize, len: usize, old: u32) -> bool {
        let mut ignored = 0u32;
        // SAFETY: forwarded.
        unsafe { VirtualProtect(at as *const _, len, old, &mut ignored) != 0 }
    }

    pub fn query(addr: usize) -> Option<game_data::arxan::RegionInfo> {
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data; all-zero is a valid value.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { core::mem::zeroed() };
        let want = core::mem::size_of::<MEMORY_BASIC_INFORMATION>();
        // SAFETY: VirtualQuery only reads the address-space map; `mbi` is a valid out-buffer.
        let got = unsafe { VirtualQuery(addr as *const _, &mut mbi, want) };
        (got == want).then_some(game_data::arxan::RegionInfo {
            base: mbi.BaseAddress as usize,
            size: mbi.RegionSize,
            committed: mbi.State == MEM_COMMIT,
            protect: mbi.Protect,
        })
    }
}

#[cfg(windows)]
pub use sys::query;

/// # Safety
/// As `sys::unprotect`.
#[cfg(windows)]
unsafe fn write_unprotected(at: usize, len: usize, write: impl FnOnce(Option<u32>)) -> Option<u32> {
    // SAFETY: forwarded from the caller.
    let old = unsafe { sys::unprotect(at, len) };
    write(old);
    // SAFETY: as above.
    let _ = unsafe { sys::reprotect(at, len, old.unwrap_or(0)) };
    old
}

/// On a protect failure it logs and writes anyway (load-bearing): either the page was already
/// writable, or the write faults at startup where someone sees it.
///
/// # Safety
/// `slot` must point at a vtable or IAT slot of the game process.
#[cfg(windows)]
pub unsafe fn write_slot(slot: *mut usize, value: usize, slot_index: usize) -> bool {
    let write = |old: Option<u32>| {
        if old.is_none() {
            // SAFETY: GetLastError has no preconditions.
            let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            logging::warn!("steam: VirtualProtect failed for vtable slot {slot_index} (err={err})");
        }
        // SAFETY: a valid aligned slot; now writable, or the write faults visibly at startup.
        unsafe { slot.write_volatile(value) };
    };
    let len = core::mem::size_of::<usize>();
    // SAFETY: the caller guarantees `slot` is a slot of this process.
    unsafe { write_unprotected(slot as usize, len, write) }.is_some()
}

/// # Safety
/// `at..at+bytes.len()+1` must be writable memory of this process.
#[cfg(windows)]
pub unsafe fn write_c_string(at: usize, bytes: &[u8]) {
    let dst = at as *mut u8;
    // SAFETY: the caller guarantees the range is writable; `bytes` is our own memory.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        dst.add(bytes.len()).write(0);
    }
}

/// # Safety
/// Both ranges must lie in the game image.
#[cfg(windows)]
pub unsafe fn patch_bytes_ignoring_protect(
    at: usize,
    protect_at: usize,
    protect_len: usize,
    bytes: &[u8],
) {
    let write = |_| {
        // SAFETY: the caller guarantees the range is in the game image.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    };
    // SAFETY: as above.
    unsafe { write_unprotected(protect_at, protect_len, write) };
}

/// # Safety
/// `at..at+bytes.len()` must lie in the game's code, inside one region: the restore applies the
/// first page's old protection to the whole range.
#[cfg(windows)]
pub unsafe fn patch_code_checked(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the caller guarantees the range is game code.
    let Some(old) = (unsafe { sys::unprotect(at, bytes.len()) }) else {
        return false;
    };
    // SAFETY: the range is now writable and does not overlap `bytes` (our own memory).
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // SAFETY: flushing a range of our own process has no preconditions.
    let flushed =
        unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len()) } != 0;
    // SAFETY: as above.
    let restored = unsafe { sys::reprotect(at, bytes.len(), old) };
    flushed && restored
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvAction {
    Raise,
    Abort,
}

/// Our hook makes the fault fatal; with it missing a catch-all could swallow it, so abort.
/// `Pending` raises: before the hook is attempted a fault is left to the game.
pub fn av_or_abort(state: crate::lifecycle::ExcHookState) -> AvAction {
    use crate::lifecycle::ExcHookState::{Failed, Installed, Pending};
    match state {
        Pending | Installed => AvAction::Raise,
        Failed => AvAction::Abort,
    }
}

/// A real fault, not `RaiseException`: ntdll dispatches a raise in process, past `except_hook`,
/// so a catch-all handler could swallow it. Aborts if it ever returns.
pub fn raise_access_violation(context: &'static str) -> ! {
    let _ = context;
    #[cfg(windows)]
    if av_or_abort(crate::state::LIFECYCLE.exception_hook_state()) == AvAction::Raise {
        // SAFETY: a null read in asm: a defined fault, with no memory or flags to preserve.
        unsafe {
            core::arch::asm!("mov {r}, qword ptr [{r}]", r = inout(reg) 0u64 => _, options(nostack))
        };
    }
    std::process::abort()
}

pub fn is_bad_read_ptr(p: usize) -> bool {
    #[cfg(windows)]
    {
        let info = sys::query(p);
        crate::exceptions::is_bad_read_protect(info.is_some(), info.map_or(0, |i| i.protect))
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::MemoryExt;

    #[test]
    fn raise_av_decision_aborts_when_no_handler() {
        use crate::lifecycle::ExcHookState::{Failed, Installed, Pending};
        assert_eq!(av_or_abort(Failed), AvAction::Abort);
        assert_eq!(av_or_abort(Installed), AvAction::Raise);
        assert_eq!(av_or_abort(Pending), AvAction::Raise);
    }

    #[test]
    fn direct_memory_reads_our_own_bytes() {
        let v: u64 = 0x1122_3344_5566_7788;
        // SAFETY: `v` is a live local, readable for 8 bytes.
        let m = unsafe { DirectMemory::trusting() };
        assert_eq!(m.u64(&v as *const u64 as usize), Ok(v));
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_probes_fail_safely() {
        assert!(ProbedMemory.u8(8).is_err());
        assert!(is_bad_read_ptr(8));
    }
}
