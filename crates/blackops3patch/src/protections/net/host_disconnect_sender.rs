// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::HostDisconnectInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum HostDisconnectSenderClass {
        NonHostSender => "host-disconnect-from-non-host",
    }
}

pub struct HostDisconnectSender;

impl Protection for HostDisconnectSender {
    const ID: &'static str = "NET-041";
    type Input<'a> = HostDisconnectInput;
    type Class = HostDisconnectSenderClass;

    fn switch() -> &'static Switch {
        &registry::NET_041
    }

    // NET-041: A forged "the host left" message.
    fn inspect(i: &HostDisconnectInput) -> Option<Evidence<HostDisconnectSenderClass>> {
        (i.parse_ok
            && i.session_host != 0
            && i.carried_xuid == i.session_host
            && i.sender != i.session_host)
            .then_some(Evidence::of(HostDisconnectSenderClass::NonHostSender))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const HOST: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;

    fn input(
        session_host: u64,
        sender: u64,
        carried_xuid: u64,
        parse_ok: bool,
    ) -> HostDisconnectInput {
        HostDisconnectInput {
            parse_ok,
            carried_xuid,
            session_host,
            sender,
        }
    }

    fn flagged(i: HostDisconnectInput) -> bool {
        HostDisconnectSender::inspect(&i).is_some()
    }

    #[test]
    fn host_sender_passes() {
        assert!(!flagged(input(HOST, HOST, HOST, true)));
    }

    #[test]
    fn non_host_claiming_the_host_is_flagged() {
        let got = HostDisconnectSender::inspect(&input(HOST, MEMBER, HOST, true));
        assert_eq!(
            got,
            Some(Evidence::of(HostDisconnectSenderClass::NonHostSender))
        );
    }

    #[test]
    fn session_host_zero_passes() {
        assert!(!flagged(input(0, MEMBER, 0, true)));
        assert!(!flagged(input(0, MEMBER, HOST, true)));
    }

    #[test]
    fn parse_failure_passes() {
        assert!(!flagged(input(HOST, MEMBER, HOST, false)));
    }

    #[test]
    fn carried_xuid_not_the_host_is_left_to_the_game() {
        assert!(!flagged(input(HOST, MEMBER, MEMBER, true)));
        assert!(!flagged(input(HOST, HOST, MEMBER, true)));
    }

    proptest! {
        #[test]
        fn net_041_flags_iff_a_non_host_names_the_host(
            host in prop_oneof![Just(0u64), Just(HOST), any::<u64>()],
            sender in prop_oneof![Just(0u64), Just(HOST), Just(MEMBER), any::<u64>()],
            carried in prop_oneof![Just(0u64), Just(HOST), Just(MEMBER), any::<u64>()],
            parse_ok in any::<bool>(),
        ) {
            let got = flagged(input(host, sender, carried, parse_ok));
            prop_assert_eq!(got, parse_ok && host != 0 && carried == host && sender != host);
        }
    }
}
