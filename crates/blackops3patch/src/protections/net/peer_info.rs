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
        i.names_another().then_some(Evidence {
            class: PeerInfoClass::WriteOfAnother,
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
        PeerInfo::inspect(&i).is_some()
    }

    #[test]
    fn a_self_report_passes() {
        assert!(!flagged(input(A, A)));
    }

    #[test]
    fn a_write_of_another_is_flagged() {
        let ev = PeerInfo::inspect(&input(B, A)).unwrap();
        assert_eq!(ev.class, PeerInfoClass::WriteOfAnother);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn a_write_of_a_guest_passes() {
        assert!(!flagged(input(GUEST, A)));
    }

    #[test]
    fn class_name_is_peer_info_write_of_another() {
        assert_eq!(
            PeerInfoClass::WriteOfAnother.name(),
            "peer-info-write-of-another"
        );
    }

    #[test]
    fn net_051_switch_matches_id() {
        assert_eq!(PeerInfo::switch().id(), PeerInfo::ID);
    }
}
