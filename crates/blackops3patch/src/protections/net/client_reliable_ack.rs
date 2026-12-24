// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::ReliableAckInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::caps::RELIABLE_COMMANDS as RELIABLE_WINDOW;

pub const fn ack_is_sane(seq: i32, ack: i32, window: i32) -> bool {
    let behind = seq.wrapping_sub(ack);
    behind >= 0 && behind < window
}

input_class! {
    pub enum ClientReliableAckClass {
        OutOfWindow => "reliable-ack-out-of-window",
    }
}

pub struct ClientReliableAck;

impl Protection for ClientReliableAck {
    const ID: &'static str = "NET-044";
    type Input<'a> = ReliableAckInput;
    type Class = ClientReliableAckClass;

    fn switch() -> &'static Switch {
        &registry::NET_044
    }

    // NET-044: A client confirming commands you never sent.
    fn inspect(i: &ReliableAckInput) -> Option<Evidence<ClientReliableAckClass>> {
        (!ack_is_sane(i.sequence, i.acknowledge, RELIABLE_WINDOW)).then_some(Evidence {
            class: ClientReliableAckClass::OutOfWindow,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    const W: i32 = RELIABLE_WINDOW;

    #[test]
    fn equal_is_sane() {
        for seq in [0, 1, 100, -5, i32::MIN, i32::MAX] {
            assert!(ack_is_sane(seq, seq, W), "{seq}");
        }
    }

    #[test]
    fn behind_by_the_window_is_not_sane() {
        assert!(ack_is_sane(1000, 1000 - (W - 1), W));
        assert!(!ack_is_sane(1000, 1000 - W, W));
        assert!(!ack_is_sane(1000, 0, W));
    }

    #[test]
    fn ahead_by_one_is_not_sane() {
        assert!(!ack_is_sane(1000, 1001, W));
        assert!(!ack_is_sane(0, 1, W));
        assert!(!ack_is_sane(-1, 0, W));
    }

    #[test]
    fn i32_min_and_max_acks_are_not_sane() {
        for seq in [0, 5, 1000, W, W - 1] {
            assert!(!ack_is_sane(seq, i32::MAX, W), "{seq}");
            assert!(!ack_is_sane(seq, i32::MIN, W), "{seq}");
            assert!(!ack_is_sane(seq, i32::MIN + 500, W), "{seq}");
        }
        assert!(ack_is_sane(i32::MAX, i32::MAX, W));
        assert!(ack_is_sane(i32::MIN, i32::MIN, W));
    }

    #[test]
    fn wraparound_trailing_ack_is_sane() {
        assert!(ack_is_sane(i32::MIN, i32::MAX, W));
        assert!(ack_is_sane(i32::MIN.wrapping_add(2), i32::MAX - 1, W));
        assert!(ack_is_sane(i32::MIN.wrapping_add(W - 2), i32::MAX, W));
        assert!(!ack_is_sane(i32::MIN.wrapping_add(W), i32::MAX, W));
        assert!(!ack_is_sane(i32::MAX, i32::MIN, W));
    }

    #[test]
    fn inspect_flags_only_out_of_window() {
        let f = |sequence, acknowledge| {
            ClientReliableAck::inspect(&ReliableAckInput {
                sequence,
                acknowledge,
            })
            .map(|e| e.class)
        };
        assert_eq!(f(10, 10), None);
        assert_eq!(f(10, 3), None);
        assert_eq!(f(10, 11), Some(ClientReliableAckClass::OutOfWindow));
        assert_eq!(f(10, i32::MAX), Some(ClientReliableAckClass::OutOfWindow));
    }

    #[test]
    fn class_name_is_reliable_ack_out_of_window() {
        assert_eq!(
            ClientReliableAckClass::OutOfWindow.name(),
            "reliable-ack-out-of-window"
        );
    }

    #[test]
    fn net_044_switch_matches_id() {
        assert_eq!(ClientReliableAck::switch().id(), ClientReliableAck::ID);
    }

    proptest! {
        #[test]
        fn net_044_sane_iff_trailing_within_the_window(seq in any::<i32>(), d in any::<i32>()) {
            let ack = seq.wrapping_sub(d);
            prop_assert_eq!(ack_is_sane(seq, ack, W), (0..W).contains(&d));
        }

        #[test]
        fn net_044_inspect_never_panics(
            sequence in any::<i32>(),
            acknowledge in any::<i32>(),
            window in any::<i32>(),
        ) {
            let _ = ack_is_sane(sequence, acknowledge, window);
            let _ = ClientReliableAck::inspect(&ReliableAckInput { sequence, acknowledge });
        }
    }
}
