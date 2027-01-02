// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::ContentRelayInput;
use crate::protections::{Evidence, Protection, Switch, registry};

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
        (i.parse_ok && i.session_host != 0 && i.sender != 0 && i.sender != i.session_host)
            .then_some(Evidence::of(ContentRelayClass::RelayFromNonHost))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let got = ContentRelay::inspect(&input(true, HOST, MEMBER));
        assert_eq!(got, Some(Evidence::of(ContentRelayClass::RelayFromNonHost)));
    }

    #[test]
    fn a_zero_host_or_sender_or_failed_parse_passes() {
        assert!(!flagged(input(true, 0, MEMBER)));
        assert!(!flagged(input(true, HOST, 0)));
        assert!(!flagged(input(false, HOST, MEMBER)));
    }

    proptest! {
        #[test]
        fn net_052_flags_iff_a_known_non_host_relays(
            parse_ok in any::<bool>(),
            host in prop_oneof![Just(0u64), Just(HOST), any::<u64>()],
            sender in prop_oneof![Just(0u64), Just(HOST), Just(MEMBER), any::<u64>()],
        ) {
            let got = flagged(input(parse_ok, host, sender));
            prop_assert_eq!(got, parse_ok && host != 0 && sender != 0 && sender != host);
        }
    }
}
