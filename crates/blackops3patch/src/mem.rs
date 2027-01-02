// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::{MappedImage, Memory, Unreadable};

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
            Err(Unreadable)
        }
    }
}

#[cfg(not(windows))]
impl Memory for ProbedMemory {
    fn read(&self, _addr: usize, _out: &mut [u8]) -> Result<(), Unreadable> {
        Err(Unreadable)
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

pub struct Bounded<M> {
    pub inner: M,
    pub range: Option<(usize, usize)>,
}

impl<M: Memory> Memory for Bounded<M> {
    /// Reads only inside `range`, start to end. Without one it refuses every read.
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
        let inside = self.range.is_some_and(|(lo, hi)| {
            addr >= lo && addr.checked_add(out.len()).is_some_and(|e| e <= hi)
        });
        if inside {
            self.inner.read(addr, out)
        } else {
            Err(Unreadable)
        }
    }
}

pub fn image_at(base: usize) -> MappedImage<'static, ProbedMemory> {
    MappedImage {
        mem: &ProbedMemory,
        base,
    }
}

#[cfg(windows)]
mod sys {
    use core::ffi::c_void;
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, VirtualProtect, VirtualQuery,
    };

    /// The old protection, or `None` with the reason in `GetLastError`.
    ///
    /// # Safety
    /// Memory of this process the caller may re-protect.
    pub unsafe fn protect(at: *const c_void, len: usize, protection: u32) -> Option<u32> {
        let mut old = 0u32;
        // SAFETY: the caller may re-protect the range; a bad one fails instead of faulting.
        let ok = unsafe { VirtualProtect(at, len, protection, &mut old) };
        (ok != 0).then_some(old)
    }

    pub fn region(addr: usize) -> Option<MEMORY_BASIC_INFORMATION> {
        // SAFETY: MEMORY_BASIC_INFORMATION is plain data; all-zero is a valid value.
        let mut mbi: MEMORY_BASIC_INFORMATION = unsafe { core::mem::zeroed() };
        let want = core::mem::size_of::<MEMORY_BASIC_INFORMATION>();
        // SAFETY: VirtualQuery only reads the address-space map; `mbi` is a valid out-buffer.
        let got = unsafe { VirtualQuery(addr as *const _, &mut mbi, want) };
        (got == want).then_some(mbi)
    }

    pub fn query(addr: usize) -> Option<game_data::memory::RegionInfo> {
        region(addr).map(|m| game_data::memory::RegionInfo {
            base: m.BaseAddress as usize,
            size: m.RegionSize,
            committed: m.State == MEM_COMMIT,
            protect: m.Protect,
        })
    }

    /// Where the game's image starts and ends. Probes the header on every call.
    pub fn image_range() -> Option<(usize, usize)> {
        let base = crate::state::GAME.get()?.base;
        let ids = game_data::build_detect::report_ids(&super::ProbedMemory, base)?;
        let size = usize::try_from(ids.size_of_image).ok()?;
        Some((base, base.checked_add(size)?))
    }
}

#[cfg(windows)]
pub use sys::{image_range, query};
#[cfg(windows)]
pub(crate) use sys::{protect, region};
#[cfg(windows)]
use windows_sys::Win32::System::Memory::PAGE_EXECUTE_READWRITE;

/// # Safety
/// The range must be memory of this process that the caller may re-protect.
#[cfg(windows)]
unsafe fn write_unprotected(at: usize, len: usize, write: impl FnOnce(Option<u32>)) -> Option<u32> {
    // SAFETY: the caller guarantees the range may be re-protected.
    let old = unsafe { protect(at as *const _, len, PAGE_EXECUTE_READWRITE) };
    write(old);
    if let Some(old) = old {
        // SAFETY: the caller guarantees the range may be re-protected.
        unsafe { protect(at as *const _, len, old) };
    }
    old
}

/// Writes even when the protect call fails, which it logs.
///
/// # Safety
/// `slot` must point at a vtable or IAT slot of the game process.
#[cfg(windows)]
pub unsafe fn write_slot(slot: *mut usize, value: usize, slot_index: usize) {
    let write = |old: Option<u32>| {
        if old.is_none() {
            // SAFETY: GetLastError has no preconditions.
            let err = unsafe { windows_sys::Win32::Foundation::GetLastError() };
            logging::warn!("steam: VirtualProtect failed for vtable slot {slot_index} (err={err})");
        }
        // SAFETY: the caller guarantees an aligned slot of this process; a read-only one faults.
        unsafe { slot.write_volatile(value) };
    };
    let len = core::mem::size_of::<usize>();
    // SAFETY: the caller guarantees `slot` is a slot of this process.
    unsafe { write_unprotected(slot as usize, len, write) };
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
/// `protect_at..+protect_len` must lie in the game image and cover `at..+bytes.len()`.
#[cfg(windows)]
pub unsafe fn patch_bytes_ignoring_protect(
    at: usize,
    protect_at: usize,
    protect_len: usize,
    bytes: &[u8],
) {
    let write = |_| {
        // SAFETY: the caller guarantees the range is inside the unprotected one; a read-only page faults.
        unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    };
    // SAFETY: the caller guarantees the protected range is in the game image.
    unsafe { write_unprotected(protect_at, protect_len, write) };
}

/// `None` when nothing was written, else whether the flush and the restore both worked.
///
/// # Safety
/// `at..at+bytes.len()` must be memory of this process that may be re-protected, inside one region.
#[cfg(windows)]
pub unsafe fn write_code(at: usize, bytes: &[u8]) -> Option<bool> {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the caller guarantees the range may be re-protected.
    let old = unsafe { protect(at as *const _, bytes.len(), PAGE_EXECUTE_READWRITE) }?;
    // SAFETY: the range is now writable and does not overlap `bytes` (our own memory).
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    // SAFETY: flushing a range of our own process has no preconditions.
    let flushed =
        unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len()) } != 0;
    // SAFETY: the caller guarantees the range may be re-protected.
    let restored = unsafe { protect(at as *const _, bytes.len(), old) }.is_some();
    Some(flushed && restored)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvAction {
    Raise,
    Abort,
}

pub fn av_or_abort(state: crate::lifecycle::ExcHookState) -> AvAction {
    use crate::lifecycle::ExcHookState::{Failed, Installed, Pending};
    match state {
        Pending | Installed => AvAction::Raise,
        Failed => AvAction::Abort,
    }
}

/// Must be a real fault, never `RaiseException`. Aborts if it ever returns.
pub fn raise_access_violation() -> ! {
    #[cfg(windows)]
    if av_or_abort(crate::state::LIFECYCLE.exception_hook_state()) == AvAction::Raise {
        // SAFETY: a null read in asm: a defined fault, with no memory or flags to preserve.
        unsafe {
            core::arch::asm!("mov {r}, qword ptr [{r}]", r = inout(reg) 0u64 => _, options(nostack))
        };
    }
    std::process::abort()
}

pub fn is_bad_read_protect(query_ok: bool, protect: u32) -> bool {
    const READABLE: u32 = 0xEE;
    const NO_READ: u32 = 0x101;
    !query_ok || protect & READABLE == 0 || protect & NO_READ != 0
}

pub fn is_bad_read_ptr(p: usize) -> bool {
    #[cfg(windows)]
    {
        let info = sys::query(p);
        is_bad_read_protect(info.is_some(), info.map_or(0, |i| i.protect))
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

    #[test]
    fn bounded_refuses_reads_outside_its_range() {
        const START: usize = 0x10_0000;
        const END: usize = START + 0x1000;
        let mut flat = game_data::memory::fake::FakeMemory::new();
        flat.map(START - 0x10, &[0u8; 0x2000]);
        flat.map(0x7000_0000, &[0u8; 8]);
        let narrow = Bounded {
            inner: flat,
            range: Some((START, END)),
        };
        let mut b = [0u8; 8];
        assert!(narrow.read(START, &mut b).is_ok());
        assert!(narrow.read(END - 8, &mut b).is_ok());
        assert!(narrow.read(END - 7, &mut b).is_err(), "straddles the end");
        assert!(narrow.read(END, &mut b).is_err());
        assert!(narrow.read(START - 1, &mut b).is_err());
        assert!(narrow.read(0x7000_0000, &mut b).is_err());
        assert!(narrow.read(usize::MAX - 3, &mut b).is_err(), "overflow");
        let unknown = Bounded {
            range: None,
            ..narrow
        };
        assert!(unknown.read(START, &mut b).is_err());
    }

    #[test]
    fn is_bad_read_protect_table() {
        let rows = [
            (false, 0x00, true),
            (true, 0x00, true),
            (true, 0x01, true),
            (true, 0x02, false),
            (true, 0x04, false),
            (true, 0x10, true),
            (true, 0x20, false),
            (true, 0x104, true),
            (true, 0x204, false),
            (true, 0x40, false),
            (false, 0x04, true),
            (true, 0x08, false),
            (true, 0x80, false),
        ];
        for (ok, p, bad) in rows {
            assert_eq!(is_bad_read_protect(ok, p), bad, "ok={ok} protect={p:#x}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_code_write_is_told_apart_from_a_refused_one() {
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READONLY, VirtualAlloc, VirtualFree,
        };
        // SAFETY: a fresh page of our own, or null.
        let page = unsafe {
            VirtualAlloc(
                core::ptr::null(),
                0x1000,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_READONLY,
            )
        };
        assert!(!page.is_null(), "VirtualAlloc");
        let at = page as usize;
        // SAFETY: the range is in the page above.
        assert_eq!(unsafe { write_code(at, &[1, 2, 3, 4]) }, Some(true));
        assert_eq!(ProbedMemory.u32(at), Ok(0x0403_0201));
        assert_eq!(query(at).map(|r| r.protect), Some(PAGE_READONLY));
        // SAFETY: allocated above and not used again.
        assert_ne!(unsafe { VirtualFree(page, 0, MEM_RELEASE) }, 0);
        // SAFETY: address 8 is never mapped, so the protect call fails and nothing is written.
        assert_eq!(unsafe { write_code(8, &[1]) }, None);
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_probes_fail_safely() {
        assert!(ProbedMemory.u8(8).is_err());
        assert!(is_bad_read_ptr(8));
    }
}
