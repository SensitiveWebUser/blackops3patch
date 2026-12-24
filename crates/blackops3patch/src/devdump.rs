// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::conf::{istream_int, last_value};
use game_data::{Memory, MemoryExt};
use std::io::{self, Write};

pub const PAGE: usize = 4096;

pub fn partial_name(file: &str) -> String {
    format!("{file}.partial")
}

pub fn clean_file(time_date_stamp: u32) -> String {
    format!("BlackOps3.{time_date_stamp:08X}.clean.devdump.bin")
}

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;

pub fn region_readable(r: &game_data::arxan::RegionInfo) -> bool {
    r.committed && r.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
}

pub fn requested(conf: &[u8]) -> bool {
    last_value(conf, contracts::conf::DEVDUMP_KEY).is_some_and(|v| istream_int(v) == Some(1))
}

/// Exactly `devdump=2`, last line wins: dump the image of any build and install nothing.
pub fn image_only(conf: &[u8]) -> bool {
    last_value(conf, contracts::conf::DEVDUMP_KEY).is_some_and(|v| istream_int(v) == Some(2))
}

pub fn activate(
    conf: Option<&[u8]>,
    dump_only: impl FnOnce(),
    lc: &crate::lifecycle::Lifecycle,
    act: &impl crate::lifecycle::Activation,
) {
    if conf.is_some_and(image_only) {
        dump_only();
    } else {
        crate::lifecycle::run_patching(lc, act);
    }
}

const SAMPLES: u32 = 1024;
const PDATA_ENTRY: u32 = 12;
pub const DECRYPTED_PERCENT: u32 = 50;

pub fn code_percent(mem: &impl Memory, base: usize) -> Option<u32> {
    let img = game_data::memory::MappedImage { mem, base };
    let (dir, size) = pe::Pe::parse(&img, pe::Layout::Mapped)
        .ok()?
        .exception_directory()?;
    let count = size.checked_div(PDATA_ENTRY)?;
    let step = usize::try_from(count.div_ceil(SAMPLES).max(1)).ok()?;
    let at = |rva: u32| base.checked_add(usize::try_from(rva).ok()?);
    let (mut seen, mut code) = (0u32, 0u32);
    for i in (0..count).step_by(step) {
        let entry = dir.checked_add(i.checked_mul(PDATA_ENTRY)?)?;
        let begin = mem.u32(at(entry)?).ok()?;
        seen = seen.saturating_add(1);
        if mem.u8(at(begin)?).is_ok_and(|b| b >> 4 == 4) {
            code = code.saturating_add(1);
        }
    }
    code.saturating_mul(100).checked_div(seen)
}

pub const SETTLE_S: u32 = 60;
pub const GIVE_UP_S: u32 = 600;

pub const UNPROTECTED_NOTICE: &str = "BlackOps3Patch developer build: image dump only.\n\n\
    Nothing is installed, so NOTHING IS PROTECTED. Do not go online.\n\n\
    To turn this off, remove devdump=2 from blackops3patch.conf and restart the game.";

pub trait ImageOnly {
    fn show_unprotected_notice(&self);
    fn code_percent(&self) -> Option<u32>;
    fn sleep_one_second(&self);
    fn log(&self, level: logging::Level, line: core::fmt::Arguments<'_>);
    fn dump(&self);
}

pub fn run_image_only(env: &impl ImageOnly) {
    use logging::Level;
    env.log(
        Level::Info,
        format_args!("devdump: image only, nothing is installed; waiting for decrypted code"),
    );
    env.show_unprotected_notice();
    let mut settled = 0u32;
    let mut last = None;
    for _ in 0..GIVE_UP_S {
        last = env.code_percent();
        settled = match last {
            Some(p) if p >= DECRYPTED_PERCENT => settled.saturating_add(1),
            _ => 0,
        };
        if settled > SETTLE_S {
            break;
        }
        env.sleep_one_second();
    }
    let percent = last.unwrap_or(0);
    if settled > SETTLE_S {
        env.log(
            Level::Info,
            format_args!("devdump: code looks decrypted ({percent}%)"),
        );
    } else {
        env.log(
            Level::Warn,
            format_args!("devdump: code still looks ENCRYPTED ({percent}%), dumping anyway"),
        );
    }
    env.dump();
}

#[derive(Default, Debug)]
pub struct Once {
    requested: Option<bool>,
    done: bool,
}

impl Once {
    pub fn tick(
        &mut self,
        conf_changed: bool,
        read_requested: impl FnOnce() -> bool,
        run: impl FnOnce() -> Option<bool>,
    ) {
        if self.done {
            return;
        }
        if conf_changed || self.requested.is_none() {
            self.requested = Some(read_requested());
        }
        if self.requested == Some(true) {
            match run() {
                Some(true) => self.done = true,
                Some(false) => self.requested = Some(false),
                None => {}
            }
        }
    }
}

pub fn guarded<T>(lc: &crate::lifecycle::Lifecycle, f: impl FnOnce() -> T) -> Option<T> {
    use core::sync::atomic::Ordering;
    let _g = lc.try_guard()?;
    if !lc.installed.load(Ordering::Acquire) {
        return None;
    }
    Some(f())
}

const E_LFANEW: usize = 60;
const COFF_FROM_NT: usize = 4;
const OPT_FROM_NT: usize = 24;
const COFF_NUMBER_OF_SECTIONS: usize = 2;
const COFF_SIZE_OF_OPTIONAL_HEADER: usize = 16;
const OPT_SECTION_ALIGNMENT: usize = 32;
const OPT_FILE_ALIGNMENT: usize = 36;
const OPT_SIZE_OF_HEADERS: usize = 60;
const OPT_NUMBER_OF_RVA_AND_SIZES: usize = 108;
const OPT_DATA_DIRECTORIES: usize = 112;
const DIR_SECURITY: usize = 4;
const SECTION_HEADER_SIZE: usize = 40;
const SEC_VIRTUAL_SIZE: usize = 8;
const SEC_VIRTUAL_ADDRESS: usize = 12;
const SEC_SIZE_OF_RAW_DATA: usize = 16;
const SEC_POINTER_TO_RAW_DATA: usize = 20;

fn field<const N: usize>(b: &[u8], at: usize) -> Result<[u8; N], pe::Error> {
    at.checked_add(N)
        .and_then(|end| b.get(at..end))
        .and_then(|s| s.try_into().ok())
        .ok_or(pe::Error::Truncated)
}

fn get_u16(b: &[u8], at: usize) -> Result<u16, pe::Error> {
    field(b, at).map(u16::from_le_bytes)
}

fn get_u32(b: &[u8], at: usize) -> Result<u32, pe::Error> {
    field(b, at).map(u32::from_le_bytes)
}

fn put_u32(b: &mut [u8], at: usize, v: u32) -> Result<(), pe::Error> {
    at.checked_add(4)
        .and_then(|end| b.get_mut(at..end))
        .ok_or(pe::Error::Truncated)?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn at(base: usize, off: usize) -> Result<usize, pe::Error> {
    base.checked_add(off).ok_or(pe::Error::Truncated)
}

/// Headers rewritten for the mapped-layout file. The certificate directory is cleared: it holds
/// a file offset, not an RVA, so it would point at unrelated bytes.
pub fn rebuild_headers(headers: &[u8]) -> Result<Vec<u8>, pe::Error> {
    pe::Pe::parse(headers, pe::Layout::Mapped)?;
    let mut out = headers.to_vec();
    let nt = usize::try_from(get_u32(headers, E_LFANEW)?).map_err(|_| pe::Error::BadLfanew)?;
    let coff = at(nt, COFF_FROM_NT)?;
    let opt = at(nt, OPT_FROM_NT)?;
    let sections = get_u16(headers, at(coff, COFF_NUMBER_OF_SECTIONS)?)?;
    let size_of_opt = get_u16(headers, at(coff, COFF_SIZE_OF_OPTIONAL_HEADER)?)?;

    let section_alignment = get_u32(headers, at(opt, OPT_SECTION_ALIGNMENT)?)?;
    put_u32(&mut out, at(opt, OPT_FILE_ALIGNMENT)?, section_alignment)?;

    let dirs = get_u32(headers, at(opt, OPT_NUMBER_OF_RVA_AND_SIZES)?)?;
    if usize::try_from(dirs).is_ok_and(|n| n > DIR_SECURITY) {
        let entry = at(opt, OPT_DATA_DIRECTORIES + DIR_SECURITY * 8)?;
        put_u32(&mut out, entry, 0)?;
        put_u32(&mut out, at(entry, 4)?, 0)?;
    }

    let mut s = at(opt, usize::from(size_of_opt))?;
    let mut first_va = u32::MAX;
    for _ in 0..sections {
        let virtual_size = get_u32(headers, at(s, SEC_VIRTUAL_SIZE)?)?;
        let virtual_address = get_u32(headers, at(s, SEC_VIRTUAL_ADDRESS)?)?;
        put_u32(&mut out, at(s, SEC_SIZE_OF_RAW_DATA)?, virtual_size)?;
        put_u32(&mut out, at(s, SEC_POINTER_TO_RAW_DATA)?, virtual_address)?;
        first_va = first_va.min(virtual_address);
        s = at(s, SECTION_HEADER_SIZE)?;
    }

    let soh_at = at(opt, OPT_SIZE_OF_HEADERS)?;
    let soh = get_u32(headers, soh_at)?;
    let rounded = match section_alignment {
        0 => soh,
        a => soh.div_ceil(a).saturating_mul(a),
    };
    put_u32(&mut out, soh_at, rounded.min(first_va).max(soh))?;
    Ok(out)
}

pub fn copy_pages(
    mem: &impl Memory,
    readable: impl Fn(usize) -> bool,
    base: usize,
    size: usize,
    headers: &[u8],
    out: &mut impl Write,
) -> io::Result<u32> {
    let mut page = [0u8; PAGE];
    let mut unreadable = 0u32;
    let mut off = 0usize;
    while off < size {
        let len = PAGE.min(size.saturating_sub(off));
        let Some(buf) = page.get_mut(..len) else {
            break;
        };
        let addr = base
            .checked_add(off)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        if !readable(addr) || mem.read(addr, buf).is_err() {
            buf.fill(0);
            unreadable = unreadable.saturating_add(1);
        }
        if let Some(h) = headers.get(off..) {
            let n = h.len().min(len);
            if let (Some(dst), Some(src)) = (buf.get_mut(..n), h.get(..n)) {
                dst.copy_from_slice(src);
            }
        }
        out.write_all(buf)?;
        off = off.saturating_add(len);
    }
    Ok(unreadable)
}

#[cfg(windows)]
pub mod live {
    use super::*;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::path::Path;

    struct LiveImage {
        base: usize,
    }

    impl ImageOnly for LiveImage {
        fn show_unprotected_notice(&self) {
            let spawned = std::thread::Builder::new()
                .name(String::from("blackops3patch-notice"))
                .spawn(|| crate::report::show_warning_box(UNPROTECTED_NOTICE));
            if let Err(e) = spawned {
                logging::warn!("devdump: unprotected notice not shown ({e})");
            }
        }
        fn code_percent(&self) -> Option<u32> {
            super::code_percent(&crate::mem::ProbedMemory, self.base)
        }
        fn sleep_one_second(&self) {
            std::thread::sleep(core::time::Duration::from_secs(1));
        }
        fn log(&self, level: logging::Level, line: core::fmt::Arguments<'_>) {
            logging::log!(level, "{line}");
        }
        fn dump(&self) {
            dump_clean(self.base, crate::paths::known_data_dir());
        }
    }

    pub fn activate(lc: &crate::lifecycle::Lifecycle, act: &impl crate::lifecycle::Activation) {
        use crate::config_watch::ConfFs;
        static DUMP_ONLY: AtomicBool = AtomicBool::new(false);
        if DUMP_ONLY.load(Ordering::Acquire) {
            return;
        }
        let conf = crate::config_watch::StdConfFs::new(crate::paths::data_dir()).read();
        super::activate(
            conf.as_deref().map(|b| b.as_slice()),
            || {
                if !DUMP_ONLY.swap(true, Ordering::AcqRel) {
                    start_image_only();
                }
            },
            lc,
            act,
        );
    }

    fn start_image_only() {
        crate::paths::create_data_dir();
        crate::log_target().set_banner(format_args!("{}", contracts::version::VERSION_FULL));
        logging::install(crate::log_target());
        logging::set_enabled(true);
        let base = crate::paths::exe_base();
        let spawned = std::thread::Builder::new()
            .name(String::from("blackops3patch-devdump"))
            .spawn(move || run_image_only(&LiveImage { base }));
        if let Err(e) = spawned {
            logging::warn!("devdump: failed: {:?}", e.kind());
        }
    }

    pub fn dump_clean(base: usize, dir: Option<&Path>) -> bool {
        let mem = crate::mem::ProbedMemory;
        let img = game_data::memory::MappedImage { mem: &mem, base };
        let Some(ids) = pe::header_ids(&img) else {
            logging::warn!("devdump: failed: {:?}", io::ErrorKind::InvalidData);
            return false;
        };
        dump_as(base, dir, &clean_file(ids.time_date_stamp))
    }

    pub fn dump(base: usize, dir: Option<&Path>) -> bool {
        dump_as(base, dir, contracts::files::DEVDUMP_FILE)
    }

    fn dump_as(base: usize, dir: Option<&Path>, file: &str) -> bool {
        core::hint::black_box(contracts::files::DEVDUMP_MARKER);
        let Some(dir) = dir else {
            logging::warn!("devdump: failed: {:?}", io::ErrorKind::NotFound);
            return false;
        };
        let partial = dir.join(partial_name(file));
        let result = write(base, &partial, file)
            .and_then(|k| std::fs::rename(&partial, dir.join(file)).map(|()| k));
        match result {
            Ok(k) => {
                logging::info!("devdump: done ({k} unreadable pages)");
                true
            }
            Err(e) => {
                let _ = std::fs::remove_file(&partial);
                logging::warn!("devdump: failed: {:?}", e.kind());
                false
            }
        }
    }

    fn invalid<E>(_: E) -> io::Error {
        io::Error::from(io::ErrorKind::InvalidData)
    }

    fn write(base: usize, path: &Path, file: &str) -> io::Result<u32> {
        let mem = crate::mem::ProbedMemory;
        let mut first = vec![0u8; PAGE];
        mem.read(base, &mut first).map_err(invalid)?;
        let size = pe::Pe::parse(first.as_slice(), pe::Layout::Mapped)
            .map_err(invalid)?
            .size_of_image();
        let headers = rebuild_headers(&first).map_err(invalid)?;
        let size = usize::try_from(size).map_err(invalid)?;
        logging::info!("devdump: writing {file} ({size} bytes)");
        const WRITE_BUFFER: usize = 1 << 20;
        let mut w = io::BufWriter::with_capacity(WRITE_BUFFER, std::fs::File::create(path)?);
        let readable = |addr| crate::mem::query(addr).is_some_and(|r| region_readable(&r));
        let unreadable = copy_pages(&mem, readable, base, size, &headers, &mut w)?;
        w.flush()?;
        Ok(unreadable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::memory::fake::FakeMemory;
    use pe::test_image::{Spec, build};

    fn mapped() -> pe::test_image::Built {
        build(
            &Spec::with_exports(&[("Probe", 0x1010)]),
            pe::Layout::Mapped,
        )
    }

    #[test]
    fn requested_only_by_exactly_one() {
        assert!(requested(b"playername=x\ndevdump=1\n"));
        assert!(requested(b"devdump=1\r\n"));
        assert!(requested(b"devdump=0\ndevdump=1\n"));
        for off in [
            &b""[..],
            b"devdump=0\n",
            b"devdump=2\n",
            b"devdump=\n",
            b"devdump=1\ndevdump=0\n",
        ] {
            assert!(!requested(off), "{}", String::from_utf8_lossy(off));
        }
    }

    #[test]
    fn rebuilt_headers_map_sections_one_to_one() {
        let img = mapped();
        let hdr = img
            .bytes
            .get(..pe::test_image::SIZE_OF_HEADERS as usize)
            .unwrap();
        let rebuilt = rebuild_headers(hdr).unwrap();
        assert_eq!(rebuilt.len(), hdr.len());
        let p = pe::Pe::parse(rebuilt.as_slice(), pe::Layout::File).unwrap();
        assert_eq!(p.sections().len(), 3);
        for s in p.sections() {
            assert_eq!(s.raw_offset, s.virtual_address);
            assert_eq!(s.raw_size, s.virtual_size);
        }
        let opt = img.offsets.opt;
        assert_eq!(
            get_u32(&rebuilt, opt + OPT_FILE_ALIGNMENT),
            Ok(pe::test_image::SECTION_ALIGN)
        );
        let mut dump = img.bytes.clone();
        dump[..rebuilt.len()].copy_from_slice(&rebuilt);
        let exports = pe::Pe::parse(dump.as_slice(), pe::Layout::File)
            .unwrap()
            .exports()
            .unwrap();
        assert_eq!(exports.len(), 1);
        assert_eq!(exports[0].name, b"Probe");
    }

    #[test]
    fn rebuilt_headers_clear_the_certificate_directory() {
        let img = mapped();
        let mut hdr = img.bytes[..pe::test_image::SIZE_OF_HEADERS as usize].to_vec();
        let entry = img.offsets.data_dirs + DIR_SECURITY * 8;
        put_u32(&mut hdr, entry, 0x3000).unwrap();
        put_u32(&mut hdr, entry + 4, 0x80).unwrap();
        let rebuilt = rebuild_headers(&hdr).unwrap();
        assert_eq!(get_u32(&rebuilt, entry), Ok(0));
        assert_eq!(get_u32(&rebuilt, entry + 4), Ok(0));
    }

    #[test]
    fn rebuild_refuses_what_is_not_a_pe() {
        assert!(rebuild_headers(b"not a PE").is_err());
        let img = mapped();
        assert!(rebuild_headers(&img.bytes[..img.offsets.sections + 50]).is_err());
    }

    #[test]
    fn unreadable_page_is_zero_filled_and_counted() {
        const BASE: usize = 0x1_4000_0000;
        let mut mem = FakeMemory::new();
        mem.map(BASE, &[0xAA; PAGE]);
        mem.map(BASE + 2 * PAGE, &[0xCC; PAGE]);
        let size = 2 * PAGE + 100;
        let headers = [0x11u8; 16];
        let mut out = Vec::new();
        let k = copy_pages(&mem, |_| true, BASE, size, &headers, &mut out).unwrap();
        assert_eq!(k, 1);
        assert_eq!(out.len(), size);
        assert_eq!(&out[..16], &headers);
        assert!(out[16..PAGE].iter().all(|&b| b == 0xAA));
        assert!(out[PAGE..2 * PAGE].iter().all(|&b| b == 0));
        assert!(out[2 * PAGE..].iter().all(|&b| b == 0xCC));
    }

    #[test]
    fn page_the_region_check_rejects_is_skipped_unread() {
        const BASE: usize = 0x1_4000_0000;
        let mut mem = FakeMemory::new();
        mem.map(BASE, &[0xAA; 3 * PAGE]);
        let mut out = Vec::new();
        let k = copy_pages(&mem, |a| a != BASE + PAGE, BASE, 3 * PAGE, &[], &mut out).unwrap();
        assert_eq!(k, 1);
        assert!(out[PAGE..2 * PAGE].iter().all(|&b| b == 0));
        assert!(
            out[..PAGE]
                .iter()
                .chain(&out[2 * PAGE..])
                .all(|&b| b == 0xAA)
        );
    }

    #[test]
    fn region_readable_rejects_guard_noaccess_and_uncommitted() {
        let r = |committed, protect| game_data::arxan::RegionInfo {
            base: 0,
            size: PAGE,
            committed,
            protect,
        };
        assert!(region_readable(&r(true, 0x02)));
        assert!(region_readable(&r(true, 0x20)));
        assert!(!region_readable(&r(true, 0x01)));
        assert!(!region_readable(&r(true, 0x104)));
        assert!(!region_readable(&r(false, 0x02)));
    }

    #[test]
    fn size_of_headers_rounds_up_to_the_new_alignment_capped_at_the_first_section() {
        let img = mapped();
        let soh = img.offsets.opt + 60;
        let hdr = &img.bytes[..pe::test_image::SIZE_OF_HEADERS as usize];
        assert_eq!(get_u32(&rebuild_headers(hdr).unwrap(), soh), Ok(0x1000));
        let mut big = hdr.to_vec();
        put_u32(&mut big, img.offsets.opt + OPT_SECTION_ALIGNMENT, 0x4000).unwrap();
        assert_eq!(get_u32(&rebuild_headers(&big).unwrap(), soh), Ok(0x1000));
    }

    #[test]
    fn partial_name_is_the_final_name_plus_a_suffix() {
        for file in [
            contracts::files::DEVDUMP_FILE.to_owned(),
            clean_file(0x0000_00AB),
        ] {
            assert!(file.ends_with(".devdump.bin"));
            assert_eq!(partial_name(&file), format!("{file}.partial"));
        }
    }

    #[test]
    fn a_clean_dump_is_named_by_its_stamp_and_never_as_the_hooked_one() {
        assert_eq!(clean_file(0xAB), "BlackOps3.000000AB.clean.devdump.bin");
        assert_ne!(clean_file(1), clean_file(2));
        assert_ne!(clean_file(1), contracts::files::DEVDUMP_FILE);
    }

    #[test]
    fn image_only_is_exactly_two_and_excludes_the_dump_after_install() {
        assert!(image_only(b"devdump=1\ndevdump=2\r\n"));
        assert!(!requested(b"devdump=2\n"));
        for off in [
            &b""[..],
            b"devdump=1\n",
            b"devdump=3\n",
            b"devdump=2\ndevdump=0\n",
        ] {
            assert!(!image_only(off), "{}", String::from_utf8_lossy(off));
        }
    }

    const BASE: usize = 0x1_4000_0000;

    fn with_functions(starts: [u8; 4]) -> FakeMemory {
        const TEXT: u32 = 0x1000;
        const TABLE: u32 = 0x100;
        let mut text = vec![0u8; 0x200];
        for (i, b) in (0u32..).zip(starts) {
            let begin = TEXT + i * 0x20;
            text[(i * 0x20) as usize] = b;
            pe::test_image::put_runtime_function(
                &mut text,
                TEXT + TABLE + i * PDATA_ENTRY,
                (begin, begin + 0x20, 0),
            );
        }
        let img = build(
            &Spec {
                text,
                exception_directory: Some((TEXT + TABLE, 4 * PDATA_ENTRY)),
                ..Spec::with_exports(&[("Probe", 0x1010)])
            },
            pe::Layout::Mapped,
        );
        let mut mem = FakeMemory::new();
        mem.map(BASE, &img.bytes);
        mem
    }

    #[test]
    fn code_percent_counts_functions_that_start_like_x64_code() {
        assert_eq!(
            code_percent(&with_functions([0x48, 0x40, 0x4C, 0x55]), BASE),
            Some(75)
        );
        assert_eq!(
            code_percent(&with_functions([0x9A, 0x13, 0xF0, 0x00]), BASE),
            Some(0)
        );
        assert_eq!(code_percent(&FakeMemory::new(), BASE), None);
        let mut no_table = FakeMemory::new();
        no_table.map(BASE, &mapped().bytes);
        assert_eq!(code_percent(&no_table, BASE), None);
    }

    struct Env<F: Fn(u32) -> Option<u32>> {
        percent: F,
        slept: core::cell::Cell<u32>,
        dumps: core::cell::Cell<u32>,
        warned: core::cell::Cell<bool>,
        notices: core::cell::Cell<u32>,
    }

    impl<F: Fn(u32) -> Option<u32>> ImageOnly for Env<F> {
        fn show_unprotected_notice(&self) {
            assert_eq!((self.slept.get(), self.dumps.get()), (0, 0));
            self.notices.set(self.notices.get() + 1);
        }
        fn code_percent(&self) -> Option<u32> {
            (self.percent)(self.slept.get())
        }
        fn sleep_one_second(&self) {
            assert_eq!(self.dumps.get(), 0);
            self.slept.set(self.slept.get() + 1);
        }
        fn log(&self, level: logging::Level, _: core::fmt::Arguments<'_>) {
            self.warned
                .set(self.warned.get() || level == logging::Level::Warn);
        }
        fn dump(&self) {
            self.dumps.set(self.dumps.get() + 1);
        }
    }

    fn wait(percent: impl Fn(u32) -> Option<u32>) -> (u32, u32, bool) {
        let e = Env {
            percent,
            slept: Default::default(),
            dumps: Default::default(),
            warned: Default::default(),
            notices: Default::default(),
        };
        run_image_only(&e);
        assert_eq!(e.notices.get(), 1, "one notice, whatever the wait does");
        (e.slept.get(), e.dumps.get(), e.warned.get())
    }

    #[test]
    fn the_notice_says_what_is_off_and_how_to_turn_it_back_on() {
        for want in [
            "NOTHING IS PROTECTED",
            "Do not go online",
            "remove devdump=2",
        ] {
            assert!(UNPROTECTED_NOTICE.contains(want), "{want}");
        }
    }

    #[test]
    fn the_dump_waits_for_code_that_stays_decrypted() {
        assert_eq!(wait(|_| Some(DECRYPTED_PERCENT)), (SETTLE_S, 1, false));
        assert_eq!(
            wait(|s| Some(if s < 5 { 7 } else { 88 })),
            (5 + SETTLE_S, 1, false)
        );
        assert_eq!(
            wait(|s| (s != 30).then_some(88)),
            (31 + SETTLE_S, 1, false),
            "a gap restarts the wait"
        );
    }

    #[test]
    fn code_that_never_looks_decrypted_is_dumped_once_with_a_warning() {
        assert_eq!(wait(|_| Some(7)), (GIVE_UP_S, 1, true));
        assert_eq!(wait(|_| None), (GIVE_UP_S, 1, true));
    }

    #[cfg(windows)]
    #[test]
    fn the_clean_dump_of_a_mapped_exe_has_its_header_size_and_leaves_no_partial() {
        let base = crate::paths::exe_base();
        assert!(code_percent(&crate::mem::ProbedMemory, base).is_some_and(|p| p <= 100));
        let dir = std::env::temp_dir().join(format!("bo3p-devdump-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(live::dump_clean(base, Some(&dir)));
        let files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        assert_eq!(files.len(), 1, "{files:?}");
        let bytes = std::fs::read(&files[0]).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let p = pe::Pe::parse(bytes.as_slice(), pe::Layout::File).unwrap();
        assert_eq!(bytes.len(), p.size_of_image() as usize);
        let stamp = pe::header_ids(bytes.as_slice()).unwrap().time_date_stamp;
        assert_eq!(files[0].file_name().unwrap(), clean_file(stamp).as_str());
        assert!(!live::dump_clean(base, None), "no known folder, no file");
    }

    #[test]
    fn once_runs_after_activation_and_never_again() {
        let mut o = Once::default();
        let (mut reads, mut runs) = (0, 0);
        for ran in [None, None, Some(true), Some(true), Some(true)] {
            o.tick(
                false,
                || {
                    reads += 1;
                    true
                },
                || {
                    runs += 1;
                    ran
                },
            );
        }
        assert_eq!((reads, runs), (1, 3));
    }

    #[test]
    fn a_failed_dump_waits_for_the_next_conf_edit() {
        let mut o = Once::default();
        let mut runs = 0;
        let mut tick = |o: &mut Once, changed, ran| {
            o.tick(
                changed,
                || true,
                || {
                    runs += 1;
                    ran
                },
            )
        };
        tick(&mut o, false, Some(false));
        tick(&mut o, false, Some(true));
        tick(&mut o, true, Some(true));
        tick(&mut o, true, Some(true));
        assert_eq!(runs, 2, "failed, then re-armed by the edit, then done");
    }

    #[test]
    fn once_without_the_key_never_runs_until_the_conf_asks() {
        let mut o = Once::default();
        let mut runs = 0;
        o.tick(
            false,
            || false,
            || {
                runs += 1;
                Some(true)
            },
        );
        o.tick(
            false,
            || panic!("re-read without a change"),
            || {
                runs += 1;
                Some(true)
            },
        );
        assert_eq!(runs, 0);
        o.tick(
            true,
            || true,
            || {
                runs += 1;
                Some(true)
            },
        );
        assert_eq!(runs, 1);
        o.tick(
            true,
            || true,
            || {
                runs += 1;
                Some(true)
            },
        );
        assert_eq!(runs, 1, "never again once done");
    }

    #[test]
    fn guarded_skips_until_installed_and_when_busy() {
        use core::sync::atomic::Ordering;
        let lc = crate::lifecycle::Lifecycle::new();
        assert_eq!(guarded(&lc, || 1), None, "activation not finished");
        lc.installed.store(true, Ordering::Release);
        {
            let _held = lc.lock.lock().unwrap();
            assert_eq!(guarded(&lc, || 2), None, "lock busy");
        }
        assert_eq!(guarded(&lc, || 3), Some(3));
    }
}
