// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::{Cell, RefCell};
use core::fmt;

use logging::Level;

use super::Telemetry;
use super::activity::{Activity, LineBudget, Snapshot};

pub struct Recording {
    pub now: Cell<u64>,
    pub may_log: Cell<bool>,
    pub entries: RefCell<Vec<(Level, String)>>,
    budget: LineBudget,
}

impl Default for Recording {
    fn default() -> Self {
        Recording {
            now: Cell::new(0),
            may_log: Cell::new(true),
            entries: RefCell::new(Vec::new()),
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

    pub fn lines(&self) -> Vec<String> {
        self.entries
            .borrow()
            .iter()
            .map(|(_, s)| s.clone())
            .collect()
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
    fn line_budget(&self) -> &LineBudget {
        &self.budget
    }
}

pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn counts(a: &Activity) -> (u32, u32, u32, u32) {
    let Snapshot {
        checked,
        passed,
        acted,
        would,
        ..
    } = a.take();
    (checked, passed, acted, would)
}
