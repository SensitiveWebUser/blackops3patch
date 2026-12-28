// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(unsafe_op_in_unsafe_fn)]

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};

mod head;
mod line;
mod recent;
mod sink;

pub use line::LineBuf;
pub use recent::{RECENT_BYTES, Recent};
pub use sink::FileSink;

#[cfg(test)]
pub mod fake;
#[cfg(test)]
pub use fake::{FakeClock, MemorySink};

#[cfg(windows)]
pub mod os;
#[cfg(windows)]
pub use os::SystemClock;

pub const MAX_BYTES: u64 = 16 * 1024 * 1024;
pub const LINE_MAX: usize = 512;
pub const TAG_WIDTH: usize = 11;
pub const TAG_LOG: &str = "LOG";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

static ENABLED: AtomicBool = AtomicBool::new(false);
static TARGET: OnceLock<&'static dyn Target> = OnceLock::new();
static RECENT: Recent = Recent::new();

#[inline]
pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

pub fn set_enabled(on: bool) {
    let was = ENABLED.swap(on, Ordering::Relaxed);
    if was
        && !on
        && let Some(t) = TARGET.get()
    {
        t.close();
    }
}

/// Lets go of the file while logging is off, so nothing is held open or checked during play.
pub fn rest() {
    if !enabled()
        && let Some(t) = TARGET.get()
    {
        t.rest();
    }
}

/// An event for the player to read. Written even while logging is off.
pub fn event(tag: &'static str, args: fmt::Arguments<'_>) {
    __private::event(tag, args, true);
}

/// An event that reaches the file only while logging is on. A crash entry always shows it.
pub fn detail_event(tag: &'static str, args: fmt::Arguments<'_>) {
    __private::event(tag, args, enabled());
}

pub fn each_recent(f: impl FnMut(&[u8])) {
    RECENT.each(f);
}

pub fn reopen_if_missing() {
    if let Some(t) = TARGET.get() {
        t.reopen_if_missing();
    }
}

pub fn install(target: &'static dyn Target) {
    let _ = TARGET.set(target);
}

pub trait Target: Sync {
    fn emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>);
    /// Never blocks or allocates: returns false (line dropped) when it cannot write now.
    fn try_emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>) -> bool;
    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>);
    fn now(&self) -> Timestamp;
    fn close(&self);
    fn rest(&self) {}
    fn reopen_if_missing(&self);
    fn note_dropped(&self) {}
}

pub trait Sink {
    fn ensure_open(&mut self) -> std::io::Result<u64>;
    fn append(&mut self, line: &[u8]) -> std::io::Result<()>;
    fn rotate(&mut self) -> std::io::Result<()>;
    fn close(&mut self);
    fn missing(&self) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Timestamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millis: u16,
}

pub trait Clock: Sync {
    fn now(&self) -> Timestamp;
    fn thread_id(&self) -> u32;
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Level::Error => "ERROR",
            Level::Warn => "WARN ",
            Level::Info => "INFO ",
            Level::Debug => "DEBUG",
        }
    }
}

pub fn render_line<const N: usize>(
    out: &mut LineBuf<N>,
    ts: Timestamp,
    level: Level,
    thread_id: u32,
    module: &str,
    args: fmt::Arguments<'_>,
) {
    use fmt::Write as _;
    let _ = out.write_str(head::Head::new(ts, level, thread_id).as_str());
    let _ = head::write_padded(out, module, head::MODULE_WIDTH);
    let _ = out.write_str(" ");
    let _ = fmt::Write::write_fmt(&mut head::Escape(&mut *out), args);
    let _ = out.push_reserved("\r\n");
}

/// Column 24 holds the tag where a detail line has its level, thread and module, so neither kind
/// can be read as the other.
pub fn render_event<const N: usize>(
    out: &mut LineBuf<N>,
    ts: Timestamp,
    tag: &str,
    args: fmt::Arguments<'_>,
) {
    use fmt::Write as _;
    let _ = out.write_str(head::stamp(&head::date_time(ts)));
    let _ = head::write_padded(out, tag, TAG_WIDTH);
    let _ = out.write_str(" ");
    let _ = fmt::Write::write_fmt(&mut head::Escape(&mut *out), args);
}

const SELF_MODULE: &str = "logging";

struct Parenthesised<'a>(&'a str);

impl fmt::Display for Parenthesised<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            Ok(())
        } else {
            write!(f, " ({})", self.0)
        }
    }
}
const BANNER_MAX: usize = 192;

struct State<S> {
    sink: S,
    len: Option<u64>,
    banner: LineBuf<BANNER_MAX>,
    marked: bool,
}

pub struct Logger<S: Sink, C: Clock> {
    state: Mutex<State<S>>,
    clock: C,
    max_bytes: u64,
    pending_dropped: AtomicU32,
}

type Line = LineBuf<LINE_MAX>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<S: Sink, C: Clock> Logger<S, C> {
    pub const fn new(sink: S, clock: C, max_bytes: u64) -> Self {
        Self {
            state: Mutex::new(State {
                sink,
                len: None,
                banner: LineBuf::new(),
                marked: false,
            }),
            clock,
            max_bytes,
            pending_dropped: AtomicU32::new(0),
        }
    }

    pub fn set_banner(&self, args: fmt::Arguments<'_>) {
        use fmt::Write as _;
        let mut st = lock(&self.state);
        st.banner.clear();
        let _ = st.banner.write_fmt(args);
    }

    fn render(
        &self,
        ts: Timestamp,
        tid: u32,
        level: Level,
        module: &str,
        args: fmt::Arguments<'_>,
    ) -> Line {
        let mut line = Line::with_reserve(2);
        render_line(&mut line, ts, level, tid, module, args);
        line
    }

    fn needs_rotation(&self, len: u64, extra: usize) -> bool {
        len > 0 && len.saturating_add(u64::try_from(extra).unwrap_or(u64::MAX)) > self.max_bytes
    }

    fn rotate(&self, st: &mut State<S>) -> std::io::Result<()> {
        st.len = None;
        st.marked = false;
        st.sink.rotate()
    }

    fn render_event(&self, ts: Timestamp, tag: &str, args: fmt::Arguments<'_>) -> Line {
        let mut line = Line::with_reserve(2);
        render_event(&mut line, ts, tag, args);
        let _ = line.push_reserved("\r\n");
        line
    }

    /// The first line of a file, or of a game start, names the version.
    fn open(&self, st: &mut State<S>, ts: Timestamp) -> std::io::Result<u64> {
        if let Some(len) = st.len {
            return Ok(len);
        }
        let mut len = st.sink.ensure_open()?;
        if st.marked && len > 0 {
            st.len = Some(len);
            return Ok(len);
        }
        let marker = self.render_event(
            ts,
            TAG_LOG,
            format_args!("log opened{}", Parenthesised(st.banner.as_str())),
        );
        if self.needs_rotation(len, marker.len()) {
            self.rotate(st)?;
            len = st.sink.ensure_open()?;
        }
        st.len = Some(len);
        st.sink.append(marker.as_bytes())?;
        st.marked = true;
        let len = len.saturating_add(marker.len() as u64);
        st.len = Some(len);
        Ok(len)
    }

    fn write(&self, st: &mut State<S>, line: &[u8], ts: Timestamp) -> std::io::Result<()> {
        let mut len = self.open(st, ts)?;
        if self.needs_rotation(len, line.len()) {
            self.rotate(st)?;
            len = self.open(st, ts)?;
        }
        st.sink.append(line)?;
        st.len = Some(len.saturating_add(line.len() as u64));
        Ok(())
    }
}

impl<S: Sink + Send, C: Clock> Target for Logger<S, C> {
    fn emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>) {
        let ts = self.clock.now();
        let tid = self.clock.thread_id();
        let line = self.render(ts, tid, level, module, args);
        let mut st = lock(&self.state);
        let pending = match self.pending_dropped.load(Ordering::Relaxed) {
            0 => 0,
            _ => self.pending_dropped.swap(0, Ordering::Relaxed),
        };
        if pending != 0 {
            let note = self.render(
                ts,
                tid,
                Level::Warn,
                SELF_MODULE,
                format_args!("logging: {pending} line(s) dropped"),
            );
            if self.write(&mut st, note.as_bytes(), ts).is_err() {
                self.pending_dropped.fetch_add(pending, Ordering::Relaxed);
            }
        }
        if self.write(&mut st, line.as_bytes(), ts).is_err() {
            self.note_dropped();
        }
    }

    fn try_emit(&self, level: Level, module: &'static str, args: fmt::Arguments<'_>) -> bool {
        let line = self.render(
            self.clock.now(),
            self.clock.thread_id(),
            level,
            module,
            args,
        );
        let mut st = match self.state.try_lock() {
            Ok(st) => st,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return false,
        };
        let Some(len) = st.len else {
            return false;
        };
        if self.needs_rotation(len, line.len()) || st.sink.append(line.as_bytes()).is_err() {
            return false;
        }
        st.len = Some(len.saturating_add(line.len() as u64));
        true
    }

    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>) {
        let ts = self.clock.now();
        let line = self.render_event(ts, tag, args);
        let mut st = lock(&self.state);
        if self.write(&mut st, line.as_bytes(), ts).is_err() {
            self.note_dropped();
        }
    }

    fn now(&self) -> Timestamp {
        self.clock.now()
    }

    fn close(&self) {
        let mut st = lock(&self.state);
        st.sink.close();
        st.len = None;
        st.marked = false;
    }

    fn rest(&self) {
        let mut st = lock(&self.state);
        st.sink.close();
        st.len = None;
    }

    fn reopen_if_missing(&self) {
        let mut st = lock(&self.state);
        if st.sink.missing() {
            st.sink.close();
            st.len = None;
            st.marked = false;
        }
    }

    fn note_dropped(&self) {
        self.pending_dropped.fetch_add(1, Ordering::Relaxed);
    }
}

fn count_drop() {
    if let Some(t) = TARGET.get() {
        t.note_dropped();
    }
}

pub fn emergency(level: Level, module: &'static str, args: fmt::Arguments<'_>) {
    if !enabled() {
        return;
    }
    let Some(target) = TARGET.get() else {
        return;
    };
    if __private::in_log() {
        count_drop();
        return;
    }
    if !target.try_emit(level, module, args) {
        count_drop();
    }
}

pub fn short_module(path: &'static str) -> &'static str {
    match path.split_once("::") {
        Some((_, rest)) => rest,
        None => path,
    }
}

#[doc(hidden)]
pub mod __private {
    use super::*;
    use core::cell::Cell;

    std::thread_local! {
        static IN_LOG: Cell<bool> = const { Cell::new(false) };
    }

    pub(crate) fn in_log() -> bool {
        IN_LOG.try_with(Cell::get).unwrap_or(false)
    }

    pub fn event(tag: &'static str, args: fmt::Arguments<'_>, to_file: bool) {
        let Some(target) = TARGET.get() else {
            return;
        };
        RECENT.push(target.now(), tag, args);
        if to_file {
            guarded(|| target.event(tag, args));
        }
    }

    pub fn log(level: Level, module_path: &'static str, args: fmt::Arguments<'_>) {
        let Some(target) = TARGET.get() else {
            return;
        };
        guarded(|| target.emit(level, short_module(module_path), args));
    }

    fn guarded(write: impl FnOnce()) {
        let entered = IN_LOG.try_with(|f| !f.replace(true)).unwrap_or(false);
        if !entered {
            count_drop();
            return;
        }
        write();
        let _ = IN_LOG.try_with(|f| f.set(false));
    }
}

#[macro_export]
macro_rules! log {
    ($level:expr, $($arg:tt)+) => {
        if $crate::enabled() {
            $crate::__private::log($level, ::core::module_path!(), ::core::format_args!($($arg)+));
        }
    };
}

/// A detail line that is written even while logging is off.
#[macro_export]
macro_rules! always {
    ($level:expr, $($arg:tt)+) => {
        $crate::__private::log($level, ::core::module_path!(), ::core::format_args!($($arg)+))
    };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)+) => { $crate::log!($crate::Level::Error, $($arg)+) };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)+) => { $crate::log!($crate::Level::Warn, $($arg)+) };
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)+) => { $crate::log!($crate::Level::Info, $($arg)+) };
}

#[macro_export]
macro_rules! debug {
    ($($arg:tt)+) => { $crate::log!($crate::Level::Debug, $($arg)+) };
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod bench;
