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
    use proptest::prelude::*;

    fn run(msg_type: i32) -> (Option<UnvalidatedLobbyTypesClass>, bool) {
        let p = ScriptedPackager::new(&[true; 8]);
        let (got, log) = p.asked(msg_type, UnvalidatedLobbyTypes::inspect);
        let got = got.map(|e| {
            assert_eq!(e.value, u32::try_from(msg_type).ok());
            e.class
        });
        (got, log.is_empty())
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
    fn fire_line_names_the_type() {
        use crate::protections::recording::{Recording, switch};
        use crate::protections::{Mode, check};
        let sw = switch("NET-042", Mode::Observe);
        let t = Recording::new();
        let p = ScriptedPackager::new(&[true; 8]);
        let _ = p.asked(0x16, |i| check::<UnvalidatedLobbyTypes>(&sw, i, &t));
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
        fn net_042_flags_iff_the_type_is_unvalidated(
            msg_type in prop_oneof![-2..0x30, any::<i32>()],
        ) {
            let want = matches!(msg_type, 0x0F | 0x16 | 0x1E)
                .then_some(UnvalidatedLobbyTypesClass::UnvalidatedType);
            prop_assert_eq!(run(msg_type), (want, true));
        }
    }
}
