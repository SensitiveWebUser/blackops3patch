// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use contracts::game_build::GameBuild;
use core::ops::Range;
use core::sync::atomic::{AtomicBool, Ordering};
use game_data::arxan::{self as data, Collection, RegionInfo, messages};
use std::sync::{Mutex, MutexGuard, PoisonError};

pub trait CodeImage {
    fn base(&self) -> usize;
    fn size_of_image(&self) -> u32;
    fn sections(&self) -> Vec<pe::Section>;
    fn query(&self, addr: usize) -> Option<RegionInfo>;
    fn read(&self, at: usize, out: &mut [u8]) -> bool;
    fn write(&self, at: usize, bytes: &[u8]) -> bool;
    fn ready_signal_set(&self) -> bool;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallError {
    pub message: String,
    pub supported_build: bool,
}

impl core::fmt::Display for InstallError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedPatch {
    pub at: usize,
    pub original: [u8; 8],
    pub replacement: [u8; 8],
    pub len: u8,
}

impl SavedPatch {
    fn original(&self) -> &[u8] {
        self.original.get(..usize::from(self.len)).unwrap_or(&[])
    }
    fn replacement(&self) -> &[u8] {
        self.replacement.get(..usize::from(self.len)).unwrap_or(&[])
    }
}

pub struct State {
    pub patches: Mutex<Vec<SavedPatch>>,
    pub active: AtomicBool,
    pub external: AtomicBool,
    pub waiting_for_ready: AtomicBool,
}

impl State {
    pub const fn new() -> Self {
        Self {
            patches: Mutex::new(Vec::new()),
            active: AtomicBool::new(false),
            external: AtomicBool::new(false),
            waiting_for_ready: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<SavedPatch>> {
        self.patches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // EXC-039: The game's integrity checks undoing the patch.
    pub fn install(
        &self,
        build: Option<GameBuild>,
        img: &impl CodeImage,
    ) -> Result<&'static str, InstallError> {
        self.install_with(build, img, &data::COLLECTIONS)
    }

    pub fn install_with(
        &self,
        build: Option<GameBuild>,
        img: &impl CodeImage,
        collections: &[Collection],
    ) -> Result<&'static str, InstallError> {
        let mut patches = self.lock();
        if self.active.load(Ordering::Acquire) {
            return Ok(messages::ACTIVE);
        }
        if build.is_none() {
            return Err(InstallError {
                message: String::from(messages::UNSUPPORTED),
                supported_build: false,
            });
        }
        let failed = |message: String| InstallError {
            message,
            supported_build: true,
        };

        let ranges = data::scan_ranges(&img.sections(), img.base(), img.size_of_image(), |a| {
            img.query(a)
        });

        if external_present(img, &ranges, collections) {
            self.external.store(true, Ordering::Release);
            self.waiting_for_ready.store(false, Ordering::Release);
            self.active.store(true, Ordering::Release);
            return Ok(messages::EXTERNAL);
        }

        patches.clear();
        let total = collections
            .iter()
            .fold(0usize, |n, c| n.saturating_add(c.expected));
        patches.reserve(total);
        let patterns: Vec<&[u8]> = collections.iter().map(|c| c.pattern).collect();
        let found = find_each(img, &ranges, &patterns, SCAN_CHUNK);
        for (c, matches) in collections.iter().zip(found) {
            if let Err(message) = collect(img, c, matches, &mut patches) {
                patches.clear();
                return Err(failed(message));
            }
        }

        for (applied, p) in patches.iter().enumerate() {
            if img.write(p.at, p.replacement()) {
                continue;
            }
            let _ = img.write(p.at, p.original());
            for done in patches.get(..applied).unwrap_or(&[]).iter().rev() {
                let _ = img.write(done.at, done.original());
            }
            patches.clear();
            return Err(failed(String::from(messages::INCOMPLETE)));
        }

        self.external.store(false, Ordering::Release);
        self.waiting_for_ready.store(true, Ordering::Release);
        self.active.store(true, Ordering::Release);
        Ok(messages::APPLIED)
    }

    // EXC-040: Integrity checks that return while the game loads.
    /// After the ready signal, re-write every reverted site. A failed write leaves `waiting` set.
    pub fn maintain(&self, img: &impl CodeImage) {
        if !self.maintenance_pending() || !img.ready_signal_set() {
            return;
        }
        let patches = self.lock();
        if !self.active.load(Ordering::Acquire) || !self.waiting_for_ready.load(Ordering::Acquire) {
            return;
        }
        for p in patches.iter() {
            let mut now = [0u8; 8];
            let site = now.get_mut(..usize::from(p.len)).unwrap_or(&mut []);
            if img.read(p.at, site) && *site == *p.replacement() {
                continue;
            }
            if !img.write(p.at, p.replacement()) {
                return;
            }
        }
        self.waiting_for_ready.store(false, Ordering::Release);
    }

    pub fn maintenance_pending(&self) -> bool {
        self.active.load(Ordering::Acquire)
            && !self.external.load(Ordering::Acquire)
            && self.waiting_for_ready.load(Ordering::Acquire)
    }

    pub fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

const SCAN_CHUNK: usize = 64 * 1024;

fn find(img: &impl CodeImage, ranges: &[Range<usize>], pattern: &[u8]) -> Vec<usize> {
    find_chunked(img, ranges, pattern, SCAN_CHUNK)
}

fn find_chunked(
    img: &impl CodeImage,
    ranges: &[Range<usize>],
    pattern: &[u8],
    chunk: usize,
) -> Vec<usize> {
    find_each(img, ranges, &[pattern], chunk)
        .pop()
        .unwrap_or_default()
}

/// One pass for several patterns. Chunks carry `longest - 1` extra bytes and keep only matches
/// starting inside, so the result equals a whole-range scan (the exact counts depend on it).
fn find_each(
    img: &impl CodeImage,
    ranges: &[Range<usize>],
    patterns: &[&[u8]],
    chunk: usize,
) -> Vec<Vec<usize>> {
    let mut out: Vec<Vec<usize>> = patterns.iter().map(|_| Vec::new()).collect();
    let Some(longest) = patterns.iter().map(|p| p.len()).max().filter(|&n| n > 0) else {
        return out;
    };
    let (chunk, tail) = (chunk.max(1), longest.saturating_sub(1));
    let mut buf = vec![0u8; chunk.saturating_add(tail)];
    let mut offsets = Vec::new();
    for r in ranges {
        let mut start = r.start;
        while start < r.end {
            let end = start.saturating_add(chunk).saturating_add(tail).min(r.end);
            let Some(window) = buf.get_mut(..end.saturating_sub(start)) else {
                break;
            };
            if img.read(start, window) {
                for (pattern, hits) in patterns.iter().zip(out.iter_mut()) {
                    offsets.clear();
                    data::find_all(window, pattern, &mut offsets);
                    hits.extend(
                        offsets
                            .iter()
                            .filter(|&&o| o < chunk)
                            .map(|o| start.wrapping_add(*o)),
                    );
                }
            }
            start = start.saturating_add(chunk);
        }
    }
    out
}

fn external_present(img: &impl CodeImage, ranges: &[Range<usize>], cs: &[Collection]) -> bool {
    let mut counts = [0usize; 3];
    for ((n, c), min) in counts.iter_mut().zip(cs).zip(data::EXTERNAL_THRESHOLDS) {
        *n = find(img, ranges, c.patch).len();
        if *n < min {
            break;
        }
    }
    data::external_bypass_present(counts)
}

fn collect(
    img: &impl CodeImage,
    c: &Collection,
    matches: Vec<usize>,
    out: &mut Vec<SavedPatch>,
) -> Result<(), String> {
    let len = c.patch.len();
    let mut replacement = [0u8; 8];
    let (Some(slot), Ok(len_u8)) = (replacement.get_mut(..len), u8::try_from(len)) else {
        return Err(String::from(messages::INCOMPLETE));
    };
    slot.copy_from_slice(c.patch);
    if matches.len() != c.expected {
        return Err(messages::count_mismatch(c.expected, matches.len()));
    }
    for at in matches {
        let in_exec = img
            .query(at)
            .is_some_and(|info| data::range_ok(&info, at, len, true));
        if !in_exec {
            return Err(String::from(messages::OUTSIDE_EXEC));
        }
        let mut p = SavedPatch {
            at,
            original: [0; 8],
            replacement,
            len: len_u8,
        };
        let original = p.original.get_mut(..len).unwrap_or(&mut []);
        if !img.read(at, original) {
            return Err(String::from(messages::OUTSIDE_EXEC));
        }
        out.push(p);
    }
    Ok(())
}

#[cfg(windows)]
pub mod live {
    use super::*;
    use crate::mem::ProbedMemory;
    use game_data::{MappedImage, Memory, MemoryExt};

    pub struct LiveImage;

    fn game() -> Option<game_data::Game> {
        crate::state::GAME.get().copied()
    }

    impl CodeImage for LiveImage {
        fn base(&self) -> usize {
            game().map_or(0, |g| g.base)
        }

        fn size_of_image(&self) -> u32 {
            let src = MappedImage {
                mem: &ProbedMemory,
                base: self.base(),
            };
            pe::header_ids_lenient(&src).map_or(0, |h| h.size_of_image)
        }

        fn sections(&self) -> Vec<pe::Section> {
            let src = MappedImage {
                mem: &ProbedMemory,
                base: self.base(),
            };
            pe::Pe::parse(&src, pe::Layout::Mapped)
                .map_or_else(|_| Vec::new(), |p| p.sections().to_vec())
        }

        fn query(&self, addr: usize) -> Option<RegionInfo> {
            crate::mem::query(addr)
        }

        fn read(&self, at: usize, out: &mut [u8]) -> bool {
            at != 0 && ProbedMemory.read(at, out).is_ok()
        }

        fn write(&self, at: usize, bytes: &[u8]) -> bool {
            // SAFETY: `at` is a patch site `collect` checked with `range_ok(require_exec)`.
            unsafe { crate::mem::patch_code_checked(at, bytes) }
        }

        fn ready_signal_set(&self) -> bool {
            game().is_some_and(|g| {
                ProbedMemory
                    .ptr(g.addr(game_data::addr::ARXAN_READY_SIGNAL))
                    .is_ok_and(|v| v != 0)
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const BASE: usize = 0x40_0000;
    const EXEC: u32 = 1 << 29;
    const PAGE_EXECUTE_READ: u32 = 0x20;
    const PAGE_READONLY: u32 = 0x02;

    struct FakeImage {
        mem: RefCell<Vec<u8>>,
        exec_len: usize,
        writes: Cell<usize>,
        reads: Cell<usize>,
        fail_write_at: Option<usize>,
        unreadable: Cell<Option<usize>>,
        readonly_at: Cell<Option<usize>>,
        log: RefCell<Vec<(usize, Vec<u8>)>>,
        ready: Cell<bool>,
    }

    impl FakeImage {
        fn new(exec_len: usize, data_len: usize) -> Self {
            Self {
                mem: RefCell::new(vec![0x90; exec_len + data_len]),
                exec_len,
                writes: Cell::new(0),
                reads: Cell::new(0),
                fail_write_at: None,
                unreadable: Cell::new(None),
                readonly_at: Cell::new(None),
                log: RefCell::new(Vec::new()),
                ready: Cell::new(false),
            }
        }
        fn plant(&self, off: usize, bytes: &[u8]) {
            self.mem.borrow_mut()[off..off + bytes.len()].copy_from_slice(bytes);
        }
        fn at(&self, off: usize, len: usize) -> Vec<u8> {
            self.mem.borrow()[off..off + len].to_vec()
        }
    }

    impl CodeImage for FakeImage {
        fn base(&self) -> usize {
            BASE
        }
        fn size_of_image(&self) -> u32 {
            self.mem.borrow().len() as u32
        }
        fn sections(&self) -> Vec<pe::Section> {
            vec![pe::Section {
                name: *b".text\0\0\0",
                virtual_address: 0,
                virtual_size: self.mem.borrow().len() as u32,
                raw_offset: 0,
                raw_size: 0,
                characteristics: EXEC,
            }]
        }
        fn query(&self, addr: usize) -> Option<RegionInfo> {
            let off = addr.checked_sub(BASE)?;
            let len = self.mem.borrow().len();
            if off < self.exec_len {
                let readonly = self.readonly_at.get() == Some(off);
                Some(RegionInfo {
                    base: BASE,
                    size: self.exec_len,
                    committed: true,
                    protect: if readonly {
                        PAGE_READONLY
                    } else {
                        PAGE_EXECUTE_READ
                    },
                })
            } else if off < len {
                Some(RegionInfo {
                    base: BASE + self.exec_len,
                    size: len - self.exec_len,
                    committed: true,
                    protect: PAGE_READONLY,
                })
            } else {
                None
            }
        }
        fn read(&self, at: usize, out: &mut [u8]) -> bool {
            self.reads.set(self.reads.get() + 1);
            if self.unreadable.get().is_some_and(|o| at == BASE + o) {
                return false;
            }
            let m = self.mem.borrow();
            let Some(src) = at.checked_sub(BASE).and_then(|o| m.get(o..o + out.len())) else {
                return false;
            };
            out.copy_from_slice(src);
            true
        }
        fn write(&self, at: usize, bytes: &[u8]) -> bool {
            let n = self.writes.get();
            self.writes.set(n + 1);
            if self.fail_write_at == Some(n) {
                return false;
            }
            self.log.borrow_mut().push((at - BASE, bytes.to_vec()));
            self.plant(at - BASE, bytes);
            true
        }
        fn ready_signal_set(&self) -> bool {
            self.ready.get()
        }
    }

    const P1: &[u8] = &[0xA1, 0xA2, 0xA3, 0xA4];
    const P2: &[u8] = &[0xB1, 0xB2, 0xB3, 0xB4];
    const SMALL: [Collection; 2] = [
        Collection {
            pattern: P1,
            patch: &[0xC1, 0xC2],
            expected: 2,
        },
        Collection {
            pattern: P2,
            patch: &[0xD1, 0xD2],
            expected: 1,
        },
    ];

    fn shipped_sites() -> usize {
        data::COLLECTIONS.iter().map(|c| c.expected).sum()
    }

    fn synthetic_image() -> (FakeImage, usize) {
        let mut code = Vec::new();
        for c in &data::COLLECTIONS {
            for _ in 0..c.expected {
                code.extend_from_slice(c.pattern);
                code.push(0x90);
            }
        }
        let img = FakeImage::new(code.len(), 16);
        img.plant(0, &code);
        (img, code.len())
    }

    fn planted() -> FakeImage {
        let img = FakeImage::new(256, 64);
        img.plant(10, P1);
        img.plant(40, P1);
        img.plant(100, P2);
        img
    }

    fn supported() -> Option<GameBuild> {
        Some(GameBuild::September2026)
    }

    #[test]
    fn unknown_build_is_refused_as_unsupported() {
        let s = State::new();
        let e = s.install_with(None, &planted(), &SMALL).unwrap_err();
        assert_eq!(e.message, messages::UNSUPPORTED);
        assert!(!e.supported_build);
        assert!(!s.active());
    }

    #[test]
    fn exact_counts_apply_every_patch_in_order_and_wait_for_ready() {
        let s = State::new();
        let img = planted();
        assert_eq!(
            s.install_with(supported(), &img, &SMALL),
            Ok(messages::APPLIED)
        );
        assert_eq!(
            *img.log.borrow(),
            vec![
                (10, vec![0xC1, 0xC2]),
                (40, vec![0xC1, 0xC2]),
                (100, vec![0xD1, 0xD2]),
            ]
        );
        assert_eq!(img.at(10, 4), [0xC1, 0xC2, 0xA3, 0xA4]);
        assert!(s.active());
        assert!(s.maintenance_pending());
        assert!(!s.external.load(Ordering::Relaxed));
    }

    #[test]
    fn a_second_install_reports_already_active_without_writing() {
        let s = State::new();
        let img = planted();
        s.install_with(supported(), &img, &SMALL).unwrap();
        let writes = img.writes.get();
        assert_eq!(s.install_with(None, &img, &SMALL), Ok(messages::ACTIVE));
        assert_eq!(img.writes.get(), writes);
    }

    #[test]
    fn a_short_count_fails_with_the_exact_message_and_writes_nothing() {
        let s = State::new();
        let img = FakeImage::new(256, 64);
        img.plant(10, P1);
        img.plant(100, P2);
        let e = s.install_with(supported(), &img, &SMALL).unwrap_err();
        assert_eq!(
            e.message,
            "Arxan checksum pattern count mismatch: expected 2, found 1"
        );
        assert!(e.supported_build);
        assert_eq!(img.writes.get(), 0);
        assert!(s.lock().is_empty());
        assert!(!s.active());
    }

    #[test]
    fn a_pattern_in_data_memory_is_not_counted() {
        let s = State::new();
        let img = planted();
        img.plant(256 + 8, P2);
        assert_eq!(
            s.install_with(supported(), &img, &SMALL),
            Ok(messages::APPLIED)
        );
    }

    #[test]
    fn a_site_outside_executable_memory_fails() {
        let s = State::new();
        let img = planted();
        img.readonly_at.set(Some(40));
        let e = s.install_with(supported(), &img, &SMALL).unwrap_err();
        assert_eq!(e.message, messages::OUTSIDE_EXEC);
        assert_eq!(img.writes.get(), 0);
    }

    #[test]
    fn an_unreadable_site_is_refused_and_nothing_is_written() {
        let s = State::new();
        let img = planted();
        img.unreadable.set(Some(40));
        let e = s.install_with(supported(), &img, &SMALL).unwrap_err();
        assert_eq!(e.message, messages::OUTSIDE_EXEC);
        assert!(e.supported_build);
        assert_eq!(img.writes.get(), 0);
        assert!(s.lock().is_empty());
        assert!(!s.active());
        assert_eq!(img.at(40, 4), P1);
    }

    #[test]
    fn a_write_failure_restores_the_site_and_rolls_back_in_reverse() {
        let s = State::new();
        let mut img = planted();
        img.fail_write_at = Some(2);
        let e = s.install_with(supported(), &img, &SMALL).unwrap_err();
        assert_eq!(e.message, messages::INCOMPLETE);
        assert!(e.supported_build);
        assert_eq!(
            *img.log.borrow(),
            vec![
                (10, vec![0xC1, 0xC2]),
                (40, vec![0xC1, 0xC2]),
                (100, vec![0xB1, 0xB2]),
                (40, vec![0xA1, 0xA2]),
                (10, vec![0xA1, 0xA2]),
            ]
        );
        assert_eq!(img.at(10, 4), P1);
        assert_eq!(img.at(40, 4), P1);
        assert!(!s.active());
        assert!(s.lock().is_empty());
        img.fail_write_at = None;
        assert_eq!(
            s.install_with(supported(), &img, &SMALL),
            Ok(messages::APPLIED)
        );
    }

    #[test]
    fn synthetic_shipped_collections_detect_an_external_bypass() {
        let cs = &data::COLLECTIONS;
        let mut code = Vec::new();
        for c in [&cs[1], &cs[0], &cs[2]] {
            let (rep, n) = (c.patch, c.expected);
            for _ in 0..n {
                code.extend_from_slice(rep);
                code.push(0x90);
            }
        }
        let img = FakeImage::new(code.len(), 16);
        img.plant(0, &code);
        let s = State::new();
        assert_eq!(s.install(supported(), &img), Ok(messages::EXTERNAL));
        assert!(s.active());
        assert!(s.external.load(Ordering::Relaxed));
        assert!(!s.maintenance_pending());
        assert_eq!(img.writes.get(), 0);
    }

    #[test]
    fn synthetic_shipped_collections_apply_with_exact_counts() {
        let (img, _) = synthetic_image();
        let s = State::new();
        assert_eq!(s.install(supported(), &img), Ok(messages::APPLIED));
        assert_eq!(img.writes.get(), shipped_sites());
    }

    #[test]
    fn maintain_waits_for_the_ready_signal_then_reapplies_once() {
        let s = State::new();
        let img = planted();
        s.install_with(supported(), &img, &SMALL).unwrap();
        img.plant(40, &[0xA1, 0xA2]);
        let writes = img.writes.get();
        s.maintain(&img);
        assert_eq!(img.writes.get(), writes, "not ready yet");
        assert!(s.maintenance_pending());
        img.ready.set(true);
        s.maintain(&img);
        assert_eq!(img.writes.get(), writes + 1, "only the reverted site");
        assert_eq!(img.at(40, 2), [0xC1, 0xC2]);
        assert!(!s.maintenance_pending());
        s.maintain(&img);
        assert_eq!(img.writes.get(), writes + 1, "done for good");
    }

    #[test]
    fn maintain_rewrites_a_site_it_cannot_read() {
        let s = State::new();
        let img = planted();
        s.install_with(supported(), &img, &SMALL).unwrap();
        let writes = img.writes.get();
        img.unreadable.set(Some(40));
        img.ready.set(true);
        s.maintain(&img);
        assert_eq!(img.writes.get(), writes + 1, "only the unreadable site");
        assert_eq!(img.log.borrow().last(), Some(&(40, vec![0xC1, 0xC2])));
        assert!(!s.maintenance_pending());
    }

    #[test]
    fn a_failed_maintain_write_keeps_waiting() {
        let s = State::new();
        let mut img = planted();
        s.install_with(supported(), &img, &SMALL).unwrap();
        img.plant(10, &[0xA1, 0xA2]);
        img.fail_write_at = Some(img.writes.get());
        img.ready.set(true);
        s.maintain(&img);
        assert!(s.maintenance_pending());
        img.fail_write_at = None;
        s.maintain(&img);
        assert!(!s.maintenance_pending());
    }

    #[test]
    fn a_pattern_straddling_a_chunk_edge_is_counted_once() {
        let img = FakeImage::new(64, 0);
        img.plant(6, P1);
        img.plant(16, P1);
        img.plant(60, P1);
        let r = BASE..BASE + 64;
        let want = vec![BASE + 6, BASE + 16, BASE + 60];
        for chunk in [1, 3, 4, 7, 8, 64, 1000] {
            assert_eq!(
                find_chunked(&img, core::slice::from_ref(&r), P1, chunk),
                want,
                "chunk {chunk}"
            );
        }
        assert_eq!(find(&img, core::slice::from_ref(&r), P1), want);
        let img = FakeImage::new(16, 0);
        img.plant(6, &[1, 1, 1, 1]);
        let got = find_chunked(&img, core::slice::from_ref(&(BASE..BASE + 16)), &[1, 1], 8);
        assert_eq!(got, vec![BASE + 6, BASE + 7, BASE + 8]);
    }

    #[test]
    fn synthetic_shipped_collections_keep_exact_counts_across_chunk_edges() {
        let cs = &data::COLLECTIONS;
        let (img, len) = synthetic_image();
        let r = BASE..BASE + len;
        let want: Vec<usize> = cs.iter().map(|c| c.expected).collect();
        for chunk in [5, 13, 4096] {
            let counts: Vec<usize> = cs
                .iter()
                .map(|c| find_chunked(&img, core::slice::from_ref(&r), c.pattern, chunk).len())
                .collect();
            assert_eq!(counts, want, "chunk {chunk}");
        }
    }

    #[test]
    fn one_pass_for_several_patterns_equals_a_scan_per_pattern() {
        let img = FakeImage::new(96, 0);
        img.plant(6, P1);
        img.plant(30, &[0xA1, 0xA2]);
        img.plant(62, P1);
        img.plant(90, P2);
        let r = core::slice::from_ref(&(BASE..BASE + 96));
        let short: &[u8] = &[0xA1, 0xA2];
        let pats: [&[u8]; 4] = [P1, short, P2, &[]];
        for chunk in [1, 2, 3, 5, 8, 31, 96, 1000] {
            let each = find_each(&img, r, &pats, chunk);
            let single: Vec<Vec<usize>> = pats
                .iter()
                .map(|p| find_chunked(&img, r, p, chunk))
                .collect();
            assert_eq!(each, single, "chunk {chunk}");
            assert_eq!(each[1], vec![BASE + 6, BASE + 30, BASE + 62]);
            assert!(each[3].is_empty(), "an empty pattern matches nothing");
        }
    }

    #[test]
    fn the_scan_reads_in_bounded_chunks() {
        let img = FakeImage::new(4 * SCAN_CHUNK, 0);
        let _ = find(
            &img,
            core::slice::from_ref(&(BASE..BASE + 4 * SCAN_CHUNK)),
            P1,
        );
        assert_eq!(img.reads.get(), 4);
    }

    #[test]
    fn maintain_does_nothing_before_install() {
        let s = State::new();
        let img = planted();
        img.ready.set(true);
        s.maintain(&img);
        assert_eq!(img.writes.get(), 0);
        assert!(!s.maintenance_pending());
    }

    fn big_real_image(size: usize) -> (FakeImage, usize) {
        let img = FakeImage::new(size, 16);
        let stride = size / shipped_sites();
        let mut at = 0;
        for c in data::COLLECTIONS.iter() {
            for _ in 0..c.expected {
                img.plant(at, c.pattern);
                at += stride;
            }
        }
        (img, size)
    }

    #[test]
    fn a_fresh_install_copies_the_image_out_twice() {
        let (img, len) = big_real_image(4 * SCAN_CHUNK);
        let s = State::new();
        assert_eq!(s.install(supported(), &img), Ok(messages::APPLIED));
        let sites = shipped_sites();
        let reads = img.reads.get();
        assert_eq!(reads, 2 * (len / SCAN_CHUNK) + sites, "reads");
    }

    #[test]
    #[ignore = "benchmark; run explicitly"]
    fn bench_install_scan() {
        let (img, len) = big_real_image(48 << 20);
        let runs = 5u32;
        let start = std::time::Instant::now();
        for _ in 0..runs {
            let s = State::new();
            assert_eq!(s.install(supported(), &img), Ok(messages::APPLIED));
            for p in s.lock().iter() {
                img.plant(p.at - BASE, p.original());
            }
        }
        let per = start.elapsed() / runs;
        println!(
            "arxan install over {} MiB: {per:?} per run, {} reads",
            len >> 20,
            img.reads.get() / runs as usize
        );
    }
}
