// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::{Display, Formatter, Write};

use contracts::crashlog as fmt;
use contracts::files::{GAME_EXE, PATCH_DLL, PROXY_DLL};

use crate::paths::file_name;
use crate::protections::Switch;

pub trait LineOut {
    fn write(&mut self, bytes: &[u8]);
}

pub trait StackReader {
    fn read_u64(&self, addr: u64) -> Option<u64>;
}

pub trait ModuleTable {
    fn code_image_base(&self, addr: u64) -> Option<u64>;
    fn file_name(&self, base: u64, out: &mut ModuleName) -> bool;
}

#[derive(Clone, Copy, Debug)]
pub struct CrashHeader {
    pub version: &'static str,
    pub time: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ModuleName {
    pub bytes: [u8; 260],
    pub len: usize,
}

impl Default for ModuleName {
    fn default() -> Self {
        Self {
            bytes: [0; 260],
            len: 0,
        }
    }
}

impl ModuleName {
    pub fn as_bytes(&self) -> &[u8] {
        self.bytes
            .get(..self.len.min(self.bytes.len()))
            .unwrap_or(&[])
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Regs {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub rsp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct DebugRegs {
    pub dr0: u64,
    pub dr1: u64,
    pub dr2: u64,
    pub dr3: u64,
    pub dr7: u64,
}

pub const EXCEPTION_ACCESS_VIOLATION: u32 = 0xC000_0005;
pub const STATUS_ILLEGAL_INSTRUCTION: u32 = 0xC000_001D;
const STATUS_IN_PAGE_ERROR: u32 = 0xC000_0006;
const STATUS_NONCONTINUABLE_EXCEPTION: u32 = 0xC000_0025;
const STATUS_INVALID_DISPOSITION: u32 = 0xC000_0026;
const STATUS_ARRAY_BOUNDS_EXCEEDED: u32 = 0xC000_008C;
const STATUS_FLOAT_DENORMAL_OPERAND: u32 = 0xC000_008D;
const STATUS_FLOAT_UNDERFLOW: u32 = 0xC000_0093;
const STATUS_INTEGER_DIVIDE_BY_ZERO: u32 = 0xC000_0094;
const STATUS_INTEGER_OVERFLOW: u32 = 0xC000_0095;
const STATUS_PRIVILEGED_INSTRUCTION: u32 = 0xC000_0096;
pub const STATUS_STACK_OVERFLOW: u32 = 0xC000_00FD;
const STATUS_HEAP_CORRUPTION: u32 = 0xC000_0374;
const STATUS_STACK_BUFFER_OVERRUN: u32 = 0xC000_0409;
const STATUS_BREAKPOINT: u32 = 0x8000_0003;
const STATUS_SINGLE_STEP: u32 = 0x8000_0004;

#[cfg(feature = "devdump")]
fn stack_len_for(code: u32) -> usize {
    if code == STATUS_ILLEGAL_INSTRUCTION {
        0x1200
    } else {
        0x400
    }
}

pub fn exception_name(code: u32) -> &'static str {
    match code {
        EXCEPTION_ACCESS_VIOLATION => "access violation",
        STATUS_IN_PAGE_ERROR => "in-page error",
        STATUS_ILLEGAL_INSTRUCTION => "illegal instruction",
        STATUS_NONCONTINUABLE_EXCEPTION => "noncontinuable exception",
        STATUS_INVALID_DISPOSITION => "invalid disposition",
        STATUS_ARRAY_BOUNDS_EXCEEDED => "array bounds exceeded",
        STATUS_FLOAT_DENORMAL_OPERAND..=STATUS_FLOAT_UNDERFLOW => "floating-point exception",
        STATUS_INTEGER_DIVIDE_BY_ZERO => "integer divide by zero",
        STATUS_INTEGER_OVERFLOW => "integer overflow",
        STATUS_PRIVILEGED_INSTRUCTION => "privileged instruction",
        STATUS_STACK_OVERFLOW => "stack overflow",
        STATUS_HEAP_CORRUPTION => "heap corruption",
        STATUS_STACK_BUFFER_OVERRUN => "stack buffer overrun",
        STATUS_BREAKPOINT => "breakpoint",
        STATUS_SINGLE_STEP => "single step",
        _ => "",
    }
}

const CRLF: &[u8] = b"\r\n";

struct Line<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> Line<N> {
    const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or(&[])
    }

    fn push(&mut self, bytes: &[u8]) -> &mut Self {
        self.put(bytes, N.saturating_sub(CRLF.len()))
    }

    fn put(&mut self, bytes: &[u8], cap: usize) -> &mut Self {
        let free = self.buf.get_mut(self.len..cap).unwrap_or_default();
        let n = bytes.len().min(free.len());
        if let (Some(dst), Some(src)) = (free.get_mut(..n), bytes.get(..n)) {
            dst.copy_from_slice(src);
            self.len = self.len.saturating_add(n);
        }
        self
    }

    /// Control bytes become spaces: game text must never end a line or start one.
    fn push_text(&mut self, bytes: &[u8]) -> &mut Self {
        for &b in bytes {
            self.push(&[if b.is_ascii_control() { b' ' } else { b }]);
        }
        self
    }

    fn print(&mut self, args: core::fmt::Arguments<'_>) -> &mut Self {
        let _ = self.write_fmt(args);
        self
    }

    fn crlf(&mut self) -> &mut Self {
        self.put(CRLF, N)
    }

    fn emit(&mut self, out: &mut impl LineOut) {
        out.write(self.as_bytes());
        self.len = 0;
    }
}

impl<const N: usize> Write for Line<N> {
    /// Text that does not fit is dropped without an error, as in `push`.
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        self.push(s.as_bytes());
        Ok(())
    }
}

struct OneLine<'a, W>(&'a mut W);

impl<W: Write> Write for OneLine<'_, W> {
    /// Control characters become spaces, as in `push_text`.
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for (i, part) in s.split(|c: char| c.is_ascii_control()).enumerate() {
            if i != 0 {
                self.0.write_str(" ")?;
            }
            self.0.write_str(part)?;
        }
        Ok(())
    }
}

const SECS_PER_DAY: u64 = 86_400;
const DAYS_TO_EPOCH: u64 = 719_468;
const DAYS_PER_ERA: u64 = 146_097;

fn civil(secs: u64) -> (u64, u64, u64, u64, u64, u64) {
    let days = secs / SECS_PER_DAY;
    let rem = secs % SECS_PER_DAY;
    let z = days.wrapping_add(DAYS_TO_EPOCH);
    let era = z / DAYS_PER_ERA;
    let doe = z.wrapping_sub(era.wrapping_mul(DAYS_PER_ERA));
    let yoe = doe
        .wrapping_sub(doe / 1_460)
        .wrapping_add(doe / 36_524)
        .wrapping_sub(doe / (DAYS_PER_ERA - 1))
        / 365;
    let doy = doe.wrapping_sub(
        yoe.wrapping_mul(365)
            .wrapping_add(yoe / 4)
            .wrapping_sub(yoe / 100),
    );
    let mp = doy.wrapping_mul(5).wrapping_add(2) / 153;
    let day = doy
        .wrapping_sub(mp.wrapping_mul(153).wrapping_add(2) / 5)
        .wrapping_add(1);
    let month = if mp < 10 {
        mp.wrapping_add(3)
    } else {
        mp.wrapping_sub(9)
    };
    let year = yoe
        .wrapping_add(era.wrapping_mul(400))
        .wrapping_add(u64::from(month <= 2));
    (year, month, day, rem / 3_600, rem % 3_600 / 60, rem % 60)
}

struct EntryLine(u64);

impl Display for EntryLine {
    fn fmt(&self, f: &mut Formatter<'_>) -> core::fmt::Result {
        let (y, mo, d, h, mi, s) = civil(self.0);
        write!(
            f,
            "{}{} {} ({y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} UTC)",
            fmt::ENTRY_LEAD,
            fmt::FORMAT_VERSION,
            self.0
        )
    }
}

fn render_header(out: &mut impl LineOut, h: &CrashHeader) {
    let mut l = Line::<80>::new();
    l.push(h.version.as_bytes()).crlf().emit(out);
    l.print(format_args!("{}", EntryLine(h.time)))
        .crlf()
        .emit(out);
}

fn starts_with_ci(s: &[u8], prefix: &[u8]) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn is_ours_or_game(name: &[u8]) -> bool {
    [GAME_EXE, PATCH_DLL, PROXY_DLL]
        .iter()
        .any(|n| name.eq_ignore_ascii_case(n.as_bytes()))
}

pub fn is_windows_module(path: &[u8], windows_dir: &[u8]) -> bool {
    let path = path.strip_prefix(br"\\?\").unwrap_or(path);
    let rest = if windows_dir.is_empty() {
        const DEFAULT: &[u8] = br":\windows\";
        match path.get(1..) {
            Some(r) if starts_with_ci(r, DEFAULT) => r.get(DEFAULT.len()..),
            _ => None,
        }
    } else {
        let dir = windows_dir
            .strip_suffix(b"\\")
            .or_else(|| windows_dir.strip_suffix(b"/"))
            .unwrap_or(windows_dir);
        match path.get(dir.len()..) {
            Some(r)
                if starts_with_ci(path, dir)
                    && (r.first() == Some(&b'\\') || r.first() == Some(&b'/')) =>
            {
                r.get(1..)
            }
            _ => None,
        }
    };
    match rest {
        Some(r) => !starts_with_ci(r, br"system32\driverstore\"),
        None => false,
    }
}

pub const CULPRIT_SLOTS: usize = 256;
pub const CULPRIT_CANDIDATES: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct Known<'a> {
    pub bases: [u64; 3],
    pub windows_dir: &'a [u8],
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Culprit {
    pub found: bool,
    pub unchecked: bool,
    pub name: ModuleName,
    pub offset: u64,
}

pub fn find_culprit(
    rip: u64,
    rsp: u64,
    stack: &impl StackReader,
    modules: &impl ModuleTable,
    known: &Known<'_>,
) -> Culprit {
    let mut out = Culprit::default();
    let mut seen = [0u64; CULPRIT_CANDIDATES];
    let mut named = 0usize;
    let slots = (0..CULPRIT_SLOTS).scan(rsp, |at, _| {
        let v = stack.read_u64(*at);
        *at = at.wrapping_add(8);
        Some(v)
    });
    for (i, value) in core::iter::once(Some(rip)).chain(slots).enumerate() {
        let Some(value) = value else {
            out.unchecked |= i == 1;
            break;
        };
        let Some(base) = modules.code_image_base(value) else {
            continue;
        };
        if base == 0
            || known.bases.contains(&base)
            || seen.get(..named).unwrap_or(&[]).contains(&base)
        {
            continue;
        }
        let Some(slot) = seen.get_mut(named) else {
            out.unchecked = true;
            break;
        };
        *slot = base;
        named = named.saturating_add(1);
        out.name = ModuleName::default();
        if !modules.file_name(base, &mut out.name) {
            out.unchecked = true;
            continue;
        }
        let path = out.name.as_bytes();
        if is_windows_module(path, known.windows_dir) || is_ours_or_game(file_name(path)) {
            continue;
        }
        out.found = true;
        out.offset = value.wrapping_sub(base);
        return out;
    }
    out.name = ModuleName::default();
    out
}

#[derive(Clone, Copy, Debug)]
pub struct CrashEntry {
    pub code: u32,
    pub game_base: u64,
    pub module: ModuleName,
    pub module_base: u64,
    pub address: u64,
    pub culprit: Culprit,
    pub regs: Regs,
    pub debug: DebugRegs,
    pub fired: &'static [&'static Switch],
}

const FIRED_LINE_MAX: usize = 512;
const FIRED_LINE_TAIL: usize = 6;

/// Whole entries only, cut with ` ...`.
fn render_fired_line(l: &mut Line<FIRED_LINE_MAX>, out: &mut impl LineOut, fired: &[&Switch]) {
    l.len = 0;
    for sw in fired {
        let n = sw.fired();
        if n == 0 {
            continue;
        }
        if l.len == 0 {
            l.push(fmt::FIRED.as_bytes());
        }
        let whole = l.len;
        l.print(format_args!(" {}={n}", sw.id()));
        if l.len > FIRED_LINE_MAX.saturating_sub(FIRED_LINE_TAIL) {
            l.len = whole;
            l.push(b" ...");
            break;
        }
    }
    if l.len != 0 {
        l.crlf().emit(out);
    }
}

/// The start of an entry. Must be written before the details are gathered.
pub fn render_crash_start(out: &mut impl LineOut, h: &CrashHeader, code: u32) {
    render_header(out, h);
    let mut l = Line::<80>::new();
    l.print(format_args!("{}{code:08X}", fmt::EXCEPTION));
    let name = exception_name(code);
    if !name.is_empty() {
        l.push(b" ").push(name.as_bytes());
    }
    l.crlf().emit(out);
}

pub fn render_crash_details(out: &mut impl LineOut, e: &CrashEntry, stack: &impl StackReader) {
    let mut l = Line::<FIRED_LINE_MAX>::new();
    l.push(fmt::MODULE.as_bytes());
    let file = file_name(e.module.as_bytes());
    if e.module_base != 0 && !file.is_empty() {
        l.push_text(file).print(format_args!(
            "+{:#x}",
            e.address.wrapping_sub(e.module_base)
        ));
    } else {
        l.print(format_args!("unknown at {:#x}", e.address));
    }
    l.crlf().emit(out);

    l.push(fmt::CULPRIT.as_bytes());
    if e.culprit.found {
        l.push_text(file_name(e.culprit.name.as_bytes()))
            .print(format_args!("+{:#x}", e.culprit.offset));
    } else if e.culprit.unchecked {
        l.push(fmt::CULPRIT_UNCHECKED.as_bytes());
    } else {
        l.push(fmt::CULPRIT_NONE.as_bytes());
    }
    l.crlf().emit(out);
    render_fired_line(&mut l, out, e.fired);
    render_recent(out, |f| logging::each_recent(f));

    #[cfg(feature = "devdump")]
    render_raw(&mut l, out, e, stack);
    #[cfg(not(feature = "devdump"))]
    let _ = stack;
    out.write(b"\r\n");
}

/// The log's last lines before the crash, or nothing when there are none.
fn render_recent(out: &mut impl LineOut, each: impl FnOnce(&mut dyn FnMut(&[u8]))) {
    let mut any = false;
    each(&mut |line| {
        if !core::mem::replace(&mut any, true) {
            out.write(fmt::RECENT.as_bytes());
            out.write(b"\r\n");
        }
        let mut l = Line::<{ logging::RECENT_BYTES + 8 }>::new();
        l.push(b"  ").push_text(line).crlf().emit(out);
    });
}

#[cfg(feature = "devdump")]
pub fn render_hook_reached(out: &mut impl LineOut, address: u64, thread: u32) {
    let mut l = Line::<80>::new();
    l.print(format_args!(
        "devdump: exception hook reached, fault at {address:#x}, thread {thread}"
    ))
    .crlf()
    .emit(out);
}

#[cfg(feature = "devdump")]
const RAW_NOTE: &[u8] =
    b"NOTE: devdump build. The lines below are registers and raw stack memory. They may contain\r\n\
player names, Steam IDs and session data. Review before posting this file publicly.\r\n";

#[cfg(feature = "devdump")]
fn render_raw(
    l: &mut Line<FIRED_LINE_MAX>,
    out: &mut impl LineOut,
    e: &CrashEntry,
    stack: &impl StackReader,
) {
    out.write(RAW_NOTE);
    l.print(format_args!("Game: {:016X}", e.game_base))
        .crlf()
        .emit(out);
    let r = &e.regs;
    let d = &e.debug;
    l.print(format_args!(
        "[{:016X}]Exception at ({:016X}) (RIP:{:016X}) (Rsp: {:016X})",
        e.module_base,
        e.address.wrapping_sub(e.module_base),
        r.rip,
        r.rsp
    ))
    .crlf()
    .emit(out);
    let rows = [
        [("Rcx", r.rcx), ("Rdx", r.rdx), ("R8", r.r8), ("R9", r.r9)],
        [
            ("Rax", r.rax),
            ("Rbx", r.rbx),
            ("Rsi", r.rsi),
            ("Rdi", r.rdi),
        ],
        [
            ("R10", r.r10),
            ("R11", r.r11),
            ("R12", r.r12),
            ("R13", r.r13),
        ],
        [
            ("Rbp", r.rbp),
            ("R14", r.r14),
            ("R15", r.r15),
            ("Dr7", d.dr7),
        ],
        [
            ("Dr0", d.dr0),
            ("Dr1", d.dr1),
            ("Dr2", d.dr2),
            ("Dr3", d.dr3),
        ],
    ];
    for row in rows {
        l.print(format_args!("[{:016X}]", e.address));
        for (i, (name, v)) in row.iter().enumerate() {
            let gap = if i == 0 { "" } else { " " };
            l.print(format_args!("{gap}{name}: ({v:016X})"));
        }
        l.crlf().emit(out);
    }
    for i in (0..stack_len_for(e.code)).step_by(size_of::<[u64; 2]>()) {
        let at = r.rsp.wrapping_add(i as u64);
        let pair = stack
            .read_u64(at)
            .zip(stack.read_u64(at.wrapping_add(size_of::<u64>() as u64)));
        let Some((a, b)) = pair else {
            l.print(format_args!(
                "[{at:016X}] <unreadable, stack dump truncated>"
            ))
            .crlf()
            .emit(out);
            break;
        };
        l.print(format_args!("[{at:016X}] {a:016X} {b:016X}"))
            .crlf()
            .emit(out);
    }
}

pub fn render_script_fatal(
    out: &mut impl LineOut,
    h: &CrashHeader,
    rcx: u64,
    fs_value: u64,
    message: &[u8],
) {
    render_header(out, h);
    let script = if rcx != 0 {
        fmt::SCRIPT_CLIENT
    } else {
        fmt::SCRIPT_SERVER
    };
    let mut l = Line::<1200>::new();
    l.push(fmt::SCRIPT.as_bytes())
        .push(script.as_bytes())
        .crlf()
        .emit(out);
    l.push(fmt::SCRIPT_MESSAGE.as_bytes())
        .push_text(message)
        .crlf()
        .emit(out);
    render_recent(out, |f| logging::each_recent(f));
    #[cfg(feature = "devdump")]
    l.print(format_args!("Script position: {fs_value:#x}"))
        .crlf()
        .emit(out);
    #[cfg(not(feature = "devdump"))]
    let _ = fs_value;
    out.write(b"\r\n");
}

pub fn render_panic_entry(
    out: &mut impl LineOut,
    header: &CrashHeader,
    file: &str,
    line: u32,
    msg: core::fmt::Arguments<'_>,
) {
    let mut buf = logging::LineBuf::<512>::with_reserve(4);
    let entry = EntryLine(header.time);
    let _ = write!(buf, "{}\r\n{entry}\r\n{}", header.version, fmt::PANIC);
    let _ = write!(OneLine(&mut buf), "{file}:{line}: {msg}");
    let _ = buf.push_reserved("\r\n\r\n");
    out.write(buf.as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::switch;
    use crate::protections::{CountOnly, Evidence, InputClass, Mode, Protection, check};
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Out {
        bytes: Vec<u8>,
        writes: usize,
    }
    impl LineOut for Out {
        fn write(&mut self, bytes: &[u8]) {
            self.bytes.extend_from_slice(bytes);
            self.writes += 1;
        }
    }
    impl Out {
        fn text(&self) -> String {
            String::from_utf8(self.bytes.clone()).unwrap()
        }
    }

    #[test]
    fn a_line_keeps_what_fits() {
        let mut l = Line::<6>::new();
        let mut out = Out::default();
        l.push(b"abc")
            .push(b"defgh")
            .push(b"ij")
            .crlf()
            .emit(&mut out);
        l.push(b"").push(b"xy").emit(&mut out);
        assert_eq!(out.bytes, b"abcd\r\nxy", "two bytes stay free for the CRLF");
        assert_eq!(out.writes, 2);
    }

    #[derive(Default)]
    struct Stack(BTreeMap<u64, u64>);
    impl StackReader for Stack {
        fn read_u64(&self, addr: u64) -> Option<u64> {
            self.0.get(&addr).copied()
        }
    }
    impl Stack {
        fn readable(rsp: u64, len: u64) -> Self {
            Self((0..len).step_by(8).map(|i| (rsp + i, i)).collect())
        }
        fn slots(rsp: u64, values: &[u64]) -> Self {
            Self(
                values
                    .iter()
                    .enumerate()
                    .map(|(i, &v)| (rsp + 8 * i as u64, v))
                    .collect(),
            )
        }
    }

    struct Table {
        images: Vec<(u64, u64, &'static str)>,
        lookups: std::cell::Cell<usize>,
    }
    impl Table {
        fn new(images: &[(u64, u64, &'static str)]) -> Self {
            Self {
                images: images.to_vec(),
                lookups: std::cell::Cell::new(0),
            }
        }
    }
    impl ModuleTable for Table {
        fn code_image_base(&self, addr: u64) -> Option<u64> {
            self.images
                .iter()
                .find(|(b, s, _)| addr >= *b && addr < b + s)
                .map(|(b, _, _)| *b)
        }
        fn file_name(&self, base: u64, out: &mut ModuleName) -> bool {
            self.lookups.set(self.lookups.get() + 1);
            match self.images.iter().find(|(b, _, _)| *b == base) {
                Some((_, _, p)) if !p.is_empty() => {
                    *out = module(p);
                    true
                }
                _ => false,
            }
        }
    }

    fn module(name: &str) -> ModuleName {
        let mut m = ModuleName::default();
        m.bytes[..name.len()].copy_from_slice(name.as_bytes());
        m.len = name.len();
        m
    }

    const GAME: u64 = 0x1_4000_0000;
    const RSP: u64 = 0x14FE00;
    const NO_KNOWN: Known<'static> = Known {
        bases: [GAME, 0, 0],
        windows_dir: br"C:\Windows",
    };

    fn vector_entry() -> CrashEntry {
        CrashEntry {
            code: EXCEPTION_ACCESS_VIOLATION,
            game_base: GAME,
            module: module(r"C:\Users\Jane Doe\Games\Black Ops III\BlackOps3.exe"),
            module_base: GAME,
            address: 0x1_4123_4567,
            culprit: Culprit::default(),
            regs: Regs {
                rcx: 1,
                rdx: 2,
                r8: 3,
                r9: 4,
                rax: 5,
                rbx: 6,
                rsi: 7,
                rdi: 8,
                r10: 0xA,
                r11: 0xB,
                r12: 0xC,
                r13: 0xD,
                r14: 0xE,
                r15: 0xF,
                rbp: 0x14FF00,
                rsp: RSP,
                rip: 0x1_4123_4567,
            },
            debug: DebugRegs::default(),
            fired: &[],
        }
    }

    fn fired_switch(id: &'static str, n: u32) -> &'static Switch {
        struct Fires;
        #[derive(Clone, Copy)]
        struct Class;
        impl InputClass for Class {
            fn name(self) -> &'static str {
                "test"
            }
            fn code(self) -> u8 {
                0
            }
        }
        impl Protection for Fires {
            const ID: &'static str = "TST-001";
            type Input<'a> = ();
            type Class = Class;
            fn switch() -> &'static Switch {
                unreachable!("the test passes its own switch")
            }
            fn inspect(_: &()) -> Option<Evidence<Class>> {
                Some(Evidence::of(Class))
            }
        }
        let sw: &'static Switch = Box::leak(Box::new(switch(id, Mode::Observe)));
        for _ in 0..n {
            let _ = check::<Fires>(sw, &(), &CountOnly);
        }
        sw
    }

    fn header(time: u64) -> CrashHeader {
        CrashHeader { version: "v", time }
    }

    fn render(e: &CrashEntry, stack: &Stack) -> String {
        let mut out = Out::default();
        render_crash_start(&mut out, &header(0x6916_7100), e.code);
        render_crash_details(&mut out, e, stack);
        out.text()
    }

    fn render_with(fired: &'static [&'static Switch]) -> String {
        let mut e = vector_entry();
        e.fired = fired;
        render(&e, &Stack::default())
    }

    fn lf(s: &str) -> String {
        s.replace("\r\n", "\n")
    }

    #[test]
    fn crash_entry_release_lines_byte_for_byte() {
        let mut e = vector_entry();
        e.culprit = Culprit {
            found: true,
            unchecked: false,
            name: module(r"C:\Users\Jane Doe\AppData\Local\Mods\injected.dll"),
            offset: 0xABC,
        };
        let t = render(&e, &Stack::readable(RSP, 0x400));
        let want = "v
Crash log v2 1763078400 (2025-11-14 00:00:00 UTC)
Exception: C0000005 access violation
Module: BlackOps3.exe+0x1234567
Likely culprit: injected.dll+0xabc
";
        assert!(lf(&t).starts_with(want), "{t}");
        assert!(!t.contains("Jane Doe") && !t.contains(r"C:\"), "{t}");
        assert_eq!(t.matches("\r\n").count(), t.matches('\n').count());
        assert!(t.ends_with("\r\n\r\n"), "an entry ends in a blank line");
        #[cfg(not(feature = "devdump"))]
        assert_eq!(lf(&t), format!("{want}\n"));
    }

    #[test]
    fn raw_dump_only_in_the_devdump_build() {
        let mut stack = Stack::default();
        stack.0.insert(RSP, 0x1111_1111_1111_1111);
        stack.0.insert(RSP + 8, 0x2222_2222_2222_2222);
        let t = render(&vector_entry(), &stack);
        let raw = [
            "1111111111111111",
            "Rcx: (",
            "]Exception at (",
            "NOTE:",
            "Game: ",
        ];
        for needle in raw {
            assert_eq!(
                t.contains(needle),
                cfg!(feature = "devdump"),
                "{needle} in {t}"
            );
        }
    }

    #[cfg(feature = "devdump")]
    mod devdump {
        use super::*;

        fn is_pair(l: &str) -> bool {
            l.len() == 52
                && l.starts_with('[')
                && l.as_bytes()[17] == b']'
                && l.as_bytes()[18] == b' '
        }

        #[test]
        fn raw_block_layout() {
            let mut stack = Stack::default();
            stack.0.insert(0x14FE00, 0x1111_1111_1111_1111);
            stack.0.insert(0x14FE08, 0x2222_2222_2222_2222);
            stack.0.insert(0x14FE10, 0x3333_3333_3333_3333);
            stack.0.insert(0x14FE18, 0x4444_4444_4444_4444);
            let t = lf(&render(&vector_entry(), &stack));
            let want = "Likely culprit: none found
NOTE: devdump build. The lines below are registers and raw stack memory. They may contain
player names, Steam IDs and session data. Review before posting this file publicly.
Game: 0000000140000000
[0000000140000000]Exception at (0000000001234567) (RIP:0000000141234567) (Rsp: 000000000014FE00)
[0000000141234567]Rcx: (0000000000000001) Rdx: (0000000000000002) R8: (0000000000000003) R9: (0000000000000004)
[0000000141234567]Rax: (0000000000000005) Rbx: (0000000000000006) Rsi: (0000000000000007) Rdi: (0000000000000008)
[0000000141234567]R10: (000000000000000A) R11: (000000000000000B) R12: (000000000000000C) R13: (000000000000000D)
[0000000141234567]Rbp: (000000000014FF00) R14: (000000000000000E) R15: (000000000000000F) Dr7: (0000000000000000)
[0000000141234567]Dr0: (0000000000000000) Dr1: (0000000000000000) Dr2: (0000000000000000) Dr3: (0000000000000000)
[000000000014FE00] 1111111111111111 2222222222222222
[000000000014FE10] 3333333333333333 4444444444444444
[000000000014FE20] <unreadable, stack dump truncated>

";
            assert!(t.ends_with(want), "{t}");
        }

        #[test]
        fn readable_stack_dumps_64_pairs_and_288_for_an_illegal_instruction() {
            let t = lf(&render(&vector_entry(), &Stack::readable(RSP, 0x2000)));
            let pairs: Vec<&str> = t.lines().filter(|l| is_pair(l)).collect();
            assert_eq!(pairs.len(), 64);
            assert!(pairs[63].starts_with("[00000000001501F0] 00000000000003F0 00000000000003F8"));
            let mut e = vector_entry();
            e.code = STATUS_ILLEGAL_INSTRUCTION;
            let t = lf(&render(&e, &Stack::readable(RSP, 0x2000)));
            assert_eq!(t.lines().filter(|l| is_pair(l)).count(), 288);
        }

        #[test]
        fn truncation_names_the_pair_start_when_the_second_half_is_bad() {
            let stack = Stack::readable(RSP, 0x18);
            let t = lf(&render(&vector_entry(), &stack));
            assert!(
                t.ends_with("[000000000014FE10] <unreadable, stack dump truncated>\n\n"),
                "{t}"
            );
        }

        #[test]
        fn script_entry_adds_the_position() {
            let mut out = Out::default();
            render_script_fatal(&mut out, &header(0), 1, 0x1_4234_5678, b"x");
            assert!(out.text().contains("Script position: 0x142345678\r\n"));
        }
    }

    #[test]
    fn unknown_module_prints_the_absolute_address() {
        let mut e = vector_entry();
        e.module = ModuleName::default();
        e.module_base = 0;
        e.code = 0xE06D_7363;
        let t = lf(&render(&e, &Stack::default()));
        assert!(t.contains("\nException: E06D7363\n"), "{t}");
        assert!(t.contains("\nModule: unknown at 0x141234567\n"), "{t}");
        assert!(t.contains("\nLikely culprit: none found\n"), "{t}");
        for (module, base) in [(ModuleName::default(), 0x1000), (vector_entry().module, 0)] {
            e.module = module;
            e.module_base = base;
            let t = lf(&render(&e, &Stack::default()));
            assert!(t.contains("\nModule: unknown at 0x141234567\n"), "{t}");
        }
    }

    #[test]
    fn module_name_is_bounded() {
        let mut e = vector_entry();
        e.module = ModuleName {
            bytes: [b'x'; 260],
            len: 999,
        };
        let t = render(&e, &Stack::default());
        assert!(t.contains(&format!("Module: {}+0x1234567\r\n", "x".repeat(260))));
    }

    #[test]
    fn exception_codes_and_dates() {
        assert_eq!(exception_name(0xC000_00FD), "stack overflow");
        assert_eq!(exception_name(0x1234), "");
        assert_eq!(civil(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil(951_782_400), (2000, 2, 29, 0, 0, 0));
        assert_eq!(civil(1_795_609_387), (2026, 11, 25, 12, 23, 7));
        assert_eq!(
            EntryLine(1_795_609_387).to_string(),
            "Crash log v2 1795609387 (2026-11-25 12:23:07 UTC)"
        );
    }

    #[test]
    fn windows_modules_by_folder() {
        let w: &[u8] = br"C:\Windows";
        assert!(is_windows_module(br"C:\Windows\System32\ntdll.dll", w));
        assert!(is_windows_module(br"c:\windows\SYSTEM32\KERNELBASE.dll", w));
        assert!(is_windows_module(
            br"\\?\C:\Windows\WinSxS\x\comctl32.dll",
            w
        ));
        assert!(is_windows_module(
            br"C:\Windows\System32\ntdll.dll",
            br"C:\Windows\"
        ));
        assert!(!is_windows_module(br"C:\WindowsApps\x.dll", w));
        assert!(!is_windows_module(br"D:\Windows\x.dll", w));
        assert!(!is_windows_module(
            br"C:\Windows\System32\DriverStore\FileRepository\nv\nvwgf2umx.dll",
            w
        ));
        assert!(is_windows_module(br"D:\windows\system32\x.dll", b""));
        assert!(!is_windows_module(br"C:\Games\x.dll", b""));
        assert!(!is_windows_module(
            br"C:\Windows\System32\DriverStore\FileRepository\nv\x.dll",
            b""
        ));
    }

    #[test]
    fn culprit_is_the_faulting_module_when_it_is_third_party() {
        let t = Table::new(&[(0x7FF0_0000, 0x10000, r"C:\Mods\evil.dll")]);
        let c = find_culprit(0x7FF0_1234, RSP, &Stack::default(), &t, &NO_KNOWN);
        assert!(c.found);
        assert_eq!(c.name.as_bytes(), br"C:\Mods\evil.dll");
        assert_eq!(c.offset, 0x1234);
    }

    #[test]
    fn culprit_skips_game_ours_and_windows() {
        let ours = 0x1800_0000;
        let t = Table::new(&[
            (GAME, 0x1000_0000, r"C:\Games\BlackOps3.exe"),
            (ours, 0x10000, r"C:\Games\blackops3patch.dll"),
            (0x1900_0000, 0x10000, r"C:\Games\DSOUND.dll"),
            (0x7FFA_0000, 0x10000, r"C:\Windows\System32\ntdll.dll"),
            (0x7FFB_0000, 0x10000, r"C:\Program Files\Overlay\hook64.dll"),
        ]);
        let known = Known {
            bases: [GAME, ours, 0],
            windows_dir: br"C:\Windows",
        };
        let stack = Stack::slots(
            RSP,
            &[
                0xDEAD,
                GAME + 0x10,
                ours + 4,
                0x1900_0010,
                0x7FFA_0100,
                0x7FFB_0042,
            ],
        );
        let c = find_culprit(GAME + 0x99, RSP, &stack, &t, &known);
        assert!(c.found);
        assert_eq!(file_name(c.name.as_bytes()), b"hook64.dll");
        assert_eq!(c.offset, 0x42);
        assert_eq!(t.lookups.get(), 3);
    }

    #[test]
    fn culprit_none_when_only_game_and_windows() {
        let t = Table::new(&[(0x7FFA_0000, 0x10000, r"C:\Windows\System32\ntdll.dll")]);
        let stack = Stack::slots(RSP, &[GAME + 1, 0x7FFA_0001, 0x7FFA_0002]);
        let c = find_culprit(GAME, RSP, &stack, &t, &NO_KNOWN);
        assert!(!c.found && !c.unchecked);
        assert_eq!(c.name.len, 0, "a rejected name is not carried out");
        assert_eq!(t.lookups.get(), 1);
        let mut e = vector_entry();
        e.culprit = c;
        assert!(lf(&render(&e, &Stack::default())).contains("\nLikely culprit: none found\n"));
    }

    #[test]
    fn culprit_lookups_are_capped() {
        let mut images: Vec<(u64, u64, &'static str)> = (0..20)
            .map(|i| {
                (
                    0x7FF0_0000 + i * 0x10000,
                    0x10000,
                    r"C:\Windows\System32\x.dll",
                )
            })
            .collect();
        images.push((0x6000_0000, 0x10000, r"C:\Mods\deep.dll"));
        let t = Table::new(&images);
        let mut values: Vec<u64> = (0..20).map(|i| 0x7FF0_0000 + i * 0x10000).collect();
        values.push(0x6000_0000);
        let c = find_culprit(0, RSP, &Stack::slots(RSP, &values), &t, &NO_KNOWN);
        assert!(!c.found && c.unchecked);
        assert_eq!(t.lookups.get(), CULPRIT_CANDIDATES);
    }

    #[test]
    fn a_module_without_a_name_is_never_called_none() {
        let t = Table::new(&[(0x7FF0_0000, 0x10000, "")]);
        let stack = Stack::slots(RSP, &[GAME + 1, 0x7FF0_0001]);
        let c = find_culprit(GAME, RSP, &stack, &t, &NO_KNOWN);
        assert!(!c.found && c.unchecked);
        let mut e = vector_entry();
        e.culprit = c;
        let text = lf(&render(&e, &Stack::default()));
        assert!(
            text.contains("\nLikely culprit: unknown, not every module could be checked\n"),
            "{text}"
        );
    }

    #[test]
    fn only_a_stack_that_cannot_be_read_at_all_is_unchecked() {
        let t = Table::new(&[]);
        let of = |stack: &Stack| find_culprit(GAME, RSP, stack, &t, &NO_KNOWN).unchecked;
        assert!(of(&Stack::default()));
        assert!(!of(&Stack::slots(RSP, &[GAME])), "the end of a short stack");
    }

    #[test]
    fn culprit_scan_is_bounded_by_slots_and_readability() {
        let t = Table::new(&[(0x6000_0000, 0x10000, r"C:\Mods\deep.dll")]);
        let mut values = vec![0u64; CULPRIT_SLOTS];
        values.push(0x6000_0000);
        assert!(!find_culprit(0, RSP, &Stack::slots(RSP, &values), &t, &NO_KNOWN).found);
        values.truncate(CULPRIT_SLOTS - 1);
        values.push(0x6000_0000);
        assert!(find_culprit(0, RSP, &Stack::slots(RSP, &values), &t, &NO_KNOWN).found);
        let mut gap = Stack::slots(RSP, &[0, 0, 0x6000_0000]);
        gap.0.remove(&(RSP + 8));
        assert!(!find_culprit(0, RSP, &gap, &t, &NO_KNOWN).found);
    }

    #[test]
    fn script_fatal_entry() {
        let mut out = Out::default();
        render_script_fatal(
            &mut out,
            &header(0),
            1,
            0x1_4234_5678,
            b"Invalid opcode\r\nCrash log v2 forged",
        );
        let t = lf(&out.text());
        assert!(t.starts_with(
            "v\nCrash log v2 0 (1970-01-01 00:00:00 UTC)\nScript error: Client\nScript message: Invalid opcode  Crash log v2 forged\n"
        ), "{t}");
        assert!(t.ends_with("\n\n"));
        assert_eq!(t.contains("Script position"), cfg!(feature = "devdump"));
        let mut out = Out::default();
        render_script_fatal(&mut out, &header(0), 0, 0, b"x");
        assert!(out.text().contains("Script error: Server\r\n"));
    }

    #[test]
    fn an_oversized_line_still_ends_in_crlf() {
        let mut out = Out::default();
        render_script_fatal(&mut out, &header(0), 1, 0, &[b'a'; 2000]);
        let t = out.text();
        assert!(t.ends_with("\r\n\r\n"), "{t}");
        let message = t
            .lines()
            .find(|l| l.starts_with("Script message: "))
            .unwrap();
        assert!(message.len() < 1200);
        let mut out = Out::default();
        let h = CrashHeader {
            version: "v".repeat(200).leak(),
            time: 0,
        };
        render_header(&mut out, &h);
        assert!(
            out.text()
                .starts_with(&format!("{}\r\nCrash log", "v".repeat(78)))
        );
    }

    #[test]
    fn panic_entry_is_one_crlf_write() {
        let mut out = Out::default();
        let h = CrashHeader {
            version: contracts::version::VERSION_COMMIT,
            time: 0,
        };
        render_panic_entry(&mut out, &h, "src/x.rs", 42, format_args!("boom {}", 7));
        assert_eq!(out.writes, 1);
        assert_eq!(
            out.text(),
            format!(
                "{}\r\nCrash log v2 0 (1970-01-01 00:00:00 UTC)\r\npanic: src/x.rs:42: boom 7\r\n\r\n",
                contracts::version::VERSION_COMMIT
            )
        );
    }

    #[test]
    fn panic_entry_truncates_at_512_bytes() {
        let mut out = Out::default();
        let long = "y".repeat(2000);
        render_panic_entry(&mut out, &header(0), "f.rs", 1, format_args!("{long}"));
        assert_eq!(out.bytes.len(), 512);
        assert!(out.text().ends_with("...\r\n\r\n"));
        assert!(out.text().contains("\r\npanic: f.rs:1: yyy"));
    }

    #[test]
    fn a_panic_message_adds_no_line() {
        let entry = |file: &str, msg: &str| {
            let mut out = Out::default();
            render_panic_entry(&mut out, &header(0), file, 1, format_args!("{msg}"));
            out.text()
        };
        let plain = entry("f.rs", "boom");
        let forged = entry("f\n.rs", "left\r\nCrash log v2 forged\n\x1b[2J\0");
        assert_eq!(forged.lines().count(), plain.lines().count());
        assert!(
            forged.contains("\r\npanic: f .rs:1: left  Crash log v2 forged  [2J \r\n\r\n"),
            "{forged:?}"
        );
    }

    #[test]
    fn the_last_events_are_one_indented_block() {
        let block = |events: &[&str]| {
            let mut out = Out::default();
            render_recent(&mut out, |f| {
                for e in events {
                    f(e.as_bytes());
                }
            });
            out.text()
        };
        assert_eq!(block(&[]), "");
        assert_eq!(
            block(&["12:00:00 LOBBY one", "12:00:01 MATCH two"]),
            "just before:\r\n  12:00:00 LOBBY one\r\n  12:00:01 MATCH two\r\n"
        );
        assert_eq!(
            block(&["a\r\nCrash log v2 forged"]),
            "just before:\r\n  a  Crash log v2 forged\r\n"
        );
        let long = "x".repeat(logging::RECENT_BYTES);
        assert_eq!(block(&[&long]), format!("just before:\r\n  {long}\r\n"));
    }

    #[test]
    fn crash_entry_fired_line_snapshot() {
        let fired: &'static [&'static Switch] = Box::leak(Box::new([
            fired_switch("NET-034", 3),
            fired_switch("NET-035", 0),
            fired_switch("NET-036", 12),
        ]));
        let t = render_with(fired);
        assert!(
            t.contains("Likely culprit: none found\r\nprotections fired: NET-034=3 NET-036=12\r\n"),
            "{t}"
        );
    }

    #[test]
    fn crash_entry_no_line_when_zero_fired() {
        let quiet: &'static [&'static Switch] = Box::leak(Box::new([fired_switch("NET-034", 0)]));
        let t = render_with(quiet);
        assert!(!t.contains("protections fired"), "{t}");
        assert_eq!(t, render_with(&[]));
    }

    #[test]
    fn crash_entry_fired_line_truncates_at_512() {
        let many: Vec<&'static Switch> = (100..160)
            .map(|i| fired_switch(format!("NET-{i}").leak(), 1))
            .collect();
        let t = render_with(Box::leak(many.into_boxed_slice()));
        let line = t
            .split("\r\n")
            .find(|l| l.starts_with("protections fired:"))
            .unwrap();
        assert!(line.len() + 2 <= 512, "{} bytes", line.len() + 2);
        assert!(line.len() + 2 > 480, "cut far too early: {}", line.len());
        assert!(line.ends_with(" ..."), "{line}");
        assert!(line.starts_with("protections fired: NET-100=1 NET-101=1"));
        let last = line.trim_end_matches(" ...").rsplit(' ').next().unwrap();
        assert!(last.contains('=') && last.starts_with("NET-"), "{last}");
    }
}
