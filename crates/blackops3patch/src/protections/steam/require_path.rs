// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

pub const REQUIRE_PATH_BUF: usize = game_data::caps::HKS_REQUIRE_BUF;

pub const fn fits_require_buffer(len: usize) -> bool {
    len < REQUIRE_PATH_BUF
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RequirePathInput {
    pub len: usize,
}

input_class! {
    pub enum RequirePathClass {
        Overlong => "require-path-overlong",
    }
}

pub struct RequirePath;

impl Protection for RequirePath {
    const ID: &'static str = "STEAM-031";
    type Input<'a> = RequirePathInput;
    type Class = RequirePathClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_031
    }

    // STEAM-031: Over-long script module names and paths.
    fn inspect(i: &RequirePathInput) -> Option<Evidence<RequirePathClass>> {
        (!fits_require_buffer(i.len)).then_some(Evidence {
            class: RequirePathClass::Overlong,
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
    fn length_boundary_table() {
        let table: [(usize, bool); 6] = [
            (0, true),
            (0xFE, true),
            (0xFF, true),
            (0x100, false),
            (0x101, false),
            (usize::MAX, false),
        ];
        for (len, fits) in table {
            assert_eq!(fits_require_buffer(len), fits, "{len:#x}");
            assert_eq!(
                RequirePath::inspect(&RequirePathInput { len }).map(|e| e.class),
                (!fits).then_some(RequirePathClass::Overlong),
                "{len:#x}"
            );
        }
        assert_eq!(REQUIRE_PATH_BUF, 0x100);
    }

    #[test]
    fn class_name_is_fixed() {
        assert_eq!(RequirePathClass::Overlong.name(), "require-path-overlong");
    }

    #[test]
    fn steam_031_switch_matches_id() {
        assert_eq!(RequirePath::switch().id(), RequirePath::ID);
    }

    proptest! {
        #[test]
        fn steam_031_flags_exactly_what_does_not_fit(len in any::<usize>()) {
            let flagged = RequirePath::inspect(&RequirePathInput { len }).is_some();
            prop_assert_eq!(flagged, len >= 0x100);
        }
    }
}
