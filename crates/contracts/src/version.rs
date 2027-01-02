// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const VERSION_FULL: &str = concat!("blackops3patch ", env!("CARGO_PKG_VERSION"));
pub const COMMIT: &str = env!("BLACKOPS3PATCH_COMMIT");
pub const VERSION_COMMIT: &str = concat!(
    "blackops3patch ",
    env!("CARGO_PKG_VERSION"),
    " (commit ",
    env!("BLACKOPS3PATCH_COMMIT"),
    ")"
);

#[cfg(test)]
#[path = "build_id.rs"]
mod build_id;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_commit_is_the_version_then_a_well_formed_commit() {
        assert!(build_id::is_build_id(COMMIT), "{COMMIT}");
        assert_eq!(VERSION_COMMIT, format!("{VERSION_FULL} (commit {COMMIT})"));
        assert!(!VERSION_FULL.contains("commit"));
    }

    #[test]
    fn only_a_commit_or_unknown_is_a_build_id() {
        for ok in ["0123456789ab", "0123456789ab-dirty", "unknown"] {
            assert!(build_id::is_build_id(ok), "{ok}");
        }
        for bad in [
            "",
            "-dirty",
            "unknown-dirty",
            "0123456789a",
            "0123456789abc",
            "0123456789AB",
            "0123456789ab-dirty-dirty",
            "0123456789ab dirty",
            "0123456789ab\n",
            "main",
            "/home/alice",
        ] {
            assert!(!build_id::is_build_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn version_full_names_the_dll_stem() {
        let stem = crate::files::PATCH_DLL.strip_suffix(".dll").unwrap();
        assert_eq!(VERSION_FULL, format!("{stem} {VERSION}"));
    }
}
