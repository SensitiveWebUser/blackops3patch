// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};

pub const GAME_EXE: &str = "BlackOps3.exe";
pub const PATCH_DLL: &str = "blackops3patch.dll";
pub const PROXY_DLL: &str = "dsound.dll";
pub const DATA_DIR: &str = "blackops3patch";
pub const CONF_FILE: &str = "blackops3patch.conf";
pub const MODS_ANSWERS_FILE: &str = "blackops3patch-mods.conf";
pub const TRACE_LOG: &str = "blackops3patch.log";
pub const TRACE_LOG_ROTATED: &str = "blackops3patch.old.log";
pub const CRASH_LOG: &str = "crash.log";
pub const CRASH_LOG_BEFORE: &str = "crashes.log";
pub const RETIRED_FILES: [&str; 4] = [
    "blackops3patch_trace.log",
    "blackops3patch_trace.log.1",
    "last-start.txt",
    "blackops3patch-dsound.log",
];
pub const PROXY_BACKUP: &str = "dsound.dll.before-blackops3patch";
pub const PROXY_MARKER: &[u8; 18] = b"blackops3patch.dll";
pub const LINUX_LAUNCH_OPTION: &str = r#"WINEDLLOVERRIDES="dsound=n,b" %command%"#;
pub const DEVDUMP_MARKER: &[u8] = b"BO3P-DEVDUMP";
pub const HANG_MARKER: &[u8] = b"BO3P-HANGDUMP";
pub const DEVDUMP_FILE: &str = "BlackOps3.devdump.bin";

pub fn dump_folder(time_date_stamp: u32) -> String {
    format!("dump-{time_date_stamp:08X}")
}

pub fn data_dir(game_dir: &Path) -> PathBuf {
    game_dir.join(DATA_DIR)
}

pub fn data_file(game_dir: &Path, name: &str) -> PathBuf {
    data_dir(game_dir).join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_is_a_lowercase_folder_beside_the_dlls() {
        assert_eq!(DATA_DIR, "blackops3patch");
        assert_eq!(DATA_DIR, DATA_DIR.to_ascii_lowercase());
        let game = Path::new("/games/bo");
        assert_eq!(data_dir(game), Path::new("/games/bo/blackops3patch"));
        assert_eq!(
            data_file(game, CONF_FILE),
            Path::new("/games/bo/blackops3patch/blackops3patch.conf")
        );
        assert_eq!(data_file(game, CRASH_LOG).parent(), Some(&*data_dir(game)));
    }

    #[test]
    fn no_data_file_shares_a_name_with_the_folder_or_a_dll() {
        for name in [
            CONF_FILE,
            MODS_ANSWERS_FILE,
            TRACE_LOG,
            TRACE_LOG_ROTATED,
            CRASH_LOG,
            PROXY_BACKUP,
            DEVDUMP_FILE,
        ] {
            assert_ne!(name, DATA_DIR);
            assert_ne!(name, PATCH_DLL);
            assert_ne!(name, PROXY_DLL);
            assert!(!name.contains(['/', '\\']), "{name} is a bare file name");
        }
    }

    #[test]
    fn no_retired_name_is_in_use() {
        for name in RETIRED_FILES.into_iter().chain([CRASH_LOG_BEFORE]) {
            assert!(
                ![
                    CONF_FILE,
                    MODS_ANSWERS_FILE,
                    TRACE_LOG,
                    TRACE_LOG_ROTATED,
                    CRASH_LOG,
                    PROXY_BACKUP,
                ]
                .contains(&name)
            );
        }
    }

    #[test]
    fn patch_dll_names_agree_and_are_lowercase() {
        assert_eq!(PATCH_DLL, PATCH_DLL.to_ascii_lowercase());
        assert_eq!(PROXY_MARKER, PATCH_DLL.as_bytes());
    }
}
