// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreadable {
    pub addr: usize,
}

impl core::fmt::Display for Unreadable {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "unreadable memory at 0x{:016X}", self.addr)
    }
}

pub trait Memory {
    fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable>;
}

pub trait MemoryExt: Memory {
    fn read_array<const N: usize>(&self, a: usize) -> Result<[u8; N], Unreadable> {
        let mut b = [0u8; N];
        self.read(a, &mut b)?;
        Ok(b)
    }
    fn u8(&self, a: usize) -> Result<u8, Unreadable> {
        self.read_array(a).map(u8::from_le_bytes)
    }
    fn u16(&self, a: usize) -> Result<u16, Unreadable> {
        self.read_array(a).map(u16::from_le_bytes)
    }
    fn u32(&self, a: usize) -> Result<u32, Unreadable> {
        self.read_array(a).map(u32::from_le_bytes)
    }
    fn i32(&self, a: usize) -> Result<i32, Unreadable> {
        self.read_array(a).map(i32::from_le_bytes)
    }
    fn u64(&self, a: usize) -> Result<u64, Unreadable> {
        self.read_array(a).map(u64::from_le_bytes)
    }
    fn ptr(&self, a: usize) -> Result<usize, Unreadable> {
        self.read_array(a).map(usize::from_le_bytes)
    }
}

impl<M: Memory + ?Sized> MemoryExt for M {}

pub struct MappedImage<'m, M: Memory> {
    pub mem: &'m M,
    pub base: usize,
}

impl<M: Memory> pe::Source for MappedImage<'_, M> {
    fn read_at(&self, offset: usize, out: &mut [u8]) -> bool {
        match self.base.checked_add(offset) {
            Some(addr) => self.mem.read(addr, out).is_ok(),
            None => false,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod fake {
    use super::{Memory, Unreadable};
    use std::collections::BTreeMap;

    #[derive(Default, Debug)]
    pub struct FakeMemory {
        regions: BTreeMap<usize, Vec<u8>>,
    }

    impl FakeMemory {
        pub fn new() -> Self {
            Self::default()
        }

        pub fn map(&mut self, addr: usize, bytes: &[u8]) {
            let end = addr.checked_add(bytes.len());
            assert!(
                end.is_some(),
                "mapping at {addr:#X} wraps the address space"
            );
            let end = end.unwrap_or(usize::MAX);
            if let Some((start, region)) = self.regions.range(..addr).next_back() {
                let prev_end = start.saturating_add(region.len());
                assert!(
                    prev_end <= addr,
                    "mapping at {addr:#X} overlaps the one at {start:#X}"
                );
            }
            if let Some((&start, _)) = self.regions.range(addr..).next() {
                assert!(
                    start >= end && start != addr,
                    "mapping at {addr:#X} overlaps the one at {start:#X}"
                );
            }
            self.regions.insert(addr, bytes.to_vec());
        }

        pub fn write(&mut self, addr: usize, bytes: &[u8]) {
            for (i, b) in bytes.iter().enumerate() {
                let Some(a) = addr.checked_add(i) else { return };
                if let Some((start, region)) = self.regions.range_mut(..=a).next_back()
                    && let Some(slot) = a.checked_sub(*start).and_then(|o| region.get_mut(o))
                {
                    *slot = *b;
                }
            }
        }

        fn byte(&self, a: usize) -> Option<u8> {
            let (start, region) = self.regions.range(..=a).next_back()?;
            region.get(a.checked_sub(*start)?).copied()
        }
    }

    impl Memory for FakeMemory {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
            for (i, o) in out.iter_mut().enumerate() {
                let a = addr.checked_add(i).ok_or(Unreadable { addr })?;
                *o = self.byte(a).ok_or(Unreadable { addr: a })?;
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeMemory;
    use super::*;

    #[test]
    fn fake_memory_reads_mapped_bytes_and_rejects_unmapped() {
        let mut m = FakeMemory::new();
        m.map(0x1000, &[0x78, 0x56, 0x34, 0x12]);
        assert_eq!(m.u32(0x1000), Ok(0x1234_5678));
        assert_eq!(m.u32(0x1002), Err(Unreadable { addr: 0x1004 }));
    }

    #[test]
    fn adjacent_mappings_are_allowed_and_overlapping_ones_panic() {
        let mut m = FakeMemory::new();
        m.map(0x1000, &[0; 0x10]);
        m.map(0x1010, &[0; 0x10]);
        m.map(0x0FF0, &[0; 0x10]);
        for (addr, len) in [
            (0x1000, 1),
            (0x100F, 1),
            (0x0FF8, 0x10),
            (0x101F, 4),
            (0x0F00, 0x200),
        ] {
            let mut copy = FakeMemory::new();
            copy.map(0x0FF0, &[0; 0x10]);
            copy.map(0x1000, &[0; 0x10]);
            copy.map(0x1010, &[0; 0x10]);
            let hit = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                copy.map(addr, &vec![0; len]);
            }));
            assert!(hit.is_err(), "{addr:#X}+{len:#X} should overlap");
        }
    }

    #[test]
    fn write_changes_only_mapped_bytes() {
        let mut m = FakeMemory::new();
        m.map(0x1000, &[0; 4]);
        m.write(0x0FFE, &[1, 2, 3, 4, 5, 6, 7, 8]);
        let mut out = [0u8; 4];
        m.read(0x1000, &mut out).unwrap();
        assert_eq!(out, [3, 4, 5, 6]);
        assert_eq!(m.u8(0x0FFF), Err(Unreadable { addr: 0x0FFF }));
        assert_eq!(m.u8(0x1004), Err(Unreadable { addr: 0x1004 }));
    }

    #[test]
    fn a_read_may_straddle_two_adjacent_mappings() {
        let mut m = FakeMemory::new();
        m.map(0x1000, &[0x11, 0x22]);
        m.map(0x1002, &[0x33, 0x44]);
        assert_eq!(m.u32(0x1000), Ok(0x4433_2211));
        assert_eq!(m.u16(0x1001), Ok(0x3322));
    }
}
