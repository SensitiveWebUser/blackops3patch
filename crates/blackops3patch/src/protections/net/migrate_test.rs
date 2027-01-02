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
        i.names_another()
            .then_some(Evidence::of(MigrateTestClass::AckForAnother))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::carried_ids::testkit::flags_only_another;

    #[test]
    fn net_055_flags_only_another() {
        flags_only_another::<MigrateTest>(MigrateTestClass::AckForAnother);
    }
}
