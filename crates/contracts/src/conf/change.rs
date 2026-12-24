// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileStamp {
    modified: u128,
    len: u64,
}

impl FileStamp {
    pub const fn new(modified: u128, len: u64) -> Self {
        Self { modified, len }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stat {
    Missing,
    Present(FileStamp),
    Error,
}

#[derive(Debug)]
pub struct ChangeDetector {
    exists: bool,
    seen: Option<FileStamp>,
}

impl Default for ChangeDetector {
    fn default() -> Self {
        Self::new()
    }
}

impl ChangeDetector {
    pub const fn new() -> Self {
        Self {
            exists: false,
            seen: None,
        }
    }

    pub fn observe(&mut self, stat: Stat) -> bool {
        match stat {
            Stat::Error => false,
            Stat::Missing => core::mem::replace(&mut self.exists, false),
            Stat::Present(t) => {
                let was = core::mem::replace(&mut self.exists, true);
                let same = self.seen.replace(t) == Some(t);
                !was || !same
            }
        }
    }

    pub fn forget(&mut self) {
        self.seen = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn change_detector_table() {
        let t1 = FileStamp::new(1, 0);
        let t2 = FileStamp::new(2, 0);
        let mut d = ChangeDetector::new();
        assert!(!d.observe(Stat::Missing));
        assert!(d.observe(Stat::Present(t1)));
        assert!(!d.observe(Stat::Present(t1)));
        assert!(d.observe(Stat::Present(t2)));
        assert!(d.observe(Stat::Present(t1)), "older mtime is a change too");
        assert!(d.observe(Stat::Missing), "exists -> missing is a change");
        assert!(!d.observe(Stat::Missing));
        assert!(
            d.observe(Stat::Present(t1)),
            "re-created with the same mtime"
        );
    }

    #[test]
    fn a_size_change_counts_and_a_forgotten_change_is_reported_again() {
        let at = |len| Stat::Present(FileStamp::new(1, len));
        let mut d = ChangeDetector::new();
        assert!(d.observe(at(1)));
        assert!(d.observe(at(2)), "same mtime, new size");
        d.forget();
        assert!(!d.observe(Stat::Error));
        assert!(d.observe(at(2)));
        assert!(!d.observe(at(2)));
        d.forget();
        assert!(d.observe(Stat::Missing), "deleted while forgotten");
        d.forget();
        assert!(!d.observe(Stat::Missing));
    }

    #[test]
    fn change_detector_error_is_no_change_and_keeps_state() {
        let mut d = ChangeDetector::new();
        assert!(d.observe(Stat::Present(FileStamp::new(5, 0))));
        assert!(!d.observe(Stat::Error));
        assert!(!d.observe(Stat::Present(FileStamp::new(5, 0))));
        let mut d = ChangeDetector::new();
        assert!(!d.observe(Stat::Error));
        assert!(d.observe(Stat::Present(FileStamp::new(5, 0))));
    }
}
