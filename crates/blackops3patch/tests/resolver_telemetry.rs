// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::Arguments;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use blackops3patch::game::sys_error_format::{RESOLVER_TELEMETRY, SysErrorFormatClass};
use blackops3patch::protections::{Evidence, Telemetry as _, registry, sanitized};
use logging::Level;

struct Reached(AtomicU32);

impl logging::Target for Reached {
    fn emit(&self, _: Level, _: &'static str, _: Arguments<'_>) {
        self.0.fetch_add(1, Relaxed);
    }
    fn try_emit(&self, _: Level, _: &'static str, _: Arguments<'_>) -> bool {
        self.0.fetch_add(1, Relaxed);
        true
    }
    fn event(&self, _: &'static str, _: Arguments<'_>) {
        self.0.fetch_add(1, Relaxed);
    }
    fn now(&self) -> logging::Timestamp {
        logging::Timestamp::default()
    }
    fn close(&self) {}
    fn reopen_if_missing(&self) {}
}

#[test]
fn resolver_telemetry_counts_but_never_logs() {
    static REACHED: Reached = Reached(AtomicU32::new(0));
    logging::install(&REACHED);
    logging::set_enabled(true);
    logging::info!("the log works");
    assert_eq!(REACHED.0.load(Relaxed), 1);
    assert!(RESOLVER_TELEMETRY.may_log());
    let found = Some(Evidence::of(SysErrorFormatClass::ErrorTextAsFormat));
    assert!(sanitized(&registry::STEAM_030, found, &RESOLVER_TELEMETRY));
    assert_eq!(registry::STEAM_030.fired(), 1);
    RESOLVER_TELEMETRY.log(Level::Error, format_args!("dropped"));
    RESOLVER_TELEMETRY.verdict("STEAM-030", "guards", format_args!("dropped"));
    RESOLVER_TELEMETRY.event("STEAM-030", format_args!("dropped"));
    assert_eq!(REACHED.0.load(Relaxed), 1);
}
