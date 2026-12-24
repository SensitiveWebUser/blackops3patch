// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const STEAM_APP_ID: &str = "311210";

pub const LINUX_LAUNCH_OPTION: &str = r#"WINEDLLOVERRIDES="dsound=n,b" %command%"#;

/// Never the exe: a direct launch skips the WINEDLLOVERRIDES launch option.
pub fn steam_run_url() -> String {
    format!("steam://run/{STEAM_APP_ID}")
}

/// A program started from an elevated copy would inherit administrator rights.
pub fn refuse_elevated(elevated: bool) -> Result<(), crate::ErrorCode> {
    if elevated {
        Err(crate::ErrorCode::RunsElevated)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_strings_are_exact() {
        assert_eq!(steam_run_url(), "steam://run/311210");
        assert_eq!(
            LINUX_LAUNCH_OPTION,
            "WINEDLLOVERRIDES=\"dsound=n,b\" %command%"
        );
    }

    #[test]
    fn an_elevated_copy_refuses_to_launch_or_open_a_page() {
        assert_eq!(refuse_elevated(true), Err(crate::ErrorCode::RunsElevated));
        assert_eq!(refuse_elevated(false), Ok(()));
    }
}
