// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::asset_stream as layout;
use game_data::{Memory, MemoryExt};

use crate::game::asset_stream::read_block;
use crate::hooks::Hook;
use crate::protections::steam::asset_pointer::AssetPointer;

pub type ResolveFn = unsafe extern "system" fn(usize);

pub static RESOLVE_ADDRESS: Hook<ResolveFn> = Hook::new(
    "hkLoad_ResolveAddress",
    game_data::addr::LOAD_RESOLVE_ADDRESS,
);
pub static RESOLVE_ALIAS: Hook<ResolveFn> =
    Hook::new("hkLoad_ResolveAlias", game_data::addr::LOAD_RESOLVE_ALIAS);

#[inline]
pub fn describe(
    mem: &impl Memory,
    blocks: usize,
    stored: usize,
    reads: u64,
) -> Option<AssetPointer> {
    let v = mem.u64(stored).ok()?.wrapping_sub(1);
    let index = u32::try_from(v >> layout::STORED_BLOCK_SHIFT).ok()?;
    Some(AssetPointer {
        index,
        offset: v & layout::STORED_OFFSET_MASK,
        reads,
        block: read_block(mem, blocks, index),
    })
}

#[cfg(windows)]
pub use sys::{hk_load_resolve_address, hk_load_resolve_alias};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_ptr;
    use crate::mem::DirectMemory;
    use crate::protections::{LiveTelemetry, Mode, registry, steam};
    use game_data::addr;

    const ALIAS_READS: u64 = 8;

    #[inline]
    fn observe(stored: usize, reads: u64) {
        if registry::STEAM_040.mode() == Mode::Off {
            return;
        }
        let Some(blocks) = game_ptr(addr::LOAD_STREAM_BLOCKS) else {
            return;
        };
        // SAFETY: the game reads the same value and block table on this thread.
        let mem = unsafe { DirectMemory::trusting() };
        if let Some(p) = describe(&mem, blocks.as_ptr() as usize, stored, reads) {
            steam::asset_pointer::asset_pointer(&p, &LiveTelemetry);
        }
    }

    // STEAM-040: Map files that point outside the memory they loaded.
    pub unsafe extern "system" fn hk_load_resolve_address(stored: usize) {
        let Some(original) = RESOLVE_ADDRESS.original() else {
            return;
        };
        observe(stored, 0);
        // SAFETY: trampoline call with the game's own argument.
        unsafe { original(stored) }
    }

    // STEAM-040: Map files that point outside the memory they loaded.
    pub unsafe extern "system" fn hk_load_resolve_alias(stored: usize) {
        let Some(original) = RESOLVE_ALIAS.original() else {
            return;
        };
        observe(stored, ALIAS_READS);
        // SAFETY: trampoline call with the game's own argument.
        unsafe { original(stored) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::Protection;
    use crate::protections::steam::asset_pointer::{AssetPointerClass, AssetPointers};
    use crate::protections::steam::asset_stream::Block;
    use game_data::memory::fake::FakeMemory;

    const BLOCKS: usize = 0x1000;
    const TABLE: usize = 0x2000;
    const STORED: usize = 0x3000;

    fn game(stored: u64) -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(BLOCKS, &TABLE.to_le_bytes());
        let mut table = Vec::new();
        for n in 1..=layout::BLOCKS as u64 {
            table.extend((0x10_0000 * n).to_le_bytes());
            table.extend((0x100 * n).to_le_bytes());
        }
        m.map(TABLE, &table);
        m.map(STORED, &stored.to_le_bytes());
        m
    }

    fn stored(block: u64, offset: u64) -> u64 {
        ((block << layout::STORED_BLOCK_SHIFT) | offset) + 1
    }

    #[test]
    fn a_block_past_the_table_is_never_read() {
        for n in [layout::BLOCKS as u64, layout::BLOCKS as u64 + 1, 0xFFFF] {
            let mut m = game(stored(n, 0x24));
            let end = TABLE + layout::BLOCKS * layout::BLOCK_STRIDE;
            m.map(end, &[0x11; 0x100]);
            let p = describe(&m, BLOCKS, STORED, 8);
            assert_eq!(p.map(|p| p.block), Some(None), "{n}");
        }
    }

    #[test]
    fn describe_splits_the_value_as_the_game_does() {
        for n in 0..layout::BLOCKS as u64 {
            assert_eq!(
                describe(&game(stored(n, 0x24)), BLOCKS, STORED, 8),
                Some(AssetPointer {
                    index: n as u32,
                    offset: 0x24,
                    reads: 8,
                    block: Some(Block {
                        base: 0x10_0000 * (n as usize + 1),
                        size: 0x100 * (n + 1),
                    }),
                }),
                "{n}"
            );
        }
    }

    #[test]
    fn a_pointer_is_judged_against_its_own_block() {
        let class = |v| {
            let p = describe(&game(v), BLOCKS, STORED, 0).unwrap();
            AssetPointers::inspect(&p).map(|e| e.class)
        };
        assert_eq!(class(stored(1, 0x200)), None);
        assert_eq!(
            class(stored(0, 0x200)),
            Some(AssetPointerClass::PastBlockEnd)
        );
        assert_eq!(class(stored(10, 0)), Some(AssetPointerClass::UnknownBlock));
        assert_eq!(class(0), Some(AssetPointerClass::UnknownBlock));
        assert_eq!(
            class(stored(5, layout::STORED_OFFSET_MASK - 1)),
            Some(AssetPointerClass::PastBlockEnd)
        );
    }

    #[test]
    fn a_missing_block_table_is_recorded_as_no_block() {
        for table in [0usize, 0x9_0000, usize::MAX] {
            let mut m = game(stored(5, 0));
            m.write(BLOCKS, &table.to_le_bytes());
            let p = describe(&m, BLOCKS, STORED, 0).unwrap();
            assert_eq!(
                AssetPointers::inspect(&p).map(|e| e.class),
                Some(AssetPointerClass::NoBlock)
            );
        }
    }
}
