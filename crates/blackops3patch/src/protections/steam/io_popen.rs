// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Decision, Evidence, Protection, Switch, Telemetry};
use crate::protections::{check, registry};

input_class! {
    pub enum IoPopenClass {
        ProgramStart => "io-popen",
    }
}

#[inline]
pub fn io_popen(t: &impl Telemetry) -> Decision {
    check::<IoPopen>(&registry::STEAM_036, &(), t)
}

pub struct IoPopen;

impl Protection for IoPopen {
    const ID: &'static str = "STEAM-036";
    type Input<'a> = ();
    type Class = IoPopenClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_036
    }

    // STEAM-036: Scripts starting programs through Lua's `io.popen`.
    fn inspect((): &()) -> Option<Evidence<IoPopenClass>> {
        Some(Evidence {
            class: IoPopenClass::ProgramStart,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;
    use crate::protections::{Lock, Mode, Stage};

    #[test]
    fn steam_036_switch_matches_id() {
        assert_eq!(IoPopen::switch().id(), IoPopen::ID);
    }

    #[test]
    fn only_enforce_refuses_and_the_line_carries_only_the_class() {
        for (mode, want, line) in [
            (Mode::Off, Decision::Continue, None),
            (
                Mode::Observe,
                Decision::Continue,
                Some("protect: STEAM-036 observe: would block class=io-popen (fired 1)"),
            ),
            (
                Mode::Enforce,
                Decision::Block,
                Some("protect: STEAM-036 enforce: blocked class=io-popen (fired 1)"),
            ),
        ] {
            let t = Recording::new();
            let sw = Switch::new("STEAM-036", Stage::Beta, mode, Lock::Free);
            assert_eq!(check::<IoPopen>(&sw, &(), &t), want, "{mode:?}");
            assert_eq!(t.lines(), line.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn every_program_start_is_counted() {
        use crate::protections::activity::{STEAM_036, render_summary};
        let t = Recording::new();
        let _ = STEAM_036.take();
        for _ in 0..3 {
            assert_eq!(io_popen(&t), Decision::Continue, "observe by default");
        }
        let mut line = String::new();
        assert!(render_summary(
            &STEAM_036,
            &STEAM_036.take(),
            5_000,
            false,
            &mut line
        ));
        assert_eq!(
            line,
            "protect: STEAM-036 last 5s: checked 3, passed 0, would block 3 (io-popen x3)"
        );
    }
}
