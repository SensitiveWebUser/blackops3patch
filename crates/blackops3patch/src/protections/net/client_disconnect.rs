// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::CarriedXuidInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum ClientDisconnectClass {
        DisconnectOfAnother => "client-disconnect-of-another",
    }
}

pub struct ClientDisconnect;

impl Protection for ClientDisconnect {
    const ID: &'static str = "NET-048";
    type Input<'a> = CarriedXuidInput;
    type Class = ClientDisconnectClass;

    fn switch() -> &'static Switch {
        &registry::NET_048
    }

    // NET-048: A player asking the host to disconnect someone else.
    fn inspect(i: &CarriedXuidInput) -> Option<Evidence<ClientDisconnectClass>> {
        i.names_another().then_some(Evidence {
            class: ClientDisconnectClass::DisconnectOfAnother,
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
        ClientDisconnect::inspect(&i).is_some()
    }

    #[test]
    fn self_disconnect_passes() {
        assert!(!flagged(input(A, A)));
    }

    #[test]
    fn disconnect_of_another_is_flagged() {
        let ev = ClientDisconnect::inspect(&input(B, A)).unwrap();
        assert_eq!(ev.class, ClientDisconnectClass::DisconnectOfAnother);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn a_disconnect_of_a_guest_passes() {
        assert!(!flagged(input(GUEST, A)));
    }

    #[test]
    fn class_name_is_client_disconnect_of_another() {
        assert_eq!(
            ClientDisconnectClass::DisconnectOfAnother.name(),
            "client-disconnect-of-another"
        );
    }

    #[test]
    fn net_048_switch_matches_id() {
        assert_eq!(ClientDisconnect::switch().id(), ClientDisconnect::ID);
    }
}
