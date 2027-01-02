// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use logging::Level;

use netauth_engine::refusal::Refusal;

use crate::protections::Telemetry;
use crate::protections::activity::{bump, window_secs, write_counts};

pub struct Diag {
    refusals: [AtomicU32; Refusal::ALL.len()],
    fragment: Maximum,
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
            fragment: Maximum::new(),
        }
    }

    pub fn note_refusal(&self, r: Refusal, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        if let Some(c) = self.refusals.get(r.index()) {
            bump(c);
        }
    }

    pub fn note_fragment_size(&self, n: usize, t: &impl Telemetry) {
        if t.may_log() {
            self.fragment.note(n);
        }
    }

    pub fn reset(&self) {
        for c in &self.refusals {
            c.store(0, Ordering::Relaxed);
        }
        self.fragment.reset();
    }

    pub fn write(&self, t: &impl Telemetry, window_ms: u64) {
        let mut counts = Refusal::ALL.map(|r| {
            let n = self.refusals.get(r.index());
            (r.name(), n.map_or(0, |c| c.swap(0, Ordering::Relaxed)))
        });
        counts.sort_by_key(|(_, n)| core::cmp::Reverse(*n));
        if counts.first().is_some_and(|(_, n)| *n != 0) {
            let mut line = format!("auth: refused last {}s: ", window_secs(window_ms));
            write_counts(&mut line, counts.into_iter(), LISTED_MAX);
            t.log(Level::Info, format_args!("{line}"));
        }
        if let Some(max) = self.fragment.take() {
            t.log(
                Level::Info,
                format_args!("auth: largest fragment {max} bytes"),
            );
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

pub fn note_fragment_size(n: usize) {
    DIAG.note_fragment_size(n, &TraceLog);
}

pub fn note_refusal(r: Refusal) {
    DIAG.note_refusal(r, &TraceLog);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;

    fn byte_free(line: &str) -> bool {
        line.starts_with("auth: ")
            && line
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b" :-,+".contains(&b))
    }

    #[test]
    fn diag_counts_become_one_summary_per_window_and_are_byte_free() {
        let d = Diag::new();
        let t = Recording::new();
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
        d.note_fragment_size(600, &t);
        d.note_fragment_size(1253, &t);
        d.write(&t, 5_000);
        d.note_fragment_size(100, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest fragment 1253 bytes"]);

        let d = Diag::new();
        for r in Refusal::ALL {
            d.note_refusal(r, &t);
        }
        d.note_fragment_size(usize::MAX, &t);
        d.write(&t, 4_600);
        let lines = t.take();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with(&format!(", +{} more", Refusal::ALL.len() - LISTED_MAX)));
        for l in &lines {
            assert!(byte_free(l), "{l}");
        }
    }

    #[test]
    fn disabled_logging_counts_nothing() {
        let d = Diag::new();
        let quiet = Recording::quiet();
        d.note_refusal(Refusal::QueueFull, &quiet);
        d.note_fragment_size(900, &quiet);
        let t = Recording::new();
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
        let t = Recording::new();
        d.note_fragment_size(1253, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest fragment 1253 bytes"]);
        d.reset();
        d.note_fragment_size(900, &t);
        d.write(&t, 5_000);
        assert_eq!(t.take(), ["auth: largest fragment 900 bytes"]);
    }

    #[test]
    fn refusal_counts_saturate() {
        let d = Diag::new();
        let t = Recording::new();
        d.refusals[Refusal::LocalBusy.index()].store(u32::MAX, Ordering::Relaxed);
        d.note_refusal(Refusal::LocalBusy, &t);
        d.write(&t, 5_000);
        assert_eq!(
            t.take(),
            [format!("auth: refused last 5s: local-busy x{}", u32::MAX)]
        );
    }
}
