// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::memory::{MappedImage, Memory};
use contracts::game_build::{GameBuild, identify};

fn image<M: Memory>(mem: &M, base: usize) -> Option<MappedImage<'_, M>> {
    (base != 0).then_some(MappedImage { mem, base })
}

pub fn detect<M: Memory>(mem: &M, base: usize) -> Option<GameBuild> {
    let ids = pe::header_ids(&image(mem, base)?)?;
    identify(ids.time_date_stamp, ids.size_of_image)
}

pub fn report_ids<M: Memory>(mem: &M, base: usize) -> Option<pe::HeaderIds> {
    pe::header_ids_lenient(&image(mem, base)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::fake::FakeMemory;
    use contracts::game_build::GameBuild::September2026;

    const BASE: usize = 0x1_4000_0000;
    const TS: u32 = 0x6A7B6355;
    const SIZE: u32 = 0x1D75BC00;

    fn image(ts: u32, size: u32, entry: u32, sig: &[u8; 4], machine: u16, lfanew: i32) -> Vec<u8> {
        let mut b = vec![0u8; 0x200];
        b[0..2].copy_from_slice(b"MZ");
        b[0x3C..0x40].copy_from_slice(&lfanew.to_le_bytes());
        let nt = 0x80;
        b[nt..nt + 4].copy_from_slice(sig);
        b[nt + 4..nt + 6].copy_from_slice(&machine.to_le_bytes());
        b[nt + 8..nt + 12].copy_from_slice(&ts.to_le_bytes());
        b[nt + 24..nt + 26].copy_from_slice(&0x20Bu16.to_le_bytes());
        b[nt + 24 + 16..nt + 24 + 20].copy_from_slice(&entry.to_le_bytes());
        b[nt + 24 + 56..nt + 24 + 60].copy_from_slice(&size.to_le_bytes());
        b
    }

    fn mem(bytes: &[u8]) -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(BASE, bytes);
        m
    }

    fn good(ts: u32, size: u32, entry: u32) -> FakeMemory {
        mem(&image(ts, size, entry, b"PE\0\0", 0x8664, 0x80))
    }

    #[test]
    fn retail_and_dump_fingerprints_with_any_entry_point() {
        for entry in [0, 0x02BD40FC, 0x02BD334C, 0xDEADBEEF] {
            assert_eq!(detect(&good(0x693D731E, 0x1D74AC00, entry), BASE), None);
            assert_eq!(detect(&good(0x693D731E, 0x1D74B000, entry), BASE), None);
            assert_eq!(
                detect(&good(0x6A7B6355, 0x1D75BC00, entry), BASE),
                Some(September2026)
            );
            assert_eq!(
                detect(&good(0x6A7B6355, 0x1D75C000, entry), BASE),
                Some(September2026)
            );
        }
    }

    #[test]
    fn near_misses_are_unknown() {
        assert_eq!(detect(&good(TS, SIZE, 0), BASE), Some(September2026));
        assert_eq!(detect(&good(TS + 1, SIZE, 0), BASE), None, "timestamp");
        assert_eq!(detect(&good(TS, SIZE + 0x1000, 0), BASE), None, "size");
        let m = good(0x11111111, 0x22222000, 0);
        assert_eq!(detect(&m, BASE), None);
        assert!(report_ids(&m, BASE).is_some(), "the header still parses");
    }

    #[test]
    fn base_zero_is_unknown_without_reading() {
        let m = FakeMemory::new();
        assert_eq!(detect(&m, 0), None);
        assert_eq!(report_ids(&m, 0), None);
    }

    #[test]
    fn unreadable_memory_is_unknown_not_a_fault() {
        let m = FakeMemory::new();
        assert_eq!(detect(&m, BASE), None);
        assert_eq!(report_ids(&m, BASE), None);
        let whole = image(TS, SIZE, 0, b"PE\0\0", 0x8664, 0x80);
        assert_eq!(detect(&mem(&whole), BASE), Some(September2026));
        let mut short = whole;
        short.truncate(0x98 + 50);
        assert_eq!(detect(&mem(&short), BASE), None);
    }

    #[test]
    fn report_ids_is_lenient_where_detect_is_strict() {
        assert_eq!(detect(&good(TS, SIZE, 0x1234), BASE), Some(September2026));
        let bad_sig = mem(&image(TS, SIZE, 0x1234, b"XX\0\0", 0x8664, 0x80));
        assert_eq!(detect(&bad_sig, BASE), None);
        let ids = report_ids(&bad_sig, BASE).unwrap();
        assert_eq!(
            (ids.time_date_stamp, ids.size_of_image, ids.entry_point),
            (TS, SIZE, 0x1234)
        );
        let i386 = mem(&image(TS, SIZE, 0, b"PE\0\0", 0x014C, 0x80));
        assert_eq!(detect(&i386, BASE), None);
        assert!(report_ids(&i386, BASE).is_some());
    }

    #[test]
    fn non_positive_e_lfanew_is_rejected_by_both() {
        assert_eq!(detect(&good(TS, SIZE, 0), BASE), Some(September2026));
        for lfanew in [0, -1, i32::MIN] {
            let m = mem(&image(TS, SIZE, 0, b"PE\0\0", 0x8664, lfanew));
            assert_eq!(detect(&m, BASE), None, "{lfanew}");
            assert_eq!(report_ids(&m, BASE), None, "{lfanew}");
        }
    }
}
