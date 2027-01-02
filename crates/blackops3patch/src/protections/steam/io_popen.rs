// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Decision, Evidence, Protection, Switch, Telemetry, gate, registry};

input_class! {
    pub enum IoPopenClass {
        ProgramStart => "io-popen",
    }
}

#[inline]
pub fn io_popen(t: &impl Telemetry) -> Decision {
    gate::<IoPopen>(&(), t)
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
        Some(Evidence::of(IoPopenClass::ProgramStart))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::{Recording, switch};
    use crate::protections::{Mode, check};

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
            let sw = switch("STEAM-036", mode);
            assert_eq!(check::<IoPopen>(&sw, &(), &t), want, "{mode:?}");
            assert_eq!(t.lines(), line.into_iter().collect::<Vec<_>>());
        }
    }

    #[test]
    fn every_program_start_is_counted() {
        use crate::protections::activity::STEAM_036;
        use crate::protections::recording::summary_of;
        let t = Recording::new();
        let _ = STEAM_036.take();
        for _ in 0..3 {
            assert_eq!(io_popen(&t), Decision::Continue, "observe by default");
        }
        assert_eq!(
            summary_of(&STEAM_036, &STEAM_036.take()),
            "protect: STEAM-036 last 5s: checked 3, passed 0, would block 3 (io-popen x3)"
        );
    }
}
