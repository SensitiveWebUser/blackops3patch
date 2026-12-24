// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, Telemetry, record, registry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Access {
    Read,
    Write,
    Append,
    Update,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    Game,
    Patch,
    Elsewhere,
}

input_class! {
    pub enum IoOpenClass {
        ReadGame => "io-read-game",
        ReadPatch => "io-read-patch",
        ReadElsewhere => "io-read-elsewhere",
        WriteGame => "io-write-game",
        WritePatch => "io-write-patch",
        WriteElsewhere => "io-write-elsewhere",
        AppendGame => "io-append-game",
        AppendPatch => "io-append-patch",
        AppendElsewhere => "io-append-elsewhere",
        UpdateGame => "io-update-game",
        UpdatePatch => "io-update-patch",
        UpdateElsewhere => "io-update-elsewhere",
        Unclassified => "io-open-unclassified",
    }
}

impl IoOpenClass {
    pub fn of(opened: Option<(Access, Place)>) -> IoOpenClass {
        use IoOpenClass as C;
        let Some((access, place)) = opened else {
            return C::Unclassified;
        };
        match (access, place) {
            (Access::Read, Place::Game) => C::ReadGame,
            (Access::Read, Place::Patch) => C::ReadPatch,
            (Access::Read, Place::Elsewhere) => C::ReadElsewhere,
            (Access::Write, Place::Game) => C::WriteGame,
            (Access::Write, Place::Patch) => C::WritePatch,
            (Access::Write, Place::Elsewhere) => C::WriteElsewhere,
            (Access::Append, Place::Game) => C::AppendGame,
            (Access::Append, Place::Patch) => C::AppendPatch,
            (Access::Append, Place::Elsewhere) => C::AppendElsewhere,
            (Access::Update, Place::Game) => C::UpdateGame,
            (Access::Update, Place::Patch) => C::UpdatePatch,
            (Access::Update, Place::Elsewhere) => C::UpdateElsewhere,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct IoOpenInput {
    pub opened: Option<(Access, Place)>,
}

pub fn io_open(i: &IoOpenInput, t: &impl Telemetry) {
    record::<IoOpen>(&registry::STEAM_035, i, t);
}

pub struct IoOpen;

impl Protection for IoOpen {
    const ID: &'static str = "STEAM-035";
    type Input<'a> = IoOpenInput;
    type Class = IoOpenClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_035
    }

    // STEAM-035: Scripts opening files through Lua's `io` library.
    fn inspect(i: &IoOpenInput) -> Option<Evidence<IoOpenClass>> {
        Some(Evidence {
            class: IoOpenClass::of(i.opened),
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::activity::ClassTable;
    use crate::protections::recording::Recording;
    use crate::protections::{InputClass, Lock, Mode, Stage};
    use proptest::prelude::*;

    const ACCESS: [(Access, &str); 4] = [
        (Access::Read, "read"),
        (Access::Write, "write"),
        (Access::Append, "append"),
        (Access::Update, "update"),
    ];
    const PLACES: [(Place, &str); 3] = [
        (Place::Game, "game"),
        (Place::Patch, "patch"),
        (Place::Elsewhere, "elsewhere"),
    ];

    #[test]
    fn every_open_is_recorded_under_its_mode_and_place() {
        let mut seen = Vec::new();
        for (access, a) in ACCESS {
            for (place, p) in PLACES {
                let i = IoOpenInput {
                    opened: Some((access, place)),
                };
                let ev = IoOpen::inspect(&i).unwrap();
                assert_eq!(ev.class.name(), format!("io-{a}-{p}"));
                assert_eq!(ev.value, None);
                seen.push(ev.class);
            }
        }
        let ev = IoOpen::inspect(&IoOpenInput { opened: None }).unwrap();
        assert_eq!(ev.class.name(), "io-open-unclassified");
        seen.push(ev.class);
        assert_eq!(seen, IoOpenClass::VARIANTS);
    }

    #[test]
    fn steam_035_switch_matches_id() {
        assert_eq!(IoOpen::switch().id(), IoOpen::ID);
    }

    #[test]
    fn steam_035_never_says_it_blocked_even_when_set_to_enforce() {
        let i = IoOpenInput {
            opened: Some((Access::Write, Place::Patch)),
        };
        for (mode, want) in [
            (Mode::Off, None),
            (Mode::Observe, Some("observe")),
            (Mode::Enforce, Some("enforce")),
        ] {
            let t = Recording::new();
            let sw = Switch::new("STEAM-035", Stage::Beta, mode, Lock::Free);
            record::<IoOpen>(&sw, &i, &t);
            let want: Vec<String> = want
                .map(|m| format!("protect: STEAM-035 {m}: recorded class=io-write-patch (fired 1)"))
                .into_iter()
                .collect();
            assert_eq!(t.lines(), want);
        }
    }

    #[test]
    fn io_open_counts_every_open_as_recorded() {
        use crate::protections::activity::{STEAM_035, render_summary};
        let t = Recording::new();
        let _ = STEAM_035.take();
        for opened in [
            Some((Access::Read, Place::Game)),
            Some((Access::Read, Place::Game)),
            Some((Access::Write, Place::Patch)),
            None,
        ] {
            io_open(&IoOpenInput { opened }, &t);
        }
        let mut line = String::new();
        assert!(render_summary(
            &STEAM_035,
            &STEAM_035.take(),
            5_000,
            false,
            &mut line
        ));
        assert_eq!(
            line,
            "protect: STEAM-035 last 5s: checked 4, passed 0, recorded 4 (io-read-game x2, \
             io-write-patch x1, io-open-unclassified x1)"
        );
        assert_eq!(t.lines().len(), 1, "one line a period, however many opens");
    }

    proptest! {
        #[test]
        fn steam_035_inspect_never_panics(a in 0usize..5, p in 0usize..3) {
            let opened = ACCESS.get(a).map(|(a, _)| (*a, PLACES[p].0));
            let ev = IoOpen::inspect(&IoOpenInput { opened });
            prop_assert_eq!(
                ev.map(|e| e.class == IoOpenClass::Unclassified),
                Some(opened.is_none())
            );
        }
    }
}
