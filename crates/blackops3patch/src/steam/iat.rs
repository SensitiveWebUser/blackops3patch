// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const PF_FASTFAIL_AVAILABLE: u32 = 23;
pub const FUNCTION: &[u8] = b"IsProcessorFeaturePresent";

// STEAM-006: Bad input ending the game without a crash record.
pub fn must_fault(feature: u32) -> bool {
    feature == PF_FASTFAIL_AVAILABLE
}

pub trait IatMemory {
    fn read(&self, slot: usize) -> usize;
    fn protect_rw(&self, slot: usize) -> Option<u32>;
    fn write(&self, slot: usize, value: usize);
    fn restore(&self, slot: usize, old: u32);
}

pub fn detour_iat_ptr(slot: Option<usize>, new_fn: usize, mem: &impl IatMemory) -> usize {
    let Some(slot) = slot.filter(|&s| s != 0) else {
        return 0;
    };
    let current = mem.read(slot);
    if current == new_fn || current == 0 {
        return 0;
    }
    let Some(old) = mem.protect_rw(slot) else {
        return 0;
    };
    let prev = mem.read(slot);
    mem.write(slot, new_fn);
    mem.restore(slot, old);
    prev
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Slot {
        value: Cell<usize>,
        protect_ok: bool,
        log: RefCell<Vec<&'static str>>,
    }

    impl Slot {
        fn new(v: usize) -> Self {
            Self {
                value: Cell::new(v),
                protect_ok: true,
                log: RefCell::new(Vec::new()),
            }
        }
    }

    const AT: usize = 0x40_1000;

    impl IatMemory for Slot {
        fn read(&self, slot: usize) -> usize {
            assert_eq!(slot, AT);
            self.value.get()
        }
        fn protect_rw(&self, _: usize) -> Option<u32> {
            self.log.borrow_mut().push("rw");
            self.protect_ok.then_some(0x02)
        }
        fn write(&self, _: usize, v: usize) {
            self.value.set(v);
        }
        fn restore(&self, _: usize, old: u32) {
            assert_eq!(old, 0x02);
            self.log.borrow_mut().push("restore");
        }
    }

    #[test]
    fn detour_swaps_and_returns_the_previous_value() {
        let s = Slot::new(0x1111);
        assert_eq!(detour_iat_ptr(Some(AT), 0x2222, &s), 0x1111);
        assert_eq!(s.value.get(), 0x2222);
        assert_eq!(*s.log.borrow(), ["rw", "restore"]);
        assert_eq!(detour_iat_ptr(Some(AT), 0x2222, &s), 0);
    }

    #[test]
    fn detour_refuses_null_missing_and_unprotectable_slots() {
        let s = Slot::new(0);
        assert_eq!(detour_iat_ptr(Some(AT), 0x2222, &s), 0);
        assert_eq!(s.value.get(), 0);
        assert_eq!(detour_iat_ptr(None, 0x2222, &s), 0);
        let mut s = Slot::new(0x1111);
        s.protect_ok = false;
        assert_eq!(detour_iat_ptr(Some(AT), 0x2222, &s), 0);
        assert_eq!(s.value.get(), 0x1111);
    }

    #[test]
    fn only_fastfail_faults() {
        assert!(must_fault(23));
        for f in (0..23).chain(24..64).chain([u32::MAX]) {
            assert!(!must_fault(f), "{f}");
        }
    }
}
