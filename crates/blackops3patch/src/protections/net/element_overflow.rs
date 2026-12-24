// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::PackageElementInput;
use crate::protections::{Evidence, Protection, Switch, registry};

input_class! {
    pub enum ElementOverflowClass {
        ElementAfterOverflow => "element-after-overflow",
    }
}

pub struct ElementOverflow;

impl Protection for ElementOverflow {
    const ID: &'static str = "NET-035";
    type Input<'a> = PackageElementInput;
    type Class = ElementOverflowClass;

    fn switch() -> &'static Switch {
        &registry::NET_035
    }

    // NET-035: Reads past the end of a lobby message.
    fn inspect(input: &PackageElementInput) -> Option<Evidence<ElementOverflowClass>> {
        (input.reading && input.overflowed).then_some(Evidence {
            class: ElementOverflowClass::ElementAfterOverflow,
            value: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn flagged(reading: bool, overflowed: bool) -> bool {
        ElementOverflow::inspect(&PackageElementInput {
            reading,
            overflowed,
        })
        .is_some_and(|e| e.class == ElementOverflowClass::ElementAfterOverflow && e.value.is_none())
    }

    #[test]
    fn overflowed_read_is_refused() {
        assert!(flagged(true, true));
    }

    #[test]
    fn write_mode_untouched() {
        assert!(!flagged(false, true));
        assert!(!flagged(false, false));
    }

    #[test]
    fn read_before_overflow_passes() {
        assert!(!flagged(true, false));
    }

    #[test]
    fn class_name_is_element_after_overflow() {
        assert_eq!(
            ElementOverflowClass::ElementAfterOverflow.name(),
            "element-after-overflow"
        );
    }

    #[test]
    fn net_035_switch_matches_id() {
        assert_eq!(ElementOverflow::switch().id(), ElementOverflow::ID);
    }

    proptest! {
        #[test]
        fn net_035_inspect_never_panics(reading in any::<bool>(), overflowed in any::<bool>()) {
            let got = ElementOverflow::inspect(&PackageElementInput {
                reading,
                overflowed,
            });
            prop_assert_eq!(got.is_some(), reading && overflowed);
        }
    }
}
