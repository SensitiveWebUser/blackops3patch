// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::CarriedXuidInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum MigrateTestClass {
        AckForAnother => "migrate-test-ack-for-another",
    }
}

pub struct MigrateTest;

impl Protection for MigrateTest {
    const ID: &'static str = "NET-055";
    type Input<'a> = CarriedXuidInput;
    type Class = MigrateTestClass;

    fn switch() -> &'static Switch {
        &registry::NET_055
    }

    // NET-055: A player answering a host-migration test for someone else.
    fn inspect(i: &CarriedXuidInput) -> Option<Evidence<MigrateTestClass>> {
        i.names_another().then_some(Evidence {
            class: MigrateTestClass::AckForAnother,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;

    const A: u64 = 0x0110_0000_0000_0001;
    const B: u64 = 0x0110_0000_0000_0002;
    const GUEST: u64 = 0x9C3E_5A71_D204_8B6F;

    fn input(carried_xuid: u64, sender: u64) -> CarriedXuidInput {
        CarriedXuidInput {
            parse_ok: true,
            carried_xuid,
            sender,
            carried_is_member: true,
        }
    }

    fn flagged(i: CarriedXuidInput) -> bool {
        MigrateTest::inspect(&i).is_some()
    }

    #[test]
    fn an_own_ack_passes() {
        assert!(!flagged(input(A, A)));
    }

    #[test]
    fn an_ack_for_another_is_flagged() {
        let ev = MigrateTest::inspect(&input(B, A)).unwrap();
        assert_eq!(ev.class, MigrateTestClass::AckForAnother);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn an_ack_for_a_guest_passes() {
        assert!(!flagged(input(GUEST, A)));
    }

    #[test]
    fn class_name_is_migrate_test_ack_for_another() {
        assert_eq!(
            MigrateTestClass::AckForAnother.name(),
            "migrate-test-ack-for-another"
        );
    }

    #[test]
    fn net_055_switch_matches_id() {
        assert_eq!(MigrateTest::switch().id(), MigrateTest::ID);
    }
}
