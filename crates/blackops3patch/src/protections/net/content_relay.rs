// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::ContentRelayInput;
use crate::protections::{Evidence, Protection, Switch, registry};

const fn relay_from_non_host(parse_ok: bool, session_host: u64, sender: u64) -> bool {
    parse_ok && session_host != 0 && sender != 0 && sender != session_host
}

input_class! {
    pub enum ContentRelayClass {
        RelayFromNonHost => "content-relay-from-non-host",
    }
}

pub struct ContentRelay;

impl Protection for ContentRelay {
    const ID: &'static str = "NET-052";
    type Input<'a> = ContentRelayInput;
    type Class = ContentRelayClass;

    fn switch() -> &'static Switch {
        &registry::NET_052
    }

    // NET-052: A player overwriting another player's lobby content.
    fn inspect(i: &ContentRelayInput) -> Option<Evidence<ContentRelayClass>> {
        relay_from_non_host(i.parse_ok, i.session_host, i.sender).then_some(Evidence {
            class: ContentRelayClass::RelayFromNonHost,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    const HOST: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;

    fn input(parse_ok: bool, host: u64, sender: u64) -> ContentRelayInput {
        ContentRelayInput {
            parse_ok,
            session_host: host,
            sender,
        }
    }

    fn flagged(i: ContentRelayInput) -> bool {
        ContentRelay::inspect(&i).is_some()
    }

    #[test]
    fn the_host_passes() {
        assert!(!flagged(input(true, HOST, HOST)));
    }

    #[test]
    fn a_relay_from_a_non_host_is_flagged() {
        let ev = ContentRelay::inspect(&input(true, HOST, MEMBER)).unwrap();
        assert_eq!(ev.class, ContentRelayClass::RelayFromNonHost);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn a_zero_host_or_sender_or_failed_parse_passes() {
        assert!(!flagged(input(true, 0, MEMBER)));
        assert!(!flagged(input(true, HOST, 0)));
        assert!(!flagged(input(false, HOST, MEMBER)));
    }

    #[test]
    fn class_name_is_content_relay_from_non_host() {
        assert_eq!(
            ContentRelayClass::RelayFromNonHost.name(),
            "content-relay-from-non-host"
        );
    }

    #[test]
    fn net_052_switch_matches_id() {
        assert_eq!(ContentRelay::switch().id(), ContentRelay::ID);
    }

    proptest! {
        #[test]
        fn net_052_inspect_never_panics(
            parse_ok in any::<bool>(),
            host in prop_oneof![Just(0u64), Just(HOST), any::<u64>()],
            sender in prop_oneof![Just(0u64), Just(HOST), Just(MEMBER), any::<u64>()],
        ) {
            let got = flagged(input(parse_ok, host, sender));
            if !parse_ok || host == 0 || sender == 0 || sender == host {
                prop_assert!(!got);
            }
            prop_assert_eq!(got, flagged(input(parse_ok, sender, host)));
        }
    }
}
