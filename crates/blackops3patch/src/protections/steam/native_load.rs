// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::mods_answers::Answer;

use crate::protections::sites::NativeLoadInput;
use crate::protections::{
    Decision, Evidence, Mode, Protection, Switch, Telemetry, registry, uninspectable,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Pass,
    Refuse,
    Ask,
}

pub fn decide(answer: Option<Answer>, mode: Mode) -> Action {
    match (mode, answer) {
        (Mode::Off | Mode::Observe, _) | (Mode::Enforce, Some(Answer::Allow)) => Action::Pass,
        (Mode::Enforce, Some(Answer::Deny)) => Action::Refuse,
        (Mode::Enforce, None) => Action::Ask,
    }
}

input_class! {
    pub enum NativeLoadClass {
        Unapproved => "native-load-unapproved",
        Denied => "native-load-denied",
        Unidentified => "native-load-unidentified",
    }
}

/// Refuses a `require` candidate unasked: a Yes could not load it, so a box would only stall.
pub fn unidentified(sw: &Switch, t: &impl Telemetry) -> Decision {
    uninspectable(
        sw,
        Evidence {
            class: NativeLoadClass::Unidentified,
            value: None,
        },
        t,
    )
}

pub struct NativeLoad;

impl Protection for NativeLoad {
    const ID: &'static str = "STEAM-027";
    type Input<'a> = NativeLoadInput;
    type Class = NativeLoadClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_027
    }

    // STEAM-027: Mods and maps loading a DLL without asking.
    fn inspect(i: &NativeLoadInput) -> Option<Evidence<NativeLoadClass>> {
        let class = match i.answer {
            Some(Answer::Allow) => return None,
            Some(Answer::Deny) => NativeLoadClass::Denied,
            None => NativeLoadClass::Unapproved,
        };
        Some(Evidence { class, value: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::{Decision, InputClass, Lock, Stage, check};

    const ANSWERS: [Option<Answer>; 3] = [None, Some(Answer::Allow), Some(Answer::Deny)];

    #[test]
    fn decide_table() {
        let table = [
            (Mode::Off, None, Action::Pass),
            (Mode::Off, Some(Answer::Allow), Action::Pass),
            (Mode::Off, Some(Answer::Deny), Action::Pass),
            (Mode::Observe, None, Action::Pass),
            (Mode::Observe, Some(Answer::Allow), Action::Pass),
            (Mode::Observe, Some(Answer::Deny), Action::Pass),
            (Mode::Enforce, None, Action::Ask),
            (Mode::Enforce, Some(Answer::Allow), Action::Pass),
            (Mode::Enforce, Some(Answer::Deny), Action::Refuse),
        ];
        for (mode, answer, want) in table {
            assert_eq!(decide(answer, mode), want, "{mode:?} {answer:?}");
        }
    }

    #[test]
    fn the_gate_blocks_exactly_what_enforce_refuses() {
        let t = crate::protections::CountOnly;
        for mode in [Mode::Off, Mode::Observe, Mode::Enforce] {
            let sw = Switch::new("STEAM-027", Stage::Beta, mode, Lock::Free);
            for answer in ANSWERS {
                let d = check::<NativeLoad>(&sw, &NativeLoadInput { answer }, &t);
                let blocked = mode == Mode::Enforce && answer != Some(Answer::Allow);
                assert_eq!(d == Decision::Block, blocked, "{mode:?} {answer:?}");
            }
        }
    }

    #[test]
    fn inspect_flags_unanswered_and_denied_only() {
        let class = |answer| NativeLoad::inspect(&NativeLoadInput { answer }).map(|e| e.class);
        assert_eq!(class(None), Some(NativeLoadClass::Unapproved));
        assert_eq!(class(Some(Answer::Deny)), Some(NativeLoadClass::Denied));
        assert_eq!(class(Some(Answer::Allow)), None);
    }

    #[test]
    fn class_names_are_fixed() {
        assert_eq!(NativeLoadClass::Unapproved.name(), "native-load-unapproved");
        assert_eq!(NativeLoadClass::Denied.name(), "native-load-denied");
        assert_eq!(
            NativeLoadClass::Unidentified.name(),
            "native-load-unidentified"
        );
    }

    #[test]
    fn steam_027_switch_matches_id() {
        assert_eq!(NativeLoad::switch().id(), NativeLoad::ID);
    }

    #[test]
    fn an_unidentified_candidate_is_refused_and_logged_with_its_class() {
        let t = crate::protections::recording::Recording::new();
        t.now.set(1);
        let sw = Switch::new("STEAM-027", Stage::Beta, Mode::Enforce, Lock::Free);
        assert_eq!(unidentified(&sw, &t), Decision::Block);
        t.now.set(2);
        assert_eq!(unidentified(&sw, &t), Decision::Block);
        assert_eq!(
            t.lines(),
            ["protect: STEAM-027 enforce: blocked class=native-load-unidentified (fired 1)"],
            "one line per period"
        );
    }

    #[test]
    fn observe_logs_would_block_with_the_class_only() {
        let t = crate::protections::recording::Recording::new();
        t.now.set(1);
        let sw = Switch::new("STEAM-027", Stage::Beta, Mode::Observe, Lock::Free);
        let d = check::<NativeLoad>(&sw, &NativeLoadInput { answer: None }, &t);
        assert_eq!(d, Decision::Continue);
        assert_eq!(
            t.lines(),
            ["protect: STEAM-027 observe: would block class=native-load-unapproved (fired 1)"]
        );
    }
}
