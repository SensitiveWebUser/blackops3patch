// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::VoiceSubpacketInput;
use crate::protections::{Evidence, Protection, Switch, registry};

const fn length_is_zero(length: u32) -> bool {
    length == 0
}

input_class! {
    pub enum VoiceSubpacketClass {
        ZeroLength => "voice-subpacket-zero-length",
    }
}

pub struct VoiceSubpacket;

impl Protection for VoiceSubpacket {
    const ID: &'static str = "NET-049";
    type Input<'a> = VoiceSubpacketInput;
    type Class = VoiceSubpacketClass;

    fn switch() -> &'static Switch {
        &registry::NET_049
    }

    // NET-049: Voice pieces of zero length.
    fn inspect(i: &VoiceSubpacketInput) -> Option<Evidence<VoiceSubpacketClass>> {
        length_is_zero(i.length).then_some(Evidence {
            class: VoiceSubpacketClass::ZeroLength,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn flagged(length: u32) -> bool {
        VoiceSubpacket::inspect(&VoiceSubpacketInput { length }).is_some()
    }

    #[test]
    fn a_zero_length_is_flagged() {
        let ev = VoiceSubpacket::inspect(&VoiceSubpacketInput { length: 0 }).unwrap();
        assert_eq!(ev.class, VoiceSubpacketClass::ZeroLength);
        assert_eq!(ev.value, None);
    }

    #[test]
    fn a_non_zero_length_passes() {
        assert!(!flagged(1));
        assert!(!flagged(0xFF));
    }

    #[test]
    fn class_name_is_voice_subpacket_zero_length() {
        assert_eq!(
            VoiceSubpacketClass::ZeroLength.name(),
            "voice-subpacket-zero-length"
        );
    }

    #[test]
    fn net_049_is_locked_to_enforce() {
        use crate::protections::{Lock, Mode, Stage};
        let sw = VoiceSubpacket::switch();
        assert_eq!(
            (sw.stage(), sw.mode(), sw.lock()),
            (Stage::Stable, Mode::Enforce, Lock::Enforce)
        );
    }

    #[test]
    fn net_049_switch_matches_id() {
        assert_eq!(VoiceSubpacket::switch().id(), VoiceSubpacket::ID);
    }

    proptest! {
        #[test]
        fn net_049_inspect_never_panics(length in any::<u32>()) {
            prop_assert_eq!(flagged(length), length == 0);
        }
    }
}
