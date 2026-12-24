// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::PackageFieldInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::netproto::lobby_type::SESSION_MAX as LOBBY_TYPE_MAX;

input_class! {
    pub enum NullSessionLobbyTypeClass {
        NullSessionLobbyType => "null-session-lobby-type",
    }
}

fn key_is(key: &core::ffi::CStr, name: &[u8]) -> bool {
    key.to_bytes().eq_ignore_ascii_case(name)
}

/// A negative `lobbytype` is already refused by the package range filter; `targetlobby` has no
/// other filter, so both sides of 0..=1 are refused.
fn null_session(key: &core::ffi::CStr, value: i64) -> bool {
    if key_is(key, b"lobbytype") {
        value > LOBBY_TYPE_MAX
    } else if key_is(key, b"targetlobby") {
        !(0..=LOBBY_TYPE_MAX).contains(&value)
    } else {
        false
    }
}

pub struct NullSessionLobbyType;

impl Protection for NullSessionLobbyType {
    const ID: &'static str = "NET-043";
    type Input<'a> = PackageFieldInput<'a>;
    type Class = NullSessionLobbyTypeClass;

    fn switch() -> &'static Switch {
        &registry::NET_043
    }

    // NET-043: Lobby types that belong to no session.
    fn inspect(input: &PackageFieldInput<'_>) -> Option<Evidence<NullSessionLobbyTypeClass>> {
        (input.reading && null_session(input.key, input.value)).then_some(Evidence {
            class: NullSessionLobbyTypeClass::NullSessionLobbyType,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;
    use std::ffi::CString;

    fn field(key: &'static core::ffi::CStr, value: i64, reading: bool) -> bool {
        NullSessionLobbyType::inspect(&PackageFieldInput {
            key,
            value,
            reading,
        })
        .is_some_and(|e| e.class == NullSessionLobbyTypeClass::NullSessionLobbyType)
    }

    #[test]
    fn read_flags_lobbytype_above_one() {
        assert!(!field(c"lobbytype", 0, true));
        assert!(!field(c"lobbytype", 1, true));
        assert!(field(c"lobbytype", 2, true));
        assert!(field(c"lobbytype", 3, true));
        assert!(!field(c"lobbytype", -1, true));
    }

    #[test]
    fn only_the_exact_lobbytype_key() {
        assert!(field(c"LobbyType", 2, true), "case-insensitive");
        assert!(!field(c"srclobbytype", 2, true));
        assert!(!field(c"destlobbytype", 2, true));
        assert!(!field(c"lobbytypes", 2, true));
        assert!(!field(c"heartbeatnum", 2, true));
        assert!(!field(c"", 2, true));
    }

    #[test]
    fn read_flags_targetlobby_outside_zero_one() {
        assert!(!field(c"targetlobby", 0, true));
        assert!(!field(c"targetlobby", 1, true));
        assert!(field(c"targetlobby", 2, true));
        assert!(field(c"TargetLobby", 3, true), "case-insensitive");
        assert!(field(c"targetlobby", -1, true));
        assert!(field(c"targetlobby", i64::from(u32::MAX), true));
        assert!(!field(c"targetlobby", 2, false), "a write is never gated");
    }

    #[test]
    fn targetlobby_leaves_other_keys_as_they_were() {
        assert!(!field(c"lobbytype", -1, true));
        assert!(!field(c"lobbytype", 1, true));
        assert!(field(c"lobbytype", 2, true));
        for k in [c"targetlobbys", c"target", c"srclobbytype", c"membercount"] {
            assert!(!field(k, -1, true));
            assert!(!field(k, 2, true));
        }
    }

    #[test]
    fn write_path_never_flagged() {
        assert!(!field(c"lobbytype", 2, false));
        assert!(!field(c"lobbytype", i64::from(i32::MAX), false));
    }

    #[test]
    fn class_name_is_null_session_lobby_type() {
        assert_eq!(
            NullSessionLobbyTypeClass::NullSessionLobbyType.name(),
            "null-session-lobby-type"
        );
    }

    #[test]
    fn net_043_switch_matches_id() {
        assert_eq!(
            NullSessionLobbyType::switch().id(),
            NullSessionLobbyType::ID
        );
    }

    proptest! {
        #[test]
        fn net_043_inspect_never_panics(
            value in any::<i64>(),
            reading in any::<bool>(),
            bytes in prop::collection::vec(any::<u8>(), 0..64),
        ) {
            let text = CString::new(bytes.into_iter().filter(|b| *b != 0).collect::<Vec<u8>>())
                .unwrap_or_default();
            let flagged = NullSessionLobbyType::inspect(&PackageFieldInput {
                key: &text,
                value,
                reading,
            })
            .is_some();
            let lobby_key = [&b"lobbytype"[..], b"targetlobby"]
                .iter()
                .any(|k| text.to_bytes().eq_ignore_ascii_case(k));
            if !reading || !lobby_key || (0..=LOBBY_TYPE_MAX).contains(&value) {
                prop_assert!(!flagged);
            }
        }
    }
}
