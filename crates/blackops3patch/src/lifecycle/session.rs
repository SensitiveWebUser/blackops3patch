// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use contracts::version::VERSION_COMMIT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub name: [u8; 16],
    pub friends_only: bool,
    pub privacy_mode: bool,
    pub auto_install_mods: bool,
    pub password_set: bool,
}

impl fmt::Display for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let len = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        let name = self.name.get(..len).unwrap_or(&[]);
        write!(f, "session: {VERSION_COMMIT} | name=\"")?;
        for chunk in name.utf8_chunks() {
            f.write_str(chunk.valid())?;
            for b in chunk.invalid() {
                write!(f, "\\x{b:02X}")?;
            }
        }
        f.write_str("\"")?;
        self.write_flags(f)
    }
}

impl Session {
    fn write_flags(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            " | friendsOnly={} | privacyMode={} | autoInstallMods={} | password={}",
            i32::from(self.friends_only),
            i32::from(self.privacy_mode),
            i32::from(self.auto_install_mods),
            if self.password_set { "set" } else { "none" }
        )
    }

    pub fn without_name(&self) -> SessionWithoutName<'_> {
        SessionWithoutName(self)
    }
}

pub struct SessionWithoutName<'a>(&'a Session);

impl fmt::Display for SessionWithoutName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "session: {VERSION_COMMIT}")?;
        self.0.write_flags(f)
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
