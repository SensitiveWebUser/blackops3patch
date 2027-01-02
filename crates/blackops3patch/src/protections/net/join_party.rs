// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::join_party as jp;
use game_data::netproto::msg_type;

use super::lobby_inspect::{self, InspectFail, counted_list};
use crate::net::packager::{Packager, walk};
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, Protection, Switch, registry};

#[cfg(test)]
pub(super) const HEADER_CALLS: usize = 20;

/// An oversized count is named even when its own read refused it.
pub fn package_inspect(p: &mut (impl Packager + ?Sized)) -> Option<InspectFail> {
    let header = walk(p, 0, jp::HEADER);
    let _ = p.array_start(c"members");
    let count = p.i32_at(jp::MEMBER_COUNT);
    if count > jp::MAX_MEMBERS {
        return Some(InspectFail::OversizedMembers);
    }
    if !header {
        return Some(InspectFail::BadPacket);
    }
    let count = usize::try_from(count).unwrap_or(0);
    if let Err(f) = counted_list(p, count, jp::MEMBERS, jp::MEMBER_STRIDE, jp::MEMBER) {
        return Some(f);
    }
    if !walk(p, 0, jp::TRAILER) {
        return Some(InspectFail::BadTrailer);
    }
    None
}

input_class! {
    pub enum JoinPartyClass {
        OversizedMembers => "join-party-oversized-members",
        ElementWithoutMembers => "join-party-element-without-members",
        ElementOverflow => "join-party-element-overflow",
        ShortList => "join-party-short-list",
        Malformed => "join-party-malformed",
        Unavailable = lobby_inspect::UNAVAILABLE_CODE => lobby_inspect::UNAVAILABLE_NAME,
    }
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
        lobby_inspect::inspect_input(input, msg_type::JOIN_PARTY).map(|f| Evidence::of(f.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::ScriptedPackager;
    use super::*;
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
        let (got, log) = p.asked(msg_type::JOIN_PARTY, JoinParty::inspect);
        let got = got.map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        (got, log)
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
    fn an_oversized_count_its_own_read_refuses_is_named() {
        use crate::net::scripted::behind_field_checks;
        for (count, want) in [(18, None), (19, Some(InspectFail::OversizedMembers))] {
            let values = [(MEMBER_COUNT, count), (jp::HEADER[0].off, 0)];
            let mut p = behind_field_checks(&values, &crate::protections::CountOnly);
            assert_eq!(package_inspect(&mut p), want, "{count}");
        }
        let values = [(jp::HEADER[0].off, 2), (MEMBER_COUNT, 19)];
        let mut p = behind_field_checks(&values, &crate::protections::CountOnly);
        assert_eq!(package_inspect(&mut p), Some(InspectFail::BadPacket));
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

    proptest! {
        #[test]
        fn join_party_inspect_never_panics(
            results in prop::collection::vec(
                prop_oneof![999 => Just(true), 1 => Just(false)],
                0..400,
            ),
            count in prop_oneof![9 => 0..20i32, 1 => any::<i32>()],
            follow_elements in prop_oneof![0..40usize, Just(usize::MAX)],
            array_start in any::<bool>(),
            msg_type in prop_oneof![Just(msg_type::JOIN_PARTY), any::<i32>()],
        ) {
            let mut p = ScriptedPackager::new(&results).with_int(MEMBER_COUNT, count);
            p.follow_elements = follow_elements;
            p.array_start_result = array_start;
            let (got, log) = p.asked(msg_type, JoinParty::inspect);
            if msg_type != msg_type::JOIN_PARTY {
                prop_assert!(got.is_none());
            }
            let members = log.iter().filter(|l| l.starts_with("xuid xuid")).count();
            prop_assert!(members <= 18);
        }
    }
}
