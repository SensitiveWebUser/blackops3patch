// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::net::info::Packager;
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Decision, Evidence, InputClass, Switch, Telemetry, registry};

pub use game_data::netproto::msg_type::{
    HOST_HEARTBEAT as MESSAGE_TYPE_HOST_HEARTBEAT, JOIN_PARTY as MESSAGE_TYPE_JOIN_PARTY,
    LOBBY_STATE as MESSAGE_TYPE_LOBBY_STATE, LOBBY_STATE_GAME as MESSAGE_TYPE_LOBBY_STATE_GAME,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InspectFail {
    BadPacket,
    OversizedMembers,
    ElementWithoutMembers,
    BadMember,
    ElementOverflow,
    BadTrailer,
    Unavailable,
    ShortList,
    OversizedVotes,
    NomineeOverflow,
    ClientVoteCount,
}

pub(super) fn first_element(
    p: &mut (impl Packager + ?Sized),
    has_entries: bool,
) -> Result<bool, InspectFail> {
    let more = p.element(has_entries);
    match (more, has_entries) {
        (true, false) => Err(InspectFail::ElementWithoutMembers),
        (false, true) => Err(InspectFail::ShortList),
        _ => Ok(more),
    }
}

pub(super) fn next_element(
    p: &mut (impl Packager + ?Sized),
    expected: bool,
    short_is_err: bool,
) -> Result<bool, InspectFail> {
    let more = p.element(expected);
    match (more, expected) {
        (true, false) => Err(InspectFail::ElementOverflow),
        (false, true) if short_is_err => Err(InspectFail::ShortList),
        _ => Ok(more),
    }
}

pub fn inspect_with(p: &mut (impl Packager + ?Sized), msg_type: i32) -> Option<InspectFail> {
    match msg_type {
        MESSAGE_TYPE_JOIN_PARTY => super::join_party::package_inspect(p),
        MESSAGE_TYPE_LOBBY_STATE | MESSAGE_TYPE_LOBBY_STATE_GAME => {
            super::lobby_state::package_inspect(p, msg_type)
        }
        MESSAGE_TYPE_HOST_HEARTBEAT => super::heartbeat_nominees::package_inspect(p),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct InspectorUnavailable;

pub const UNAVAILABLE_CODE: u8 = 14;

impl InputClass for InspectorUnavailable {
    fn name(self) -> &'static str {
        "inspector-unavailable"
    }
    fn code(self) -> u8 {
        UNAVAILABLE_CODE
    }
}

pub fn owner(msg_type: i32) -> Option<&'static Switch> {
    match msg_type {
        MESSAGE_TYPE_JOIN_PARTY => Some(&registry::NET_036),
        MESSAGE_TYPE_LOBBY_STATE => Some(&registry::NET_037),
        MESSAGE_TYPE_LOBBY_STATE_GAME => Some(&registry::NET_038),
        MESSAGE_TYPE_HOST_HEARTBEAT => Some(&registry::NET_039),
        _ => None,
    }
}

/// An uninspectable message of an inspected type is refused through its owner's switch, so an
/// unavailable buffer is no way around the inspection.
pub fn uninspected(msg_type: i32, t: &impl Telemetry) -> Decision {
    match owner(msg_type) {
        Some(sw) => crate::protections::uninspectable(
            sw,
            Evidence {
                class: InspectorUnavailable,
                value: None,
            },
            t,
        ),
        None => Decision::Continue,
    }
}

pub fn inspect_input(input: &LobbyMsgInput<'_>, own: i32) -> Option<InspectFail> {
    if input.msg_type != own {
        return None;
    }
    let Ok(mut p) = input.packager.try_borrow_mut() else {
        return Some(InspectFail::Unavailable);
    };
    inspect_with(&mut *p, own)
}

#[cfg(test)]
pub mod scripted {
    use core::ffi::CStr;
    use std::collections::VecDeque;

    use crate::net::info::Packager;

    pub struct ScriptedPackager {
        results: VecDeque<bool>,
        ints: Vec<(usize, i32)>,
        xuids: Vec<(usize, u64)>,
        int_stream: VecDeque<i32>,
        cleared: usize,
        out: Vec<u8>,
        pub array_start_result: bool,
        pub follow_elements: bool,
        pub log: Vec<String>,
    }

    impl ScriptedPackager {
        pub fn new(results: &[bool]) -> Self {
            Self {
                results: results.iter().copied().collect(),
                ints: Vec::new(),
                xuids: Vec::new(),
                int_stream: VecDeque::new(),
                cleared: usize::MAX,
                out: vec![0; game_data::layout::LOBBY_STATE_GAME_SIZE],
                array_start_result: true,
                follow_elements: false,
                log: Vec::new(),
            }
        }
        pub fn with_int(mut self, off: usize, value: i32) -> Self {
            self.ints.push((off, value));
            self
        }
        pub fn with_xuid(mut self, off: usize, value: u64) -> Self {
            self.xuids.push((off, value));
            self
        }
        pub fn with_int_stream(mut self, values: &[i32]) -> Self {
            self.int_stream = values.iter().copied().collect();
            self
        }
        pub fn cleared_for(mut self, msg_type: i32) -> Self {
            self.cleared = crate::net::scratch::struct_for(msg_type).map_or(0, |(_, zero)| zero);
            self
        }
        fn next(&mut self, kind: &str, key: &CStr, off: usize) -> bool {
            self.log
                .push(format!("{kind} {} {off:#x}", key.to_string_lossy()));
            self.results.pop_front().unwrap_or(false)
        }
    }

    impl Packager for ScriptedPackager {
        fn uint(&mut self, k: &CStr, o: usize) -> bool {
            let ok = self.next("uint", k, o);
            if ok
                && let Some(&(_, v)) = self.ints.iter().find(|(at, _)| *at == o)
                && let Some(slot) = self.out.get_mut(o..o + 4)
            {
                slot.copy_from_slice(&v.to_le_bytes());
            }
            ok
        }
        fn int(&mut self, k: &CStr, o: usize) -> bool {
            let ok = self.next("int", k, o);
            if !ok {
                return false;
            }
            let v = match self.ints.iter().find(|(at, _)| *at == o) {
                Some(&(_, v)) => Some(v),
                None => self.int_stream.pop_front(),
            };
            if let Some(v) = v
                && let Some(slot) = self.out.get_mut(o..o + 4)
            {
                slot.copy_from_slice(&v.to_le_bytes());
            }
            true
        }
        fn uchar(&mut self, k: &CStr, o: usize) -> bool {
            self.next("uchar", k, o)
        }
        fn boolean(&mut self, k: &CStr, o: usize) -> bool {
            self.next("bool", k, o)
        }
        fn short(&mut self, k: &CStr, o: usize) -> bool {
            self.next("short", k, o)
        }
        fn u64(&mut self, k: &CStr, o: usize) -> bool {
            self.next("u64", k, o)
        }
        fn float(&mut self, k: &CStr, o: usize) -> bool {
            self.next("float", k, o)
        }
        fn xuid(&mut self, k: &CStr, o: usize) -> bool {
            let ok = self.next("xuid", k, o);
            if ok
                && let Some(&(_, v)) = self.xuids.iter().find(|(at, _)| *at == o)
                && let Some(slot) = self.out.get_mut(o..o + 8)
            {
                slot.copy_from_slice(&v.to_le_bytes());
            }
            ok
        }
        fn string(&mut self, k: &CStr, o: usize, m: i32) -> bool {
            self.next(&format!("string/{m:#x}"), k, o)
        }
        fn glob(&mut self, k: &CStr, o: usize, l: i32) -> bool {
            self.next(&format!("glob/{l:#x}"), k, o)
        }
        fn mutable_client_info(&mut self, o: usize) -> bool {
            self.next("mutable", c"clientinfo", o)
        }
        fn array_start(&mut self, k: &CStr) -> bool {
            self.log.push(format!("array {}", k.to_string_lossy()));
            self.array_start_result
        }
        fn element(&mut self, e: bool) -> bool {
            self.log.push(format!("element {e}"));
            match self.results.pop_front() {
                Some(agree) if self.follow_elements => agree == e,
                Some(r) => r,
                None => false,
            }
        }
        fn byte(&self, o: usize) -> u8 {
            assert!(
                o < self.cleared,
                "read back at {o:#x}, at or past the {:#x} bytes the shell clears",
                self.cleared
            );
            self.out.get(o).copied().unwrap_or(0)
        }
        fn overflowed(&self) -> u8 {
            0
        }
    }

    use crate::protections::net::{heartbeat_nominees, join_party, lobby_state};
    use game_data::layout::{host_heartbeat as hb, join_party as jp, lobby_state as ls};

    pub fn hostile_join_party() -> ScriptedPackager {
        ScriptedPackager::new(&[true; join_party::HEADER_CALLS])
            .with_int(jp::MEMBER_COUNT, jp::MAX_MEMBERS + 1)
    }

    pub fn empty_join_party() -> ScriptedPackager {
        let mut r = vec![true; join_party::HEADER_CALLS];
        r.extend([false, true]);
        ScriptedPackager::new(&r).with_int(jp::MEMBER_COUNT, 0)
    }

    pub fn hostile_lobby_state() -> ScriptedPackager {
        ScriptedPackager::new(&[true; lobby_state::HEADER_CALLS])
            .with_int(ls::CLIENT_COUNT, ls::MAX_CLIENTS + 1)
    }

    pub fn hostile_heartbeat() -> ScriptedPackager {
        ScriptedPackager::new(&[true; heartbeat_nominees::HEADER_CALLS + 2 * hb::MAX_NOMINEES + 1])
    }
}

#[cfg(test)]
mod tests {
    use super::scripted::ScriptedPackager;
    use super::*;
    use core::cell::RefCell;
    use proptest::prelude::*;

    const INSPECTED: [i32; 4] = [
        MESSAGE_TYPE_JOIN_PARTY,
        MESSAGE_TYPE_LOBBY_STATE,
        MESSAGE_TYPE_LOBBY_STATE_GAME,
        MESSAGE_TYPE_HOST_HEARTBEAT,
    ];

    #[test]
    fn an_inspector_ignores_every_other_type() {
        for own in INSPECTED {
            for ty in [0, 1, 2, 3, 7, 0xF, 0x10, 0x11, 0x110, -1] {
                if ty == own {
                    continue;
                }
                let p = RefCell::new(ScriptedPackager::new(&[false; 4]));
                let input = LobbyMsgInput {
                    msg_type: ty,
                    packager: &p,
                };
                assert_eq!(inspect_input(&input, own), None, "{own}/{ty}");
                assert!(
                    p.borrow().log.is_empty(),
                    "{own}/{ty}: the packager was called"
                );
            }
        }
    }

    #[test]
    fn a_type_without_an_inspector_is_not_walked() {
        for ty in [0, 1, 4, 8, 0xF, 0x11, 0x110, 0x107, -1] {
            let mut p = ScriptedPackager::new(&[false; 4]);
            assert_eq!(inspect_with(&mut p, ty), None, "{ty}");
            assert!(p.log.is_empty(), "{ty}: the packager was called");
        }
    }

    #[test]
    fn a_borrowed_packager_is_refused_as_uninspected() {
        let p = RefCell::new(ScriptedPackager::new(&[]));
        let _held = p.borrow_mut();
        for ty in INSPECTED {
            let input = LobbyMsgInput {
                msg_type: ty,
                packager: &p,
            };
            assert_eq!(inspect_input(&input, ty), Some(InspectFail::Unavailable));
            assert_eq!(
                crate::protections::sites::prep_read_msg(&input, &crate::protections::CountOnly),
                Decision::Block,
                "{ty}"
            );
        }
        let input = LobbyMsgInput {
            msg_type: 0x11,
            packager: &p,
        };
        assert_eq!(inspect_input(&input, MESSAGE_TYPE_JOIN_PARTY), None);
        assert_eq!(
            super::super::join_party::JoinPartyClass::from(InspectFail::Unavailable).name(),
            "inspector-unavailable"
        );
        assert_eq!(
            super::super::lobby_state::LobbyStateClass::from(InspectFail::Unavailable).name(),
            "inspector-unavailable"
        );
    }

    #[test]
    fn an_uninspected_message_is_refused_by_its_owner() {
        let t = &crate::protections::CountOnly;
        let ids = ["NET-036", "NET-037", "NET-038", "NET-039"];
        for (ty, id) in INSPECTED.into_iter().zip(ids) {
            assert_eq!(owner(ty).map(Switch::id), Some(id), "{ty}");
            assert_eq!(uninspected(ty, t), Decision::Block, "{ty}");
        }
        for ty in [0, 1, 4, 0x11, 0x107, -1] {
            assert!(owner(ty).is_none(), "{ty}");
            assert_eq!(uninspected(ty, t), Decision::Continue, "{ty}");
        }
        assert_eq!(InspectorUnavailable.name(), "inspector-unavailable");
    }

    #[test]
    fn lobby_state_types_are_dispatched() {
        for ty in [MESSAGE_TYPE_LOBBY_STATE, MESSAGE_TYPE_LOBBY_STATE_GAME] {
            let mut p = ScriptedPackager::new(&[false]);
            assert_eq!(
                inspect_with(&mut p, ty),
                Some(InspectFail::BadPacket),
                "{ty}"
            );
            assert_eq!(p.log.first().map(String::as_str), Some("int statenum 0x0"));
        }
    }

    #[test]
    fn host_heartbeat_type_is_dispatched() {
        let mut p = ScriptedPackager::new(&[true; 3]);
        assert_eq!(inspect_with(&mut p, MESSAGE_TYPE_HOST_HEARTBEAT), None);
        assert_eq!(
            p.log.first().map(String::as_str),
            Some("int heartbeatnum 0x0")
        );
    }

    #[test]
    #[should_panic(expected = "at or past the 0x72dc bytes the shell clears")]
    fn a_read_back_past_the_cleared_extent_fails() {
        use crate::net::info::Packager;
        let p = ScriptedPackager::new(&[]).cleared_for(MESSAGE_TYPE_LOBBY_STATE_GAME);
        let _ = p.i32_at(game_data::layout::LOBBY_STATE_GAME_BLOB - 3);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]
        #[test]
        fn read_backs_stay_inside_the_cleared_struct(
            ty in prop::sample::select(INSPECTED.to_vec()),
            results in prop::collection::vec(
                prop_oneof![999 => Just(true), 1 => Just(false)],
                0..2000,
            ),
            ints in prop::collection::vec(
                prop_oneof![16 => 0..4i32, 1 => Just(-1), 1 => 214..218i32, 1 => any::<i32>()],
                0..256,
            ),
        ) {
            let mut p = ScriptedPackager::new(&results)
                .with_int_stream(&ints)
                .cleared_for(ty);
            p.follow_elements = true;
            let _ = inspect_with(&mut p, ty);
        }
    }
}
