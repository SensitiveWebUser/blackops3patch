// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::CarriedXuidInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum PeerInfoClass {
        WriteOfAnother => "peer-info-write-of-another",
    }
}

pub struct PeerInfo;

impl Protection for PeerInfo {
    const ID: &'static str = "NET-051";
    type Input<'a> = CarriedXuidInput;
    type Class = PeerInfoClass;

    fn switch() -> &'static Switch {
        &registry::NET_051
    }

    // NET-051: A player setting another player's connectivity.
    fn inspect(i: &CarriedXuidInput) -> Option<Evidence<PeerInfoClass>> {
        i.names_another()
            .then_some(Evidence::of(PeerInfoClass::WriteOfAnother))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::carried_ids::testkit::flags_only_another;

    #[test]
    fn net_051_flags_only_another() {
        flags_only_another::<PeerInfo>(PeerInfoClass::WriteOfAnother);
    }
}
