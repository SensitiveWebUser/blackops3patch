// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::asset_stream::BLOCK_NAMES;

use crate::protections::steam::asset_stream::Block;
use crate::protections::{Evidence, Protection, Switch, Telemetry, record, registry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AssetPointer {
    pub index: u32,
    pub offset: u64,
    pub reads: u64,
    pub block: Option<Block>,
}

input_class! {
    pub enum AssetPointerClass {
        UnknownBlock => "asset-pointer-unknown-block",
        NoBlock => "asset-pointer-no-block",
        PastBlockEnd => "asset-pointer-past-block-end",
    }
}

#[inline]
pub fn asset_pointer(i: &AssetPointer, t: &impl Telemetry) {
    record::<AssetPointers>(&registry::STEAM_040, i, t);
}

pub struct AssetPointers;

impl Protection for AssetPointers {
    const ID: &'static str = "STEAM-040";
    type Input<'a> = AssetPointer;
    type Class = AssetPointerClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_040
    }

    // STEAM-040: Map files that point outside the memory they loaded.
    #[inline]
    fn inspect(i: &AssetPointer) -> Option<Evidence<AssetPointerClass>> {
        use AssetPointerClass as C;
        let known = usize::try_from(i.index).is_ok_and(|n| n < BLOCK_NAMES.len());
        let class = match i.block {
            _ if !known => C::UnknownBlock,
            None => C::NoBlock,
            Some(b) if b.base == 0 || b.size == 0 => C::NoBlock,
            Some(b) if i.offset.checked_add(i.reads).is_none_or(|end| end > b.size) => {
                C::PastBlockEnd
            }
            Some(_) => return None,
        };
        Some(Evidence {
            class,
            value: Some(i.index),
        })
    }

    fn value_name(v: u32) -> Option<&'static str> {
        BLOCK_NAMES.get(usize::try_from(v).ok()?).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;
    use crate::protections::{Lock, Mode, Stage};
    use proptest::prelude::*;

    const SIZE: u64 = 0x1000;

    fn at(index: u32, offset: u64, reads: u64) -> AssetPointer {
        AssetPointer {
            index,
            offset,
            reads,
            block: Some(Block {
                base: 0x10_0000,
                size: SIZE,
            }),
        }
    }

    fn class(i: &AssetPointer) -> Option<AssetPointerClass> {
        AssetPointers::inspect(i).map(|e| e.class)
    }

    #[test]
    fn steam_040_offset_boundary_table() {
        use AssetPointerClass::PastBlockEnd;
        for (offset, reads, want) in [
            (0, 0, None),
            (0, 8, None),
            (SIZE - 8, 8, None),
            (SIZE - 7, 8, Some(PastBlockEnd)),
            (SIZE, 0, None),
            (SIZE, 8, Some(PastBlockEnd)),
            (SIZE + 1, 0, Some(PastBlockEnd)),
            (u64::MAX, 8, Some(PastBlockEnd)),
        ] {
            assert_eq!(class(&at(5, offset, reads)), want, "{offset:#x} {reads}");
        }
    }

    #[test]
    fn steam_040_flags_a_block_number_the_table_does_not_have() {
        for index in 0..10 {
            assert_eq!(class(&at(index, 0, 8)), None, "{index}");
        }
        for index in 10..16 {
            assert_eq!(
                class(&at(index, 0, 8)),
                Some(AssetPointerClass::UnknownBlock),
                "{index}"
            );
        }
    }

    #[test]
    fn steam_040_flags_a_block_with_no_memory() {
        for block in [
            None,
            Some(Block { base: 0, size: 8 }),
            Some(Block {
                base: 0x10_0000,
                size: 0,
            }),
        ] {
            let i = AssetPointer {
                block,
                ..at(5, 0, 0)
            };
            assert_eq!(class(&i), Some(AssetPointerClass::NoBlock), "{block:?}");
        }
    }

    #[test]
    fn steam_040_switch_matches_id() {
        assert_eq!(AssetPointers::switch().id(), AssetPointers::ID);
    }

    #[test]
    fn steam_040_never_says_it_blocked_even_when_set_to_enforce() {
        for (mode, want) in [
            (Mode::Off, None),
            (Mode::Observe, Some("observe")),
            (Mode::Enforce, Some("enforce")),
        ] {
            let t = Recording::new();
            let sw = Switch::new("STEAM-040", Stage::Beta, mode, Lock::Free);
            record::<AssetPointers>(&sw, &at(5, SIZE + 1, 0), &t);
            let want: Vec<String> = want
                .map(|m| {
                    format!(
                        "protect: STEAM-040 {m}: recorded class=asset-pointer-past-block-end \
                         value=5 type=virtual (fired 1)"
                    )
                })
                .into_iter()
                .collect();
            assert_eq!(t.lines(), want);
        }
    }

    proptest! {
        #[test]
        fn steam_040_passes_exactly_the_pointers_that_fit(
            index in 0u32..16,
            base in any::<usize>(),
            size in prop_oneof![0u64..0x100, any::<u64>()],
            offset in prop_oneof![0u64..0x110, any::<u64>()],
            reads in prop_oneof![Just(0u64), Just(8u64)],
        ) {
            let i = AssetPointer { index, offset, reads, block: Some(Block { base, size }) };
            let fits = index < 10 && base != 0 && size != 0
                && u128::from(offset) + u128::from(reads) <= u128::from(size);
            prop_assert_eq!(class(&i).is_none(), fits);
        }
    }
}
