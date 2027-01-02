// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::{Cell, RefCell};
use core::fmt;

use logging::Level;

use super::activity::{Activity, LineBudget, Snapshot, render_summary};
use super::{Lock, Mode, Protection, Stage, Switch, Telemetry, record};

pub struct Recording {
    pub now: Cell<u64>,
    pub may_log: Cell<bool>,
    pub may_remember: Cell<bool>,
    pub entries: RefCell<Vec<(Level, String)>>,
    acted: Cell<u64>,
    budget: LineBudget,
}

impl Default for Recording {
    fn default() -> Self {
        Recording {
            now: Cell::new(0),
            may_log: Cell::new(true),
            may_remember: Cell::new(false),
            entries: RefCell::new(Vec::new()),
            acted: Cell::new(0),
            budget: LineBudget::new(),
        }
    }
}

impl Recording {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn quiet() -> Self {
        let t = Self::default();
        t.may_log.set(false);
        t
    }

    /// What was added to the end-of-match total.
    pub fn total(&self) -> u64 {
        self.acted.get()
    }

    pub fn lines(&self) -> Vec<String> {
        self.entries
            .borrow()
            .iter()
            .map(|(_, s)| s.clone())
            .collect()
    }

    /// The lines written for single checks.
    pub fn checked(&self) -> Vec<String> {
        let mut lines = self.lines();
        lines.retain(|l| l.contains("checked"));
        lines
    }

    pub fn take(&self) -> Vec<String> {
        let entries = self.entries.take();
        entries.into_iter().map(|(_, s)| s).collect()
    }

    pub fn advance(&self, ms: u64) {
        self.now.set(self.now.get() + ms);
    }

    pub fn entries(&self) -> Vec<(Level, String)> {
        self.entries.borrow().clone()
    }
}

impl Telemetry for Recording {
    fn now_ms(&self) -> u64 {
        self.now.get()
    }
    fn log(&self, level: Level, args: fmt::Arguments<'_>) {
        self.entries.borrow_mut().push((level, args.to_string()));
    }
    fn may_log(&self) -> bool {
        self.may_log.get()
    }
    fn may_remember(&self) -> bool {
        self.may_remember.get()
    }
    fn line_budget(&self) -> &LineBudget {
        &self.budget
    }
    fn add_to_total(&self) {
        self.acted.set(self.acted.get() + 1);
    }
}

pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    crate::state::locked(&LOCK)
}

/// A free beta switch set to `mode`.
pub const fn switch(id: &'static str, mode: Mode) -> Switch {
    Switch::new(id, Stage::Beta, mode, Lock::Free)
}

/// Checks that `P` writes `what` as recorded, never as blocked, unless it is off.
pub fn only_records<P: Protection>(input: &P::Input<'_>, what: &str) {
    for (mode, name) in [
        (Mode::Off, None),
        (Mode::Observe, Some("observe")),
        (Mode::Enforce, Some("enforce")),
    ] {
        let t = Recording::new();
        record::<P>(&switch(P::ID, mode), input, &t);
        let want = name.map(|m| format!("protect: {} {m}: recorded {what} (fired 1)", P::ID));
        assert_eq!(t.lines(), want.into_iter().collect::<Vec<_>>());
    }
}

pub fn counts(a: &Activity) -> (u32, u32, u32, u32) {
    let s = a.take();
    (s.checked(), s.passed, s.acted, s.would)
}

/// The summary line of `s` over five seconds.
pub fn summary_of(a: &Activity, s: &Snapshot) -> String {
    let mut line = String::new();
    assert!(render_summary(a, s, 5_000, false, &mut line), "no line");
    line
}
