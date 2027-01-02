// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::caps::CONFIGSTRINGS as MAX_CONFIGSTRINGS;

pub const fn store_index_in_range(index: i32) -> bool {
    index >= 0 && index < MAX_CONFIGSTRINGS
}

input_class! {
    pub enum ConfigStringIndexClass {
        IndexOutOfRange => "configstring-index-oob",
    }
}

pub struct ConfigStringIndex;

impl Protection for ConfigStringIndex {
    const ID: &'static str = "NET-046";
    type Input<'a> = i32;
    type Class = ConfigStringIndexClass;

    fn switch() -> &'static Switch {
        &registry::NET_046
    }

    // NET-046: A host writing past the config-string arrays.
    fn inspect(index: &i32) -> Option<Evidence<ConfigStringIndexClass>> {
        (!store_index_in_range(*index))
            .then_some(Evidence::of(ConfigStringIndexClass::IndexOutOfRange))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn in_range_indices_store() {
        assert!(store_index_in_range(0));
        assert!(store_index_in_range(MAX_CONFIGSTRINGS - 1));
        assert_eq!(ConfigStringIndex::inspect(&0), None);
        assert_eq!(ConfigStringIndex::inspect(&(MAX_CONFIGSTRINGS - 1)), None);
    }

    #[test]
    fn out_of_range_indices_are_refused() {
        assert!(!store_index_in_range(MAX_CONFIGSTRINGS));
        assert!(!store_index_in_range(MAX_CONFIGSTRINGS + 1));
        assert!(!store_index_in_range(i32::MAX));
        assert_eq!(
            ConfigStringIndex::inspect(&MAX_CONFIGSTRINGS).map(|e| e.class),
            Some(ConfigStringIndexClass::IndexOutOfRange)
        );
    }

    #[test]
    fn a_negative_index_is_refused() {
        assert!(!store_index_in_range(-1));
        assert!(!store_index_in_range(i32::MIN));
        assert_eq!(
            ConfigStringIndex::inspect(&-1).map(|e| e.class),
            Some(ConfigStringIndexClass::IndexOutOfRange)
        );
    }

    proptest! {
        #[test]
        fn net_046_flags_iff_out_of_range(
            index in prop_oneof![
                -2..2i32,
                MAX_CONFIGSTRINGS - 2..MAX_CONFIGSTRINGS + 2,
                0..MAX_CONFIGSTRINGS,
                any::<i32>(),
            ],
        ) {
            prop_assert_eq!(
                ConfigStringIndex::inspect(&index).is_some(),
                !(0..MAX_CONFIGSTRINGS).contains(&index)
            );
        }
    }
}
