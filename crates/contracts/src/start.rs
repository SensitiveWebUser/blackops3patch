// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const LEAD: &str = "start v1: ";
pub const MAX_BYTES: usize = 64;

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

    pub fn render(self) -> String {
        format!("{LEAD}{}\r\n", self.code())
    }

    pub fn parse(file: &[u8]) -> Option<Start> {
        let code = file.trim_ascii_end().strip_prefix(LEAD.as_bytes())?;
        Start::ALL.into_iter().find(|s| s.code().as_bytes() == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_outcome_reads_back_and_fits() {
        for s in Start::ALL {
            let line = s.render();
            assert!(line.len() < MAX_BYTES, "{line}");
            assert_eq!(Start::parse(line.as_bytes()), Some(s));
        }
        assert_eq!(Start::Active.render(), "start v1: active\r\n");
    }

    #[test]
    fn anything_else_is_no_record() {
        for bad in [
            &b""[..],
            b"start v1: ",
            b"start v2: active",
            b"start v1: fine",
            b"start v1: active extra",
            b"active",
            b"\xff\xfe",
        ] {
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
