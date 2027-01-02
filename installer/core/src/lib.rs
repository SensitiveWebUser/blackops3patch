// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(unsafe_code)]

pub mod app_info;
pub mod config;
pub mod crash_log;
pub mod diagnostics;
pub mod error;
pub mod gamebuild;
mod guard;
pub mod install;
pub mod labs;
pub mod last_session;
pub mod launch;
pub mod licences;
pub mod mods;
pub mod payload;
pub mod prefs;
pub mod safe_write;
mod scan;
pub mod startup;
pub mod steam;
#[cfg(test)]
mod test_support;
pub mod vdf;
#[cfg(windows)]
#[allow(unsafe_code)]
mod win;

pub use app_info::{AppInfo, UPDATE_REPO, app_info, release_page};
pub use config::PatchConfig;
pub use crash_log::CrashLogReport;
pub use diagnostics::{OpenTarget, resolve};
pub use error::ErrorCode;
pub use install::{
    InstallReport, InstallState, UninstallReport, install, install_state, uninstall_hijack,
};
pub use labs::{BetaChoice, BetaId, BetaState, read_beta_states, set_beta_choice};
pub use last_session::LastSessionReport;
pub use launch::{LINUX_LAUNCH_OPTION, steam_run_url};
pub use licences::{LicenceTexts, licence_texts};
pub use mods::{ModAnswer, clear_mod_answer, clear_mod_answers, list_mod_answers};
pub use payload::embedded_payload;
pub use prefs::Prefs;
pub use startup::{ResumeAction, StartupArgs, elevation_params, parse_startup_args};
pub use steam::{find_games, steam_starts};

#[cfg(windows)]
pub use win::{load_dlls_from_system_only, wait_for_exit};

pub fn relaunch_elevated(
    dir: &str,
    resume: ResumeAction,
    settings_unsaved: bool,
) -> std::io::Result<bool> {
    guard::require_game_dir_as(std::path::Path::new(dir), true)?;
    #[cfg(windows)]
    {
        Ok(win::relaunch_elevated(&elevation_params(
            dir,
            resume,
            settings_unsaved,
            std::process::id(),
        )))
    }
    #[cfg(not(windows))]
    {
        let _ = (resume, settings_unsaved);
        Ok(false)
    }
}

pub fn running_elevated() -> bool {
    #[cfg(windows)]
    {
        win::running_elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    #[cfg(not(windows))]
    #[test]
    fn off_windows_relaunch_elevated_is_inert() {
        let g = crate::test_support::stub_game_dir("relaunch");
        let dir = g.to_str().unwrap_or_default();
        assert!(!super::relaunch_elevated(dir, super::ResumeAction::Uninstall, false).unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_refused_before_the_relaunch() {
        let g = crate::test_support::stub_game_dir("relaunch-linked");
        let base = crate::test_support::tmpdir("relaunch-link");
        let link = base.join("game");
        std::os::unix::fs::symlink(&g, &link).unwrap();
        let e =
            super::relaunch_elevated(link.to_str().unwrap(), super::ResumeAction::Install, false)
                .unwrap_err();
        assert_eq!(
            crate::ErrorCode::from_io(&e),
            crate::ErrorCode::LinkedGameDir
        );
    }
}
