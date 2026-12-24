// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::netproto::msg_type::UNINSPECTED as UNVALIDATED_TYPES;

input_class! {
    pub enum UnvalidatedLobbyTypesClass {
        UnvalidatedType => "unvalidated-lobby-msg-type",
    }
}

pub struct UnvalidatedLobbyTypes;

impl Protection for UnvalidatedLobbyTypes {
    const ID: &'static str = "NET-042";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = UnvalidatedLobbyTypesClass;

    fn switch() -> &'static Switch {
        &registry::NET_042
    }

    // NET-042: Rare lobby message types: stats upload, server-list info, voice.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<UnvalidatedLobbyTypesClass>> {
        let t = input.msg_type;
        UNVALIDATED_TYPES.contains(&t).then(|| Evidence {
            class: UnvalidatedLobbyTypesClass::UnvalidatedType,
            value: u32::try_from(t).ok(),
        })
    }

    fn value_name(v: u32) -> Option<&'static str> {
        use game_data::netproto::msg_type::{MODIFIED_STATS, SERVERLIST_INFO, VOICE_PACKET};
        Some(match i32::try_from(v).ok()? {
            MODIFIED_STATS => "MODIFIED_STATS",
            SERVERLIST_INFO => "SERVERLIST_INFO",
            VOICE_PACKET => "VOICE_PACKET",
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::ScriptedPackager;
    use super::*;
    use crate::protections::InputClass;
    use core::cell::RefCell;
    use proptest::prelude::*;

    fn run(msg_type: i32) -> (Option<UnvalidatedLobbyTypesClass>, bool) {
        let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
        let got = UnvalidatedLobbyTypes::inspect(&LobbyMsgInput {
            msg_type,
            packager: &cell,
        })
        .map(|e| {
            assert_eq!(e.value, u32::try_from(msg_type).ok());
            e.class
        });
        let untouched = cell.borrow().log.is_empty();
        (got, untouched)
    }

    #[test]
    fn each_unvalidated_type_flagged() {
        for t in [0x0F, 0x16, 0x1E] {
            assert_eq!(
                run(t),
                (Some(UnvalidatedLobbyTypesClass::UnvalidatedType), true),
                "{t:#x}"
            );
        }
    }

    #[test]
    fn peer_connectivity_types_are_not_flagged() {
        for t in [0x17, 0x18] {
            assert_eq!(run(t), (None, true), "{t:#x}");
        }
    }

    #[test]
    fn other_types_pass() {
        for t in (-2..=0x30).filter(|t| !UNVALIDATED_TYPES.contains(t)) {
            assert_eq!(run(t), (None, true), "{t:#x}");
        }
        for t in [0x100, i32::MAX, i32::MIN] {
            assert_eq!(run(t), (None, true), "{t:#x}");
        }
    }

    #[test]
    fn class_name_is_unvalidated_lobby_msg_type() {
        assert_eq!(
            UnvalidatedLobbyTypesClass::UnvalidatedType.name(),
            "unvalidated-lobby-msg-type"
        );
    }

    #[test]
    fn net_042_switch_matches_id() {
        assert_eq!(
            UnvalidatedLobbyTypes::switch().id(),
            UnvalidatedLobbyTypes::ID
        );
    }

    #[test]
    fn enforce_blocks_a_flagged_type() {
        use crate::protections::sites::prep_read_msg;
        use crate::protections::{CountOnly, Decision, Lock, Mode, Stage, Switch, check};
        let sw = Switch::new("NET-042", Stage::Beta, Mode::Enforce, Lock::Free);
        let gate = |ty: i32| {
            let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
            check::<UnvalidatedLobbyTypes>(
                &sw,
                &LobbyMsgInput {
                    msg_type: ty,
                    packager: &cell,
                },
                &CountOnly,
            )
        };
        assert_eq!(gate(0x1E), Decision::Block);
        assert_eq!(gate(0x10), Decision::Continue);
        let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
        assert_eq!(
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type: 0x1E,
                    packager: &cell,
                },
                &CountOnly,
            ),
            Decision::Continue,
        );
    }

    #[test]
    fn fire_line_names_the_type() {
        use crate::protections::recording::Recording;
        use crate::protections::{Lock, Mode, Stage, Switch, check};
        let sw = Switch::new("NET-042", Stage::Beta, Mode::Observe, Lock::Free);
        let t = Recording::new();
        let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
        let _ = check::<UnvalidatedLobbyTypes>(
            &sw,
            &LobbyMsgInput {
                msg_type: 0x16,
                packager: &cell,
            },
            &t,
        );
        let lines = t.lines();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("class=unvalidated-lobby-msg-type value=22 type=SERVERLIST_INFO"),
            "{}",
            lines[0]
        );
    }

    #[test]
    fn every_unvalidated_type_has_a_name() {
        for t in UNVALIDATED_TYPES {
            assert!(
                UnvalidatedLobbyTypes::value_name(t as u32).is_some(),
                "{t:#x}"
            );
        }
        assert_eq!(UnvalidatedLobbyTypes::value_name(0x10), None);
    }

    proptest! {
        #[test]
        fn net_042_inspect_never_panics(msg_type in any::<i32>()) {
            let cell = RefCell::new(ScriptedPackager::new(&[true; 8]));
            let _ = UnvalidatedLobbyTypes::inspect(&LobbyMsgInput { msg_type, packager: &cell });
        }
    }
}
