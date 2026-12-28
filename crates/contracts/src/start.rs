// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const TAG: &str = "START";
/// Columns a tag fills in the log.
pub const TAG_WIDTH: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Unfinished,
    Active,
    Degraded,
    UnsupportedBuild,
    HookingFailed,
    IntegrityFailed,
}

impl Start {
    pub const ALL: [Start; 6] = [
        Start::Unfinished,
        Start::Active,
        Start::Degraded,
        Start::UnsupportedBuild,
        Start::HookingFailed,
        Start::IntegrityFailed,
    ];

    pub const fn code(self) -> &'static str {
        match self {
            Start::Unfinished => "unfinished",
            Start::Active => "active",
            Start::Degraded => "degraded",
            Start::UnsupportedBuild => "unsupported-build",
            Start::HookingFailed => "hooking-failed",
            Start::IntegrityFailed => "integrity-failed",
        }
    }

    pub const fn failed(self) -> bool {
        matches!(
            self,
            Start::UnsupportedBuild | Start::HookingFailed | Start::IntegrityFailed
        )
    }

    /// What the log says after [`TAG`].
    pub const fn text(self) -> &'static str {
        match self {
            Start::Unfinished => "starting",
            Start::Active => "protected",
            Start::Degraded => "running, but some protections are not active",
            Start::UnsupportedBuild => "NOT PROTECTED: this game version is not supported",
            Start::HookingFailed => "NOT PROTECTED: the patch could not hook into the game",
            Start::IntegrityFailed => "NOT PROTECTED: the game's own checks could not be handled",
        }
    }

    pub fn parse(text: &str) -> Option<Start> {
        Start::ALL.into_iter().find(|s| s.text() == text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outcome_reads_back() {
        for s in Start::ALL {
            assert_eq!(Start::parse(s.text()), Some(s));
            assert_eq!(s.text().starts_with("NOT PROTECTED"), s.failed());
        }
    }

    #[test]
    fn anything_else_is_no_outcome() {
        for bad in ["", "protected ", "Protected", "start v1: active"] {
            assert_eq!(Start::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn only_a_start_without_protection_counts_as_failed() {
        let failed: Vec<Start> = Start::ALL.into_iter().filter(|s| s.failed()).collect();
        assert_eq!(
            failed,
            [
                Start::UnsupportedBuild,
                Start::HookingFailed,
                Start::IntegrityFailed
            ]
        );
    }
}
