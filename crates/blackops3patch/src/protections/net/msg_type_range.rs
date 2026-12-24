// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::net::print::MESSAGE_TYPE_DEMO_STATE;
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub fn msg_type_is_known(msg_type: i32) -> bool {
    (0..=MESSAGE_TYPE_DEMO_STATE).contains(&msg_type)
}

input_class! {
    pub enum MsgTypeRangeClass {
        UnknownType => "unknown-lobby-msg-type",
    }
}

pub struct MsgTypeRange;

impl Protection for MsgTypeRange {
    const ID: &'static str = "NET-040";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = MsgTypeRangeClass;

    fn switch() -> &'static Switch {
        &registry::NET_040
    }

    // NET-040: Lobby message types the game has no handler for.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<MsgTypeRangeClass>> {
        (!msg_type_is_known(input.msg_type)).then_some(Evidence {
            class: MsgTypeRangeClass::UnknownType,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::ScriptedPackager;
    use super::*;
    use crate::net::print::msg_type_name_is_invalid;
    use crate::protections::InputClass;
    use core::cell::RefCell;
    use proptest::prelude::*;

    const DISPATCHED: &[i32] = &[
        0x10, 0x15, 0x13, 0x11, 0x16, 0x18, 0xB, 0xC, 0xD, 0xE, 0xF, 0x1E, 0x2, 0x3, 0x7, 0x8, 0x9,
        0xA, 0x12, 0x14, 0x1A, 0x1C, 0x1D, 0xE, 0x17, 0x19, 0x1B, 0x1E, 0x20, 0x0, 0x1,
    ];

    fn run(msg_type: i32) -> (Option<MsgTypeRangeClass>, bool) {
        let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
        let got = MsgTypeRange::inspect(&LobbyMsgInput {
            msg_type,
            packager: &cell,
        })
        .map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        let untouched = cell.borrow().log.is_empty();
        (got, untouched)
    }

    #[test]
    fn known_types_pass() {
        for t in (0..=MESSAGE_TYPE_DEMO_STATE).chain(DISPATCHED.iter().copied()) {
            assert_eq!(run(t), (None, true), "{t:#x}");
        }
    }

    #[test]
    fn types_outside_the_table_are_flagged() {
        let mods = 0x21..=0x25;
        let negative = [-1, -2, -0x100, i32::MIN];
        let past = [0x26, 0x27, 0x7F, 0x80, 0xFF, 0x100, 0x107, i32::MAX];
        for t in mods.chain(negative).chain(past) {
            assert_eq!(
                run(t),
                (Some(MsgTypeRangeClass::UnknownType), true),
                "{t:#x}"
            );
        }
    }

    #[test]
    fn bound_matches_net_010_and_the_handler_tables() {
        assert_eq!(
            DISPATCHED.iter().copied().max(),
            Some(MESSAGE_TYPE_DEMO_STATE)
        );
        assert!(DISPATCHED.iter().all(|&t| t >= 0));
        assert!(!msg_type_name_is_invalid(MESSAGE_TYPE_DEMO_STATE));
        assert!(msg_type_name_is_invalid(MESSAGE_TYPE_DEMO_STATE + 1));
        assert!(msg_type_is_known(MESSAGE_TYPE_DEMO_STATE));
    }

    #[test]
    fn every_inspected_type_is_in_range() {
        let inspected: Vec<i32> = (-0x200..0x200)
            .filter(|&t| crate::net::scratch::struct_for(t).is_some())
            .collect();
        assert_eq!(inspected.len(), 4);
        assert!(
            inspected.iter().all(|&t| msg_type_is_known(t)),
            "{inspected:?}"
        );
    }

    #[test]
    fn class_name_is_unknown_lobby_msg_type() {
        assert_eq!(
            MsgTypeRangeClass::UnknownType.name(),
            "unknown-lobby-msg-type"
        );
    }

    #[test]
    fn net_040_switch_matches_id() {
        assert_eq!(MsgTypeRange::switch().id(), MsgTypeRange::ID);
    }

    proptest! {
        #[test]
        fn net_040_inspect_never_panics(msg_type in any::<i32>()) {
            let (got, untouched) = run(msg_type);
            prop_assert!(untouched);
            let known = (0..=MESSAGE_TYPE_DEMO_STATE).contains(&msg_type);
            prop_assert_eq!(got.is_none(), known);
        }
    }
}
