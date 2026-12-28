// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

use game_data::{Memory, MemoryExt, Unreadable};

pub const VMT_LEN: usize = game_data::layout::lobby_vmt::COPY_LEN;
pub const SLOT_INSTANT_MESSAGE: usize = game_data::layout::lobby_vmt::INSTANT_MESSAGE_SLOT;
pub const OBJ_VPTR_SLOT_OFFSET: usize = game_data::layout::lobby_vmt::OBJECT_FROM_DW_LOBBY;

pub struct Records {
    pub original: AtomicUsize,
    pub copy: AtomicPtr<c_void>,
    pub pending: AtomicUsize,
}

impl Records {
    pub const fn new() -> Self {
        Self {
            original: AtomicUsize::new(0),
            copy: AtomicPtr::new(core::ptr::null_mut()),
            pending: AtomicUsize::new(0),
        }
    }
}

impl Default for Records {
    fn default() -> Self {
        Self::new()
    }
}

pub trait VmtWriter {
    fn write_ptr(&mut self, addr: usize, value: usize);
    /// The object may be rebuilt between the probe's read and this call, hence a CAS.
    fn compare_swap(&mut self, addr: usize, expected: usize, new: usize) -> bool;
    /// Never freed: a game thread may be dispatching through it at any time.
    fn leak_table(&mut self, table: [usize; VMT_LEN]) -> usize;
}

pub fn apply(
    records: &Records,
    mem: &impl Memory,
    w: &mut impl VmtWriter,
    dw_lobby: usize,
    replacement: usize,
) -> Result<(), Unreadable> {
    let (slot, vmt) = resolve(mem, dw_lobby)?;
    let vmt = nonnull(vmt)?;
    let mut table = [0usize; VMT_LEN];
    for (k, e) in table.iter_mut().enumerate() {
        *e = mem.ptr(vmt.wrapping_add(k.wrapping_mul(core::mem::size_of::<usize>())))?;
    }
    if let Some(e) = table.get_mut(SLOT_INSTANT_MESSAGE) {
        *e = replacement;
    }
    let copy = w.leak_table(table);
    records.original.store(vmt, Ordering::Relaxed);
    records.copy.store(copy as *mut c_void, Ordering::Relaxed);
    w.write_ptr(slot, copy);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Recheck {
    Unchanged,
    Reapplied,
    Pending,
    Elsewhere(usize),
    Unreadable,
}

/// Only the table we copied from is re-claimed; anything else would be overwriting a guess.
pub fn vmt_slot_needs_reapply(current: usize, ours: usize, original: usize) -> bool {
    current != ours && original == current
}

/// Puts the existing copy back when the object holds the game's table again. The write needs the
/// same sighting on two consecutive calls: MSVC destructors reset the vptr to the class table, so
/// a single sighting may be an object being freed.
pub fn recheck(
    records: &Records,
    mem: &impl Memory,
    w: &mut impl VmtWriter,
    dw_lobby: usize,
) -> Recheck {
    let original = records.original.load(Ordering::Relaxed);
    let copy = records.copy.load(Ordering::Relaxed) as usize;
    if original == 0 || copy == 0 {
        return Recheck::Unchanged;
    }
    let Ok((slot, current)) = resolve(mem, dw_lobby) else {
        records.pending.store(0, Ordering::Relaxed);
        return Recheck::Unreadable;
    };
    if vmt_slot_needs_reapply(current, copy, original) {
        if records.pending.swap(slot, Ordering::Relaxed) != slot {
            return Recheck::Pending;
        }
        records.pending.store(0, Ordering::Relaxed);
        if !w.compare_swap(slot, original, copy) {
            return Recheck::Unchanged;
        }
        return Recheck::Reapplied;
    }
    records.pending.store(0, Ordering::Relaxed);
    if current == copy {
        Recheck::Unchanged
    } else {
        Recheck::Elsewhere(current)
    }
}

pub fn guarded_recheck(
    lc: &crate::lifecycle::Lifecycle,
    f: impl FnOnce() -> Recheck,
) -> Option<Recheck> {
    let _g = lc.try_guard()?;
    Some(f())
}

fn resolve(mem: &impl Memory, dw_lobby: usize) -> Result<(usize, usize), Unreadable> {
    let obj = nonnull(mem.ptr(dw_lobby)?)?;
    let slot = nonnull(mem.ptr(obj.wrapping_add(OBJ_VPTR_SLOT_OFFSET))?)?;
    Ok((slot, mem.ptr(slot)?))
}

fn nonnull(p: usize) -> Result<usize, Unreadable> {
    if p == 0 {
        Err(Unreadable { addr: 0 })
    } else {
        Ok(p)
    }
}

// NET-019: Instant messages sent straight to the lobby handler.
pub unsafe extern "system" fn global_instant_message(
    _this: usize,
    _sender_id: u64,
    _sender_name: *const c_char,
    _msg: usize,
    _size: u32,
) -> u8 {
    #[cfg(windows)]
    report_global_instant(&crate::protections::LiveTelemetry);
    0
}

pub fn report_global_instant(t: &impl crate::protections::Telemetry) {
    crate::protections::activity::NET_019.acted(0, t);
}

#[cfg(windows)]
pub use sys::{apply_vmt_hooks, recheck_vmt};

#[cfg(windows)]
mod sys {
    use super::*;

    struct Direct;

    impl VmtWriter for Direct {
        fn write_ptr(&mut self, addr: usize, value: usize) {
            // SAFETY: `addr` is the lobby object's vptr slot, a heap qword just read via the probe.
            unsafe { (addr as *mut usize).write_unaligned(value) };
        }
        fn compare_swap(&mut self, addr: usize, expected: usize, new: usize) -> bool {
            use core::sync::atomic::AtomicUsize;
            if !addr.is_multiple_of(core::mem::align_of::<usize>()) {
                return false;
            }
            // SAFETY: aligned, just probed under the lifecycle lock; a CAS tolerates game stores.
            unsafe { AtomicUsize::from_ptr(addr as *mut usize) }
                .compare_exchange(expected, new, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
        }
        fn leak_table(&mut self, table: [usize; VMT_LEN]) -> usize {
            Box::leak(Box::new(table)).as_mut_ptr() as usize
        }
    }

    /// False only before the build is resolved; an unreadable lobby object faults instead.
    pub fn apply_vmt_hooks() -> bool {
        let Some(game) = crate::state::GAME.get() else {
            return false;
        };
        let dw = game.addr(game_data::addr::DW_LOBBY);
        let replacement = global_instant_message as *const () as usize;
        if apply(
            &crate::state::LOBBY_VMT,
            &crate::mem::ProbedMemory,
            &mut Direct,
            dw,
            replacement,
        )
        .is_err()
        {
            crate::mem::raise_access_violation("lobby VMT: lobby object not readable");
        }
        true
    }

    pub fn recheck_vmt() -> Option<Recheck> {
        let game = crate::state::GAME.get()?;
        guarded_recheck(&crate::state::LIFECYCLE, || {
            recheck(
                &crate::state::LOBBY_VMT,
                &crate::mem::ProbedMemory,
                &mut Direct,
                game.addr(game_data::addr::DW_LOBBY),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::memory::fake::FakeMemory;

    const DW: usize = 0x9B35878;
    const OBJ: usize = 0x5000_0000;
    const SLOT: usize = 0x6000_0000;
    const VMT: usize = 0x7000_0000;
    const COPY: usize = 0x8000_0000;
    const REPL: usize = 0xABCD;

    #[derive(Default)]
    struct W {
        writes: Vec<(usize, usize)>,
        leaked: Option<[usize; VMT_LEN]>,
        cas_loses: bool,
        cas_seen: Vec<(usize, usize, usize)>,
    }
    impl VmtWriter for W {
        fn write_ptr(&mut self, a: usize, v: usize) {
            self.writes.push((a, v));
        }
        fn compare_swap(&mut self, a: usize, e: usize, v: usize) -> bool {
            self.cas_seen.push((a, e, v));
            if self.cas_loses {
                return false;
            }
            self.writes.push((a, v));
            true
        }
        fn leak_table(&mut self, t: [usize; VMT_LEN]) -> usize {
            self.leaked = Some(t);
            COPY
        }
    }

    fn world() -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(DW, &OBJ.to_le_bytes());
        let mut obj = vec![0u8; OBJ_VPTR_SLOT_OFFSET + 8];
        obj[OBJ_VPTR_SLOT_OFFSET..].copy_from_slice(&SLOT.to_le_bytes());
        m.map(OBJ, &obj);
        m.map(SLOT, &VMT.to_le_bytes());
        let table: Vec<u8> = (0..VMT_LEN)
            .flat_map(|k| (0x1000 + k).to_le_bytes())
            .collect();
        m.map(VMT, &table);
        m
    }

    #[test]
    fn apply_copies_51_entries_replaces_slot_24_and_records() {
        assert_eq!(VMT_LEN, 51);
        assert_eq!(VMT_LEN, game_data::layout::lobby_vmt::COPY_LEN);
        assert_eq!(
            (VMT_LEN - 1) * 8,
            0x190,
            "the highest offset the game calls"
        );
        let r = Records::new();
        let mut w = W::default();
        apply(&r, &world(), &mut w, DW, REPL).unwrap();
        let t = w.leaked.unwrap();
        assert_eq!(t[50], 0x1000 + 50, "slot 50 is copied");
        for (k, &v) in t.iter().enumerate() {
            if k == SLOT_INSTANT_MESSAGE {
                assert_eq!(v, REPL);
            } else {
                assert_eq!(v, 0x1000 + k, "entry {k}");
            }
        }
        assert_eq!(w.writes, vec![(SLOT, COPY)]);
        assert_eq!(r.original.load(Ordering::Relaxed), VMT);
        assert_eq!(r.copy.load(Ordering::Relaxed) as usize, COPY);
    }

    #[test]
    fn apply_with_null_or_unmapped_object_errs_without_writing() {
        for null_at in [DW, OBJ + OBJ_VPTR_SLOT_OFFSET, SLOT] {
            let mut m = world();
            m.write(null_at, &0usize.to_le_bytes());
            let r = Records::new();
            let mut w = W::default();
            assert!(apply(&r, &m, &mut w, DW, REPL).is_err(), "{null_at:#x}");
            assert!(w.writes.is_empty() && w.leaked.is_none());
            assert_eq!(r.original.load(Ordering::Relaxed), 0);
        }
        let r = Records::new();
        let mut w = W::default();
        assert!(apply(&r, &FakeMemory::new(), &mut w, DW, REPL).is_err());
    }

    fn applied() -> (Records, FakeMemory) {
        let r = Records::new();
        let mut m = world();
        let mut w = W::default();
        apply(&r, &m, &mut w, DW, REPL).unwrap();
        m.write(SLOT, &COPY.to_le_bytes());
        (r, m)
    }

    fn check(r: &Records, m: &FakeMemory, w: &mut W) -> Recheck {
        recheck(r, m, w, DW)
    }

    #[test]
    fn nothing_is_put_back_before_a_copy_exists() {
        let mut m = world();
        m.write(SLOT, &VMT.to_le_bytes());
        for (original, copy) in [(VMT, 0), (0, COPY)] {
            let r = Records::new();
            r.original.store(original, Ordering::Relaxed);
            r.copy.store(copy as *mut c_void, Ordering::Relaxed);
            let mut w = W::default();
            for _ in 0..3 {
                assert_eq!(check(&r, &m, &mut w), Recheck::Unchanged);
            }
            assert!(w.writes.is_empty());
        }
    }

    #[test]
    fn a_single_sighting_of_the_games_table_does_not_write() {
        let (r, mut m) = applied();
        m.write(SLOT, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        assert!(w.writes.is_empty());
        assert_eq!(check(&r, &m, &mut w), Recheck::Reapplied);
        assert_eq!(w.writes, vec![(SLOT, COPY)]);
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        assert_eq!(w.writes.len(), 1);
    }

    #[test]
    fn a_different_slot_or_a_gap_resets_the_count() {
        let (r, mut m) = applied();
        m.write(SLOT, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        let (obj2, slot2) = (0x5100_0000usize, 0x6100_0000usize);
        m.write(DW, &obj2.to_le_bytes());
        let mut obj = vec![0u8; OBJ_VPTR_SLOT_OFFSET + 8];
        obj[OBJ_VPTR_SLOT_OFFSET..].copy_from_slice(&slot2.to_le_bytes());
        m.map(obj2, &obj);
        m.map(slot2, &VMT.to_le_bytes());
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        m.write(DW, &OBJ.to_le_bytes());
        m.write(SLOT, &COPY.to_le_bytes());
        assert_eq!(check(&r, &m, &mut w), Recheck::Unchanged);
        m.write(SLOT, &VMT.to_le_bytes());
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        assert!(w.writes.is_empty());
    }

    #[test]
    fn an_unreadable_gap_resets_the_count() {
        let (r, mut m) = applied();
        m.write(SLOT, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        m.write(OBJ + OBJ_VPTR_SLOT_OFFSET, &0usize.to_le_bytes());
        assert_eq!(check(&r, &m, &mut w), Recheck::Unreadable);
        m.write(OBJ + OBJ_VPTR_SLOT_OFFSET, &SLOT.to_le_bytes());
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        assert!(w.writes.is_empty());
    }

    #[test]
    fn reapply_is_a_compare_and_swap_that_a_lost_race_cancels() {
        let (r, mut m) = applied();
        m.write(SLOT, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        w.cas_loses = true;
        assert_eq!(check(&r, &m, &mut w), Recheck::Unchanged);
        assert!(w.writes.is_empty());
        assert_eq!(w.cas_seen, vec![(SLOT, VMT, COPY)]);
        w.cas_loses = false;
        assert_eq!(check(&r, &m, &mut w), Recheck::Pending);
        assert_eq!(check(&r, &m, &mut w), Recheck::Reapplied);
        assert_eq!(w.writes, vec![(SLOT, COPY)]);
    }

    #[test]
    fn guarded_recheck_skips_when_the_lock_is_busy() {
        use crate::lifecycle::Lifecycle;
        let lc = Lifecycle::new();
        let mut calls = 0;
        assert_eq!(
            guarded_recheck(&lc, || {
                calls += 1;
                Recheck::Unchanged
            }),
            Some(Recheck::Unchanged)
        );
        {
            let _held = lc.lock.lock().unwrap();
            assert_eq!(
                guarded_recheck(&lc, || {
                    calls += 1;
                    Recheck::Unchanged
                }),
                None
            );
        }
        assert_eq!(calls, 1);
    }

    #[test]
    fn rebuilt_object_with_original_slot_is_reapplied() {
        assert!(vmt_slot_needs_reapply(VMT, COPY, VMT));
        let (r, mut m) = applied();
        m.write(SLOT, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Pending);
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Reapplied);
        assert_eq!(w.writes, vec![(SLOT, COPY)]);
        let (r, mut m) = applied();
        let (obj2, slot2) = (0x5100_0000usize, 0x6100_0000usize);
        m.write(DW, &obj2.to_le_bytes());
        let mut obj = vec![0u8; OBJ_VPTR_SLOT_OFFSET + 8];
        obj[OBJ_VPTR_SLOT_OFFSET..].copy_from_slice(&slot2.to_le_bytes());
        m.map(obj2, &obj);
        m.map(slot2, &VMT.to_le_bytes());
        let mut w = W::default();
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Pending);
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Reapplied);
        assert_eq!(w.writes, vec![(slot2, COPY)]);
    }

    #[test]
    fn slot_already_ours_is_left() {
        assert!(!vmt_slot_needs_reapply(COPY, COPY, VMT));
        let (r, m) = applied();
        let mut w = W::default();
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Unchanged);
        assert!(w.writes.is_empty());
    }

    #[test]
    fn slot_pointing_elsewhere_is_left_alone() {
        assert!(!vmt_slot_needs_reapply(0x1234, COPY, VMT));
        let (r, mut m) = applied();
        m.write(SLOT, &0x1234usize.to_le_bytes());
        let mut w = W::default();
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Elsewhere(0x1234));
        assert!(w.writes.is_empty());
    }

    #[test]
    fn recheck_never_writes_through_an_unreadable_chain_or_when_not_installed() {
        let (r, mut m) = applied();
        m.write(OBJ + OBJ_VPTR_SLOT_OFFSET, &0usize.to_le_bytes());
        let mut w = W::default();
        assert_eq!(recheck(&r, &m, &mut w, DW), Recheck::Unreadable);
        assert_eq!(
            recheck(&r, &FakeMemory::new(), &mut w, DW),
            Recheck::Unreadable
        );
        assert_eq!(
            recheck(&Records::new(), &world(), &mut w, DW),
            Recheck::Unchanged
        );
        assert!(w.writes.is_empty());
    }

    #[test]
    fn vmt_reports_activity() {
        use crate::protections::activity::NET_019;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = NET_019.take();
        report_global_instant(&t);
        assert_eq!(counts(&NET_019), (1, 0, 1, 0));
    }

    #[test]
    fn global_instant_message_blocks() {
        // SAFETY: ignores every argument.
        let r = unsafe { global_instant_message(0, 1, core::ptr::null(), 0, 5) };
        assert_eq!(r, 0);
    }

    type SlotFn = unsafe extern "system" fn(usize, u64, *const c_char, usize, u32) -> u8;

    std::thread_local! {
        static DISPATCHED: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
    }

    unsafe extern "system" fn game_slot_24(
        _this: usize,
        _sender_id: u64,
        _sender_name: *const c_char,
        _msg: usize,
        _size: u32,
    ) -> u8 {
        DISPATCHED.with(|d| d.set(d.get() + 1));
        1
    }

    fn applied_slot_24() -> SlotFn {
        let game_entry = game_slot_24 as SlotFn as usize;
        let mut m = world();
        m.write(
            VMT + SLOT_INSTANT_MESSAGE * core::mem::size_of::<usize>(),
            &game_entry.to_le_bytes(),
        );
        let r = Records::new();
        let mut w = W::default();
        let ours = global_instant_message as SlotFn as usize;
        apply(&r, &m, &mut w, DW, ours).unwrap();
        let copy = w.leaked.unwrap();
        assert_eq!(w.writes, vec![(SLOT, COPY)], "the object now uses the copy");
        let entry = copy[SLOT_INSTANT_MESSAGE];
        assert_eq!(entry, ours, "slot 24 of the copy is the replacement");
        for (k, &v) in copy.iter().enumerate() {
            if k != SLOT_INSTANT_MESSAGE {
                assert_eq!(v, 0x1000 + k, "slot {k} is the game's");
            }
        }
        // SAFETY: `entry` was just checked to be `global_instant_message`, of type `SlotFn`.
        unsafe { core::mem::transmute::<usize, SlotFn>(entry) }
    }

    proptest::proptest! {
        #[test]
        fn slot_24_blocks_every_demonware_im(
            sender: u64,
            size: u32,
            body in proptest::collection::vec(proptest::num::u8::ANY, 0..64),
        ) {
            let slot = applied_slot_24();
            DISPATCHED.with(|d| d.set(0));
            // SAFETY: the replacement ignores every argument; nothing is dereferenced.
            let r = unsafe { slot(OBJ, sender, core::ptr::null(), body.as_ptr() as usize, size) };
            proptest::prop_assert_eq!(r, 0);
            proptest::prop_assert_eq!(DISPATCHED.with(|d| d.get()), 0);
        }
    }

    #[test]
    fn demonware_im_route_blocked_end_to_end() {
        let slot = applied_slot_24();
        DISPATCHED.with(|d| d.set(0));
        let cases = [
            (0x7Bu8, 8u32),
            (0x66, 0x400),
            (0x68, 0xFFE),
            (0x00, 0),
            (0xFF, u32::MAX),
        ];
        for (ty, size) in cases {
            let body = [b'1', ty, 0, 0, 1, 2, 3, 4];
            // SAFETY: the replacement ignores every argument.
            let res = unsafe {
                slot(
                    OBJ,
                    0x0110_0001_0000_0001,
                    c"x".as_ptr(),
                    body.as_ptr() as usize,
                    size,
                )
            };
            assert_eq!(res, 0, "type {ty:#x}");
        }
        assert_eq!(
            DISPATCHED.with(|d| d.get()),
            0,
            "the dispatcher was never reached"
        );
    }

    #[test]
    fn demonware_datagram_transport_untouched() {
        use game_data::layout::netadr;
        use netauth::geometry::{Transport, dg_limit};
        use netauth_engine::seal::transport_of;
        let mut adr = [0u8; netadr::SIZE];
        adr[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&netadr::TYPE_DEMONWARE.to_le_bytes());
        assert_eq!(transport_of(&adr), Some(Transport::Demonware));
        assert_eq!(dg_limit(Transport::Demonware), 1251);
        adr[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&netadr::TYPE_IP.to_le_bytes());
        assert_eq!(transport_of(&adr), Some(Transport::Ip));
    }
}
