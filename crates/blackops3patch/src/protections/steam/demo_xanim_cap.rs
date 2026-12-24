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
        (!xanim_add_fits(*count)).then_some(Evidence {
            class: DemoXanimCapClass::ListFull,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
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

    #[test]
    fn class_name_is_demo_xanim_list_full() {
        assert_eq!(DemoXanimCapClass::ListFull.name(), "demo-xanim-list-full");
    }

    #[test]
    fn steam_021_switch_matches_id() {
        assert_eq!(DemoXanimCap::switch().id(), DemoXanimCap::ID);
    }

    proptest! {
        #[test]
        fn steam_021_inspect_never_panics(count in any::<i32>()) {
            let _ = DemoXanimCap::inspect(&count);
        }
    }
}
