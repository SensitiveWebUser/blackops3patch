// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::Path;

use contracts::files::GAME_EXE;
pub use contracts::files::LINUX_LAUNCH_OPTION;

use crate::ErrorCode;
use crate::gamebuild::game_build;

pub const STEAM_APP_ID: &str = "311210";

/// The game must be started through this URL, never by its exe.
pub fn steam_run_url() -> String {
    format!("steam://run/{STEAM_APP_ID}")
}

/// Must read the exe on every call; never reuse an earlier answer.
pub fn check_game_version(dir: &Path) -> Result<(), ErrorCode> {
    match game_build(&dir.join(GAME_EXE)) {
        None => Err(ErrorCode::GameVersionUnreadable),
        Some(build) if !build.supported => Err(ErrorCode::GameVersionUnsupported),
        Some(_) => Ok(()),
    }
}

/// Must be called before anything starts another program.
pub fn refuse_elevated(elevated: bool) -> Result<(), ErrorCode> {
    if elevated {
        Err(ErrorCode::RunsElevated)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::stub_game_dir;
    use contracts::game_build::FINGERPRINTS;
    use pe::test_image::header_only;
    use std::fs;

    fn supported_exe() -> Vec<u8> {
        let f = FINGERPRINTS[0];
        header_only(f.time_date_stamp, f.size_of_image[0], 0)
    }

    #[test]
    fn the_version_is_read_again_at_every_launch() {
        let d = stub_game_dir("launch-version");
        let exe = d.join(GAME_EXE);
        fs::write(&exe, supported_exe()).unwrap();
        assert_eq!(check_game_version(&d), Ok(()));
        fs::write(&exe, header_only(0x1111_1111, 0x2222_2000, 0)).unwrap();
        assert_eq!(
            check_game_version(&d),
            Err(ErrorCode::GameVersionUnsupported)
        );
        for half_written in [&supported_exe()[..0x90], &[0u8; 4096][..], b""] {
            fs::write(&exe, half_written).unwrap();
            assert_eq!(
                check_game_version(&d),
                Err(ErrorCode::GameVersionUnreadable)
            );
        }
        fs::remove_file(&exe).unwrap();
        assert_eq!(
            check_game_version(&d),
            Err(ErrorCode::GameVersionUnreadable)
        );
        fs::write(&exe, supported_exe()).unwrap();
        assert_eq!(check_game_version(&d), Ok(()));
    }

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
        assert_eq!(refuse_elevated(true), Err(ErrorCode::RunsElevated));
        assert_eq!(refuse_elevated(false), Ok(()));
    }
}
