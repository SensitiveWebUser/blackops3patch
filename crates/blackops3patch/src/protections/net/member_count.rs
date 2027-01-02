// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::PackageFieldInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::{join_party as jp, lobby_state as ls};

const CAPS: [(&[u8], i64); 4] = [
    (b"membercount", jp::MAX_MEMBERS as i64),
    (b"clientcount", ls::MAX_CLIENTS as i64),
    (b"votecount", ls::MAX_VOTES as i64),
    (b"settingssize", ls::SETTINGS_MAX as i64),
];

input_class! {
    pub enum MemberCountClass {
        OversizedMemberCount => "oversized-member-count",
        NegativeCount => "negative-count",
    }
}

pub struct MemberCount;

impl Protection for MemberCount {
    const ID: &'static str = "NET-034";
    type Input<'a> = PackageFieldInput<'a>;
    type Class = MemberCountClass;

    fn switch() -> &'static Switch {
        &registry::NET_034
    }

    // NET-034: Lobby counts that are too large or negative.
    fn inspect(input: &PackageFieldInput<'_>) -> Option<Evidence<MemberCountClass>> {
        if !input.reading {
            return None;
        }
        let key = input.key.to_bytes();
        let cap = CAPS
            .iter()
            .find(|&&(k, _)| key.eq_ignore_ascii_case(k))
            .map(|&(_, cap)| cap)?;
        let class = if input.value > cap {
            MemberCountClass::OversizedMemberCount
        } else if input.value < 0 {
            MemberCountClass::NegativeCount
        } else {
            return None;
        };
        Some(Evidence::of(class))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;
    use std::ffi::CString;

    fn field(
        key: &'static std::ffi::CStr,
        value: i64,
        reading: bool,
    ) -> PackageFieldInput<'static> {
        PackageFieldInput {
            key,
            value,
            reading,
        }
    }

    fn flagged(i: &PackageFieldInput<'_>) -> bool {
        MemberCount::inspect(i).is_some()
    }

    fn class_of(i: &PackageFieldInput<'_>) -> Option<MemberCountClass> {
        MemberCount::inspect(i).map(|e| e.class)
    }

    #[test]
    fn member_count_19_flagged() {
        assert!(flagged(&field(c"membercount", 19, true)));
        assert!(flagged(&field(c"MemberCount", i64::from(i32::MAX), true)));
        assert!(flagged(&field(c"clientcount", 19, true)));
        assert!(flagged(&field(c"votecount", 217, true)));
        assert!(flagged(&field(c"settingssize", 0xC001, true)));
        assert!(flagged(&field(c"membercount", i64::from(u32::MAX), true)));
    }

    #[test]
    fn member_count_accepts_max_legal_18() {
        assert!(!flagged(&field(c"membercount", 18, true)));
        assert!(!flagged(&field(c"clientcount", 18, true)));
        assert!(!flagged(&field(c"votecount", 216, true)));
        assert!(!flagged(&field(c"settingssize", 0xC000, true)));
        assert!(!flagged(&field(c"membercount", 0, true)));
    }

    #[test]
    fn negative_count_flagged() {
        for key in [c"membercount", c"clientcount", c"votecount"] {
            for v in [-1, i64::from(i32::MIN)] {
                assert_eq!(
                    class_of(&field(key, v, true)),
                    Some(MemberCountClass::NegativeCount)
                );
            }
        }
        assert_eq!(MemberCountClass::NegativeCount.name(), "negative-count");
        assert_eq!(
            class_of(&field(c"membercount", 19, true)),
            Some(MemberCountClass::OversizedMemberCount)
        );
    }

    #[test]
    fn settings_size_zero_passes() {
        assert!(!flagged(&field(c"settingssize", 0, true)));
        assert!(!flagged(&field(c"SettingsSize", 1, true)));
    }

    #[test]
    fn negative_settings_size_flagged() {
        assert!(flagged(&field(c"settingssize", -1, true)));
        assert!(flagged(&field(c"settingssize", i64::from(i32::MIN), true)));
    }

    #[test]
    fn write_path_never_flagged() {
        assert!(!flagged(&field(c"membercount", 19, false)));
        assert!(!flagged(&field(c"votecount", i64::MAX, false)));
    }

    #[test]
    fn unrelated_key_passes() {
        assert!(!flagged(&field(c"heartbeatnum", i64::MAX, true)));
        assert!(!flagged(&field(c"membercounts", 99, true)));
        assert!(!flagged(&field(c"member", 99, true)));
        assert!(!flagged(&field(c"", 99, true)));
    }

    proptest! {
        #[test]
        fn net_034_flags_iff_a_guarded_count_is_out_of_range(
            (key, cap) in prop_oneof![
                4 => (prop::sample::select(CAPS.to_vec()), any::<u64>()).prop_map(|((key, cap), upper)| {
                    let mixed = key.iter().enumerate().map(|(i, b)| match upper >> (i % 64) & 1 {
                        0 => *b,
                        _ => b.to_ascii_uppercase(),
                    });
                    (mixed.collect::<Vec<u8>>(), Some(cap))
                }),
                1 => prop::collection::vec(1..=u8::MAX, 0..64).prop_map(|key| {
                    let cap = CAPS.iter().find(|(k, _)| key.eq_ignore_ascii_case(k)).map(|c| c.1);
                    (key, cap)
                }),
            ],
            near in -2..=2i64,
            anchor in prop::sample::select(vec![0, 1]),
            far in prop::option::of(any::<i64>()),
            reading in any::<bool>(),
        ) {
            let value = far.unwrap_or(anchor * cap.unwrap_or(0) + near);
            let key = CString::new(key).unwrap();
            let got = flagged(&PackageFieldInput { key: &key, value, reading });
            prop_assert_eq!(got, reading && cap.is_some_and(|cap| !(0..=cap).contains(&value)));
        }
    }
}
