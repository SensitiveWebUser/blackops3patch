// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use contracts::version::VERSION_COMMIT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub friends_only: bool,
    pub privacy_mode: bool,
    pub auto_install_mods: bool,
    pub password_set: bool,
}

impl fmt::Display for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session: {VERSION_COMMIT} | friendsOnly={} | privacyMode={} | autoInstallMods={} | password={}",
            i32::from(self.friends_only),
            i32::from(self.privacy_mode),
            i32::from(self.auto_install_mods),
            if self.password_set { "set" } else { "none" }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookCounts {
    pub created: usize,
    pub failed: usize,
    pub protective_failed: usize,
}

impl HookCounts {
    pub fn of(r: &crate::hooks::Report) -> Self {
        Self {
            created: r.created,
            failed: r.failed,
            protective_failed: r.protective_not_live(),
        }
    }
}

impl fmt::Display for HookCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "session: hooks created={} failed={} protective_failed={}",
            self.created, self.failed, self.protective_failed
        )
    }
}
