// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use core::ffi::c_void;
use core::sync::atomic::{AtomicU32, AtomicU64};
use std::sync::OnceLock;

use game_data::Game;
use game_data::exceptions::Redirect;

use crate::protections::Telemetry;
use crate::protections::activity::{self, Activity};

pub mod crash;
pub mod dispatcher;
pub mod script;
#[cfg(windows)]
mod sys;

pub use crash::{
    CrashEntry, CrashHeader, DebugRegs, Known, LineOut, ModuleName, ModuleTable, Regs, StackReader,
    find_culprit, render_crash_details, render_crash_start, render_panic_entry,
    render_script_fatal,
};
#[cfg(all(windows, feature = "devdump"))]
pub use sys::still_in_place;
#[cfg(all(windows, feature = "devdump"))]
pub use sys::write_log_line;
#[cfg(windows)]
pub use sys::{install_hook, prepare_log, write_panic_entry};

pub type ZwContinueFn = unsafe extern "system" fn(*mut c_void, u8) -> i32;

/// The folder is opened at install, the file only by the first entry.
#[derive(Debug)]
pub struct CrashLog {
    pub folder: usize,
    pub name: Box<[u16]>,
    pub file: core::sync::atomic::AtomicUsize,
}

#[derive(Debug, Clone, Copy)]
pub struct CrashFns {
    pub nt_suspend_process: usize,
    pub lock_loader: usize,
    pub unlock_loader: usize,
}

pub struct State {
    pub dump_owner: DumpOwner,
    pub zw_continue: OnceLock<ZwContinueFn>,
    pub crash_log: OnceLock<CrashLog>,
    pub crash_fns: OnceLock<CrashFns>,
    pub previous_filter: OnceLock<usize>,
}

impl State {
    pub const fn new() -> Self {
        Self {
            dump_owner: DumpOwner::new(0),
            zw_continue: OnceLock::new(),
            crash_log: OnceLock::new(),
            crash_fns: OnceLock::new(),
            previous_filter: OnceLock::new(),
        }
    }
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fault {
    pub address: u64,
    pub code: u32,
    pub flags: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RedirectRow {
    pub index: usize,
    pub redirect: &'static Redirect,
}

impl core::ops::Deref for RedirectRow {
    type Target = Redirect;
    fn deref(&self) -> &Redirect {
        self.redirect
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Redirect(RedirectRow),
    ScriptError,
    Dump { stack_len: usize, fatal: bool },
    NotHandled,
}

pub const EXCEPTION_NONCONTINUABLE: u32 = 0x1;

const CXX_THROW: u32 = 0xE06D_7363;
const DOTNET_THROW: u32 = 0xE043_4352;

/// C++ and .NET throws are raised non-continuable even when a handler is waiting for them.
fn is_language_throw(code: u32) -> bool {
    matches!(code, CXX_THROW | DOTNET_THROW)
}

/// A stack overflow leaves too little stack to log it.
pub fn log_when_unhandled(code: u32, flags: u32) -> bool {
    flags & EXCEPTION_NONCONTINUABLE != 0 || code != crash::STATUS_STACK_OVERFLOW
}

pub const ROWS: usize = game_data::exceptions::REDIRECTS.len();

pub const ROW_NAMES: [&str; ROWS] = [
    "EXC-001 killcam-anim",
    "EXC-002 zbarrier-attach-weapon",
    "EXC-003 asm-set-animation-rate",
    "EXC-004 orphaned-thread",
    "EXC-005 character-index",
    "EXC-006 lua-crash-1",
    "EXC-007 lua-crash-2",
    "EXC-008 lua-crash-3",
    "EXC-009 lua-null-string-rcx",
    "EXC-010 unnamed",
    "EXC-011 clientfield-gsc",
    "EXC-012 clientfield",
    "EXC-013 clientfield",
    "EXC-014 clientfield-csc",
    "EXC-015 clientfield-gsc",
    "EXC-016 zns",
    "EXC-017 entity-impact-type",
    "EXC-018 dobj-bone-index",
];

pub static RECOVERY_COUNTERS: [AtomicU32; ROWS] = [const { AtomicU32::new(0) }; ROWS];

pub fn count_recovery(counters: &[AtomicU32; ROWS], row: usize) {
    if let Some(c) = counters.get(row) {
        c.fetch_add(1, core::sync::atomic::Ordering::Relaxed);
    }
}

pub static RECOVERY_RECORDS: [&Activity; ROWS] = [
    &activity::EXC_001,
    &activity::EXC_002,
    &activity::EXC_003,
    &activity::EXC_004,
    &activity::EXC_005,
    &activity::EXC_006,
    &activity::EXC_007,
    &activity::EXC_008,
    &activity::EXC_009,
    &activity::EXC_010,
    &activity::EXC_011,
    &activity::EXC_012,
    &activity::EXC_013,
    &activity::EXC_014,
    &activity::EXC_015,
    &activity::EXC_016,
    &activity::EXC_017,
    &activity::EXC_018,
];

pub fn record_recovery(row: usize, t: &impl Telemetry) {
    if let Some(a) = RECOVERY_RECORDS.get(row) {
        a.acted(0, t);
    }
}

pub fn record_script_error(fatal: bool, t: &impl Telemetry) {
    if !fatal {
        activity::EXC_020.acted(0, t);
    }
}

pub fn recovery_snapshot(counters: &[AtomicU32; ROWS]) -> [u32; ROWS] {
    counters
        .each_ref()
        .map(|c| c.load(core::sync::atomic::Ordering::Relaxed))
}

pub fn recovery_delta(prev: &[u32; ROWS], now: &[u32; ROWS]) -> impl Iterator<Item = (usize, u32)> {
    prev.iter()
        .zip(now)
        .map(|(p, n)| n.wrapping_sub(*p))
        .enumerate()
        .filter(|&(_, d)| d != 0)
}

#[cfg(test)]
pub fn classify(game: &Game, f: &Fault) -> Decision {
    classify_opt(Some(game), f)
}

// EXC-019: Crash recovery running where it should not.
/// `game` is `None` before `GAME` is known. No register value is special-cased: a peer-steered
/// register must not let a fault skip the table and the crash path.
pub fn classify_opt(game: Option<&Game>, f: &Fault) -> Decision {
    if let Some(game) = game
        && f.code == crash::EXCEPTION_ACCESS_VIOLATION
    {
        if let Ok(addr) = usize::try_from(f.address)
            && let Some(index) = game_data::exceptions::redirect_index(game, addr)
            && let Some(redirect) = game_data::exceptions::REDIRECTS.get(index)
        {
            return Decision::Redirect(RedirectRow { index, redirect });
        }
        if game.addr(game_data::addr::SCRVM_ERROR) as u64 == f.address {
            return Decision::ScriptError;
        }
    }
    if is_language_throw(f.code) {
        return Decision::NotHandled;
    }
    if f.code == crash::EXCEPTION_ACCESS_VIOLATION || f.flags & EXCEPTION_NONCONTINUABLE != 0 {
        let (stack_len, fatal) = dump_for(f.code);
        return Decision::Dump { stack_len, fatal };
    }
    Decision::NotHandled
}

pub fn dump_for(code: u32) -> (usize, bool) {
    (
        crash::stack_len_for(code),
        code != crash::STATUS_ILLEGAL_INSTRUCTION,
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Edits {
    pub rax: Option<u64>,
    pub rcx: Option<u64>,
    pub rdx: Option<u64>,
    pub rsi: Option<u64>,
    pub r8: Option<u64>,
    pub rip: Option<u64>,
    pub rsp: Option<u64>,
    pub push: Option<u64>,
}

const PAGE: usize = 0x1000;

#[repr(C, align(4096))]
pub struct EmptyStringPage(core::cell::UnsafeCell<[u8; PAGE]>);

// SAFETY: only handed to the game as a raw address; Rust reads it only in single-threaded tests.
unsafe impl Sync for EmptyStringPage {}

static EMPTY_STRING_PAGE: EmptyStringPage = EmptyStringPage(core::cell::UnsafeCell::new([0; PAGE]));

pub fn empty_string_ptr() -> u64 {
    EMPTY_STRING_PAGE.0.get() as u64
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Statics {
    pub empty_string: u64,
    pub clientfield_msg: u64,
    pub runtime_error_return: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    pub rsp: u64,
    pub live: [core::ops::Range<u64>; 2],
}

/// The slot for a pushed return address: entry alignment needs a 16-aligned `rsp`, and the
/// slot must not overlap the context the resume reads. `None` takes the crash path.
pub fn return_slot(f: &Frame) -> Option<u64> {
    if !f.rsp.is_multiple_of(16) {
        return None;
    }
    let slot = f.rsp.checked_sub(8)?;
    let end = f.rsp;
    let clear = f.live.iter().all(|r| end <= r.start || r.end <= slot);
    clear.then_some(slot)
}

pub fn redirect_edits(game: &Game, r: &Redirect, s: &Statics, f: &Frame) -> Option<Edits> {
    use game_data::exceptions::{RedirectAction, Reg};
    let live = |rva| game.addr(rva) as u64;
    Some(match r.action {
        RedirectAction::Jump { rip, zero_rax } => Edits {
            rax: zero_rax.then_some(0),
            rip: Some(live(rip)),
            ..Edits::default()
        },
        RedirectAction::EmptyStringInto(reg) => {
            let p = Some(s.empty_string);
            match reg {
                Reg::Rcx => Edits {
                    rcx: p,
                    ..Edits::default()
                },
                Reg::Rdx => Edits {
                    rdx: p,
                    ..Edits::default()
                },
                Reg::Rsi => Edits {
                    rsi: p,
                    ..Edits::default()
                },
            }
        }
        RedirectAction::ScriptRuntimeError { instance } => Edits {
            rcx: Some(instance),
            rdx: Some(s.clientfield_msg),
            r8: Some(0),
            rip: Some(live(game_data::addr::SCRVM_RUNTIME_ERROR)),
            rsp: Some(return_slot(f)?),
            push: Some(s.runtime_error_return),
            ..Edits::default()
        },
    })
}

pub type DumpOwner = AtomicU64;

const FATAL_OWNER: u64 = 1 << 32;

fn owner_word(tid: u32, fatal: bool) -> u64 {
    u64::from(tid) | if fatal { FATAL_OWNER } else { 0 }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Claim {
    Write,
    Skip,
    SuspendProcess,
}

// EXC-021: Crash entries that are unbounded or hold personal data.
// EXC-022: A crashed game that keeps running.
/// `wait` pauses briefly and returns false once the budget is spent. The wait is bounded because
/// the writer may need a lock this thread holds.
pub fn claim_dump(
    owner: &DumpOwner,
    self_tid: u32,
    fatal: bool,
    mut wait: impl FnMut() -> bool,
) -> Claim {
    use core::sync::atomic::Ordering::SeqCst;
    loop {
        let Err(held) = owner.compare_exchange(0, owner_word(self_tid, fatal), SeqCst, SeqCst)
        else {
            return Claim::Write;
        };
        if !fatal {
            return Claim::Skip;
        }
        if held == owner_word(self_tid, true) || held == owner_word(self_tid, false) {
            return Claim::SuspendProcess;
        }
        if held & FATAL_OWNER != 0 {
            let_fatal_writer_finish(owner, &mut wait);
            return Claim::SuspendProcess;
        }
        if !wait() {
            return Claim::SuspendProcess;
        }
    }
}

/// Before suspending the process, so the freeze never cuts another fatal entry short.
pub fn let_fatal_writer_finish(owner: &DumpOwner, wait: &mut impl FnMut() -> bool) {
    while owner.load(core::sync::atomic::Ordering::SeqCst) & FATAL_OWNER != 0 && wait() {}
}

pub fn is_bad_read_protect(query_ok: bool, protect: u32) -> bool {
    const READABLE: u32 = 0xEE;
    const NO_READ: u32 = 0x101;
    !query_ok || protect & READABLE == 0 || protect & NO_READ != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::game_build::GameBuild::September2026;
    use game_data::exceptions::REDIRECTS;
    use std::sync::atomic::Ordering;

    const B: u64 = 0x7FF6_1000_0000;
    const SEP: Game = Game {
        base: B as usize,
        build: Some(September2026),
    };
    const AV: u32 = 0xC000_0005;
    const ILL: u32 = 0xC000_001D;
    const STATICS: Statics = Statics {
        empty_string: 0xE000,
        clientfield_msg: 0xC000,
        runtime_error_return: 0xD000,
    };
    const RSP: u64 = 0x5_0000;
    const FRAME: Frame = Frame {
        rsp: RSP,
        live: [RSP - 0x600..RSP - 0x130, RSP - 0x100..RSP - 0x68],
    };

    fn f(code: u32, flags: u32, address: u64) -> Fault {
        Fault {
            address,
            code,
            flags,
        }
    }

    #[test]
    fn a_refused_script_store_takes_the_dump_path() {
        assert_eq!(dump_for(AV), (0x400, true));
        assert_eq!(dump_for(0x8000_0003), (0x400, true));
        assert_eq!(dump_for(crash::STATUS_ILLEGAL_INSTRUCTION), (0x1200, false));
    }

    #[test]
    fn empty_string_static_is_isolated_and_zero() {
        assert_eq!(core::mem::size_of::<EmptyStringPage>(), 4096);
        assert_eq!(core::mem::align_of::<EmptyStringPage>(), 4096);
        let p = empty_string_ptr();
        assert_eq!(p % 4096, 0);
        // SAFETY: `p` is the address of a live 4096-byte static.
        let bytes = unsafe { core::slice::from_raw_parts(p as *const u8, 4096) };
        assert!(bytes.iter().all(|&b| b == 0));
        let s = Statics {
            empty_string: p,
            clientfield_msg: 0,
            runtime_error_return: 0,
        };
        let row = &game_data::exceptions::REDIRECTS[6];
        assert_eq!(redirect_edits(&SEP, row, &s, &FRAME).unwrap().rdx, Some(p));
    }

    #[derive(Clone, Copy)]
    enum Want {
        Jump { rip: u64, zero_rax: bool },
        Rdx,
        Rsi,
        Rcx,
        RuntimeError { inst: u64 },
    }

    const RUNTIME_ERROR_RVA: u64 = 0x12EA450;

    const SITES: &[(u64, Want)] = {
        use Want::*;
        const fn j(rip: u64) -> Want {
            Jump {
                rip,
                zero_rax: false,
            }
        }
        const fn jz(rip: u64) -> Want {
            Jump {
                rip,
                zero_rax: true,
            }
        }
        &[
            (0x22D284D, jz(0x22D31DE)),
            (0x464FEF, jz(0x4651A2)),
            (0x15E4B7A, j(0x15E4BA3)),
            (0x12EE4EC, j(0x12EE5E8)),
            (0x22C8F9C, j(0x22C8FC6)),
            (0x1C9F121, j(0x1C9F2CE)),
            (0x221C803, Rdx),
            (0x221C066, Rsi),
            (0x2232236, Rcx),
            (0x1E9DF97, j(0x1E9E123)),
            (0x1A604C4, j(0x1A6054B)),
            (0x133EC1, j(0x133F12)),
            (0x133EEB, j(0x133F12)),
            (0x133F31, j(0x133F42)),
            (0xC15B80, RuntimeError { inst: 1 }),
            (0xC15C50, RuntimeError { inst: 1 }),
            (0xC18CF5, RuntimeError { inst: 1 }),
            (0x1A5F94B, RuntimeError { inst: 0 }),
            (0x1A5FA5E, RuntimeError { inst: 0 }),
            (0x1A5FB5E, RuntimeError { inst: 0 }),
            (0x1A5FBFD, RuntimeError { inst: 0 }),
            (0x1A5FE76, RuntimeError { inst: 0 }),
            (0x1A5FF86, RuntimeError { inst: 0 }),
            (0x1A6003D, RuntimeError { inst: 0 }),
            (0x1A602C7, RuntimeError { inst: 0 }),
            (0x13591F3, j(0x13591FA)),
            (0x11D2580, jz(0x11D2592)),
            (0x22C4275, jz(0x22C433E)),
        ]
    };

    #[test]
    fn every_redirect_site_recovers_with_its_expected_edits() {
        let sites_in_table: usize = REDIRECTS.iter().map(|row| row.faults.len()).sum();
        assert_eq!(sites_in_table, SITES.len());
        let game = SEP;
        for &(rva, want) in SITES {
            let live = B + rva;
            let ctx = format!("fault {rva:#X}");
            let d = classify(&game, &f(AV, 0, live));
            let Decision::Redirect(row) = d else {
                panic!("{ctx}: expected a redirect, got {d:?}");
            };
            let got = redirect_edits(&game, row.redirect, &STATICS, &FRAME)
                .unwrap_or_else(|| panic!("{ctx}: refused"));
            let expected = match want {
                Want::Jump { rip, zero_rax } => Edits {
                    rax: zero_rax.then_some(0),
                    rip: Some(B + rip),
                    ..Edits::default()
                },
                Want::Rdx => Edits {
                    rdx: Some(STATICS.empty_string),
                    ..Edits::default()
                },
                Want::Rsi => Edits {
                    rsi: Some(STATICS.empty_string),
                    ..Edits::default()
                },
                Want::Rcx => Edits {
                    rcx: Some(STATICS.empty_string),
                    ..Edits::default()
                },
                Want::RuntimeError { inst } => Edits {
                    rcx: Some(inst),
                    rdx: Some(STATICS.clientfield_msg),
                    r8: Some(0),
                    rip: Some(B + RUNTIME_ERROR_RVA),
                    rsp: Some(RSP - 8),
                    push: Some(STATICS.runtime_error_return),
                    ..Edits::default()
                },
            };
            assert_eq!(got, expected, "{ctx}");
            for near in [live - 1, live + 1] {
                assert_eq!(
                    classify(&game, &f(AV, 0, near)),
                    Decision::Dump {
                        stack_len: 0x400,
                        fatal: true
                    },
                    "{ctx}: {near:#X} is not a recovery site"
                );
            }
            assert_eq!(
                classify(&game, &f(0x8000_0003, 0, live)),
                Decision::NotHandled,
                "{ctx}: access violations only"
            );
        }
    }

    #[test]
    fn runtime_error_return_slot_is_aligned_and_clear_of_the_context() {
        let at = |rsp: u64, live: [core::ops::Range<u64>; 2]| return_slot(&Frame { rsp, live });
        let far = || [0..0x10, 0x20..0x30];
        assert_eq!(at(RSP, far()), Some(RSP - 8));
        for off in [8, 4, 1] {
            assert_eq!(
                at(RSP + off, far()),
                None,
                "rsp {off:#x} off 16-byte alignment"
            );
        }
        assert_eq!(at(0, far()), None);
        assert_eq!(at(RSP, [0..RSP - 8, RSP..RSP + 0x10]), Some(RSP - 8));
        assert_eq!(at(RSP, [0..RSP - 7, far()[1].clone()]), None);
        assert_eq!(at(RSP, [far()[0].clone(), RSP - 1..RSP + 0x10]), None);
        let row = REDIRECTS
            .iter()
            .find(|r| {
                matches!(
                    r.action,
                    game_data::exceptions::RedirectAction::ScriptRuntimeError { .. }
                )
            })
            .unwrap();
        let blocked = Frame {
            rsp: RSP,
            live: [RSP - 0x4D0..RSP, far()[1].clone()],
        };
        assert_eq!(redirect_edits(&SEP, row, &STATICS, &blocked), None);
        let other = &REDIRECTS[0];
        assert!(redirect_edits(&SEP, other, &STATICS, &blocked).is_some());
    }

    const NON_AV: [u32; 6] = [
        0x8000_0003,
        0x8000_0004,
        0x8000_0001,
        ILL,
        0xC000_0094,
        0xC000_0096,
    ];

    fn all_sites() -> Vec<(usize, u64)> {
        let mut out = Vec::new();
        for row in REDIRECTS {
            for &fault in row.faults {
                let live = SEP.addr(fault);
                let i = game_data::exceptions::redirect_index(&SEP, live).unwrap();
                out.push((i, live as u64));
            }
        }
        out
    }

    #[test]
    fn non_av_code_at_row_address_is_not_handled() {
        let mut av_rows_seen = std::collections::BTreeSet::new();
        for (row, live) in all_sites() {
            av_rows_seen.insert(row);
            for code in NON_AV {
                let ctx = format!("{} {live:#X} code {code:#X}", ROW_NAMES[row]);
                assert_eq!(
                    classify(&SEP, &f(code, 0, live)),
                    Decision::NotHandled,
                    "{ctx}"
                );
                assert_eq!(
                    classify(&SEP, &f(code, EXCEPTION_NONCONTINUABLE, live)),
                    Decision::Dump {
                        stack_len: crash::stack_len_for(code),
                        fatal: code != ILL,
                    },
                    "{ctx}: non-continuable"
                );
            }
        }
        assert_eq!(
            av_rows_seen.into_iter().collect::<Vec<_>>(),
            (0..ROWS).collect::<Vec<_>>(),
            "all eighteen rows"
        );
    }

    #[test]
    fn av_at_row_address_still_redirects() {
        for (row, live) in all_sites() {
            for flags in [0, EXCEPTION_NONCONTINUABLE] {
                assert_eq!(
                    classify(&SEP, &f(AV, flags, live)),
                    Decision::Redirect(RedirectRow {
                        index: row,
                        redirect: &REDIRECTS[row]
                    }),
                    "{} {live:#X} flags {flags}",
                    ROW_NAMES[row]
                );
            }
        }
    }

    #[test]
    fn row_policy_names_carry_no_address() {
        for (i, name) in ROW_NAMES.iter().enumerate() {
            assert!(name.starts_with(&format!("EXC-{:03} ", i + 1)), "{name}");
            assert!(!name.contains("0x"), "{name}");
        }
    }

    #[test]
    fn recovery_delta_reports_only_changed_rows() {
        let mut prev = [0u32; ROWS];
        let mut now = [0u32; ROWS];
        assert_eq!(recovery_delta(&prev, &now).count(), 0);
        now[0] = 1;
        now[4] = 3;
        now[17] = 2;
        assert_eq!(
            recovery_delta(&prev, &now).collect::<Vec<_>>(),
            [(0, 1), (4, 3), (17, 2)]
        );
        prev = now;
        now[4] = 5;
        assert_eq!(recovery_delta(&prev, &now).collect::<Vec<_>>(), [(4, 2)]);
        prev[9] = u32::MAX;
        now = prev;
        now[9] = 1;
        assert_eq!(recovery_delta(&prev, &now).collect::<Vec<_>>(), [(9, 2)]);
    }

    #[test]
    fn exceptions_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        for (row, a) in RECOVERY_RECORDS.iter().enumerate() {
            assert!(ROW_NAMES[row].starts_with(a.id()), "{}", a.id());
            let _ = a.take();
            record_recovery(row, &t);
            assert_eq!(counts(a), (1, 0, 1, 0), "{}", a.id());
        }
        record_recovery(ROWS, &t);
        let _ = activity::EXC_020.take();
        record_script_error(true, &t);
        record_script_error(false, &t);
        assert_eq!(counts(&activity::EXC_020), (1, 0, 1, 0));
        assert!(t.lines().is_empty(), "the exception path never writes");
    }

    #[test]
    fn count_recovery_bumps_one_row_and_wraps() {
        let c: [AtomicU32; ROWS] = [const { AtomicU32::new(0) }; ROWS];
        count_recovery(&c, 4);
        count_recovery(&c, 4);
        count_recovery(&c, ROWS);
        let snap = recovery_snapshot(&c);
        assert_eq!(snap[4], 2);
        assert_eq!(snap.iter().sum::<u32>(), 2, "an unknown row counts nothing");
        c[0].store(u32::MAX, Ordering::Relaxed);
        count_recovery(&c, 0);
        assert_eq!(recovery_snapshot(&c)[0], 0);
    }

    #[test]
    fn scrvm_error_address_is_the_script_branch() {
        for code in NON_AV {
            assert_eq!(
                classify(&SEP, &f(code, 0, B + 0x12EA4E0)),
                Decision::NotHandled,
                "{code:#X}: access violations only"
            );
        }
        for near in [B + 0x12EA4DF, B + 0x12EA4E1] {
            assert_eq!(
                classify(&SEP, &f(AV, 0, near)),
                Decision::Dump {
                    stack_len: 0x400,
                    fatal: true
                }
            );
        }
        assert_eq!(
            classify(&SEP, &f(AV, 0, B + 0x12EA4E0)),
            Decision::ScriptError
        );
        assert_eq!(
            classify_opt(None, &f(AV, 0, B + 0x12EA4E0)),
            Decision::Dump {
                stack_len: 0x400,
                fatal: true
            }
        );
    }

    #[test]
    fn crash_path_entry_and_fatality() {
        let dump = |len, fatal| Decision::Dump {
            stack_len: len,
            fatal,
        };
        assert_eq!(classify(&SEP, &f(AV, 0, B + 0x22C8FB6)), dump(0x400, true));
        assert_eq!(classify(&SEP, &f(ILL, 0, 0x10)), Decision::NotHandled);
        assert_eq!(
            classify(&SEP, &f(ILL, EXCEPTION_NONCONTINUABLE, 0x10)),
            dump(0x1200, false)
        );
        assert_eq!(classify(&SEP, &f(0xC000_0094, 1, 0x10)), dump(0x400, true));
        assert_eq!(
            classify(&SEP, &f(0x4001_0006, 0, 0x10)),
            Decision::NotHandled
        );
        for code in [CXX_THROW, DOTNET_THROW] {
            assert_eq!(classify(&SEP, &f(code, 1, 0x10)), Decision::NotHandled);
        }
        assert_eq!(classify(&SEP, &f(0xE06D_7364, 1, 0x10)), dump(0x400, true));
        assert!(log_when_unhandled(CXX_THROW, EXCEPTION_NONCONTINUABLE));
        assert!(log_when_unhandled(ILL, 0) && log_when_unhandled(0xC000_0094, 0));
        assert!(log_when_unhandled(AV, 0) && log_when_unhandled(0x8000_0003, 0));
        assert!(!log_when_unhandled(crash::STATUS_STACK_OVERFLOW, 0));
        assert_eq!(
            classify(&SEP, &f(0x8000_0003, 0, B + 0x1059)),
            Decision::NotHandled
        );
        assert_eq!(classify_opt(None, &f(AV, 0, B + 0x10)), dump(0x400, true));
    }

    fn never_waits() -> bool {
        panic!("waited")
    }

    #[test]
    fn single_dump_owner_and_fatal_tail() {
        let owner = DumpOwner::new(0);
        assert_eq!(claim_dump(&owner, 7, true, never_waits), Claim::Write);
        let held = owner.load(Ordering::SeqCst);
        let finishes = || {
            owner.store(0, Ordering::SeqCst);
            true
        };
        let claim = claim_dump(&owner, 9, true, finishes);
        assert_eq!(claim, Claim::SuspendProcess, "one entry is enough");
        assert_eq!(owner.load(Ordering::SeqCst), 0, "not claimed again");
        owner.store(held, Ordering::SeqCst);
        assert_eq!(claim_dump(&owner, 9, false, never_waits), Claim::Skip);
        for nested in [true, false] {
            let want = if nested {
                Claim::SuspendProcess
            } else {
                Claim::Skip
            };
            assert_eq!(claim_dump(&owner, 7, nested, never_waits), want);
        }
        assert_eq!(owner.load(Ordering::SeqCst), held, "losers change nothing");
        owner.store(0, Ordering::SeqCst);
        let_fatal_writer_finish(&owner, &mut never_waits);
    }

    #[test]
    fn a_fatal_fault_behind_a_non_fatal_writer_waits_then_writes_its_own_entry() {
        let owner = DumpOwner::new(0);
        assert_eq!(claim_dump(&owner, 7, false, never_waits), Claim::Write);
        let_fatal_writer_finish(&owner, &mut never_waits);
        let mut waits = 0;
        let claim = claim_dump(&owner, 9, true, || {
            waits += 1;
            if waits == 3 {
                owner.store(0, Ordering::SeqCst);
            }
            true
        });
        assert_eq!((claim, waits), (Claim::Write, 3));
        assert_ne!(owner.load(Ordering::SeqCst) & FATAL_OWNER, 0, "now fatal");
    }

    #[test]
    fn a_non_fatal_writer_that_never_finishes_cannot_stop_the_fatal_tail() {
        let owner = DumpOwner::new(0);
        assert_eq!(claim_dump(&owner, 7, false, never_waits), Claim::Write);
        let mut budget = 5;
        let claim = claim_dump(&owner, 9, true, || {
            budget -= 1;
            budget > 0
        });
        assert_eq!((claim, budget), (Claim::SuspendProcess, 0));
        assert_eq!(
            claim_dump(&owner, 7, true, never_waits),
            Claim::SuspendProcess,
            "a fatal fault nested in its own non-fatal entry"
        );
    }

    #[test]
    fn a_fatal_writer_taking_over_during_the_wait_gets_time_to_finish() {
        let owner = DumpOwner::new(0);
        assert_eq!(claim_dump(&owner, 7, false, never_waits), Claim::Write);
        let mut waits = 0;
        let claim = claim_dump(&owner, 9, true, || {
            waits += 1;
            owner.store(0, Ordering::SeqCst);
            if waits == 1 {
                assert_eq!(claim_dump(&owner, 11, true, never_waits), Claim::Write);
            }
            true
        });
        assert_eq!((claim, waits), (Claim::SuspendProcess, 2));
    }

    #[test]
    fn a_fatal_writer_that_never_finishes_cannot_stop_the_fatal_tail() {
        let owner = DumpOwner::new(0);
        assert_eq!(claim_dump(&owner, 7, true, never_waits), Claim::Write);
        let mut budget = 5;
        let mut wait = || {
            budget -= 1;
            budget > 0
        };
        let claim = claim_dump(&owner, 9, true, &mut wait);
        assert_eq!(claim, Claim::SuspendProcess);
        assert!(!wait(), "the whole budget was given");
        let_fatal_writer_finish(&owner, &mut || false);
    }

    #[test]
    fn is_bad_read_protect_table() {
        let rows = [
            (false, 0x00, true),
            (true, 0x00, true),
            (true, 0x01, true),
            (true, 0x02, false),
            (true, 0x04, false),
            (true, 0x10, true),
            (true, 0x20, false),
            (true, 0x104, true),
            (true, 0x204, false),
            (true, 0x40, false),
            (false, 0x04, true),
            (true, 0x08, false),
            (true, 0x80, false),
        ];
        for (ok, p, bad) in rows {
            assert_eq!(is_bad_read_protect(ok, p), bad, "ok={ok} protect={p:#x}");
        }
    }

    #[test]
    fn state_starts_empty() {
        let s = State::new();
        assert_eq!(s.dump_owner.load(Ordering::SeqCst), 0);
        assert!(s.zw_continue.get().is_none());
        assert!(s.crash_log.get().is_none());
    }
}
