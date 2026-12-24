// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::HostDisconnectInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub const fn non_host_claims_host(
    session_host: u64,
    sender: u64,
    carried_xuid: u64,
    parse_ok: bool,
) -> bool {
    parse_ok && session_host != 0 && carried_xuid == session_host && sender != session_host
}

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
        non_host_claims_host(i.session_host, i.sender, i.carried_xuid, i.parse_ok).then_some(
            Evidence {
                class: HostDisconnectSenderClass::NonHostSender,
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
        let ev = HostDisconnectSender::inspect(&input(HOST, MEMBER, HOST, true)).unwrap();
        assert_eq!(ev.class, HostDisconnectSenderClass::NonHostSender);
        assert_eq!(ev.value, None);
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

    #[test]
    fn class_name_is_host_disconnect_from_non_host() {
        assert_eq!(
            HostDisconnectSenderClass::NonHostSender.name(),
            "host-disconnect-from-non-host"
        );
    }

    #[test]
    fn net_041_switch_matches_id() {
        assert_eq!(
            HostDisconnectSender::switch().id(),
            HostDisconnectSender::ID
        );
    }

    proptest! {
        #[test]
        fn net_041_inspect_never_panics(
            host in prop_oneof![Just(0u64), Just(HOST), any::<u64>()],
            sender in prop_oneof![Just(HOST), Just(MEMBER), any::<u64>()],
            carried in prop_oneof![Just(HOST), Just(MEMBER), any::<u64>()],
            parse_ok in any::<bool>(),
        ) {
            let got = flagged(input(host, sender, carried, parse_ok));
            if !parse_ok || host == 0 || carried != host || sender == host {
                prop_assert!(!got);
            }
            if got {
                prop_assert!(flagged(input(host, !host, carried, parse_ok)));
            }
        }
    }
}
