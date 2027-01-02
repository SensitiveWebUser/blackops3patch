// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::VoiceSubpacketInput;
use crate::protections::{Evidence, Protection, Switch, registry};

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
        (i.length == 0).then_some(Evidence::of(VoiceSubpacketClass::ZeroLength))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn flagged(length: u32) -> bool {
        VoiceSubpacket::inspect(&VoiceSubpacketInput { length }).is_some()
    }

    #[test]
    fn a_zero_length_is_flagged() {
        let got = VoiceSubpacket::inspect(&VoiceSubpacketInput { length: 0 });
        assert_eq!(got, Some(Evidence::of(VoiceSubpacketClass::ZeroLength)));
    }

    #[test]
    fn a_non_zero_length_passes() {
        assert!(!flagged(1));
        assert!(!flagged(0xFF));
    }

    proptest! {
        #[test]
        fn net_049_flags_iff_the_length_is_zero(length in prop_oneof![0..3u32, any::<u32>()]) {
            prop_assert_eq!(flagged(length), length == 0);
        }
    }
}
