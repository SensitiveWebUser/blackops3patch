// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

pub const DEMO_MAX_XANIMS: i32 = game_data::caps::DEMO_XANIM_RECORDS;

pub const fn xanim_add_fits(count: i32) -> bool {
    count >= 0 && count < DEMO_MAX_XANIMS
}

input_class! {
    pub enum DemoXanimCapClass {
        ListFull => "demo-xanim-list-full",
    }
}

pub struct DemoXanimCap;

impl Protection for DemoXanimCap {
    const ID: &'static str = "STEAM-021";
    type Input<'a> = i32;
    type Class = DemoXanimCapClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_021
    }

    // STEAM-021: The demo recorder's animation list overflowing.
    fn inspect(count: &i32) -> Option<Evidence<DemoXanimCapClass>> {
        (!xanim_add_fits(*count)).then_some(Evidence::of(DemoXanimCapClass::ListFull))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn cap_minus_one_adds() {
        assert!(xanim_add_fits(DEMO_MAX_XANIMS - 1));
        assert!(xanim_add_fits(0));
        assert_eq!(DemoXanimCap::inspect(&(DEMO_MAX_XANIMS - 1)), None);
    }

    #[test]
    fn cap_skips() {
        assert!(!xanim_add_fits(DEMO_MAX_XANIMS));
        assert!(!xanim_add_fits(DEMO_MAX_XANIMS + 1));
        assert!(!xanim_add_fits(i32::MAX));
        assert_eq!(
            DemoXanimCap::inspect(&DEMO_MAX_XANIMS).map(|e| e.class),
            Some(DemoXanimCapClass::ListFull)
        );
    }

    #[test]
    fn a_negative_count_skips() {
        assert!(!xanim_add_fits(-1));
        assert!(!xanim_add_fits(i32::MIN));
    }

    proptest! {
        #[test]
        fn steam_021_flags_iff_no_record_is_free(
            count in prop_oneof![
                -2..2i32,
                DEMO_MAX_XANIMS - 2..DEMO_MAX_XANIMS + 2,
                0..DEMO_MAX_XANIMS,
                any::<i32>(),
            ],
        ) {
            prop_assert_eq!(
                DemoXanimCap::inspect(&count).is_some(),
                !(0..DEMO_MAX_XANIMS).contains(&count)
            );
        }
    }
}
