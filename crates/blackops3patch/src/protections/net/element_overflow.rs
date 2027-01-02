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
        (input.reading && input.overflowed)
            .then_some(Evidence::of(ElementOverflowClass::ElementAfterOverflow))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flagged(reading: bool, overflowed: bool) -> bool {
        let got = ElementOverflow::inspect(&PackageElementInput {
            reading,
            overflowed,
        });
        got == Some(Evidence::of(ElementOverflowClass::ElementAfterOverflow))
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
}
