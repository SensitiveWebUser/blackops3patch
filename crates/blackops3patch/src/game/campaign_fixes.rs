// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use std::cell::Cell;
use std::sync::{Mutex, PoisonError};

use game_data::Memory;
use game_data::campaign::{
    DAMAGE_OVERRIDE_FUNCTION, GscPatch, INFECTION_ZOMBIES_NAMESPACE, patch_for_version,
};
use game_data::layout::{gsc, xasset};

use crate::hooks::Hook;

pub const ODS_PATCHED: &str = "BlackOps3Patch: fixed Demon Within Realistic damage transition.\n";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PatchOutcome {
    NotApplicable,
    Patched,
    AlreadyPatched,
    ProtectFailed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plan {
    NotApplicable,
    AlreadyPatched,
    Write { at: usize, bytes: &'static [u8] },
}

fn decode_export(e: &[u8]) -> Option<gsc::ScriptExport> {
    let field = |i: usize| -> Option<u32> {
        let start = i.checked_mul(4)?;
        let bytes: [u8; 4] = e.get(start..start.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_le_bytes(bytes))
    };
    Some(gsc::ScriptExport {
        checksum: field(0)?,
        bytecode_offset: field(1)?,
        function_name: field(2)?,
        function_namespace: field(3)?,
        parameter_flags: field(4)?,
    })
}

fn is_target(e: &gsc::ScriptExport, patch: &GscPatch) -> bool {
    e.function_name == DAMAGE_OVERRIDE_FUNCTION
        && e.function_namespace == INFECTION_ZOMBIES_NAMESPACE
        && e.checksum == patch.checksum
}

/// Decides where to rewrite the condition. Offsets are bounded by the smallest of the header's
/// fixup-table offset, `region` and `asset_len`; the last two are costly, so asked lazily. Only the
/// first matching export counts. The second value is `Some(true)` if a header field pointed outside
/// the buffer, `Some(false)` if every bound held, `None` if the parse stopped earlier.
pub fn plan_checked<M: Memory>(
    mem: &M,
    base: usize,
    region: impl FnOnce() -> Option<usize>,
    asset_len: impl FnOnce() -> Option<u32>,
) -> (Plan, Option<bool>) {
    let bounds = Cell::new(None);
    let p = plan(mem, base, region, asset_len, &bounds).unwrap_or(Plan::NotApplicable);
    (p, bounds.get())
}

const GSC_CLASSES: [&str; 1] = ["gsc-header-outside-buffer"];

pub fn gsc_class(code: u8) -> Option<&'static str> {
    crate::protections::activity::named(&GSC_CLASSES, code)
}

const HEADER_LEN: usize = gsc::EXPORT_COUNT + 2;

fn header_field<const N: usize>(h: &[u8], off: usize) -> Option<[u8; N]> {
    h.get(off..off.checked_add(N)?)?.try_into().ok()
}

fn table_fits(table: u32, count: u16, size: u32) -> Option<bool> {
    let entry = u64::try_from(gsc::EXPORT_ENTRY_SIZE).ok()?;
    Some(
        count <= gsc::MAX_EXPORTS
            && table <= size
            && u64::from(count).checked_mul(entry)? <= u64::from(size.checked_sub(table)?),
    )
}

// CFG-015: Campaign scripts that claim more data than they hold.
fn plan<M: Memory>(
    mem: &M,
    base: usize,
    region: impl FnOnce() -> Option<usize>,
    asset_len: impl FnOnce() -> Option<u32>,
    bounds: &Cell<Option<bool>>,
) -> Option<Plan> {
    let out_of_bounds = || {
        bounds.set(Some(true));
        None
    };
    let at = |off: usize| base.checked_add(off);
    let mut header = [0u8; HEADER_LEN];
    mem.read(base, &mut header).ok()?;
    if header.get(..gsc::MAGIC.len())? != gsc::MAGIC {
        return None;
    }
    let patch = patch_for_version(*header.get(gsc::VERSION)?)?;
    let claimed = u32::from_le_bytes(header_field(&header, gsc::FIXUP_TABLE_OFFSET)?);
    if !(gsc::MIN_SIZE..=gsc::MAX_SIZE).contains(&claimed) {
        return out_of_bounds();
    }
    let size = claimed.min(u32::try_from(region()?).unwrap_or(u32::MAX));
    if size < gsc::MIN_SIZE {
        return out_of_bounds();
    }
    let table = u32::from_le_bytes(header_field(&header, gsc::EXPORT_TABLE_OFFSET)?);
    let count = u16::from_le_bytes(header_field(&header, gsc::EXPORT_COUNT)?);
    if table_fits(table, count, size) != Some(true) {
        return out_of_bounds();
    }
    let len = usize::from(count).checked_mul(gsc::EXPORT_ENTRY_SIZE)?;
    let mut exports = vec![0u8; len];
    mem.read(at(usize::try_from(table).ok()?)?, &mut exports)
        .ok()?;
    let (entries, _) = exports.as_chunks::<{ gsc::EXPORT_ENTRY_SIZE }>();
    let first = entries
        .iter()
        .filter_map(|e| decode_export(e))
        .find(|e| is_target(e, patch))?;

    let size = size.min(asset_len()?);
    if size < gsc::MIN_SIZE || table_fits(table, count, size) != Some(true) {
        return out_of_bounds();
    }
    let offset = first.bytecode_offset;
    if offset > size
        || size
            .checked_sub(offset)
            .is_none_or(|room| patch.min_size > room)
    {
        return out_of_bounds();
    }
    bounds.set(Some(false));
    let condition = at(usize::try_from(offset.checked_add(patch.offset)?).ok()?)?;
    let mut current = vec![0u8; patch.original.len()];
    mem.read(condition, &mut current).ok()?;
    if current == patch.replacement {
        return Some(Plan::AlreadyPatched);
    }
    if current != patch.original {
        return None;
    }
    Some(Plan::Write {
        at: condition,
        bytes: patch.replacement,
    })
}

pub trait GscCode: Memory {
    fn region_len(&self, base: usize) -> Option<usize>;
    fn asset_len(&self, base: usize) -> Option<u32>;
    fn write_code(&mut self, at: usize, bytes: &[u8]) -> bool;
}

std::thread_local! {
    static IN_PATCH_LOCK: Cell<bool> = const { Cell::new(false) };
}

struct ReentryGuard;

impl ReentryGuard {
    fn enter() -> Option<Self> {
        let entered = IN_PATCH_LOCK
            .try_with(|f| !f.replace(true))
            .unwrap_or(false);
        entered.then_some(Self)
    }
}

impl Drop for ReentryGuard {
    fn drop(&mut self) {
        let _ = IN_PATCH_LOCK.try_with(|f| f.set(false));
    }
}

fn apply<C: GscCode>(
    code: &mut C,
    lock: &Mutex<()>,
    base: usize,
    t: &impl crate::protections::Telemetry,
) -> PatchOutcome {
    if base == 0 {
        return PatchOutcome::NotApplicable;
    }
    let Some(_reentry) = ReentryGuard::enter() else {
        return PatchOutcome::NotApplicable;
    };
    let _held = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let shared: &C = code;
    let (plan, bounds) = plan_checked(
        shared,
        base,
        || shared.region_len(base),
        || shared.asset_len(base),
    );
    if let Some(refused) = bounds {
        let v = crate::protections::activity::verdict(!refused, 0);
        crate::protections::activity::CFG_015.count(v, t);
    }
    match plan {
        Plan::NotApplicable => PatchOutcome::NotApplicable,
        Plan::AlreadyPatched => PatchOutcome::AlreadyPatched,
        Plan::Write { at, bytes } => {
            if code.write_code(at, bytes) {
                PatchOutcome::Patched
            } else {
                PatchOutcome::ProtectFailed
            }
        }
    }
}

/// Runs the original linker first (field identifiers resolve only after linking), then patches.
pub fn on_link<C: GscCode>(
    code: &mut C,
    lock: &Mutex<()>,
    base: usize,
    original: impl FnOnce() -> i64,
    t: &impl crate::protections::Telemetry,
) -> (i64, PatchOutcome) {
    let result = original();
    let outcome = apply(code, lock, base, t);
    if outcome == PatchOutcome::Patched {
        #[cfg(windows)]
        logging::os::output_debug_string(format_args!("{ODS_PATCHED}"));
        logging::info!("{}", ODS_PATCHED.trim_end());
    }
    (result, outcome)
}

pub fn region_len_of(info: Option<game_data::arxan::RegionInfo>, base: usize) -> Option<usize> {
    let r =
        info.filter(|r| r.committed && !crate::exceptions::is_bad_read_protect(true, r.protect))?;
    if base < r.base {
        return None;
    }
    r.base
        .checked_add(r.size)?
        .checked_sub(base)
        .filter(|&n| n > 0)
}

pub fn script_len<M: Memory>(mem: &M, pools: usize, base: usize) -> Option<u32> {
    use xasset::script_parse_tree as rec;
    if base == 0 {
        return None;
    }
    let entry_at =
        pools.checked_add(xasset::SCRIPT_PARSE_TREE.checked_mul(xasset::POOL_STRIDE)?)?;
    let mut entry = [0u8; xasset::ENTRY_READ_LEN];
    mem.read(entry_at, &mut entry).ok()?;
    let array =
        usize::try_from(u64::from_le_bytes(header_field(&entry, xasset::POOL_PTR)?)).ok()?;
    let item_size = u32::from_le_bytes(header_field(&entry, xasset::ITEM_SIZE)?);
    let count = u32::from_le_bytes(header_field(&entry, xasset::ITEM_COUNT)?);
    if array == 0 || usize::try_from(item_size).ok()? != rec::SIZE || count > xasset::MAX_ITEMS {
        return None;
    }
    let mut records = vec![0u8; usize::try_from(count).ok()?.checked_mul(rec::SIZE)?];
    mem.read(array, &mut records).ok()?;
    let base = u64::try_from(base).ok()?;
    let (chunks, _) = records.as_chunks::<{ rec::SIZE }>();
    let record = chunks
        .iter()
        .find(|r| header_field(*r, rec::BUFFER).map(u64::from_le_bytes) == Some(base))?;
    let len = u32::from_le_bytes(header_field(record, rec::LEN)?);
    (len >= gsc::MIN_SIZE).then_some(len)
}

#[cfg(any(windows, test))]
struct ImageBounded<'a, M> {
    inner: &'a M,
    start: usize,
    len: usize,
}

#[cfg(any(windows, test))]
impl<M: Memory> Memory for ImageBounded<'_, M> {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
        let inside = addr.checked_sub(self.start).is_some_and(|off| {
            off.checked_add(out.len())
                .is_some_and(|end| end <= self.len)
        });
        if inside {
            self.inner.read(addr, out)
        } else {
            Err(game_data::Unreadable { addr })
        }
    }
}

#[cfg(test)]
struct SliceCode<'a>(&'a mut [u8]);

#[cfg(test)]
impl Memory for SliceCode<'_> {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
        let src = addr
            .checked_add(out.len())
            .and_then(|end| self.0.get(addr..end))
            .ok_or(game_data::Unreadable { addr })?;
        out.copy_from_slice(src);
        Ok(())
    }
}

#[cfg(test)]
impl GscCode for SliceCode<'_> {
    fn region_len(&self, base: usize) -> Option<usize> {
        self.0.len().checked_sub(base)
    }
    fn asset_len(&self, base: usize) -> Option<u32> {
        u32::try_from(self.0.len().checked_sub(base)?).ok()
    }
    fn write_code(&mut self, at: usize, bytes: &[u8]) -> bool {
        match at
            .checked_add(bytes.len())
            .and_then(|end| self.0.get_mut(at..end))
        {
            Some(dst) => {
                dst.copy_from_slice(bytes);
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
pub fn patch_demon_within(buffer: &mut [u8]) -> PatchOutcome {
    let mut code = SliceCode(buffer);
    let region = code.0.len();
    match plan_checked(&code, 0, || Some(region), || code.asset_len(0)).0 {
        Plan::NotApplicable => PatchOutcome::NotApplicable,
        Plan::AlreadyPatched => PatchOutcome::AlreadyPatched,
        Plan::Write { at, bytes } => {
            if code.write_code(at, bytes) {
                PatchOutcome::Patched
            } else {
                PatchOutcome::ProtectFailed
            }
        }
    }
}

pub type ScrGscObjLinkFn = unsafe extern "system" fn(i32, *mut core::ffi::c_char) -> i64;

pub static SCR_GSC_OBJ_LINK: Hook<ScrGscObjLinkFn> =
    Hook::new("hkScr_GscObjLink", game_data::addr::SCR_GSC_OBJ_LINK);

#[cfg(windows)]
pub use sys::scr_gsc_obj_link_hook;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::mem::ProbedMemory;
    use core::ffi::c_char;
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;

    fn image_range() -> Option<(usize, usize)> {
        static RANGE: std::sync::OnceLock<Option<(usize, usize)>> = std::sync::OnceLock::new();
        *RANGE.get_or_init(|| {
            let game = crate::state::GAME.get()?;
            let ids = game_data::build_detect::report_ids(&ProbedMemory, game.base)?;
            Some((game.base, usize::try_from(ids.size_of_image).ok()?))
        })
    }

    struct LiveCode;

    impl Memory for LiveCode {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            ProbedMemory.read(addr, out)
        }
    }

    impl GscCode for LiveCode {
        fn region_len(&self, base: usize) -> Option<usize> {
            region_len_of(crate::mem::query(base), base)
        }
        fn asset_len(&self, base: usize) -> Option<u32> {
            let (start, len) = image_range()?;
            // SAFETY: `ImageBounded` confines reads to the game's committed image.
            let direct = unsafe { crate::mem::DirectMemory::trusting() };
            let image = ImageBounded {
                inner: &direct,
                start,
                len,
            };
            let game = crate::state::GAME.get()?;
            script_len(&image, game.addr(game_data::addr::XASSET_POOLS), base)
        }
        fn write_code(&mut self, at: usize, bytes: &[u8]) -> bool {
            let mut old = 0u32;
            // SAFETY: the range is in the script just linked and probed; VirtualProtect checks it.
            if unsafe {
                VirtualProtect(
                    at as *const _,
                    bytes.len(),
                    PAGE_EXECUTE_READWRITE,
                    &mut old,
                )
            } == 0
            {
                return false;
            }
            // SAFETY: the range is now writable and `bytes` is a 'static table entry.
            unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
            // SAFETY: flushing a range of our own process has no preconditions.
            unsafe { FlushInstructionCache(GetCurrentProcess(), at as *const _, bytes.len()) };
            let mut ignored = 0u32;
            // SAFETY: as for the first VirtualProtect; the result is ignored.
            let _ = unsafe { VirtualProtect(at as *const _, bytes.len(), old, &mut ignored) };
            true
        }
    }

    pub unsafe extern "system" fn scr_gsc_obj_link_hook(instance: i32, script: *mut c_char) -> i64 {
        let Some(original) = SCR_GSC_OBJ_LINK.original() else {
            return 0;
        };
        on_link(
            &mut LiveCode,
            &crate::state::CAMPAIGN_LOCK,
            script as usize,
            // SAFETY: the replaced function's trampoline, called once with the game's arguments.
            || unsafe { original(instance, script) },
            &crate::protections::LiveTelemetry,
        )
        .0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::campaign::GSC_PATCHES;
    use game_data::memory::fake::FakeMemory;

    const P1B: &game_data::campaign::GscPatch = &GSC_PATCHES[0];
    const P1C: &game_data::campaign::GscPatch = &GSC_PATCHES[1];

    fn put32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn export(b: &mut [u8], at: usize, checksum: u32, off: u32, ns: u32) {
        put32(b, at, checksum);
        put32(b, at + 4, off);
        put32(b, at + 8, DAMAGE_OVERRIDE_FUNCTION);
        put32(b, at + 12, ns);
        put32(b, at + 16, 0);
    }

    fn fixture(p: &game_data::campaign::GscPatch) -> Vec<u8> {
        let mut b = vec![0u8; 0x400];
        b[..7].copy_from_slice(&gsc::MAGIC);
        b[7] = p.version;
        put32(&mut b, 0x28, 0x400);
        put32(&mut b, 0x20, 0x100);
        b[0x3A..0x3C].copy_from_slice(&2u16.to_le_bytes());
        export(&mut b, 0x100, p.checksum, 0x300, 0x1234);
        export(
            &mut b,
            0x114,
            p.checksum,
            0x200,
            INFECTION_ZOMBIES_NAMESPACE,
        );
        let at = 0x200 + p.offset as usize;
        b[at..at + p.original.len()].copy_from_slice(p.original);
        b
    }

    fn unchanged(mut b: Vec<u8>) {
        let before = b.clone();
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::NotApplicable);
        assert_eq!(b, before);
    }

    #[test]
    fn patches_both_script_versions() {
        let mut b = fixture(P1B);
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::Patched);
        assert_eq!(
            &b[0x2B4..0x2BB],
            &[0x6B, 0xF1, 0x90, 0x3A, 0x5D, 0x08, 0x42]
        );
        let mut want = fixture(P1B);
        want[0x2B4..0x2BB].copy_from_slice(P1B.replacement);
        assert_eq!(b, want, "nothing else changes");

        let mut c = fixture(P1C);
        assert_eq!(patch_demon_within(&mut c), PatchOutcome::Patched);
        assert_eq!(
            &c[0x2C4..0x2CE],
            &[0x6B, 0xF1, 0x90, 0x3A, 0xBB, 0x09, 0x08, 0x51, 0x53, 0x0E]
        );
    }

    #[test]
    fn a_header_size_above_64_mib_is_left_alone() {
        let mut b = fixture(P1B);
        put32(&mut b, 0x28, gsc::MAX_SIZE + 1);
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x28, gsc::MAX_SIZE);
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::Patched);
    }

    #[test]
    fn a_second_run_is_a_no_op() {
        let mut b = fixture(P1B);
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::Patched);
        let once = b.clone();
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::AlreadyPatched);
        assert_eq!(b, once);
    }

    #[test]
    fn leaves_anything_unexpected_alone() {
        let mut b = fixture(P1B);
        b[7] = 0x1D;
        unchanged(b);
        let mut b = fixture(P1B);
        b[0] = 0x81;
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x28, 0x3F);
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x28, 0x40);
        unchanged(b);
        let mut b = fixture(P1B);
        b[0x3A..0x3C].copy_from_slice(&4097u16.to_le_bytes());
        unchanged(b);
        let mut b = fixture(P1B);
        b[0x3A..0x3C].copy_from_slice(&1u16.to_le_bytes());
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x114, 0xDEADBEEF);
        unchanged(b);
        let mut b = fixture(P1C);
        put32(&mut b, 0x100, P1B.checksum);
        put32(&mut b, 0x114, P1B.checksum);
        unchanged(b);
        let mut b = fixture(P1B);
        b[0x2B4 + 3] ^= 0xFF;
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x118, 0x400 - 0xD4);
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x10C, INFECTION_ZOMBIES_NAMESPACE);
        put32(&mut b, 0x104, 0x3FF);
        unchanged(b);
        let mut b = fixture(P1B);
        put32(&mut b, 0x10C, INFECTION_ZOMBIES_NAMESPACE);
        unchanged(b);
        let mut b = fixture(P1B);
        b.truncate(0x2B8);
        unchanged(b);
        let mut b = fixture(P1B);
        b.truncate(0x110);
        unchanged(b);
        unchanged(Vec::new());
        let mut b = fixture(P1B);
        b.truncate(0x3B);
        unchanged(b);
    }

    struct CountingCode<'a>(SliceCode<'a>, std::cell::Cell<usize>);

    impl Memory for CountingCode<'_> {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            self.1.set(self.1.get() + 1);
            self.0.read(addr, out)
        }
    }

    #[test]
    fn a_linked_script_costs_two_probes() {
        let mut b = fixture(P1B);
        put32(&mut b, 0x100, 0xDEAD_BEEF);
        put32(&mut b, 0x114, 0xDEAD_BEEF);
        let m = CountingCode(SliceCode(&mut b), std::cell::Cell::new(0));
        assert_eq!(
            plan_checked(&m, 0, || Some(0x400), || Some(0x400)).0,
            Plan::NotApplicable
        );
        assert_eq!(m.1.get(), 2);

        let mut b = fixture(P1B);
        let m = CountingCode(SliceCode(&mut b), std::cell::Cell::new(0));
        assert!(matches!(
            plan_checked(&m, 0, || Some(0x400), || Some(0x400)).0,
            Plan::Write { .. }
        ));
        assert_eq!(m.1.get(), 3);
    }

    #[test]
    fn the_last_offset_that_fits_is_patched() {
        let mut b = fixture(P1B);
        let off = 0x400 - P1B.min_size;
        put32(&mut b, 0x118, off);
        let at = (off + P1B.offset) as usize;
        b[at..at + 7].copy_from_slice(P1B.original);
        assert_eq!(patch_demon_within(&mut b), PatchOutcome::Patched);
        assert_eq!(&b[at..at + 7], P1B.replacement);
    }

    struct FakeCode {
        mem: std::rc::Rc<std::cell::RefCell<FakeMemory>>,
        protect_ok: bool,
        region: Option<usize>,
        asset: Option<u32>,
        writes: Vec<(usize, Vec<u8>)>,
    }

    impl Memory for FakeCode {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            self.mem.borrow().read(addr, out)
        }
    }

    impl GscCode for FakeCode {
        fn region_len(&self, base: usize) -> Option<usize> {
            self.region?.checked_sub(base.checked_sub(BASE)?)
        }
        fn asset_len(&self, base: usize) -> Option<u32> {
            self.asset?
                .checked_sub(u32::try_from(base.checked_sub(BASE)?).ok()?)
        }
        fn write_code(&mut self, at: usize, bytes: &[u8]) -> bool {
            if !self.protect_ok {
                return false;
            }
            self.writes.push((at, bytes.to_vec()));
            self.mem.borrow_mut().write(at, bytes);
            true
        }
    }

    const BASE: usize = 0x7000_0000;

    fn code(buf: &[u8]) -> FakeCode {
        let mut mem = FakeMemory::new();
        mem.map(BASE, buf);
        FakeCode {
            mem: std::rc::Rc::new(std::cell::RefCell::new(mem)),
            protect_ok: true,
            region: Some(buf.len()),
            asset: u32::try_from(buf.len()).ok(),
            writes: Vec::new(),
        }
    }

    #[test]
    fn the_hook_runs_the_original_first_and_returns_its_result() {
        let lock = Mutex::new(());
        let mut buf = fixture(P1B);
        buf[7] = 0x1D;
        let mut c = code(&buf);
        let mut calls = 0;
        let shared = c.mem.clone();
        let (result, outcome) = on_link(
            &mut c,
            &lock,
            BASE,
            || {
                calls += 1;
                shared.borrow_mut().write(BASE + 7, &[0x1B]);
                -5
            },
            &crate::protections::CountOnly,
        );
        assert_eq!((result, outcome, calls), (-5, PatchOutcome::Patched, 1));
        assert_eq!(c.writes, vec![(BASE + 0x2B4, P1B.replacement.to_vec())]);
    }

    #[test]
    fn campaign_fixes_reports_activity() {
        use crate::protections::activity::CFG_015;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let lock = Mutex::new(());
        let _ = CFG_015.take();
        for _ in 0..2 {
            let mut c = code(&fixture(P1B));
            assert_eq!(
                on_link(&mut c, &lock, BASE, || 0, &t).1,
                PatchOutcome::Patched
            );
        }
        let mut c = code(&fixture(P1B));
        c.region = Some(0x80);
        assert_eq!(
            on_link(&mut c, &lock, BASE, || 0, &t).1,
            PatchOutcome::NotApplicable
        );
        let mut c = code(&[0u8; 0x400]);
        assert_eq!(
            on_link(&mut c, &lock, BASE, || 0, &t).1,
            PatchOutcome::NotApplicable
        );
        let mut b = fixture(P1B);
        put32(&mut b, 0x100, 0xDEAD_BEEF);
        put32(&mut b, 0x114, 0xDEAD_BEEF);
        let mut c = code(&b);
        assert_eq!(
            on_link(&mut c, &lock, BASE, || 0, &t).1,
            PatchOutcome::NotApplicable
        );
        assert_eq!(counts(&CFG_015), (3, 2, 1, 0));
        assert_eq!(gsc_class(0), Some("gsc-header-outside-buffer"));
    }

    #[test]
    fn a_protect_failure_writes_nothing() {
        let lock = Mutex::new(());
        let buf = fixture(P1B);
        let mut c = code(&buf);
        c.protect_ok = false;
        let (r, o) = on_link(&mut c, &lock, BASE, || 1, &crate::protections::CountOnly);
        assert_eq!((r, o), (1, PatchOutcome::ProtectFailed));
        let mut now = vec![0u8; 0x400];
        c.mem.borrow().read(BASE, &mut now).unwrap();
        assert_eq!(now, buf);
    }

    #[test]
    fn a_null_buffer_only_runs_the_original() {
        let lock = Mutex::new(());
        let mut c = code(&fixture(P1B));
        let mut calls = 0;
        let (r, o) = on_link(
            &mut c,
            &lock,
            0,
            || {
                calls += 1;
                9
            },
            &crate::protections::CountOnly,
        );
        assert_eq!((r, o, calls), (9, PatchOutcome::NotApplicable, 1));
        assert!(c.writes.is_empty());
    }

    #[test]
    fn the_bound_is_clamped_to_the_buffer_region() {
        let lock = Mutex::new(());
        let buf = fixture(P1B);
        for region in [0x200, 0x200 + P1B.min_size as usize - 1] {
            let mut c = code(&buf);
            c.region = Some(region);
            let (_, o) = on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly);
            assert_eq!(o, PatchOutcome::NotApplicable, "{region:#x}");
            assert!(c.writes.is_empty());
        }
        for region in [0x110, 0x3F, 0] {
            let mut c = code(&buf);
            c.region = Some(region);
            assert_eq!(
                on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly).1,
                PatchOutcome::NotApplicable
            );
        }
        let mut c = code(&buf);
        c.region = None;
        assert_eq!(
            on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly).1,
            PatchOutcome::NotApplicable
        );
        for region in [0x200 + P1B.min_size as usize, 0x400, 0x10_0000] {
            let mut c = code(&buf);
            c.region = Some(region);
            assert_eq!(
                on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly).1,
                PatchOutcome::Patched,
                "{region:#x}"
            );
        }
    }

    #[test]
    fn the_header_bound_still_applies_in_a_larger_region() {
        let mut b = fixture(P1B);
        put32(&mut b, 0x28, 0x200);
        let m = SliceCode(&mut b);
        assert_eq!(
            plan_checked(&m, 0, || Some(0x400), || Some(0x400)).0,
            Plan::NotApplicable
        );
    }

    #[test]
    fn the_region_is_queried_only_for_a_candidate_script() {
        let asked = std::cell::Cell::new(0);
        let region = || {
            asked.set(asked.get() + 1);
            Some(0x400)
        };
        let len = || Some(0x400);
        let mut b = fixture(P1B);
        b[7] = 0x1D;
        assert_eq!(
            plan_checked(&SliceCode(&mut b), 0, region, len).0,
            Plan::NotApplicable
        );
        let mut b = fixture(P1B);
        b[0] = 0x81;
        assert_eq!(
            plan_checked(&SliceCode(&mut b), 0, region, len).0,
            Plan::NotApplicable
        );
        assert_eq!(asked.get(), 0);
        let mut b = fixture(P1B);
        assert!(matches!(
            plan_checked(&SliceCode(&mut b), 0, region, len).0,
            Plan::Write { .. }
        ));
        assert_eq!(asked.get(), 1);
    }

    #[test]
    fn only_a_readable_committed_region_gives_a_length() {
        use game_data::arxan::RegionInfo;
        let r = |committed, protect| {
            Some(RegionInfo {
                base: 0x1000,
                size: 0x3000,
                committed,
                protect,
            })
        };
        assert_eq!(region_len_of(r(true, 0x04), 0x1800), Some(0x2800));
        assert_eq!(region_len_of(r(true, 0x02), 0x1000), Some(0x3000));
        assert_eq!(region_len_of(r(true, 0x20), 0x3FFF), Some(1));
        for protect in [0x01, 0x104, 0x10, 0] {
            assert_eq!(
                region_len_of(r(true, protect), 0x1800),
                None,
                "{protect:#x}"
            );
        }
        assert_eq!(region_len_of(r(false, 0x04), 0x1800), None);
        assert_eq!(region_len_of(None, 0x1800), None);
        assert_eq!(region_len_of(r(true, 0x04), 0x4000), None);
        assert_eq!(region_len_of(r(true, 0x04), 0x0FFF), None);
    }

    fn needed() -> u32 {
        0x200 + P1B.min_size
    }

    #[test]
    fn asset_len_below_target_skips_patch() {
        let lock = Mutex::new(());
        let buf = fixture(P1B);
        for len in [needed() - 1, 0x200, 0x110, 0x3F, 0] {
            let mut c = code(&buf);
            c.asset = Some(len);
            let (_, o) = on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly);
            assert_eq!(o, PatchOutcome::NotApplicable, "{len:#x}");
            assert!(c.writes.is_empty());
        }
        let mut c = code(&buf);
        c.asset = Some(needed());
        assert_eq!(
            on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly).1,
            PatchOutcome::Patched
        );
    }

    #[test]
    fn missing_asset_record_skips_patch() {
        let lock = Mutex::new(());
        let buf = fixture(P1B);
        let mut c = code(&buf);
        c.asset = None;
        let (_, o) = on_link(&mut c, &lock, BASE, || 0, &crate::protections::CountOnly);
        assert_eq!(o, PatchOutcome::NotApplicable);
        assert!(c.writes.is_empty());
    }

    #[test]
    fn asset_len_is_one_of_three_bounds() {
        let n = needed();
        let run = |claimed: u32, region: u32, len: u32| {
            let mut b = fixture(P1B);
            put32(&mut b, 0x28, claimed);
            plan_checked(
                &SliceCode(&mut b),
                0,
                || Some(region as usize),
                || Some(len),
            )
            .0
        };
        let wide = 0x400;
        for (claimed, region, len) in [(n, wide, wide), (wide, n, wide), (wide, wide, n)] {
            assert!(
                matches!(run(claimed, region, len), Plan::Write { .. }),
                "{claimed:#x} {region:#x} {len:#x}"
            );
        }
        for (claimed, region, len) in [
            (n - 1, wide, wide),
            (wide, n - 1, wide),
            (wide, wide, n - 1),
            (n, n + 8, n - 1),
            (n + 8, n - 1, n),
            (n - 1, n, n + 8),
        ] {
            assert_eq!(
                run(claimed, region, len),
                Plan::NotApplicable,
                "{claimed:#x} {region:#x} {len:#x}"
            );
        }
    }

    #[test]
    fn the_asset_length_is_asked_only_for_a_target_script() {
        let asked = std::cell::Cell::new(0);
        let len = || {
            asked.set(asked.get() + 1);
            Some(0x400)
        };
        let mut b = fixture(P1B);
        put32(&mut b, 0x100, 0xDEAD_BEEF);
        put32(&mut b, 0x114, 0xDEAD_BEEF);
        assert_eq!(
            plan_checked(&SliceCode(&mut b), 0, || Some(0x400), len).0,
            Plan::NotApplicable
        );
        let mut b = fixture(P1B);
        b[7] = 0x1D;
        assert_eq!(
            plan_checked(&SliceCode(&mut b), 0, || Some(0x400), len).0,
            Plan::NotApplicable
        );
        assert_eq!(asked.get(), 0);
        let mut b = fixture(P1B);
        assert!(matches!(
            plan_checked(&SliceCode(&mut b), 0, || Some(0x400), len).0,
            Plan::Write { .. }
        ));
        assert_eq!(asked.get(), 1);
    }

    const POOLS: usize = 0x5000_0000;
    const ARRAY: usize = 0x6000_0000;

    fn pool(item_size: u32, count: u32, records: &[(u64, u32, u64)]) -> FakeMemory {
        let mut table = vec![0u8; (xasset::SCRIPT_PARSE_TREE + 1) * xasset::POOL_STRIDE];
        let e = xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE;
        table[e..e + 8].copy_from_slice(&(ARRAY as u64).to_le_bytes());
        table[e + 8..e + 12].copy_from_slice(&item_size.to_le_bytes());
        table[e + 12..e + 16].copy_from_slice(&count.to_le_bytes());
        let mut array = Vec::new();
        for &(name, len, buffer) in records {
            array.extend_from_slice(&name.to_le_bytes());
            array.extend_from_slice(&len.to_le_bytes());
            array.extend_from_slice(&[0; 4]);
            array.extend_from_slice(&buffer.to_le_bytes());
        }
        let mut mem = FakeMemory::new();
        mem.map(POOLS, &table);
        mem.map(ARRAY, &array);
        mem
    }

    const LIVE: &[(u64, u32, u64)] = &[
        (0x1111, 0x500, 0x7000_0000),
        (ARRAY as u64 + 0x30, 0, 0),
        (0x2222, 0x80, 0x7000_1000),
        (0x3333, 0x40, 0x7000_2000),
        (0x4444, 0x3F, 0x7000_3000),
        (0, 0, 0),
    ];

    #[test]
    fn script_len_finds_record_by_buffer() {
        let m = pool(0x18, 6, LIVE);
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), Some(0x500));
        assert_eq!(script_len(&m, POOLS, 0x7000_1000), Some(0x80));
        assert_eq!(script_len(&m, POOLS, 0x7000_2000), Some(0x40));
        assert_eq!(script_len(&m, POOLS, 0x7000_0004), None);
        assert_eq!(script_len(&m, POOLS, 0x7000_5000), None);
        assert_eq!(script_len(&m, POOLS, 0), None);
        assert_eq!(script_len(&m, POOLS, 0x7000_3000), None);
        let m = pool(0x18, 3, LIVE);
        assert_eq!(script_len(&m, POOLS, 0x7000_2000), None);
    }

    #[test]
    fn script_len_takes_the_first_record_for_a_buffer() {
        let m = pool(0x18, 2, &[(1, 0x100, 0x7000_0000), (2, 0x900, 0x7000_0000)]);
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), Some(0x100));
        let m = pool(0x18, 2, &[(1, 0x10, 0x7000_0000), (2, 0x900, 0x7000_0000)]);
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), None, "no fallthrough");
    }

    #[test]
    fn script_len_refuses_wrong_item_size() {
        for size in [0, 0x10, 0x17, 0x19, 0x20, u32::MAX] {
            let m = pool(size, 6, LIVE);
            assert_eq!(script_len(&m, POOLS, 0x7000_0000), None, "{size:#x}");
        }
    }

    #[test]
    fn script_len_refuses_oversized_count() {
        for count in [xasset::MAX_ITEMS + 1, 1 << 20, u32::MAX] {
            let m = pool(0x18, count, LIVE);
            assert_eq!(script_len(&m, POOLS, 0x7000_0000), None, "{count}");
        }
        let m = pool(0x18, xasset::MAX_ITEMS, LIVE);
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), None);
    }

    #[test]
    fn script_len_fails_closed_on_unreadable_memory() {
        assert_eq!(script_len(&FakeMemory::new(), POOLS, 0x7000_0000), None);
        let mut m = pool(0x18, 6, LIVE);
        let e = POOLS + xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE;
        m.write(e, &0x6100_0000u64.to_le_bytes());
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), None);
        m.write(e, &0u64.to_le_bytes());
        assert_eq!(script_len(&m, POOLS, 0x7000_0000), None);
        assert_eq!(
            script_len(&pool(0x18, 6, LIVE), usize::MAX, 0x7000_0000),
            None
        );
    }

    #[test]
    fn image_bounded_refuses_reads_outside_its_range() {
        let m = pool(0x18, 6, LIVE);
        let inside = ImageBounded {
            inner: &m,
            start: POOLS,
            len: 0x2000_0000 + 0x1000,
        };
        let mut b = [0u8; 8];
        assert!(inside.read(POOLS, &mut b).is_ok());
        assert!(inside.read(ARRAY, &mut b).is_ok());
        let mut flat = FakeMemory::new();
        flat.map(POOLS - 0x10, &[0u8; 0x2000]);
        let narrow = ImageBounded {
            inner: &flat,
            start: POOLS,
            len: 0x1000,
        };
        assert!(narrow.read(POOLS, &mut b).is_ok());
        assert!(narrow.read(POOLS + 0x1000 - 8, &mut b).is_ok());
        assert!(
            narrow.read(POOLS + 0x1000 - 7, &mut b).is_err(),
            "straddles the end"
        );
        assert!(narrow.read(POOLS - 1, &mut b).is_err());
        assert!(narrow.read(ARRAY, &mut b).is_err());
        assert!(narrow.read(usize::MAX - 3, &mut b).is_err(), "overflow");
        let outside = ImageBounded {
            inner: &m,
            start: POOLS,
            len: 0x1000,
        };
        assert_eq!(script_len(&outside, POOLS, 0x7000_0000), None);
    }

    mod pool_props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn script_len_never_panics(
                entry in prop::collection::vec(any::<u8>(), 0..40),
                array in prop::collection::vec(any::<u8>(), 0..0x100),
                base in any::<usize>(),
                pools in prop_oneof![Just(POOLS), any::<usize>()],
            ) {
                let mut mem = FakeMemory::new();
                let mut table = vec![0u8; (xasset::SCRIPT_PARSE_TREE + 1) * xasset::POOL_STRIDE];
                let e = xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE;
                let n = entry.len().min(table.len() - e);
                table[e..e + n].copy_from_slice(&entry[..n]);
                table[e..e + 8].copy_from_slice(&(ARRAY as u64).to_le_bytes());
                mem.map(POOLS, &table);
                mem.map(ARRAY, &array);
                if let Some(len) = script_len(&mem, pools, base) {
                    prop_assert!(len >= gsc::MIN_SIZE);
                }
            }
        }
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #[test]
            fn arbitrary_buffers_never_panic(
                mut bytes in prop::collection::vec(any::<u8>(), 0..0x200),
                ver in prop_oneof![Just(0x1Bu8), Just(0x1C), any::<u8>()],
            ) {
                if bytes.len() >= 8 {
                    bytes[..7].copy_from_slice(&gsc::MAGIC);
                    bytes[7] = ver;
                }
                let before = bytes.clone();
                let outcome = patch_demon_within(&mut bytes);
                if outcome != PatchOutcome::Patched {
                    prop_assert_eq!(bytes, before);
                }
            }

            #[test]
            fn mutated_fixtures_never_panic(
                at in 0usize..0x400, value in any::<u8>(), which in 0usize..2,
            ) {
                let mut b = fixture(&GSC_PATCHES[which]);
                b[at] = value;
                let _ = patch_demon_within(&mut b);
            }
        }
    }
}
