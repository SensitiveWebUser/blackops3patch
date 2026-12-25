// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::conf::{istream_int, last_value};
use game_data::{Memory, MemoryExt};
use std::io::{self, Write};

pub const PAGE: usize = 4096;

pub fn partial_name(file: &str) -> String {
    format!("{file}.partial")
}

/// A dump that is encrypted or has holes has its own name, so it never replaces a good one.
pub fn dump_file(decrypted: bool, unreadable: u32) -> &'static str {
    if decrypted && unreadable == 0 {
        contracts::files::DEVDUMP_FILE
    } else {
        "BlackOps3.unusable.devdump.bin"
    }
}

const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;

pub fn region_readable(r: &game_data::arxan::RegionInfo) -> bool {
    r.committed && r.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plan {
    Install,
    Dump,
    DrillUnknownVersion,
    DrillCrash,
}

/// A build the patch does not know cannot be installed on, so it is dumped without being asked.
/// The drills run paths that a normal start never reaches.
pub fn plan(conf: Option<&[u8]>, known_build: bool) -> Plan {
    let asked = conf
        .and_then(|c| last_value(c, contracts::conf::DEVDUMP_KEY))
        .and_then(istream_int);
    match (known_build, asked) {
        (false, _) => Plan::Dump,
        (true, None | Some(0)) => Plan::Install,
        (true, Some(2)) => Plan::DrillUnknownVersion,
        (true, Some(3)) => Plan::DrillCrash,
        (true, Some(_)) => Plan::Dump,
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
const PROGRESS_S: u32 = 60;

pub const UNPROTECTED_NOTICE: &str = "BlackOps3Patch developer build: image dump only.\n\n\
    Nothing is installed, so NOTHING IS PROTECTED. Do not go online.\n\n\
    When the log says SUCCESS, close the game, copy BlackOps3.exe into the dump folder and put the \
    normal BlackOps3Patch files back.";

pub const FAILED_NOTICE: &str = "BlackOps3Patch developer build: the image dump FAILED.\n\n\
    No new dump was written. The reason is in blackops3patch_trace.log, in the blackops3patch \
    folder. If there is no log, the disk is full or that folder cannot be written to.";

pub const CRASH_DRILL_NOTICE: &str = "BlackOps3Patch developer build: crash log test.\n\n\
    60 seconds after you press OK the game will stop on purpose. Then end it and look at crashes.log, \
    in the blackops3patch folder.\n\nIf the game still runs after 2 minutes, the test FAILED.";

pub const CRASH_DRILL_NOT_RUN: &str = "BlackOps3Patch developer build: the crash log test did NOT run.\n\n\
    The patch could not install its crash handler. The reason is in the blackops3patch folder: \
    crashes.log, and blackops3patch_trace.log if the debug log is on.";

struct Percent(Option<u32>);

impl core::fmt::Display for Percent {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self.0 {
            Some(p) => write!(f, "{p}%"),
            None => f.write_str("no readable function table"),
        }
    }
}

pub trait ImageOnly {
    fn show_unprotected_notice(&self);
    fn show_failed_notice(&self);
    fn code_percent(&self) -> Option<u32>;
    fn sleep_one_second(&self);
    fn log(&self, level: logging::Level, line: core::fmt::Arguments<'_>);
    /// The pages that could not be read, or `None` if no dump was written.
    fn dump(&self, decrypted: bool) -> Option<u32>;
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
    for waited in 0..=GIVE_UP_S.saturating_add(SETTLE_S) {
        last = env.code_percent();
        settled = match last {
            Some(p) if p >= DECRYPTED_PERCENT => settled.saturating_add(1),
            _ => 0,
        };
        if settled > SETTLE_S || (waited >= GIVE_UP_S && settled == 0) {
            break;
        }
        if waited.is_multiple_of(PROGRESS_S) {
            env.log(
                Level::Info,
                format_args!(
                    "devdump: waited {waited} s of at most {GIVE_UP_S}, decrypted code: {}",
                    Percent(last)
                ),
            );
        }
        env.sleep_one_second();
    }
    let percent = Percent(last);
    let decrypted = settled > SETTLE_S;
    if decrypted {
        env.log(
            Level::Info,
            format_args!("devdump: code looks decrypted ({percent})"),
        );
    } else {
        env.log(
            Level::Warn,
            format_args!("devdump: code still looks ENCRYPTED ({percent}), dumping anyway"),
        );
    }
    match (env.dump(decrypted), decrypted) {
        (Some(0), true) => env.log(
            Level::Info,
            format_args!(
                "devdump: SUCCESS, close the game, then copy BlackOps3.exe into the dump folder"
            ),
        ),
        (Some(unreadable), true) => env.log(
            Level::Warn,
            format_args!(
                "devdump: INCOMPLETE, {unreadable} pages could not be read and are zero in the dump"
            ),
        ),
        (Some(_), false) => env.log(
            Level::Warn,
            format_args!("devdump: NOT USABLE, a file was written but its code looks encrypted"),
        ),
        (None, _) => {
            env.log(
                Level::Error,
                format_args!("devdump: FAILED, no new dump was written"),
            );
            env.show_failed_notice();
        }
    }
}

/// What to check for the errors a dump is likely to meet.
pub fn failure_hint(kind: io::ErrorKind) -> &'static str {
    use io::ErrorKind as K;
    match kind {
        K::StorageFull | K::QuotaExceeded | K::WriteZero => "the disk is full",
        K::PermissionDenied | K::ReadOnlyFilesystem => {
            "the blackops3patch folder cannot be written to, or the old dump is open elsewhere"
        }
        K::NotFound => "the blackops3patch folder is missing",
        K::InvalidData => "the game's header is unreadable",
        _ => "unexpected error",
    }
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
        fn show_failed_notice(&self) {
            crate::report::show_warning_box(FAILED_NOTICE);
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
        fn dump(&self, decrypted: bool) -> Option<u32> {
            dump(self.base, crate::paths::known_data_dir(), decrypted)
        }
    }

    pub fn activate(lc: &crate::lifecycle::Lifecycle, act: &impl crate::lifecycle::Activation) {
        use crate::config_watch::ConfFs;
        static STARTED: AtomicBool = AtomicBool::new(false);
        let conf = crate::config_watch::StdConfFs::new(crate::paths::data_dir()).read();
        let base = crate::paths::exe_base();
        let known = game_data::build_detect::detect(&crate::mem::ProbedMemory, base).is_some();
        match super::plan(conf.as_deref().map(|b| b.as_slice()), known) {
            Plan::Install => crate::lifecycle::run_patching(lc, act),
            _ if STARTED.swap(true, Ordering::AcqRel) => {}
            Plan::Dump => start_image_only(base),
            Plan::DrillUnknownVersion => {
                crate::paths::create_data_dir();
                act.record_start(contracts::start::Start::UnsupportedBuild);
                act.report_install_failure(false, "drill");
            }
            Plan::DrillCrash => drill_crash(lc, act),
        }
    }

    const DRILL_CRASH_STEP_S: u64 = 10;
    const DRILL_CRASH_STEPS: u64 = 6;

    fn drill_crash(lc: &crate::lifecycle::Lifecycle, act: &impl crate::lifecycle::Activation) {
        crate::paths::create_data_dir();
        crate::exceptions::open_log();
        note(format_args!("starting"));
        crate::lifecycle::run_patching(lc, act);
        if lc.exception_hook_state() != crate::lifecycle::ExcHookState::Installed {
            note(format_args!("NOT RUN, the exception hook is missing"));
            crate::report::show_warning_box(CRASH_DRILL_NOT_RUN);
            return;
        }
        crate::report::show_warning_box(CRASH_DRILL_NOTICE);
        for left in (1..=DRILL_CRASH_STEPS).rev() {
            let seconds = left.saturating_mul(DRILL_CRASH_STEP_S);
            note(format_args!("the game will crash in {seconds} s"));
            std::thread::sleep(core::time::Duration::from_secs(DRILL_CRASH_STEP_S));
        }
        note(format_args!("crashing now"));
        let (hook, filter) = crate::exceptions::still_in_place();
        note(format_args!(
            "exception hook in place: {hook}, last-chance filter in place: {filter}"
        ));
        crate::mem::raise_access_violation("devdump: crash drill")
    }

    fn note(line: core::fmt::Arguments<'_>) {
        crate::exceptions::write_log_line(format_args!("devdump: crash drill, {line}"));
    }

    fn start_image_only(base: usize) {
        crate::paths::create_data_dir();
        if let Some(dir) = crate::paths::known_data_dir() {
            let _ = std::fs::remove_file(dir.join(contracts::files::START_FILE));
        }
        crate::log_target().set_banner(format_args!("{}", contracts::version::VERSION_FULL));
        logging::install(crate::log_target());
        logging::set_enabled(true);
        let spawned = std::thread::Builder::new()
            .name(String::from("blackops3patch-devdump"))
            .spawn(move || run_image_only(&LiveImage { base }));
        if let Err(e) = spawned {
            log_failure(&e);
            crate::report::show_warning_box(FAILED_NOTICE);
        }
    }

    fn log_failure(e: &io::Error) {
        let kind = e.kind();
        let code = e.raw_os_error().unwrap_or(0);
        logging::error!(
            "devdump: failed: {} ({kind:?}, Windows error {code})",
            failure_hint(kind)
        );
    }

    pub fn dump(base: usize, data_dir: Option<&Path>, decrypted: bool) -> Option<u32> {
        core::hint::black_box(contracts::files::DEVDUMP_MARKER);
        let saved = data_dir
            .ok_or_else(|| io::ErrorKind::NotFound.into())
            .and_then(|dir| save(base, dir, decrypted));
        if let Err(e) = &saved {
            log_failure(e);
        }
        saved.ok()
    }

    fn save(base: usize, data_dir: &Path, decrypted: bool) -> io::Result<u32> {
        logging::info!("devdump: reading the game's header");
        let mem = crate::mem::ProbedMemory;
        let ids = pe::header_ids(&game_data::memory::MappedImage { mem: &mem, base })
            .ok_or(io::ErrorKind::InvalidData)?;
        let folder = contracts::files::dump_folder(ids.time_date_stamp);
        let dir = data_dir.join(&folder);
        logging::info!("devdump: creating the folder {folder}");
        std::fs::create_dir_all(&dir)?;
        let partial = dir.join(partial_name(contracts::files::DEVDUMP_FILE));
        let made = write(base, &partial).and_then(|(unreadable, size)| {
            let file = dump_file(decrypted, unreadable);
            std::fs::rename(&partial, dir.join(file)).map(|()| (file, unreadable, size))
        });
        if made.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        let (file, unreadable, size) = made?;
        logging::info!(
            "devdump: wrote {file} to {folder} ({size} bytes, {unreadable} of {} pages unreadable)",
            size.div_ceil(PAGE)
        );
        Ok(unreadable)
    }

    fn invalid<E>(_: E) -> io::Error {
        io::Error::from(io::ErrorKind::InvalidData)
    }

    fn write(base: usize, path: &Path) -> io::Result<(u32, usize)> {
        let mem = crate::mem::ProbedMemory;
        let mut first = vec![0u8; PAGE];
        mem.read(base, &mut first).map_err(invalid)?;
        let size = pe::Pe::parse(first.as_slice(), pe::Layout::Mapped)
            .map_err(invalid)?
            .size_of_image();
        let headers = rebuild_headers(&first).map_err(invalid)?;
        let size = usize::try_from(size).map_err(invalid)?;
        logging::info!("devdump: writing {size} bytes");
        const WRITE_BUFFER: usize = 1 << 20;
        let mut w = io::BufWriter::with_capacity(WRITE_BUFFER, std::fs::File::create(path)?);
        const PROGRESS_BYTES: usize = 64 << 20;
        let readable = |addr: usize| {
            let done = addr.saturating_sub(base);
            if done.is_multiple_of(PROGRESS_BYTES) {
                logging::info!("devdump: at {done} of {size} bytes");
            }
            crate::mem::query(addr).is_some_and(|r| region_readable(&r))
        };
        let unreadable = copy_pages(&mem, readable, base, size, &headers, &mut w)?;
        w.into_inner()?.sync_all()?;
        Ok((unreadable, size))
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
    fn an_unknown_build_is_dumped_unasked_and_a_known_one_only_when_asked() {
        for conf in [None, Some(&b"devdump=0\n"[..]), Some(b"devdump=2\n")] {
            assert_eq!(plan(conf, false), Plan::Dump);
        }
        assert_eq!(plan(None, true), Plan::Install);
        for (conf, want) in [
            (&b"devdump=1\r\n"[..], Plan::Dump),
            (b"devdump=0\ndevdump=1\n", Plan::Dump),
            (b"devdump=2\n", Plan::DrillUnknownVersion),
            (b"devdump=3\n", Plan::DrillCrash),
            (b"", Plan::Install),
            (b"debuglog=1\n", Plan::Install),
            (b"devdump=\n", Plan::Install),
            (b"devdump=1\ndevdump=0\n", Plan::Install),
        ] {
            assert_eq!(
                plan(Some(conf), true),
                want,
                "{}",
                String::from_utf8_lossy(conf)
            );
        }
    }

    #[test]
    fn an_unusable_dump_never_takes_the_name_of_a_good_one() {
        let good = dump_file(true, 0);
        assert_eq!(good, contracts::files::DEVDUMP_FILE);
        for bad in [dump_file(false, 0), dump_file(true, 1), dump_file(false, 1)] {
            assert_ne!(bad, good);
            assert!(bad.ends_with(".devdump.bin"));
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
        written: Option<u32>,
        warned: core::cell::Cell<bool>,
        notices: core::cell::Cell<u32>,
        failures: core::cell::Cell<u32>,
        lines: core::cell::RefCell<Vec<String>>,
    }

    impl<F: Fn(u32) -> Option<u32>> ImageOnly for Env<F> {
        fn show_unprotected_notice(&self) {
            assert_eq!((self.slept.get(), self.dumps.get()), (0, 0));
            self.notices.set(self.notices.get() + 1);
        }
        fn show_failed_notice(&self) {
            self.failures.set(self.failures.get() + 1);
        }
        fn code_percent(&self) -> Option<u32> {
            (self.percent)(self.slept.get())
        }
        fn sleep_one_second(&self) {
            assert_eq!(self.dumps.get(), 0);
            self.slept.set(self.slept.get() + 1);
        }
        fn log(&self, level: logging::Level, line: core::fmt::Arguments<'_>) {
            self.warned
                .set(self.warned.get() || level != logging::Level::Info);
            self.lines.borrow_mut().push(line.to_string());
        }
        fn dump(&self, _decrypted: bool) -> Option<u32> {
            self.dumps.set(self.dumps.get() + 1);
            self.written
        }
    }

    fn run<F: Fn(u32) -> Option<u32>>(percent: F, written: Option<u32>) -> Env<F> {
        let e = Env {
            percent,
            written,
            slept: Default::default(),
            dumps: Default::default(),
            warned: Default::default(),
            notices: Default::default(),
            failures: Default::default(),
            lines: Default::default(),
        };
        run_image_only(&e);
        e
    }

    fn wait(percent: impl Fn(u32) -> Option<u32>) -> (u32, u32, bool) {
        let e = run(percent, Some(0));
        assert_eq!(e.notices.get(), 1, "one notice, whatever the wait does");
        (e.slept.get(), e.dumps.get(), e.warned.get())
    }

    #[test]
    fn the_notice_says_what_is_off_and_what_to_do_after() {
        for want in [
            "NOTHING IS PROTECTED",
            "Do not go online",
            "put the normal BlackOps3Patch files back",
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
    fn a_settle_period_running_at_the_limit_is_finished() {
        for start in [GIVE_UP_S - SETTLE_S, GIVE_UP_S - 1, GIVE_UP_S] {
            let late = move |s| Some(if s < start { 7 } else { 88 });
            assert_eq!(wait(late), (start + SETTLE_S, 1, false), "{start}");
        }
        let dip = GIVE_UP_S + 10;
        assert_eq!(
            wait(|s| Some(if (GIVE_UP_S - 1..dip).contains(&s) {
                88
            } else {
                7
            })),
            (dip, 1, true),
            "a gap after the limit ends the wait"
        );
    }

    #[test]
    fn code_that_never_looks_decrypted_is_dumped_once_with_a_warning() {
        assert_eq!(wait(|_| Some(7)), (GIVE_UP_S, 1, true));
        assert_eq!(wait(|_| None), (GIVE_UP_S, 1, true));
    }

    #[test]
    fn the_last_line_says_whether_the_dump_can_be_used() {
        for (percent, written, want, failures) in [
            (88, Some(0), "devdump: SUCCESS", 0),
            (88, Some(3), "devdump: INCOMPLETE, 3 pages", 0),
            (7, Some(0), "devdump: NOT USABLE", 0),
            (88, None, "devdump: FAILED", 1),
            (7, None, "devdump: FAILED", 1),
        ] {
            let e = run(|_| Some(percent), written);
            let lines = e.lines.borrow();
            assert!(lines.last().unwrap().starts_with(want), "{lines:#?}");
            assert_eq!(e.failures.get(), failures);
        }
    }

    #[test]
    fn the_wait_is_logged_once_a_minute() {
        let e = run(|_| None, Some(0));
        let lines = e.lines.borrow();
        let waits = lines.iter().filter(|l| l.contains("devdump: waited"));
        assert_eq!(waits.count(), 10);
        assert!(
            lines[2].contains("waited 60 s of at most 600"),
            "{lines:#?}"
        );
        assert!(lines[2].contains("no readable function table"));
    }

    #[test]
    fn likely_failures_say_what_to_check() {
        use io::ErrorKind as K;
        assert!(failure_hint(K::StorageFull).contains("disk is full"));
        assert!(failure_hint(K::PermissionDenied).contains("cannot be written to"));
        assert!(failure_hint(K::NotFound).contains("missing"));
    }

    #[cfg(windows)]
    fn dump_in(tag: &str, prepare: impl Fn(&std::path::Path)) -> (bool, Vec<(String, Vec<u8>)>) {
        let base = crate::paths::exe_base();
        let ids = game_data::build_detect::report_ids(&crate::mem::ProbedMemory, base).unwrap();
        let data = std::env::temp_dir().join(format!("bo3p-devdump-{tag}-{}", std::process::id()));
        let dir = data.join(contracts::files::dump_folder(ids.time_date_stamp));
        std::fs::create_dir_all(&dir).unwrap();
        prepare(&dir);
        let ok = live::dump(base, Some(&data), true).is_some();
        let mut files: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap())
            .filter(|e| e.path().is_file())
            .map(|e| {
                let name = e.file_name().into_string().unwrap();
                (name, std::fs::read(e.path()).unwrap())
            })
            .collect();
        files.sort();
        std::fs::remove_dir_all(&data).unwrap();
        (ok, files)
    }

    #[cfg(windows)]
    #[test]
    fn the_dump_replaces_an_older_one_and_matches_the_running_exe() {
        use contracts::files::DEVDUMP_FILE;
        assert!(
            code_percent(&crate::mem::ProbedMemory, crate::paths::exe_base())
                .is_some_and(|p| p <= 100)
        );
        let (ok, files) = dump_in("saved", |dir| {
            std::fs::write(dir.join(DEVDUMP_FILE), b"an older dump").unwrap();
        });
        assert!(ok);
        let [(name, dump)] = files.as_slice() else {
            panic!("{} files", files.len());
        };
        assert_eq!(name, DEVDUMP_FILE);
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let p = pe::Pe::parse(dump.as_slice(), pe::Layout::File).unwrap();
        assert_eq!(dump.len(), p.size_of_image() as usize);
        assert_eq!(
            pe::header_ids(dump.as_slice()),
            pe::header_ids(exe.as_slice())
        );
        assert!(
            live::dump(crate::paths::exe_base(), None, true).is_none(),
            "no known folder"
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_dump_that_cannot_be_saved_fails_and_leaves_no_partial() {
        let (ok, files) = dump_in("taken", |dir| {
            std::fs::create_dir(dir.join(contracts::files::DEVDUMP_FILE)).unwrap();
        });
        assert!(!ok);
        assert!(files.iter().all(|(name, _)| !name.ends_with(".partial")));
    }
}
