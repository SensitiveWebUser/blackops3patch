// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Collection {
    pub pattern: &'static [u8],
    pub patch: &'static [u8],
    pub expected: usize,
}

pub const COLLECTIONS: [Collection; 3] = [
    Collection {
        pattern: &[0x8B, 0x0C, 0x8B, 0x33, 0x0C, 0x82],
        patch: &[0x48, 0x31, 0xC9, 0x90, 0x90, 0x90],
        expected: 259,
    },
    Collection {
        pattern: &[0x8B, 0x0C, 0x8B, 0xF7, 0xD9, 0x03, 0x0C, 0x82],
        patch: &[0x48, 0x31, 0xC9, 0x90, 0x90, 0x90, 0x90, 0x90],
        expected: 259,
    },
    Collection {
        pattern: &[0x8B, 0x04, 0x82, 0x8B, 0x14, 0x8B, 0x3B, 0xC2],
        patch: &[0x48, 0x31, 0xC0, 0x48, 0x31, 0xD2],
        expected: 847,
    },
];

const fn collection_fits(c: &Collection) -> bool {
    !c.pattern.is_empty() && c.patch.len() <= c.pattern.len() && c.patch.len() <= 8
}
const _: () = {
    let [a, b, c] = &COLLECTIONS;
    assert!(collection_fits(a) && collection_fits(b) && collection_fits(c));
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RegionInfo {
    pub base: usize,
    pub size: usize,
    pub committed: bool,
    pub protect: u32,
}

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;
const PAGE_GUARD: u32 = 0x100;
pub const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;

pub fn executable_protection(protect: u32) -> bool {
    if protect & (PAGE_GUARD | PAGE_NOACCESS) != 0 {
        return false;
    }
    matches!(
        protect & 0xFF,
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
    )
}

pub fn range_ok(info: &RegionInfo, addr: usize, len: usize, require_exec: bool) -> bool {
    if addr == 0 || len == 0 {
        return false;
    }
    if !info.committed
        || info.protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
        || (require_exec && !executable_protection(info.protect))
    {
        return false;
    }
    let Some(offset) = addr.checked_sub(info.base) else {
        return false;
    };
    info.size
        .checked_sub(offset)
        .is_some_and(|room| len <= room)
}

/// The executable ranges the scan reads, region by region. Ranges are **not merged**: a pattern
/// straddling two regions is not counted, and the expected counts were measured that way.
pub fn scan_ranges(
    sections: &[pe::Section],
    base: usize,
    size_of_image: u32,
    mut query: impl FnMut(usize) -> Option<RegionInfo>,
) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let image_size = size_of_image as usize;
    for section in sections {
        let va = section.virtual_address as usize;
        if section.characteristics & IMAGE_SCN_MEM_EXECUTE == 0 || va >= image_size {
            continue;
        }
        let remaining_image = image_size.saturating_sub(va);
        let section_size = (section.virtual_size as usize).min(remaining_image);
        let Some(section_start) = base.checked_add(va) else {
            continue;
        };
        let Some(section_end) = section_start.checked_add(section_size) else {
            continue;
        };
        let mut cursor = section_start;
        while cursor < section_end {
            let Some(info) = query(cursor) else { break };
            let region_start = cursor.max(info.base);
            let queried_end = info.base.saturating_add(info.size);
            let region_end = section_end.min(queried_end);
            if region_end <= cursor {
                break;
            }
            if info.committed && executable_protection(info.protect) && region_start < region_end {
                out.push(region_start..region_end);
            }
            cursor = region_end;
        }
    }
    out
}

/// Every (overlapping) match offset of `pattern` in `hay`, appended to `out`. Anchored on the
/// pattern's last byte, which is rare in x86 code; the first bytes (`8B`, `48`) are common.
pub fn find_all(hay: &[u8], pattern: &[u8], out: &mut Vec<usize>) {
    let Some((&anchor, _)) = pattern.split_last() else {
        return;
    };
    let last_start = match hay.len().checked_sub(pattern.len()) {
        Some(n) => n,
        None => return,
    };
    let k = pattern.len().saturating_sub(1);
    let mut at = 0usize;
    while at <= last_start {
        let window = at
            .checked_add(k)
            .zip(last_start.checked_add(k))
            .and_then(|(lo, hi)| hay.get(lo..=hi));
        let Some(skip) = window.and_then(|h| position_of(h, anchor)) else {
            return;
        };
        let Some(pos) = at.checked_add(skip) else {
            return;
        };
        if hay.get(pos..).is_some_and(|h| h.starts_with(pattern)) {
            out.push(pos);
        }
        at = match pos.checked_add(1) {
            Some(next) => next,
            None => return,
        };
    }
}

fn position_of(hay: &[u8], byte: u8) -> Option<usize> {
    const LO: u64 = u64::from_ne_bytes([0x01; 8]);
    const HI: u64 = u64::from_ne_bytes([0x80; 8]);
    let splat = u64::from_ne_bytes([byte; 8]);
    let (words, tail) = hay.as_chunks::<8>();
    let mut base = 0usize;
    for w in words {
        let x = u64::from_ne_bytes(*w) ^ splat;
        if x.wrapping_sub(LO) & !x & HI != 0
            && let Some(i) = w.iter().position(|&b| b == byte)
        {
            return base.checked_add(i);
        }
        base = base.saturating_add(8);
    }
    let i = tail.iter().position(|&b| b == byte)?;
    base.checked_add(i)
}

pub const EXTERNAL_THRESHOLDS: [usize; 3] = [
    COLLECTIONS[0].expected + COLLECTIONS[1].expected,
    COLLECTIONS[1].expected,
    COLLECTIONS[2].expected,
];

pub fn external_bypass_present(counts: [usize; 3]) -> bool {
    counts
        .iter()
        .zip(EXTERNAL_THRESHOLDS)
        .all(|(&n, min)| n >= min)
}

pub mod messages {
    pub const ACTIVE: &str = "Arxan integrity bypass is active";
    pub const EXTERNAL: &str = "Existing Arxan integrity bypass detected";
    pub const APPLIED: &str = "Arxan integrity code-patch bypass is active";
    pub const UNSUPPORTED: &str =
        "This BO3 executable does not match a build BlackOps3Patch supports";
    pub const OUTSIDE_EXEC: &str = "An Arxan checksum pattern was outside executable memory";
    pub const INCOMPLETE: &str = "Could not apply the complete Arxan integrity bypass";

    pub fn count_mismatch(expected: usize, found: usize) -> String {
        format!("Arxan checksum pattern count mismatch: expected {expected}, found {found}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ops::Range;

    const PAGE_READONLY: u32 = 0x02;
    const PAGE_READWRITE: u32 = 0x04;
    const PAGE_WRITECOPY: u32 = 0x08;
    const PAGE_NOCACHE: u32 = 0x200;
    const SCN_CODE_EXEC: u32 = 0x6000_0020;
    const SCN_DATA: u32 = 0xC000_0040;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    #[test]
    fn collections_pin_their_bytes_and_counts() {
        let want = [
            ("8B 0C 8B 33 0C 82", "48 31 C9 90 90 90", 259),
            ("8B 0C 8B F7 D9 03 0C 82", "48 31 C9 90 90 90 90 90", 259),
            ("8B 04 82 8B 14 8B 3B C2", "48 31 C0 48 31 D2", 847),
        ];
        for (c, (pattern, patch, expected)) in COLLECTIONS.iter().zip(want) {
            assert_eq!(c.pattern, hex(pattern).as_slice());
            assert_eq!(c.patch, hex(patch).as_slice());
            assert_eq!(c.expected, expected);
        }
    }

    #[test]
    fn patch_1_prefixes_patch_2() {
        let p1 = COLLECTIONS[0].patch;
        let p2 = COLLECTIONS[1].patch;
        assert_eq!(p1, &p2[..p1.len()]);
    }

    #[test]
    fn executable_protection_matches_the_four_execute_values() {
        for p in [
            PAGE_EXECUTE,
            PAGE_EXECUTE_READ,
            PAGE_EXECUTE_READWRITE,
            PAGE_EXECUTE_WRITECOPY,
        ] {
            assert!(executable_protection(p), "{p:#X}");
            assert!(
                executable_protection(p | PAGE_NOCACHE),
                "modifier bits are masked off"
            );
            assert!(!executable_protection(p | PAGE_GUARD), "guard");
        }
        for p in [
            0,
            PAGE_NOACCESS,
            PAGE_READONLY,
            PAGE_READWRITE,
            PAGE_WRITECOPY,
            0x30,
        ] {
            assert!(!executable_protection(p), "{p:#X}");
        }
        assert!(!executable_protection(PAGE_EXECUTE_READ | PAGE_NOACCESS));
    }

    fn region(base: usize, size: usize, committed: bool, protect: u32) -> RegionInfo {
        RegionInfo {
            base,
            size,
            committed,
            protect,
        }
    }

    #[test]
    fn range_ok_bounds_the_write() {
        let rx = region(0x1000, 0x1000, true, PAGE_EXECUTE_READ);
        assert!(range_ok(&rx, 0x1000, 0x1000, true));
        assert!(
            range_ok(&rx, 0x1FF8, 8, true),
            "ends exactly at the region end"
        );
        assert!(!range_ok(&rx, 0x1FF9, 8, true), "one byte past the end");
        assert!(!range_ok(&rx, 0, 8, false), "null address");
        assert!(!range_ok(&rx, 0x1000, 0, false), "empty range");
        assert!(!range_ok(&rx, 0x0FFF, 1, false), "before the region");
        assert!(!range_ok(&rx, 0x2000, 1, false), "after the region");
        let rw = region(0x1000, 0x1000, true, PAGE_READWRITE);
        assert!(range_ok(&rw, 0x1000, 4, false));
        assert!(!range_ok(&rw, 0x1000, 4, true), "exec required");
        assert!(!range_ok(
            &region(0x1000, 0x1000, false, PAGE_EXECUTE_READ),
            0x1000,
            4,
            false
        ));
        assert!(!range_ok(
            &region(0x1000, 0x1000, true, PAGE_READWRITE | PAGE_GUARD),
            0x1000,
            4,
            false
        ));
        assert!(!range_ok(
            &region(0x1000, 0x1000, true, PAGE_NOACCESS),
            0x1000,
            4,
            false
        ));
        let top = region(usize::MAX - 0xFFF, 0x1000, true, PAGE_EXECUTE);
        assert!(
            range_ok(&top, usize::MAX, 1, true),
            "no overflow at the top of memory"
        );
        assert!(!range_ok(&top, usize::MAX, 2, true));
    }

    fn section(va: u32, vsize: u32, characteristics: u32) -> pe::Section {
        pe::Section {
            name: *b".text\0\0\0",
            virtual_address: va,
            virtual_size: vsize,
            raw_offset: 0,
            raw_size: 0,
            characteristics,
        }
    }

    fn query_in(regions: &[RegionInfo]) -> impl FnMut(usize) -> Option<RegionInfo> + '_ {
        move |addr| {
            regions
                .iter()
                .copied()
                .find(|r| addr >= r.base && addr - r.base < r.size)
        }
    }

    const B: usize = 0x1_4000_0000;

    #[test]
    fn scan_ranges_walks_executable_sections_region_by_region() {
        let sections = [
            section(0x1000, 0x3000, SCN_CODE_EXEC),
            section(0x4000, 0x1000, SCN_DATA),
            section(0x5000, 0x2000, SCN_CODE_EXEC),
        ];
        let regions = [
            region(B + 0x1000, 0x1000, true, PAGE_EXECUTE_READ),
            region(B + 0x2000, 0x1000, true, PAGE_READWRITE),
            region(B + 0x3000, 0x1000, true, PAGE_EXECUTE_READWRITE),
            region(B + 0x4000, 0x1000, true, PAGE_EXECUTE_READ),
            region(B + 0x5000, 0x1000, false, PAGE_EXECUTE_READ),
            region(B + 0x6000, 0x1000, true, PAGE_EXECUTE),
        ];
        let got = scan_ranges(&sections, B, 0x8000, query_in(&regions));
        let want: Vec<Range<usize>> = vec![
            B + 0x1000..B + 0x2000,
            B + 0x3000..B + 0x4000,
            B + 0x6000..B + 0x7000,
        ];
        assert_eq!(got, want, "adjacent executable regions are NOT merged");
    }

    #[test]
    fn scan_ranges_clamps_to_size_of_image_and_skips_sections_beyond_it() {
        let sections = [
            section(0x1000, 0x5000, SCN_CODE_EXEC),
            section(0x3000, 0x10, SCN_CODE_EXEC),
        ];
        let regions = [region(B, 0x10_0000, true, PAGE_EXECUTE_READ)];
        let got = scan_ranges(&sections, B, 0x2800, query_in(&regions));
        assert_eq!(got, vec![B + 0x1000..B + 0x2800]);
    }

    #[test]
    fn scan_ranges_clamps_a_region_to_the_section_and_starts_at_the_cursor() {
        let sections = [section(0x1800, 0x400, SCN_CODE_EXEC)];
        let regions = [region(B, 0x4000, true, PAGE_EXECUTE_READ)];
        assert_eq!(
            scan_ranges(&sections, B, 0x4000, query_in(&regions)),
            vec![B + 0x1800..B + 0x1C00]
        );
    }

    #[test]
    fn scan_ranges_query_failure_ends_that_section_only() {
        let sections = [
            section(0x1000, 0x2000, SCN_CODE_EXEC),
            section(0x4000, 0x1000, SCN_CODE_EXEC),
        ];
        let regions = [
            region(B + 0x1000, 0x1000, true, PAGE_EXECUTE_READ),
            region(B + 0x4000, 0x1000, true, PAGE_EXECUTE_READ),
        ];
        let got = scan_ranges(&sections, B, 0x8000, query_in(&regions));
        assert_eq!(got, vec![B + 0x1000..B + 0x2000, B + 0x4000..B + 0x5000]);
    }

    #[test]
    fn scan_ranges_stops_a_section_when_a_region_does_not_advance() {
        let sections = [section(0x1000, 0x2000, SCN_CODE_EXEC)];
        let stale = |_addr: usize| Some(region(B, 0x1000, true, PAGE_EXECUTE_READ));
        assert_eq!(
            scan_ranges(&sections, B, 0x8000, stale),
            Vec::<Range<usize>>::new()
        );
    }

    #[test]
    fn scan_ranges_survives_hostile_headers() {
        let sections = [
            section(u32::MAX, u32::MAX, SCN_CODE_EXEC),
            section(0, u32::MAX, SCN_CODE_EXEC),
        ];
        let all = |a: usize| Some(region(a, usize::MAX - a, true, PAGE_EXECUTE));
        let got = scan_ranges(&sections, usize::MAX - 0x10, u32::MAX, all);
        assert!(got.iter().all(|r| r.start < r.end));
    }

    #[test]
    fn find_all_reports_every_overlapping_offset() {
        let mut out = Vec::new();
        find_all(&[1, 1, 1, 1], &[1, 1], &mut out);
        assert_eq!(out, vec![0, 1, 2]);
        out.clear();
        find_all(&[0, 9, 8, 7, 9, 8], &[9, 8], &mut out);
        assert_eq!(out, vec![1, 4], "a match touching the end is found");
        out.clear();
        find_all(&[9], &[9, 8], &mut out);
        assert!(out.is_empty(), "haystack shorter than the pattern");
        find_all(&[1, 2, 3], &[], &mut out);
        assert!(out.is_empty(), "an empty pattern matches nothing");
        out.push(42);
        find_all(&[5, 5], &[5], &mut out);
        assert_eq!(out, vec![42, 0, 1], "appends, never clears");
    }

    #[test]
    fn find_all_last_byte_anchor_edges() {
        let mut out = Vec::new();
        find_all(&[8, 9, 8, 9, 8], &[9, 8], &mut out);
        assert_eq!(out, vec![1, 3], "a leading anchor byte is not a match end");
        out.clear();
        find_all(&[8, 8, 8, 8], &[8, 8, 8], &mut out);
        assert_eq!(out, vec![0, 1], "anchor repeated inside the pattern");
        out.clear();
        find_all(&[0x82, 0x8B, 0x0C, 0x82], &[0x8B, 0x0C, 0x82], &mut out);
        assert_eq!(
            out,
            vec![1],
            "a match ending on the last byte of the haystack"
        );
    }

    #[test]
    fn external_bypass_needs_all_three_thresholds() {
        assert!(external_bypass_present([518, 259, 847]));
        assert!(external_bypass_present([9999, 9999, 9999]));
        assert!(!external_bypass_present([517, 259, 847]));
        assert!(!external_bypass_present([518, 258, 847]));
        assert!(!external_bypass_present([518, 259, 846]));
        assert!(!external_bypass_present([0, 0, 0]));
        assert_eq!(EXTERNAL_THRESHOLDS, [518, 259, 847]);
    }

    fn synthetic(
        counts: [usize; 3],
        planted_in_data: usize,
    ) -> (Vec<pe::Section>, Vec<RegionInfo>, Vec<u8>) {
        let size = 0x40000usize;
        let mut bytes = vec![0xCCu8; size];
        let text = [
            (0x1000usize, 0x10000usize),
            (0x11000, 0x10000),
            (0x21000, 0x10000),
        ];
        for (i, c) in COLLECTIONS.iter().enumerate() {
            let (start, _) = text[i];
            for k in 0..counts[i] {
                let at = start + k * 16;
                bytes[at..at + c.pattern.len()].copy_from_slice(c.pattern);
            }
        }
        for k in 0..planted_in_data {
            let at = 0x31000 + k * 16;
            bytes[at..at + COLLECTIONS[0].pattern.len()].copy_from_slice(COLLECTIONS[0].pattern);
        }
        let sections = vec![
            section(0x1000, 0x10000, SCN_CODE_EXEC),
            section(0x11000, 0x10000, SCN_CODE_EXEC),
            section(0x21000, 0x10000, SCN_CODE_EXEC),
            section(0x31000, 0x8000, SCN_DATA),
        ];
        let regions = vec![
            region(B, 0x1000, true, PAGE_READONLY),
            region(B + 0x1000, 0x10000, true, PAGE_EXECUTE_READ),
            region(B + 0x11000, 0x10000, true, PAGE_EXECUTE_READ),
            region(B + 0x21000, 0x10000, true, PAGE_EXECUTE_READ),
            region(B + 0x31000, 0xF000, true, PAGE_READWRITE),
        ];
        (sections, regions, bytes)
    }

    fn count(
        sections: &[pe::Section],
        regions: &[RegionInfo],
        bytes: &[u8],
        pattern: &[u8],
    ) -> Vec<usize> {
        let mut out = Vec::new();
        for r in scan_ranges(sections, B, bytes.len() as u32, query_in(regions)) {
            let mut local = Vec::new();
            find_all(&bytes[r.start - B..r.end - B], pattern, &mut local);
            out.extend(local.into_iter().map(|o| r.start + o));
        }
        out
    }

    #[test]
    fn synthetic_image_with_exact_counts_validates_and_one_short_does_not() {
        let (s, r, bytes) = synthetic([259, 259, 847], 5);
        for c in &COLLECTIONS {
            let found = count(&s, &r, &bytes, c.pattern);
            assert_eq!(
                found.len(),
                c.expected,
                "the data-section plants are not counted"
            );
            let len = c.patch.len();
            assert!(
                found
                    .iter()
                    .all(|&a| r.iter().any(|reg| range_ok(reg, a, len, true)))
            );
        }
        let (s, r, bytes) = synthetic([259, 258, 847], 0);
        let found = count(&s, &r, &bytes, COLLECTIONS[1].pattern);
        assert_eq!(found.len(), 258);
        assert_ne!(found.len(), COLLECTIONS[1].expected);
    }

    #[test]
    fn synthetic_image_patched_by_someone_else_is_detected_as_external() {
        let (s, r, mut bytes) = synthetic([259, 259, 847], 0);
        for c in &COLLECTIONS {
            for at in count(&s, &r, &bytes, c.pattern) {
                let o = at - B;
                bytes[o..o + c.patch.len()].copy_from_slice(c.patch);
            }
        }
        let counts = [0, 1, 2].map(|i| count(&s, &r, &bytes, COLLECTIONS[i].patch).len());
        assert_eq!(
            counts,
            [518, 259, 847],
            "patch 1 is a prefix of patch 2, so it counts both"
        );
        assert!(external_bypass_present(counts));
    }

    #[test]
    fn a_pattern_split_across_two_regions_is_not_found() {
        let p = COLLECTIONS[0].pattern;
        let mut bytes = vec![0u8; 0x3000];
        bytes[0x1FFE..0x1FFE + p.len()].copy_from_slice(p);
        let s = [section(0x1000, 0x2000, SCN_CODE_EXEC)];
        let r = [
            region(B + 0x1000, 0x1000, true, PAGE_EXECUTE_READ),
            region(B + 0x2000, 0x1000, true, PAGE_EXECUTE_READ),
        ];
        assert!(
            count(&s, &r, &bytes, p).is_empty(),
            "each region is scanned separately"
        );
    }

    #[test]
    fn position_of_matches_the_scalar_search_exhaustively_on_short_inputs() {
        for target in [0x00u8, 0x01, 0x7F, 0x80, 0x8B, 0xFF] {
            let near = [
                target,
                target ^ 1,
                target.wrapping_add(1),
                target.wrapping_sub(1),
                target ^ 0x80,
                0x00,
                0x80,
            ];
            for len in 0..=17usize {
                for lane in 0..len {
                    for filler in near.iter().filter(|&&b| b != target) {
                        let mut hay = vec![*filler; len];
                        hay[lane] = target;
                        assert_eq!(position_of(&hay, target), Some(lane), "{hay:02X?}");
                    }
                }
                for filler in near.iter().filter(|&&b| b != target) {
                    assert_eq!(position_of(&vec![*filler; len], target), None);
                }
            }
        }
    }

    proptest::proptest! {
        #[test]
        fn position_of_equals_iter_position(
            hay in proptest::collection::vec(proptest::num::u8::ANY, 0..100),
            byte in proptest::num::u8::ANY,
            skew in 0usize..8,
        ) {
            let hay = hay.get(skew.min(hay.len())..).unwrap();
            proptest::prop_assert_eq!(position_of(hay, byte), hay.iter().position(|&b| b == byte));
        }

        #[test]
        fn find_all_equals_the_naive_scan(
            hay in proptest::collection::vec(0u8..4, 0..200),
            pattern in proptest::collection::vec(0u8..4, 0..5),
        ) {
            let mut got = Vec::new();
            find_all(&hay, &pattern, &mut got);
            let want: Vec<usize> = if pattern.is_empty() {
                Vec::new()
            } else {
                hay.windows(pattern.len()).enumerate()
                    .filter(|(_, w)| *w == pattern.as_slice()).map(|(i, _)| i).collect()
            };
            proptest::prop_assert_eq!(got, want);
        }

        #[test]
        fn scan_ranges_never_panics_and_stays_in_sections(
            base in proptest::num::usize::ANY,
            size in proptest::num::u32::ANY,
            secs in proptest::collection::vec((proptest::num::u32::ANY, proptest::num::u32::ANY, proptest::bool::ANY), 0..4),
            answers in proptest::collection::vec((proptest::num::usize::ANY, proptest::num::usize::ANY, proptest::bool::ANY, 0u32..0x400), 0..6),
        ) {
            let sections: Vec<pe::Section> = secs.iter()
                .map(|&(va, vs, x)| section(va, vs, if x { SCN_CODE_EXEC } else { SCN_DATA }))
                .collect();
            let mut i = 0;
            let query = |_a: usize| {
                let r = answers.get(i).map(|&(b, s, c, p)| region(b, s, c, p));
                i += 1;
                r
            };
            for r in scan_ranges(&sections, base, size, query) {
                proptest::prop_assert!(r.start < r.end);
                let inside = sections.iter().any(|s| {
                    let start = base.wrapping_add(s.virtual_address as usize);
                    r.start >= start && r.end - start <= s.virtual_size as usize
                });
                proptest::prop_assert!(inside, "{:?}", r);
            }
        }
    }
}
