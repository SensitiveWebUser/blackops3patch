// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};

pub use game_data::caps::GS_P2P_BUF;

pub const fn fits_gs_p2p_buffer(size: u32) -> bool {
    (size as usize) < GS_P2P_BUF
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GsP2pInput {
    pub size: u32,
}

input_class! {
    pub enum GsP2pClass {
        Oversize => "gs-p2p-oversize",
    }
}

pub struct GsP2pOversize;

impl Protection for GsP2pOversize {
    const ID: &'static str = "STEAM-032";
    type Input<'a> = GsP2pInput;
    type Class = GsP2pClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_032
    }

    // STEAM-032: Oversized P2P packets that freeze a host.
    fn inspect(i: &GsP2pInput) -> Option<Evidence<GsP2pClass>> {
        (!fits_gs_p2p_buffer(i.size)).then_some(Evidence {
            class: GsP2pClass::Oversize,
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
    fn size_boundary_table() {
        let table: [(u32, bool); 7] = [
            (0, true),
            (1, true),
            (0xFFF, true),
            (0x1000, false),
            (0x1001, false),
            (0x10_0000, false),
            (u32::MAX, false),
        ];
        for (size, fits) in table {
            assert_eq!(fits_gs_p2p_buffer(size), fits, "{size:#x}");
            assert_eq!(
                GsP2pOversize::inspect(&GsP2pInput { size }).map(|e| e.class),
                (!fits).then_some(GsP2pClass::Oversize),
                "{size:#x}"
            );
        }
        assert_eq!(GS_P2P_BUF, 0x1000);
    }

    #[test]
    fn class_name_is_fixed() {
        assert_eq!(GsP2pClass::Oversize.name(), "gs-p2p-oversize");
    }

    #[test]
    fn steam_032_switch_matches_id() {
        assert_eq!(GsP2pOversize::switch().id(), GsP2pOversize::ID);
    }

    proptest! {
        #[test]
        fn steam_032_flags_exactly_what_the_pump_cannot_read(size in any::<u32>()) {
            let flagged = GsP2pOversize::inspect(&GsP2pInput { size }).is_some();
            prop_assert_eq!(flagged, size >= 0x1000);
        }
    }
}
