// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::join_party as jp;

use super::lobby_inspect::{
    self, InspectFail, MESSAGE_TYPE_JOIN_PARTY, first_element, next_element,
};
use crate::net::info::{Packager, walk};
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, InputClass, Protection, Switch, registry};

#[cfg(test)]
pub(super) const HEADER_CALLS: usize = 20;

fn members(p: &mut (impl Packager + ?Sized), count: i32) -> Result<(), InspectFail> {
    let mut more = first_element(p, count > 0)?;
    let mut slot = 0usize;
    while more {
        if !walk(
            p,
            jp::MEMBERS.wrapping_add(slot.wrapping_mul(jp::MEMBER_STRIDE)),
            jp::MEMBER,
        ) {
            return Err(InspectFail::BadMember);
        }
        slot = slot.wrapping_add(1);
        more = next_element(p, i32::try_from(slot).is_ok_and(|s| s < count), true)?;
    }
    Ok(())
}

pub fn package_inspect(p: &mut (impl Packager + ?Sized)) -> Option<InspectFail> {
    let header = walk(p, 0, jp::HEADER);
    let _ = p.array_start(c"members");
    if !header {
        return Some(InspectFail::BadPacket);
    }
    let count = p.i32_at(jp::MEMBER_COUNT);
    if count > jp::MAX_MEMBERS {
        return Some(InspectFail::OversizedMembers);
    }
    if let Err(f) = members(p, count) {
        return Some(f);
    }
    if !walk(p, 0, jp::TRAILER) {
        return Some(InspectFail::BadTrailer);
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum JoinPartyClass {
    OversizedMembers,
    ElementWithoutMembers,
    ElementOverflow,
    ShortList,
    Malformed,
    Unavailable = lobby_inspect::UNAVAILABLE_CODE,
}

impl InputClass for JoinPartyClass {
    fn name(self) -> &'static str {
        match self {
            JoinPartyClass::OversizedMembers => "join-party-oversized-members",
            JoinPartyClass::ElementWithoutMembers => "join-party-element-without-members",
            JoinPartyClass::ElementOverflow => "join-party-element-overflow",
            JoinPartyClass::ShortList => "join-party-short-list",
            JoinPartyClass::Malformed => "join-party-malformed",
            JoinPartyClass::Unavailable => lobby_inspect::InspectorUnavailable.name(),
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

impl crate::protections::activity::ClassTable for JoinPartyClass {
    const VARIANTS: &'static [Self] = &[
        JoinPartyClass::OversizedMembers,
        JoinPartyClass::ElementWithoutMembers,
        JoinPartyClass::ElementOverflow,
        JoinPartyClass::ShortList,
        JoinPartyClass::Malformed,
        JoinPartyClass::Unavailable,
    ];
}

impl From<InspectFail> for JoinPartyClass {
    fn from(f: InspectFail) -> Self {
        match f {
            InspectFail::OversizedMembers => JoinPartyClass::OversizedMembers,
            InspectFail::ElementWithoutMembers => JoinPartyClass::ElementWithoutMembers,
            InspectFail::ElementOverflow => JoinPartyClass::ElementOverflow,
            InspectFail::ShortList => JoinPartyClass::ShortList,
            InspectFail::BadPacket
            | InspectFail::BadMember
            | InspectFail::BadTrailer
            | InspectFail::OversizedVotes
            | InspectFail::NomineeOverflow
            | InspectFail::ClientVoteCount => JoinPartyClass::Malformed,
            InspectFail::Unavailable => JoinPartyClass::Unavailable,
        }
    }
}

pub struct JoinParty;

impl Protection for JoinParty {
    const ID: &'static str = "NET-036";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = JoinPartyClass;

    fn switch() -> &'static Switch {
        &registry::NET_036
    }

    // NET-036: Join-party messages that overfill the member list.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<JoinPartyClass>> {
        lobby_inspect::inspect_input(input, MESSAGE_TYPE_JOIN_PARTY).map(|f| Evidence {
            class: f.into(),
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::ScriptedPackager;
    use super::*;
    use core::cell::RefCell;
    use game_data::layout::join_party::MEMBER_COUNT;
    use proptest::prelude::*;

    const MEMBER_FIELDS: usize = 6;

    fn msg(count: i32, elements: usize) -> ScriptedPackager {
        let mut r = vec![true; HEADER_CALLS];
        r.push(elements > 0);
        for k in 0..elements {
            r.extend([true; MEMBER_FIELDS]);
            r.push(k + 1 < elements);
        }
        r.push(true);
        ScriptedPackager::new(&r).with_int(MEMBER_COUNT, count)
    }

    fn run(p: ScriptedPackager) -> (Option<JoinPartyClass>, Vec<String>) {
        let cell = RefCell::new(p);
        let got = JoinParty::inspect(&LobbyMsgInput {
            msg_type: MESSAGE_TYPE_JOIN_PARTY,
            packager: &cell,
        })
        .map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        (got, cell.into_inner().log)
    }

    #[test]
    fn join_party_accepts_max_legal_18_members() {
        let (got, log) = run(msg(18, 18));
        assert_eq!(got, None);
        assert_eq!(
            log.last().map(String::as_str),
            Some("int splitscreen 0x260")
        );
        assert_eq!(
            log.iter().filter(|l| l.starts_with("xuid xuid")).count(),
            18
        );
        for (count, elements) in [(0, 0), (1, 1), (2, 2), (-5, 0)] {
            assert_eq!(run(msg(count, elements)).0, None, "{count}/{elements}");
        }
    }

    #[test]
    fn join_party_19_members_flagged() {
        let (got, log) = run(msg(19, 19));
        assert_eq!(got, Some(JoinPartyClass::OversizedMembers));
        assert!(!log.iter().any(|l| l.starts_with("element")));
        assert_eq!(
            run(msg(i32::MAX, 0)).0,
            Some(JoinPartyClass::OversizedMembers)
        );
    }

    #[test]
    fn element_with_zero_members_flagged() {
        assert_eq!(
            run(msg(0, 1)).0,
            Some(JoinPartyClass::ElementWithoutMembers)
        );
        assert_eq!(
            run(msg(-1, 1)).0,
            Some(JoinPartyClass::ElementWithoutMembers)
        );
    }

    #[test]
    fn extra_element_flagged() {
        assert_eq!(run(msg(2, 3)).0, Some(JoinPartyClass::ElementOverflow));
        assert_eq!(run(msg(18, 19)).0, Some(JoinPartyClass::ElementOverflow));
    }

    #[test]
    fn fewer_elements_than_the_count_flagged() {
        let (got, log) = run(msg(3, 1));
        assert_eq!(got, Some(JoinPartyClass::ShortList));
        assert!(!log.iter().any(|l| l == "int splitscreen 0x260"));
        assert_eq!(run(msg(18, 17)).0, Some(JoinPartyClass::ShortList));
    }

    #[test]
    fn positive_count_without_elements_flagged() {
        assert_eq!(run(msg(5, 0)).0, Some(JoinPartyClass::ShortList));
        assert_eq!(run(msg(1, 0)).0, Some(JoinPartyClass::ShortList));
    }

    #[test]
    fn array_start_result_is_ignored_as_the_reader_does() {
        let mut p = msg(2, 2);
        p.array_start_result = false;
        assert_eq!(run(p).0, None);
    }

    #[test]
    fn a_failed_field_is_malformed() {
        for at in 0..HEADER_CALLS {
            let mut r = vec![true; HEADER_CALLS + 2];
            r[at] = false;
            let p = ScriptedPackager::new(&r).with_int(MEMBER_COUNT, 0);
            let (got, log) = run(p);
            assert_eq!(got, Some(JoinPartyClass::Malformed), "header call {at}");
            assert_eq!(log.len(), at + 2, "header call {at}: {log:?}");
            assert_eq!(
                log.get(at).map(String::as_str),
                EXE_READER_ORDER.get(at).copied(),
                "header call {at}"
            );
        }
        for field in 0..MEMBER_FIELDS {
            let mut r = vec![true; HEADER_CALLS + 1 + MEMBER_FIELDS];
            r[HEADER_CALLS + 1 + field] = false;
            let p = ScriptedPackager::new(&r).with_int(MEMBER_COUNT, 1);
            let (got, log) = run(p);
            assert_eq!(got, Some(JoinPartyClass::Malformed), "member field {field}");
            let at = HEADER_CALLS + 2 + field;
            assert_eq!(log.len(), at + 1, "member field {field}: {log:?}");
            assert_eq!(
                log.get(at).map(String::as_str),
                EXE_READER_ORDER.get(at).copied(),
                "member field {field}"
            );
        }
        let mut r = vec![true; HEADER_CALLS];
        r.extend([false, false]);
        let p = ScriptedPackager::new(&r).with_int(MEMBER_COUNT, 0);
        assert_eq!(run(p).0, Some(JoinPartyClass::Malformed));
    }

    const EXE_READER_ORDER: &[&str] = &[
        "int targetlobby 0x0",
        "int sourcelobby 0x4",
        "int jointype 0x8",
        "xuid probedxuid 0x10",
        "int playlistid 0x264",
        "int playlistver 0x268",
        "int ffotdver 0x26c",
        "short networkmode 0x270",
        "uint netchecksum 0x274",
        "int protocol 0x278",
        "int changelist 0x27c",
        "int pingband 0x280",
        "uint dlcbits 0x284",
        "u64 joinnonce 0x288",
        "uchar chunk 0x2b1",
        "uchar chunk 0x2b2",
        "uchar chunk 0x2b3",
        "bool isStarterPack 0x290",
        "string/0x20 password 0x291",
        "int membercount 0x18",
        "array members",
        "element true",
        "xuid xuid 0x20",
        "u64 lobbyid 0x28",
        "float skillrating 0x30",
        "float skillvariance 0x34",
        "uint pprobation 0x38",
        "uint aprobation 0x3c",
        "element true",
        "xuid xuid 0x40",
        "u64 lobbyid 0x48",
        "float skillrating 0x50",
        "float skillvariance 0x54",
        "uint pprobation 0x58",
        "uint aprobation 0x5c",
        "element false",
        "int splitscreen 0x260",
    ];

    #[test]
    fn field_order_matches_exe_reader() {
        let (got, log) = run(msg(2, 2));
        assert_eq!(got, None);
        assert_eq!(log, EXE_READER_ORDER);
    }

    #[test]
    fn join_party_class_names_are_fixed() {
        assert_eq!(
            JoinPartyClass::OversizedMembers.name(),
            "join-party-oversized-members"
        );
        assert_eq!(
            JoinPartyClass::ElementWithoutMembers.name(),
            "join-party-element-without-members"
        );
        assert_eq!(
            JoinPartyClass::ElementOverflow.name(),
            "join-party-element-overflow"
        );
        assert_eq!(JoinPartyClass::Malformed.name(), "join-party-malformed");
        assert_eq!(JoinPartyClass::ShortList.name(), "join-party-short-list");
    }

    #[test]
    fn net_036_switch_matches_id() {
        assert_eq!(JoinParty::switch().id(), JoinParty::ID);
    }

    proptest! {
        #[test]
        fn join_party_inspect_never_panics(
            results in prop::collection::vec(any::<bool>(), 0..512),
            count in any::<i32>(),
            array_start in any::<bool>(),
            msg_type in prop_oneof![Just(MESSAGE_TYPE_JOIN_PARTY), any::<i32>()],
        ) {
            let mut p = ScriptedPackager::new(&results).with_int(MEMBER_COUNT, count);
            p.array_start_result = array_start;
            let cell = RefCell::new(p);
            let got = JoinParty::inspect(&LobbyMsgInput { msg_type, packager: &cell });
            if msg_type != MESSAGE_TYPE_JOIN_PARTY {
                prop_assert!(got.is_none());
            }
            let members = cell.borrow().log.iter().filter(|l| l.starts_with("xuid xuid")).count();
            prop_assert!(members <= 18);
        }
    }
}
