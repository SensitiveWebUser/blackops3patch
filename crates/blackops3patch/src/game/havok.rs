// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;

pub type HavokVdbServeFn = unsafe extern "system" fn(*mut core::ffi::c_void, i32);

pub static HAVOK_VDB_SERVE: Hook<HavokVdbServeFn> = Hook::new(
    "hkHavokVisualDebugger_serve",
    game_data::addr::HK_VISUAL_DEBUGGER_SERVE,
)
.protective();

pub fn report_serve(t: &impl crate::protections::Telemetry) {
    crate::protections::activity::STEAM_024.each(
        "Havok debugger serve",
        crate::protections::activity::Verdict::Acted(0),
        t,
    );
}

#[cfg(windows)]
pub use sys::hk_havok_vdb_serve;

#[cfg(windows)]
mod sys {
    // STEAM-024: The game's debug server, reachable from the network.
    pub unsafe extern "system" fn hk_havok_vdb_serve(_this: *mut core::ffi::c_void, _port: i32) {
        super::report_serve(&crate::protections::LiveTelemetry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::{Switch, registry};

    const ID: &str = "STEAM-024";

    fn switch() -> &'static Switch {
        &registry::STEAM_024
    }

    #[test]
    fn havok_vdb_switch_matches_id() {
        assert_eq!(switch().id(), ID);
    }

    #[test]
    fn havok_reports_activity() {
        use crate::protections::activity::STEAM_024;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = STEAM_024.take();
        report_serve(&t);
        assert_eq!(counts(&STEAM_024), (1, 0, 1, 0));
        assert_eq!(
            t.lines(),
            ["protect: STEAM-024 checked Havok debugger serve: blocked (debugger-server-disabled)"]
        );
    }
}
