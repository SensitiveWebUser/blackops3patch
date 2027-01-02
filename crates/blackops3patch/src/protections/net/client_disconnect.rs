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
        i.names_another()
            .then_some(Evidence::of(ClientDisconnectClass::DisconnectOfAnother))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::carried_ids::testkit::flags_only_another;

    #[test]
    fn net_048_flags_only_another() {
        flags_only_another::<ClientDisconnect>(ClientDisconnectClass::DisconnectOfAnother);
    }
}
