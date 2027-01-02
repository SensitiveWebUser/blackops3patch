// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const TAG: &str = "START";
pub const TAG_WIDTH: usize = 11;
pub const TID_WIDTH: usize = 5;
pub const MODULE_WIDTH: usize = 12;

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
            let failed = matches!(
                s,
                Start::UnsupportedBuild | Start::HookingFailed | Start::IntegrityFailed
            );
            assert_eq!(s.text().starts_with("NOT PROTECTED"), failed);
        }
    }

    #[test]
    fn anything_else_is_no_outcome() {
        for bad in ["", "protected ", "Protected", "start v1: active"] {
            assert_eq!(Start::parse(bad), None, "{bad:?}");
        }
    }
}
