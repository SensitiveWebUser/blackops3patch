// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LicenceTexts {
    pub license: &'static str,
    pub notice: &'static str,
    pub third_party: &'static str,
}

pub fn licence_texts() -> LicenceTexts {
    LicenceTexts {
        license: include_str!("../../../LICENSE"),
        notice: include_str!("../../../NOTICE"),
        third_party: include_str!("../../../THIRD-PARTY-NOTICES.txt"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_carries_all_three_texts_and_the_source_url() {
        let t = licence_texts();
        assert!(t.license.contains("GNU AFFERO GENERAL PUBLIC LICENSE"));
        assert!(t.notice.contains(env!("CARGO_PKG_REPOSITORY")), "NOTICE");
        assert!(t.third_party.contains("== Rust crates"));
        assert!(t.third_party.contains("== JavaScript packages"));
    }
}
