// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::VoicePacketInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::LOBBY_CLIENT_SLOTS;

fn is_client_slot(talker: u8) -> bool {
    usize::from(talker) < LOBBY_CLIENT_SLOTS
}

/// Walks the sub-packets as the dispatch does; true once a length byte or a sub-packet's end lies
/// past `min(declared, data.len())`. A zero length stays in bounds here; NET-049 skips it.
fn walks_past_declared(declared: u16, count: u8, data: &[u8]) -> bool {
    let limit = usize::from(declared).min(data.len());
    let mut off = 0usize;
    for _ in 0..count {
        let Some(&len) = data.get(..limit).and_then(|d| d.get(off)) else {
            return true;
        };
        off = off.saturating_add(usize::from(len));
        if off > limit {
            return true;
        }
    }
    false
}

input_class! {
    pub enum VoiceSubpacketWalkClass {
        PastDeclared => "voice-subpackets-past-declared-size",
        TalkerOutOfRange => "voice-talker-out-of-range",
    }
}

pub struct VoiceSubpacketWalk;

impl Protection for VoiceSubpacketWalk {
    const ID: &'static str = "NET-053";
    type Input<'a> = VoicePacketInput<'a>;
    type Class = VoiceSubpacketWalkClass;

    fn switch() -> &'static Switch {
        &registry::NET_053
    }

    // NET-053: Voice pieces that run past the packet, or a speaker who does not exist.
    fn inspect(i: &VoicePacketInput<'_>) -> Option<Evidence<VoiceSubpacketWalkClass>> {
        let class = if !is_client_slot(i.talker) {
            VoiceSubpacketWalkClass::TalkerOutOfRange
        } else if walks_past_declared(i.declared, i.count, i.data) {
            VoiceSubpacketWalkClass::PastDeclared
        } else {
            return None;
        };
        Some(Evidence { class, value: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use game_data::layout::voice_packet::VOICE_DATA_CAP;
    use proptest::prelude::*;

    fn packed(lengths: &[u8]) -> (u16, u8, Vec<u8>) {
        let mut data = vec![0u8; VOICE_DATA_CAP];
        let mut off = 0usize;
        for &len in lengths {
            data[off] = len;
            for b in &mut data[off + 1..off + usize::from(len)] {
                *b = 0xA5;
            }
            off += usize::from(len);
        }
        (
            u16::try_from(off).unwrap(),
            u8::try_from(lengths.len()).unwrap(),
            data,
        )
    }

    fn flagged(declared: u16, count: u8, data: &[u8]) -> bool {
        VoiceSubpacketWalk::inspect(&VoicePacketInput {
            talker: 0,
            declared,
            count,
            data,
        })
        .is_some()
    }

    #[test]
    fn net_053_flags_the_hostile_input_class() {
        let (_, _, data) = packed(&[9]);
        let ev = VoiceSubpacketWalk::inspect(&VoicePacketInput {
            talker: 0,
            declared: 2,
            count: 1,
            data: &data,
        })
        .unwrap();
        assert_eq!(ev.class, VoiceSubpacketWalkClass::PastDeclared);
        assert_eq!(ev.value, None);
    }

    fn talker_class(talker: u8, lengths: &[u8]) -> Option<VoiceSubpacketWalkClass> {
        let (declared, count, data) = packed(lengths);
        VoiceSubpacketWalk::inspect(&VoicePacketInput {
            talker,
            declared,
            count,
            data: &data,
        })
        .map(|e| e.class)
    }

    #[test]
    fn a_talker_in_any_client_slot_passes() {
        for talker in 0..=17 {
            assert_eq!(talker_class(talker, &[4, 4]), None, "{talker}");
        }
    }

    #[test]
    fn a_talker_past_the_client_slots_is_flagged() {
        for talker in [18, 19, 0x7F, 0x80, 0xFF] {
            for lengths in [&[4, 4][..], &[]] {
                assert_eq!(
                    talker_class(talker, lengths),
                    Some(VoiceSubpacketWalkClass::TalkerOutOfRange),
                    "{talker}"
                );
            }
        }
    }

    #[test]
    fn net_053_passes_benign_input() {
        let (declared, count, data) = packed(&[0x42, 0xFF, 0x13]);
        assert!(!flagged(declared, count, &data));
    }

    #[test]
    fn the_senders_largest_packet_passes() {
        let (declared, count, data) = packed(&[0xFF, 0xFF, 0xFF, 0xFF, 0xB2]);
        assert_eq!(usize::from(declared), VOICE_DATA_CAP);
        assert!(!flagged(declared, count, &data));
        let (declared, count, data) = packed(&[0x77; 10]);
        assert!(!flagged(declared, count, &data));
    }

    #[test]
    fn a_walk_ending_exactly_at_the_declared_size_passes() {
        let (declared, count, data) = packed(&[4, 4]);
        assert!(!flagged(declared, count, &data));
        assert!(flagged(declared - 1, count, &data));
    }

    #[test]
    fn more_pieces_than_the_data_holds_are_flagged() {
        let (declared, _, data) = packed(&[4, 4]);
        assert!(flagged(declared, 3, &data));
    }

    #[test]
    fn a_declared_size_above_the_capacity_is_bounded_by_the_capacity() {
        let (_, _, data) = packed(&[0xFF, 0xFF, 0xFF, 0xFF, 0xB2]);
        assert!(!flagged(u16::MAX, 5, &data));
        assert!(flagged(u16::MAX, 6, &data));
        let (_, _, short) = packed(&[0xFF, 0xFF, 0xFF, 0xFF, 0xB1]);
        let mut over = short.clone();
        over[VOICE_DATA_CAP - 1] = 2;
        assert!(flagged(u16::MAX, 6, &over));
    }

    #[test]
    fn the_largest_walk_is_flagged() {
        let data = vec![0xFFu8; VOICE_DATA_CAP];
        assert!(flagged(
            u16::try_from(VOICE_DATA_CAP).unwrap(),
            u8::MAX,
            &data
        ));
    }

    #[test]
    fn zero_pieces_or_zero_lengths_stay_in_bounds() {
        assert!(!flagged(0, 0, &[]));
        let (declared, _, data) = packed(&[3]);
        assert!(!flagged(declared, 0, &data));
        let zeros = [0u8; 4];
        assert!(!flagged(4, 200, &zeros));
    }

    #[test]
    fn class_name_is_fixed() {
        assert_eq!(
            VoiceSubpacketWalkClass::PastDeclared.name(),
            "voice-subpackets-past-declared-size"
        );
        assert_eq!(
            VoiceSubpacketWalkClass::TalkerOutOfRange.name(),
            "voice-talker-out-of-range"
        );
    }

    #[test]
    fn net_053_is_locked_to_enforce() {
        use crate::protections::{Lock, Mode, Stage};
        let sw = VoiceSubpacketWalk::switch();
        assert_eq!(
            (sw.stage(), sw.mode(), sw.lock()),
            (Stage::Stable, Mode::Enforce, Lock::Enforce)
        );
    }

    #[test]
    fn net_053_switch_matches_id() {
        assert_eq!(VoiceSubpacketWalk::switch().id(), VoiceSubpacketWalk::ID);
    }

    proptest! {
        #[test]
        fn net_053_inspect_never_panics(
            declared in any::<u16>(),
            count in any::<u8>(),
            bytes in prop::collection::vec(any::<u8>(), 0..256),
        ) {
            let _ = flagged(declared, count, &bytes);
        }

        #[test]
        fn talker_flagged_iff_it_is_no_client_slot(
            talker in any::<u8>(),
            declared in any::<u16>(),
            count in any::<u8>(),
            bytes in prop::collection::vec(any::<u8>(), 0..256),
        ) {
            let class = VoiceSubpacketWalk::inspect(&VoicePacketInput {
                talker,
                declared,
                count,
                data: &bytes,
            })
            .map(|e| e.class);
            prop_assert_eq!(
                class == Some(VoiceSubpacketWalkClass::TalkerOutOfRange),
                talker >= 18
            );
            if talker < 18 {
                prop_assert_eq!(class.is_some(), flagged(declared, count, &bytes));
            }
        }

        #[test]
        fn every_sender_packing_passes(lengths in prop::collection::vec(2u8..=0xFF, 1..=10)) {
            let mut kept = Vec::new();
            let mut total = 0usize;
            for len in lengths {
                if total + usize::from(len) > VOICE_DATA_CAP {
                    break;
                }
                total += usize::from(len);
                kept.push(len);
            }
            let (declared, count, data) = packed(&kept);
            prop_assert!(!flagged(declared, count, &data));
        }

        #[test]
        fn flagged_iff_the_walk_leaves_the_declared_data(
            declared in 0u16..64,
            count in any::<u8>(),
            bytes in prop::collection::vec(any::<u8>(), 64),
        ) {
            let limit = usize::from(declared);
            let (mut off, mut out) = (0usize, false);
            for _ in 0..count {
                if off >= limit {
                    out = true;
                    break;
                }
                off += usize::from(bytes[off]);
                if off > limit {
                    out = true;
                    break;
                }
            }
            prop_assert_eq!(flagged(declared, count, &bytes), out);
        }
    }
}
