// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::CarriedXuidInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum MigrateStartClass {
        NotAMember => "migrate-start-to-non-member",
    }
}

pub struct MigrateStart;

impl Protection for MigrateStart {
    const ID: &'static str = "NET-056";
    type Input<'a> = CarriedXuidInput;
    type Class = MigrateStartClass;

    fn switch() -> &'static Switch {
        &registry::NET_056
    }

    // NET-056: Host migration started towards someone not in the lobby.
    fn inspect(i: &CarriedXuidInput) -> Option<Evidence<MigrateStartClass>> {
        (i.parse_ok && i.carried_xuid != 0 && !i.carried_is_member).then_some(Evidence {
            class: MigrateStartClass::NotAMember,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;
    use crate::protections::{Decision, InputClass, sites};

    const A: u64 = 0x0110_0000_0000_0001;
    const B: u64 = 0x0110_0000_0000_0002;

    fn input(carried_xuid: u64, carried_is_member: bool) -> CarriedXuidInput {
        CarriedXuidInput {
            parse_ok: true,
            carried_xuid,
            sender: A,
            carried_is_member,
        }
    }

    #[test]
    fn a_new_host_outside_the_lobby_is_flagged() {
        for target in [A, B, 1, u64::MAX] {
            let ev = MigrateStart::inspect(&input(target, false)).unwrap();
            assert_eq!(ev.class, MigrateStartClass::NotAMember);
            assert_eq!(ev.value, None);
        }
    }

    #[test]
    fn a_member_nobody_and_an_unread_message_pass() {
        assert!(MigrateStart::inspect(&input(B, true)).is_none());
        assert!(MigrateStart::inspect(&input(A, true)).is_none());
        assert!(MigrateStart::inspect(&input(0, false)).is_none());
        let unread = CarriedXuidInput {
            parse_ok: false,
            ..input(B, false)
        };
        assert!(MigrateStart::inspect(&unread).is_none());
    }

    #[test]
    fn net_056_only_observes_by_default() {
        let t = Recording::new();
        assert_eq!(
            sites::migrate_start(&input(B, false), &t),
            Decision::Continue
        );
        assert!(
            t.lines()
                .iter()
                .any(|l| l.contains("NET-056") && l.contains(MigrateStartClass::NotAMember.name()))
        );
    }

    #[test]
    fn net_056_switch_matches_id() {
        assert_eq!(MigrateStart::switch().id(), MigrateStart::ID);
    }
}
