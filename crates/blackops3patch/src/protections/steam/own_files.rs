// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Decision, Evidence, Protection, Switch, Telemetry, gate, registry};

input_class! {
    pub enum OwnFilesClass {
        Write => "own-file-write",
        ConfRead => "own-conf-read",
        Unresolved => "own-file-unresolved",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OwnFilesInput {
    pub refused: Option<OwnFilesClass>,
}

#[inline]
pub fn own_files(i: &OwnFilesInput, t: &impl Telemetry) -> Decision {
    gate::<OwnFiles>(i, t)
}

pub struct OwnFiles;

impl Protection for OwnFiles {
    const ID: &'static str = "STEAM-038";
    type Input<'a> = OwnFilesInput;
    type Class = OwnFilesClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_038
    }

    // STEAM-038: Scripts changing the patch's files or reading its settings.
    fn inspect(i: &OwnFilesInput) -> Option<Evidence<OwnFilesClass>> {
        i.refused.map(Evidence::of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::activity::ClassTable;
    use crate::protections::recording::Recording;
    use crate::protections::{InputClass, Lock, Mode, Stage, check};

    #[test]
    fn a_judged_open_is_refused_and_any_other_runs() {
        for class in OwnFilesClass::VARIANTS {
            let t = Recording::new();
            let sw = Switch::new("STEAM-038", Stage::Stable, Mode::Enforce, Lock::Enforce);
            let i = OwnFilesInput {
                refused: Some(*class),
            };
            assert_eq!(check::<OwnFiles>(&sw, &i, &t), Decision::Block);
            assert_eq!(
                t.lines(),
                [format!(
                    "protect: STEAM-038 enforce: blocked class={} (fired 1)",
                    class.name()
                )]
            );
        }
        let t = Recording::new();
        let i = OwnFilesInput { refused: None };
        assert_eq!(own_files(&i, &t), Decision::Continue);
        assert!(t.lines().is_empty());
    }
}
