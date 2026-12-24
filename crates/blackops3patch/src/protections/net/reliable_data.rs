// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::ReliableDataInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::netproto::datamask::{
    DISCONNECT_BIT, LEADER_ACTIVITY_BIT, PLATFORM_SESSION_BIT,
};

pub const LEADER_AUTHORITY_BITS: u32 = DISCONNECT_BIT | LEADER_ACTIVITY_BIT | PLATFORM_SESSION_BIT;

const fn non_leader_uses_authority_bit(
    parse_ok: bool,
    datamask: u32,
    session_leader: u64,
    sender: u64,
) -> bool {
    parse_ok
        && (datamask & LEADER_AUTHORITY_BITS) != 0
        && session_leader != 0
        && sender != session_leader
}

input_class! {
    pub enum ReliableDataClass {
        NonLeaderDisconnect => "reliable-data-non-leader-disconnect",
        NonLeaderActivity => "reliable-data-non-leader-activity",
        NonLeaderPlatformSession => "reliable-data-non-leader-platform-session",
    }
}

pub const fn class_for(datamask: u32) -> ReliableDataClass {
    if datamask & DISCONNECT_BIT != 0 {
        ReliableDataClass::NonLeaderDisconnect
    } else if datamask & LEADER_ACTIVITY_BIT != 0 {
        ReliableDataClass::NonLeaderActivity
    } else {
        ReliableDataClass::NonLeaderPlatformSession
    }
}

impl ReliableDataClass {
    pub const fn can_refuse(self) -> bool {
        matches!(self, ReliableDataClass::NonLeaderDisconnect)
    }
}

pub struct ReliableData;

impl Protection for ReliableData {
    const ID: &'static str = "NET-050";
    type Input<'a> = ReliableDataInput;
    type Class = ReliableDataClass;

    fn switch() -> &'static Switch {
        &registry::NET_050
    }

    // NET-050: Leader-only lobby commands from someone who is not the leader.
    fn inspect(i: &ReliableDataInput) -> Option<Evidence<ReliableDataClass>> {
        non_leader_uses_authority_bit(i.parse_ok, i.datamask, i.session_leader, i.sender).then_some(
            Evidence {
                class: class_for(i.datamask),
                value: None,
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    const LEADER: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;
    const ACK: u32 = 1 << 0;
    const NEWLEADER: u32 = 1 << 1;

    fn input(parse_ok: bool, datamask: u32, leader: u64, sender: u64) -> ReliableDataInput {
        ReliableDataInput {
            parse_ok,
            datamask,
            session_leader: leader,
            sender,
        }
    }

    fn flagged(i: ReliableDataInput) -> bool {
        ReliableData::inspect(&i).is_some()
    }

    #[test]
    fn the_leader_passes() {
        assert!(!flagged(input(true, DISCONNECT_BIT, LEADER, LEADER)));
        assert!(!flagged(input(true, PLATFORM_SESSION_BIT, LEADER, LEADER)));
    }

    #[test]
    fn a_non_leader_disconnect_bit_is_flagged() {
        let ev = ReliableData::inspect(&input(true, DISCONNECT_BIT, LEADER, MEMBER)).unwrap();
        assert_eq!(ev.class, ReliableDataClass::NonLeaderDisconnect);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn a_non_leader_leaderactivity_or_platformsession_bit_is_flagged() {
        let class = |m| ReliableData::inspect(&input(true, m, LEADER, MEMBER)).map(|e| e.class);
        assert_eq!(
            class(LEADER_ACTIVITY_BIT),
            Some(ReliableDataClass::NonLeaderActivity)
        );
        assert_eq!(
            class(PLATFORM_SESSION_BIT),
            Some(ReliableDataClass::NonLeaderPlatformSession)
        );
    }

    #[test]
    fn each_bit_has_its_own_class_and_disconnect_wins() {
        assert_eq!(
            class_for(DISCONNECT_BIT | LEADER_ACTIVITY_BIT | PLATFORM_SESSION_BIT),
            ReliableDataClass::NonLeaderDisconnect
        );
        assert_eq!(
            class_for(LEADER_ACTIVITY_BIT | PLATFORM_SESSION_BIT | 0x80),
            ReliableDataClass::NonLeaderActivity
        );
        assert_eq!(
            class_for(PLATFORM_SESSION_BIT | ACK | 0x20),
            ReliableDataClass::NonLeaderPlatformSession
        );
    }

    #[test]
    fn the_newleader_and_ack_bits_are_left_to_the_game() {
        assert!(!flagged(input(true, NEWLEADER, LEADER, MEMBER)));
        assert!(!flagged(input(true, ACK, LEADER, MEMBER)));
        assert!(!flagged(input(true, ACK | NEWLEADER, LEADER, MEMBER)));
    }

    #[test]
    fn a_zero_leader_or_failed_parse_passes() {
        assert!(!flagged(input(true, DISCONNECT_BIT, 0, MEMBER)));
        assert!(!flagged(input(false, DISCONNECT_BIT, LEADER, MEMBER)));
    }

    #[test]
    fn class_names_are_one_per_authority_bit() {
        assert_eq!(
            ReliableDataClass::NonLeaderDisconnect.name(),
            "reliable-data-non-leader-disconnect"
        );
        assert_eq!(
            ReliableDataClass::NonLeaderActivity.name(),
            "reliable-data-non-leader-activity"
        );
        assert_eq!(
            ReliableDataClass::NonLeaderPlatformSession.name(),
            "reliable-data-non-leader-platform-session"
        );
    }

    #[test]
    fn net_050_switch_matches_id() {
        assert_eq!(ReliableData::switch().id(), ReliableData::ID);
    }

    proptest! {
        #[test]
        fn net_050_inspect_never_panics(
            parse_ok in any::<bool>(),
            datamask in any::<u32>(),
            leader in prop_oneof![Just(0u64), Just(LEADER), any::<u64>()],
            sender in prop_oneof![Just(LEADER), Just(MEMBER), any::<u64>()],
        ) {
            let ev = ReliableData::inspect(&input(parse_ok, datamask, leader, sender));
            if !parse_ok || leader == 0 || sender == leader || datamask & LEADER_AUTHORITY_BITS == 0 {
                prop_assert!(ev.is_none());
            }
            let bare = ReliableData::inspect(&input(parse_ok, datamask & LEADER_AUTHORITY_BITS, leader, sender));
            prop_assert_eq!(ev, bare);
            if let Some(ev) = ev {
                let bit = match ev.class {
                    ReliableDataClass::NonLeaderDisconnect => DISCONNECT_BIT,
                    ReliableDataClass::NonLeaderActivity => LEADER_ACTIVITY_BIT,
                    ReliableDataClass::NonLeaderPlatformSession => PLATFORM_SESSION_BIT,
                };
                prop_assert!(datamask & bit != 0);
            }
        }
    }
}
