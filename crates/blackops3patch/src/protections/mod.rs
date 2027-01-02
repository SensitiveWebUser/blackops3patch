// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

pub use contracts::protect::{Lock, Mode, Stage};
use contracts::protect::{Overrides, effective};
use logging::Level;

use crate::journal;

#[derive(Debug)]
pub struct Switch {
    id: &'static str,
    stage: Stage,
    default: Mode,
    lock: Lock,
    mode: AtomicU8,
    fired: AtomicU32,
    next_log_ms: AtomicU64,
    unlogged: AtomicU32,
    hook_skipped: AtomicBool,
    activity: Option<&'static activity::Activity>,
    guards: &'static str,
}

impl Switch {
    pub const fn new(id: &'static str, stage: Stage, default: Mode, lock: Lock) -> Switch {
        assert!(
            lock.allows(default),
            "a switch's default mode must be allowed by its lock"
        );
        Switch {
            id,
            stage,
            default,
            lock,
            mode: AtomicU8::new(default as u8),
            fired: AtomicU32::new(0),
            next_log_ms: AtomicU64::new(0),
            unlogged: AtomicU32::new(0),
            hook_skipped: AtomicBool::new(false),
            activity: None,
            guards: "Bad input",
        }
    }

    pub const fn with_activity(self, a: &'static activity::Activity) -> Switch {
        Switch {
            activity: Some(a),
            ..self
        }
    }

    /// What it protects against, in the words of its manifest.
    pub const fn guarding(self, guards: &'static str) -> Switch {
        Switch { guards, ..self }
    }

    #[cfg(test)]
    pub fn activity(&self) -> Option<&'static activity::Activity> {
        self.activity
    }

    pub fn mark_hook_skipped(&self) {
        self.hook_skipped.store(true, Relaxed);
    }

    pub fn hook_skipped(&self) -> bool {
        self.hook_skipped.load(Relaxed)
    }

    /// Always `Enforce` for a [`Lock::Enforce`] switch, whose stored byte must not be read.
    #[inline]
    pub fn mode(&self) -> Mode {
        match self.lock {
            Lock::Enforce => Mode::Enforce,
            _ => Mode::from_u8(self.mode.load(Relaxed)),
        }
    }

    /// The old and new mode, or `None` when nothing changed or the lock refuses it.
    pub fn set(&self, to: Mode) -> Option<(Mode, Mode)> {
        if !self.lock.allows(to) {
            return None;
        }
        let from = Mode::from_u8(self.mode.swap(to as u8, Relaxed));
        (from != to).then_some((from, to))
    }

    pub fn fired(&self) -> u32 {
        self.fired.load(Relaxed)
    }

    pub fn id(&self) -> &'static str {
        self.id
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    pub fn default_mode(&self) -> Mode {
        self.default
    }

    pub fn lock(&self) -> Lock {
        self.lock
    }
}

pub trait InputClass: Copy + 'static {
    fn name(self) -> &'static str;
    fn code(self) -> u8;
}

macro_rules! input_class {
    (
        $vis:vis enum $class:ident {
            $($variant:ident $(= $code:expr)? => $name:expr,)+
        }
    ) => {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        #[repr(u8)]
        $vis enum $class {
            $($variant $(= $code)?,)+
        }

        impl $crate::protections::InputClass for $class {
            fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
            fn code(self) -> u8 {
                self as u8
            }
        }

        impl $crate::protections::activity::ClassTable for $class {
            const VARIANTS: &'static [Self] = &[$(Self::$variant,)+];
        }
    };
}
pub(crate) use input_class;

/// Functions that name a class by its code, which is its place in the list.
macro_rules! class_names {
    ($($vis:vis fn $name:ident => [$($class:literal),+ $(,)?];)+) => {
        $($vis fn $name(code: u8) -> Option<&'static str> {
            $crate::protections::activity::named(&[$($class),+], code)
        })+
    };
}
pub(crate) use class_names;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Evidence<C: InputClass> {
    pub class: C,
    pub value: Option<u32>,
}

impl<C: InputClass> Evidence<C> {
    pub const fn of(class: C) -> Self {
        Evidence { class, value: None }
    }
}

pub trait Protection: 'static {
    const ID: &'static str;
    type Input<'a>: ?Sized;
    type Class: InputClass;

    fn switch() -> &'static Switch;

    fn inspect(input: &Self::Input<'_>) -> Option<Evidence<Self::Class>>;

    fn value_name(_v: u32) -> Option<&'static str> {
        None
    }
}

#[must_use]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Decision {
    Continue,
    Block,
}

impl Decision {
    #[inline]
    pub fn and(self, next: impl FnOnce() -> Decision) -> Decision {
        match self {
            Decision::Continue => next(),
            Decision::Block => Decision::Block,
        }
    }

    /// Runs the game's own function unless this is a Block.
    #[inline]
    pub fn then(self, original: impl FnOnce()) -> Self {
        if self == Decision::Continue {
            original();
        }
        self
    }
}

pub trait Telemetry {
    fn now_ms(&self) -> u64;
    fn log(&self, level: Level, args: fmt::Arguments<'_>);
    fn may_log(&self) -> bool {
        true
    }
    /// Whether a crash entry should show this even while the log is off.
    fn may_remember(&self) -> bool {
        false
    }
    fn verdict(&self, _tag: &'static str, _guards: &'static str, args: fmt::Arguments<'_>) {
        self.log(Level::Info, format_args!("protect: {args}"));
    }
    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>) {
        self.log(Level::Info, format_args!("{tag} {args}"));
    }
    fn line_budget(&self) -> &activity::LineBudget {
        &activity::EACH_BUDGET
    }
    fn add_to_total(&self) {
        activity::add_to_total();
    }
}

#[cfg(windows)]
pub struct LiveTelemetry;

#[cfg(windows)]
impl Telemetry for LiveTelemetry {
    fn now_ms(&self) -> u64 {
        crate::net::live::now_ms()
    }
    fn log(&self, level: Level, args: fmt::Arguments<'_>) {
        logging::log!(level, "{args}");
    }
    fn may_log(&self) -> bool {
        logging::enabled()
    }
    fn may_remember(&self) -> bool {
        true
    }
    fn verdict(&self, tag: &'static str, guards: &'static str, args: fmt::Arguments<'_>) {
        logging::detail_event(tag, format_args!("{guards} - {args}"));
    }
    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>) {
        logging::detail_event(tag, args);
    }
}

#[cfg(test)]
pub struct CountOnly;

#[cfg(test)]
impl Telemetry for CountOnly {
    fn now_ms(&self) -> u64 {
        0
    }
    fn log(&self, _level: Level, _args: fmt::Arguments<'_>) {}
    fn may_log(&self) -> bool {
        false
    }
}

pub struct CountWhileLogging;

impl Telemetry for CountWhileLogging {
    fn now_ms(&self) -> u64 {
        0
    }
    fn log(&self, _level: Level, _args: fmt::Arguments<'_>) {}
    fn may_log(&self) -> bool {
        logging::enabled()
    }
}

pub const LOG_PERIOD_MS: u64 = 5_000;

pub const SUMMARY_PERIOD_MS: u64 = 60_000;

/// Starts the next period if the last one is over; of two racing threads only one wins.
#[inline]
pub fn claim_period(next_ms: &AtomicU64, now_ms: u64, period_ms: u64) -> bool {
    let next = next_ms.load(Relaxed);
    now_ms >= next
        && next_ms
            .compare_exchange(next, now_ms.saturating_add(period_ms), Relaxed, Relaxed)
            .is_ok()
}

#[inline]
pub fn check<P: Protection>(sw: &Switch, input: &P::Input<'_>, t: &impl Telemetry) -> Decision {
    checked::<P>(sw, input, t).0
}

#[inline]
pub fn checked<P: Protection>(
    sw: &Switch,
    input: &P::Input<'_>,
    t: &impl Telemetry,
) -> (Decision, Option<activity::Verdict>) {
    let mode = sw.mode();
    if mode == Mode::Off {
        return (Decision::Continue, None);
    }
    match P::inspect(input) {
        None => {
            if let Some(a) = sw.activity {
                a.passed(t);
            }
            (Decision::Continue, Some(activity::Verdict::Passed))
        }
        Some(ev) => {
            let (d, v) = fired(sw, mode, ev, Some(P::value_name), t);
            (d, Some(v))
        }
    }
}

#[inline]
pub fn check_each<P: Protection>(
    sw: &Switch,
    input: &P::Input<'_>,
    what: &str,
    t: &impl Telemetry,
) -> Decision {
    let (d, v) = checked::<P>(sw, input, t);
    if let (Some(a), Some(v)) = (sw.activity, v) {
        activity::each_line(a, what, v, t);
    }
    d
}

#[inline]
pub fn record<P: Protection>(sw: &Switch, input: &P::Input<'_>, t: &impl Telemetry) {
    let mode = sw.mode();
    if mode == Mode::Off {
        return;
    }
    match P::inspect(input) {
        None => {
            if let Some(a) = sw.activity {
                a.passed(t);
            }
        }
        Some(ev) => {
            if let Some(a) = sw.activity {
                a.recorded(ev.class.code(), t);
            }
            report(sw, mode, ev, Some(P::value_name), t, Outcome::Recorded);
        }
    }
}

#[inline]
pub fn gate<P: Protection>(input: &P::Input<'_>, t: &impl Telemetry) -> Decision {
    check::<P>(P::switch(), input, t)
}

#[inline]
pub fn gate_each<P: Protection>(input: &P::Input<'_>, what: &str, t: &impl Telemetry) -> Decision {
    check_each::<P>(P::switch(), input, what, t)
}

#[inline]
pub fn gate_record<P: Protection>(input: &P::Input<'_>, t: &impl Telemetry) {
    record::<P>(P::switch(), input, t);
}

/// For input the check could not run on: fails closed under enforce.
#[cold]
#[inline(never)]
pub fn uninspectable<C: InputClass>(sw: &Switch, ev: Evidence<C>, t: &impl Telemetry) -> Decision {
    match sw.mode() {
        Mode::Off => Decision::Continue,
        mode => fired(sw, mode, ev, None, t).0,
    }
}

#[cold]
#[inline(never)]
fn fired<C: InputClass>(
    sw: &Switch,
    mode: Mode,
    ev: Evidence<C>,
    value_name: Option<ValueName>,
    t: &impl Telemetry,
) -> (Decision, activity::Verdict) {
    let code = ev.class.code();
    let (decision, v, outcome) = match mode {
        Mode::Enforce => (
            Decision::Block,
            activity::Verdict::Acted(code),
            Outcome::Blocked,
        ),
        Mode::Observe | Mode::Off => (
            Decision::Continue,
            activity::Verdict::Would(code),
            Outcome::WouldBlock,
        ),
    };
    if let Some(a) = sw.activity {
        a.count(v, t);
    }
    report(sw, mode, ev, value_name, t, outcome);
    (decision, v)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Outcome {
    Blocked,
    WouldBlock,
    Sanitized,
    WouldSanitize,
    Recorded,
}

impl Outcome {
    const fn word(self) -> &'static str {
        match self {
            Outcome::Blocked => "blocked",
            Outcome::WouldBlock => "would block",
            Outcome::Sanitized => "sanitized",
            Outcome::WouldSanitize => "would sanitize",
            Outcome::Recorded => "recorded",
        }
    }

    const fn tag(self) -> &'static str {
        match self {
            Outcome::Blocked => journal::BLOCKED,
            Outcome::WouldBlock => journal::WOULD_BLOCK,
            Outcome::Sanitized => journal::FIXED,
            Outcome::WouldSanitize => journal::WOULD_FIX,
            Outcome::Recorded => journal::SEEN,
        }
    }
}

#[cold]
#[inline(never)]
fn report<C: InputClass>(
    sw: &Switch,
    mode: Mode,
    ev: Evidence<C>,
    value_name: Option<ValueName>,
    t: &impl Telemetry,
    outcome: Outcome,
) {
    let fired = match sw.fired.try_update(Relaxed, Relaxed, |n| n.checked_add(1)) {
        Ok(prev) => prev.saturating_add(1),
        Err(max) => max,
    };
    if !t.may_log() && !t.may_remember() {
        return;
    }
    if !claim_period(&sw.next_log_ms, t.now_ms(), LOG_PERIOD_MS) {
        activity::bump(&sw.unlogged);
        return;
    }
    let unlogged = sw.unlogged.swap(0, Relaxed);
    t.verdict(
        outcome.tag(),
        sw.guards,
        format_args!(
            "{} {}: {} class={}{} {}",
            sw.id,
            mode.as_str(),
            outcome.word(),
            ev.class.name(),
            ValueSuffix(ev.value, value_name),
            Counts { fired, unlogged },
        ),
    );
}

/// Whether to apply a sanitizing bound: true only under enforce. A sanitizer that closes a
/// memory-safety bug must use a [`Lock::Enforce`] switch.
#[must_use]
#[inline]
pub fn sanitized<C: InputClass>(
    sw: &Switch,
    altered: Option<Evidence<C>>,
    t: &impl Telemetry,
) -> bool {
    let mode = sw.mode();
    let (apply, outcome) = match mode {
        Mode::Off => return false,
        Mode::Observe => (false, Outcome::WouldSanitize),
        Mode::Enforce => (true, Outcome::Sanitized),
    };
    let v = match altered {
        Some(ev) if apply => activity::Verdict::Acted(ev.class.code()),
        Some(ev) => activity::Verdict::Would(ev.class.code()),
        None => activity::Verdict::Passed,
    };
    if let Some(a) = sw.activity {
        a.count(v, t);
    }
    if let Some(ev) = altered {
        report(sw, mode, ev, None, t, outcome);
    }
    apply
}

type ValueName = fn(u32) -> Option<&'static str>;

struct ValueSuffix(Option<u32>, Option<ValueName>);

impl fmt::Display for ValueSuffix {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(v) = self.0 else {
            return Ok(());
        };
        write!(f, " value={v}")?;
        match self.1.and_then(|name| name(v)) {
            Some(name) => write!(f, " type={name}"),
            None => Ok(()),
        }
    }
}

struct Counts {
    fired: u32,
    unlogged: u32,
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.unlogged {
            0 => write!(f, "(fired {})", self.fired),
            n => write!(f, "(fired {}, {n} not logged)", self.fired),
        }
    }
}

pub fn apply_overrides(reg: &[&Switch], o: &Overrides, t: &impl Telemetry) {
    for sw in reg {
        let (mode, refused) = effective(
            sw.id(),
            sw.stage(),
            sw.default_mode(),
            sw.lock(),
            sw.mode(),
            o,
        );
        if let Some(wanted) = refused {
            log_refused(sw, o.mode_of(sw.id()).is_some(), wanted, t);
        }
        if let Some((from, to)) = sw.set(mode) {
            log_changed(sw, from, to, t);
        }
        if o.has_bad_value(sw.id()) {
            t.log(
                Level::Info,
                format_args!(
                    "protect: protection.{} has an unrecognised value; mode is {}",
                    sw.id(),
                    sw.mode().as_str()
                ),
            );
        }
    }
    if o.beta_bad {
        let what = o.beta.map_or(
            "ignored, but no beta leaves enforce for it".to_string(),
            |m| format!("kept {}", m.as_str()),
        );
        t.log(
            Level::Info,
            format_args!("protect: protection.beta has an unrecognised value; {what}"),
        );
    }
    log_unknown(reg, o, t);
}

fn log_refused(sw: &Switch, by_id: bool, wanted: Mode, t: &impl Telemetry) {
    let key = if by_id {
        format!("protection.{}", sw.id())
    } else {
        "protection.beta".to_string()
    };
    t.log(
        Level::Warn,
        format_args!(
            "protect: {} is locked to enforce; {key}={} ignored",
            sw.id(),
            wanted.as_str()
        ),
    );
}

fn log_changed(sw: &Switch, from: Mode, to: Mode, t: &impl Telemetry) {
    t.log(
        Level::Info,
        format_args!(
            "protect: {} mode {} -> {} (conf)",
            sw.id(),
            from.as_str(),
            to.as_str()
        ),
    );
    if from == Mode::Off && sw.hook_skipped() {
        t.log(
            Level::Warn,
            format_args!(
                "protect: {} needs a restart: its hook was not installed",
                sw.id()
            ),
        );
    }
}

fn log_unknown(reg: &[&Switch], o: &Overrides, t: &impl Telemetry) {
    for id in o.by_id.iter().map(|(id, _)| id).chain(&o.bad_values) {
        if !reg.iter().any(|sw| id.eq_str(sw.id())) {
            t.log(
                Level::Debug,
                format_args!(
                    "protect: protection.{} names no protection in this build; ignored",
                    String::from_utf8_lossy(id.as_bytes())
                ),
            );
        }
    }
    if o.bad_keys != 0 {
        t.log(
            Level::Debug,
            format_args!(
                "protect: {} protection.* line(s) with an unrecognised key ignored",
                o.bad_keys
            ),
        );
    }
}

pub fn modes_line(reg: &[&Switch], out: &mut impl fmt::Write) -> fmt::Result {
    out.write_str("protect: modes")?;
    let mut any = false;
    for sw in reg.iter().filter(|sw| sw.lock() != Lock::Enforce) {
        any = true;
        let tag = if sw.stage() == Stage::Beta {
            "(beta)"
        } else {
            ""
        };
        write!(out, " {}={}{tag}", sw.id(), sw.mode().as_str())?;
    }
    if !any {
        out.write_str(" none")?;
    }
    Ok(())
}

pub mod activity;
pub mod carried_ids;
pub mod net;
pub mod once;
#[cfg(test)]
pub mod recording;
pub mod registry;
pub mod sites;
pub mod steam;

#[cfg(test)]
mod tests;
