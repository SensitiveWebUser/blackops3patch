// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use logging::Level;

use netauth_engine::refusal::{Refusal, SizeClass};

use crate::protections::Telemetry;

pub struct Diag {
    refusals: [AtomicU32; Refusal::ALL.len()],
    sizes: [Maximum; SizeClass::ALL.len()],
}

struct Maximum {
    max: AtomicUsize,
    grew: AtomicBool,
}

impl Maximum {
    const fn new() -> Self {
        Self {
            max: AtomicUsize::new(0),
            grew: AtomicBool::new(false),
        }
    }

    fn note(&self, n: usize) {
        if self.max.fetch_max(n, Ordering::Relaxed) < n {
            self.grew.store(true, Ordering::Relaxed);
        }
    }

    fn take(&self) -> Option<usize> {
        self.grew
            .swap(false, Ordering::Relaxed)
            .then(|| self.max.load(Ordering::Relaxed))
    }

    fn reset(&self) {
        self.max.store(0, Ordering::Relaxed);
        self.grew.store(false, Ordering::Relaxed);
    }
}

const LISTED_MAX: usize = 6;

impl Diag {
    pub const fn new() -> Self {
        Self {
            refusals: [const { AtomicU32::new(0) }; Refusal::ALL.len()],
            sizes: [const { Maximum::new() }; SizeClass::ALL.len()],
        }
    }

    pub fn note_refusal(&self, r: Refusal, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        if let Some(c) = self.refusals.get(r.index()) {
            let _ = c.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1));
        }
    }

    pub fn note_size(&self, c: SizeClass, n: usize, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        if let Some(m) = self.sizes.get(c.index()) {
            m.note(n);
        }
    }

    pub fn reset(&self) {
        for c in &self.refusals {
            c.store(0, Ordering::Relaxed);
        }
        for m in &self.sizes {
            m.reset();
        }
    }

    pub fn write(&self, t: &impl Telemetry, window_ms: u64) {
        let mut counts = Refusal::ALL.map(|r| {
            let n = self.refusals.get(r.index());
            (r, n.map_or(0, |c| c.swap(0, Ordering::Relaxed)))
        });
        counts.sort_by_key(|(_, n)| core::cmp::Reverse(*n));
        let listed = counts.iter().filter(|(_, n)| *n != 0);
        let shown = listed.clone().count();
        if shown != 0 {
            let secs = window_ms.saturating_add(500).saturating_div(1000).max(1);
            let mut line = String::new();
            let _ = write!(line, "auth: refused last {secs}s:");
            for (i, (r, n)) in listed.take(LISTED_MAX).enumerate() {
                let _ = write!(line, "{} {} x{n}", if i == 0 { "" } else { "," }, r.name());
            }
            let more = shown.saturating_sub(LISTED_MAX);
            if more != 0 {
                let _ = write!(line, ", +{more} more");
            }
            t.log(Level::Info, format_args!("{line}"));
        }
        for (c, m) in SizeClass::ALL.iter().zip(&self.sizes) {
            if let Some(max) = m.take() {
                t.log(
                    Level::Info,
                    format_args!("auth: largest {} {max} bytes", c.name()),
                );
            }
        }
    }
}

impl Default for Diag {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) struct TraceLog;

impl Telemetry for TraceLog {
    fn now_ms(&self) -> u64 {
        0
    }
    fn log(&self, level: Level, args: fmt::Arguments<'_>) {
        logging::log!(level, "{args}");
    }
    fn may_log(&self) -> bool {
        logging::enabled()
    }
}

pub(super) static DIAG: Diag = Diag::new();

pub fn note_size(c: SizeClass, n: usize) {
    DIAG.note_size(c, n, &TraceLog);
}

pub fn note_refusal(r: Refusal) {
    DIAG.note_refusal(r, &TraceLog);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Capture {
        lines: RefCell<Vec<String>>,
        quiet: bool,
    }

    impl Telemetry for Capture {
        fn now_ms(&self) -> u64 {
            0
        }
        fn log(&self, _level: Level, args: fmt::Arguments<'_>) {
            self.lines.borrow_mut().push(args.to_string());
        }
        fn may_log(&self) -> bool {
            !self.quiet
        }
    }

    impl Capture {
        fn take(&self) -> Vec<String> {
            core::mem::take(&mut *self.lines.borrow_mut())
        }
    }

    fn byte_free(line: &str) -> bool {
        line.starts_with("auth: ")
            && line
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b" :-,+".contains(&b))
    }

    #[test]
    fn diag_counts_become_one_summary_per_window_and_are_byte_free() {
        let d = Diag::new();
        let t = Capture::default();
        for _ in 0..1000 {
            d.note_refusal(Refusal::DatagramUnresolved, &t);
        }
        d.note_refusal(Refusal::LockBusy, &t);
        assert!(t.take().is_empty());
        d.write(&t, 5_000);
        assert_eq!(
            t.take(),
            ["auth: refused last 5s: datagram-unresolved x1000, lock-busy x1"]
        );
        d.write(&t, 5_000);
        assert!(t.take().is_empty());
        d.note_size(SizeClass::Datagram, 600, &t);
        d.note_size(SizeClass::Datagram, 1253, &t);
        d.write(&t, 5_000);
        d.note_size(SizeClass::Datagram, 100, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest datagram 1253 bytes"]);

        let d = Diag::new();
        for r in Refusal::ALL {
            d.note_refusal(r, &t);
        }
        for c in SizeClass::ALL {
            d.note_size(c, usize::MAX, &t);
        }
        d.write(&t, 4_600);
        let lines = t.take();
        assert_eq!(lines.len(), 1 + SizeClass::ALL.len());
        assert!(lines[0].ends_with(&format!(", +{} more", Refusal::ALL.len() - LISTED_MAX)));
        for l in &lines {
            assert!(byte_free(l), "{l}");
        }
    }

    #[test]
    fn disabled_logging_counts_nothing() {
        let d = Diag::new();
        let quiet = Capture {
            quiet: true,
            ..Capture::default()
        };
        d.note_refusal(Refusal::QueueFull, &quiet);
        d.note_size(SizeClass::Fragment, 900, &quiet);
        let t = Capture::default();
        d.write(&t, 5_000);
        assert!(t.take().is_empty());
        d.note_refusal(Refusal::QueueFull, &t);
        d.reset();
        d.write(&t, 5_000);
        assert!(t.take().is_empty());
    }

    #[test]
    fn reset_forgets_the_earlier_largest_size() {
        let d = Diag::new();
        let t = Capture::default();
        d.note_size(SizeClass::Datagram, 1253, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest datagram 1253 bytes"]);
        d.reset();
        d.note_size(SizeClass::Datagram, 900, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest datagram 900 bytes"]);
    }

    #[test]
    fn refusal_counts_saturate() {
        let d = Diag::new();
        let t = Capture::default();
        d.refusals[Refusal::LocalBusy.index()].store(u32::MAX, Ordering::Relaxed);
        d.note_refusal(Refusal::LocalBusy, &t);
        d.write(&t, 5_000);
        assert_eq!(
            t.take(),
            [format!("auth: refused last 5s: local-busy x{}", u32::MAX)]
        );
    }

    #[test]
    fn kind_names_are_unique() {
        let mut names: Vec<&str> = Refusal::ALL.iter().map(|r| r.name()).collect();
        names.extend(SizeClass::ALL.iter().map(|c| c.name()));
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
        for (i, r) in Refusal::ALL.iter().enumerate() {
            assert_eq!(r.index(), i);
        }
    }
}
