// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, Telemetry, record, registry};

pub use game_data::layout::asset_stream::{
    BLOCK_NAMES, DEFERRED_MAX, is_deferred, is_filled_by_loads,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Block {
    pub base: usize,
    pub size: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AssetLoad {
    pub index: u32,
    pub block: Option<Block>,
    pub dest: usize,
    pub size: i32,
    pub deferred: u32,
}

input_class! {
    pub enum AssetStreamClass {
        NegativeSize => "asset-load-negative-size",
        NoBlock => "asset-load-no-block",
        OutsideBlock => "asset-load-outside-block",
        PastBlockEnd => "asset-load-past-block-end",
        DeferredFull => "asset-load-deferred-full",
    }
}

#[inline]
pub fn asset_load(i: &AssetLoad, t: &impl Telemetry) {
    record::<AssetStream>(&registry::STEAM_037, i, t);
}

pub struct AssetStream;

impl Protection for AssetStream {
    const ID: &'static str = "STEAM-037";
    type Input<'a> = AssetLoad;
    type Class = AssetStreamClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_037
    }

    // STEAM-037: Map files that load more data than they asked memory for.
    #[inline]
    fn inspect(i: &AssetLoad) -> Option<Evidence<AssetStreamClass>> {
        use AssetStreamClass as C;
        if i.size == 0 || !is_filled_by_loads(i.index) {
            return None;
        }
        let class = match (u64::try_from(i.size), i.block) {
            (Err(_), _) => C::NegativeSize,
            (Ok(_), None) => C::NoBlock,
            (Ok(_), Some(b)) if b.base == 0 || b.size == 0 => C::NoBlock,
            (Ok(size), Some(b)) => {
                let offset = i.dest.checked_sub(b.base).map(|o| o as u64);
                match offset.and_then(|o| b.size.checked_sub(o)) {
                    None => C::OutsideBlock,
                    Some(room) if size > room => C::PastBlockEnd,
                    Some(_) if is_deferred(i.index) && i.deferred >= DEFERRED_MAX => {
                        C::DeferredFull
                    }
                    Some(_) => return None,
                }
            }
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

    const BASE: usize = 0x10_0000;
    const SIZE: u64 = 0x1000;
    const VIRTUAL: u32 = 5;
    const DELAY_VIRTUAL: u32 = 3;

    fn load(dest: usize, size: i32) -> AssetLoad {
        AssetLoad {
            index: VIRTUAL,
            block: Some(Block {
                base: BASE,
                size: SIZE,
            }),
            dest,
            size,
            deferred: 0,
        }
    }

    fn class(i: &AssetLoad) -> Option<AssetStreamClass> {
        AssetStream::inspect(i).map(|e| e.class)
    }

    #[test]
    fn steam_037_block_boundary_table() {
        use AssetStreamClass::{NegativeSize, OutsideBlock, PastBlockEnd};
        for (dest, size, want) in [
            (BASE, 1, None),
            (BASE, 0x1000, None),
            (BASE + 0xFFF, 1, None),
            (BASE + 0x1000, 0, None),
            (BASE, 0x1001, Some(PastBlockEnd)),
            (BASE + 0xFFF, 2, Some(PastBlockEnd)),
            (BASE + 0x1000, 1, Some(PastBlockEnd)),
            (BASE, i32::MAX, Some(PastBlockEnd)),
            (BASE + 0x1001, 1, Some(OutsideBlock)),
            (BASE - 1, 2, Some(OutsideBlock)),
            (0, 8, Some(OutsideBlock)),
            (usize::MAX, i32::MAX, Some(OutsideBlock)),
            (BASE, -1, Some(NegativeSize)),
            (BASE, i32::MIN, Some(NegativeSize)),
        ] {
            assert_eq!(class(&load(dest, size)), want, "{dest:#x} {size:#x}");
        }
    }

    #[test]
    fn steam_037_flags_a_block_with_no_memory() {
        for block in [
            None,
            Some(Block { base: 0, size: 8 }),
            Some(Block {
                base: BASE,
                size: 0,
            }),
        ] {
            let i = AssetLoad {
                block,
                ..load(BASE, 8)
            };
            assert_eq!(class(&i), Some(AssetStreamClass::NoBlock), "{block:?}");
        }
    }

    #[test]
    fn steam_037_flags_a_put_off_load_the_list_has_no_room_for() {
        for (index, deferred, want) in [
            (DELAY_VIRTUAL, DEFERRED_MAX - 1, None),
            (
                DELAY_VIRTUAL,
                DEFERRED_MAX,
                Some(AssetStreamClass::DeferredFull),
            ),
            (4, u32::MAX, Some(AssetStreamClass::DeferredFull)),
            (VIRTUAL, u32::MAX, None),
        ] {
            let i = AssetLoad {
                index,
                deferred,
                ..load(BASE, 8)
            };
            assert_eq!(class(&i), want, "{index} {deferred}");
        }
    }

    #[test]
    fn steam_037_ignores_blocks_no_load_writes_to() {
        for index in [7, 8, 9, 10, u32::MAX] {
            let i = AssetLoad {
                index,
                block: None,
                ..load(0, -1)
            };
            assert_eq!(class(&i), None, "{index}");
        }
    }

    #[test]
    fn steam_037_switch_matches_id() {
        assert_eq!(AssetStream::switch().id(), AssetStream::ID);
    }

    #[test]
    fn steam_037_never_says_it_blocked_even_when_set_to_enforce() {
        for (mode, want) in [
            (Mode::Off, None),
            (Mode::Observe, Some("observe")),
            (Mode::Enforce, Some("enforce")),
        ] {
            let t = Recording::new();
            let sw = Switch::new("STEAM-037", Stage::Beta, mode, Lock::Free);
            record::<AssetStream>(&sw, &load(BASE, 0x1001), &t);
            let want: Vec<String> = want
                .map(|m| {
                    format!(
                        "protect: STEAM-037 {m}: recorded class=asset-load-past-block-end \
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
        fn steam_037_passes_exactly_the_loads_that_fit(
            index in 0u32..7,
            base in 1usize..usize::MAX,
            block_size in prop_oneof![1u64..0x4000, any::<u64>()],
            offset in prop_oneof![(-64i64..0x4000), any::<i64>()],
            size in prop_oneof![1i32..0x4000, any::<i32>()],
        ) {
            let dest = base.wrapping_add_signed(offset as isize);
            let i = AssetLoad {
                index,
                block: Some(Block { base, size: block_size }),
                dest,
                size,
                deferred: 0,
            };
            let end = base as u128 + u128::from(block_size);
            let fits = size == 0
                || (size > 0 && block_size > 0 && dest >= base
                    && dest as u128 + size as u128 <= end);
            prop_assert_eq!(class(&i).is_none(), fits);
        }

        #[test]
        fn steam_037_inspect_never_panics(
            index in any::<u32>(),
            block in any::<Option<(usize, u64)>>(),
            dest in any::<usize>(),
            size in any::<i32>(),
            deferred in any::<u32>(),
        ) {
            let block = block.map(|(base, size)| Block { base, size });
            let _ = AssetStream::inspect(&AssetLoad { index, block, dest, size, deferred });
        }
    }
}
