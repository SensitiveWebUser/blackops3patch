// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::asset_stream as layout;
use game_data::{Memory, MemoryExt};

use crate::hooks::Hook;
use crate::protections::steam::asset_stream::{AssetLoad, Block};

pub type LoadStreamFn = unsafe extern "system" fn(u8, usize, i32) -> u8;

pub static LOAD_STREAM: Hook<LoadStreamFn> =
    Hook::new("hkLoad_Stream", game_data::addr::LOAD_STREAM);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct StreamState {
    pub index: usize,
    pub deferred: usize,
    pub blocks: usize,
}

#[inline]
pub fn describe(
    mem: &impl Memory,
    state: &StreamState,
    at_stream_start: u8,
    dest: usize,
    size: i32,
) -> Option<AssetLoad> {
    if at_stream_start == 0 || size == 0 {
        return None;
    }
    let index = mem.u32(state.index).ok()?;
    if !layout::is_filled_by_loads(index) {
        return None;
    }
    let block = || {
        let table = mem.ptr(state.blocks).ok().filter(|&t| t != 0)?;
        let at = usize::try_from(index)
            .ok()?
            .checked_mul(layout::BLOCK_STRIDE)?
            .checked_add(table)?;
        Some(Block {
            base: mem.ptr(at.checked_add(layout::BLOCK_BASE)?).ok()?,
            size: mem.u64(at.checked_add(layout::BLOCK_SIZE)?).ok()?,
        })
    };
    Some(AssetLoad {
        index,
        block: block(),
        dest,
        size,
        deferred: mem.u32(state.deferred).ok()?,
    })
}

#[cfg(windows)]
pub use sys::hk_load_stream;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_ptr;
    use crate::mem::DirectMemory;
    use crate::protections::{LiveTelemetry, Mode, registry, steam};
    use game_data::addr;

    fn state() -> Option<StreamState> {
        let at = |rva| game_ptr(rva).map(|p| p.as_ptr() as usize);
        Some(StreamState {
            index: at(addr::LOAD_STREAM_INDEX)?,
            deferred: at(addr::LOAD_STREAM_DEFERRED)?,
            blocks: at(addr::LOAD_STREAM_BLOCKS)?,
        })
    }

    // STEAM-037: Map files that load more data than they asked memory for.
    pub unsafe extern "system" fn hk_load_stream(at_start: u8, dest: usize, size: i32) -> u8 {
        let Some(original) = LOAD_STREAM.original() else {
            return 0;
        };
        if at_start != 0
            && size != 0
            && registry::STEAM_037.mode() != Mode::Off
            && let Some(state) = state()
        {
            // SAFETY: the game reads the same globals and block table on this thread.
            let mem = unsafe { DirectMemory::trusting() };
            if let Some(load) = describe(&mem, &state, at_start, dest, size) {
                steam::asset_stream::asset_load(&load, &LiveTelemetry);
            }
        }
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(at_start, dest, size) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Slot;
    use crate::protections::steam::asset_stream::{AssetStream, AssetStreamClass};
    use crate::protections::{InputClass, Protection};
    use game_data::Unreadable;

    const AT: usize = 0x1_0000;
    const TABLE: usize = AT + 0x20;
    const STATE: StreamState = StreamState {
        index: AT,
        deferred: AT + 4,
        blocks: AT + 8,
    };

    struct Mapped(Vec<u8>);

    impl Memory for Mapped {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
            let from = addr.checked_sub(AT).ok_or(Unreadable { addr })?;
            let src = self
                .0
                .get(from..from + out.len())
                .ok_or(Unreadable { addr })?;
            out.copy_from_slice(src);
            Ok(())
        }
    }

    fn loader(index: u32, deferred: u32, table: usize) -> Mapped {
        let mut m = Vec::new();
        m.extend(index.to_le_bytes());
        m.extend(deferred.to_le_bytes());
        m.extend(table.to_le_bytes());
        m.resize(TABLE - AT, 0);
        for n in 1..=layout::BLOCKS as u64 {
            m.extend((0x10_0000 * n).to_le_bytes());
            m.extend((0x100 * n).to_le_bytes());
        }
        Mapped(m)
    }

    #[test]
    fn describe_reads_the_current_block() {
        for index in 0..7u32 {
            let n = index as usize + 1;
            assert_eq!(
                describe(&loader(index, 9, TABLE), &STATE, 1, 0x1234, 8),
                Some(AssetLoad {
                    index,
                    block: Some(Block {
                        base: 0x10_0000 * n,
                        size: 0x100 * n as u64,
                    }),
                    dest: 0x1234,
                    size: 8,
                    deferred: 9,
                })
            );
        }
    }

    #[test]
    fn describe_skips_calls_that_write_nothing() {
        let m = loader(5, 0, TABLE);
        assert_eq!(describe(&m, &STATE, 0, 0, i32::MAX), None);
        assert_eq!(describe(&m, &STATE, 1, 0, 0), None);
        for index in [7, 8, 9, 10, u32::MAX] {
            assert_eq!(
                describe(&loader(index, 0, TABLE), &STATE, 1, 0, 8),
                None,
                "{index}"
            );
        }
    }

    #[test]
    fn a_missing_block_table_is_recorded_as_no_block() {
        for table in [0, 0x9_0000, usize::MAX] {
            let load = describe(&loader(5, 0, table), &STATE, 1, 0x10_0000, 8).unwrap();
            assert_eq!(load.block, None);
            assert_eq!(
                AssetStream::inspect(&load).map(|e| e.class.name()),
                Some(AssetStreamClass::NoBlock.name())
            );
        }
    }

    #[test]
    fn a_load_is_judged_against_its_own_block_not_a_neighbour() {
        let class = |index, dest, size| {
            let load = describe(&loader(index, 0, TABLE), &STATE, 1, dest, size).unwrap();
            AssetStream::inspect(&load).map(|e| e.class)
        };
        assert_eq!(class(5, 0x60_0000, 0x600), None);
        assert_eq!(
            class(5, 0x60_0000, 0x601),
            Some(AssetStreamClass::PastBlockEnd)
        );
        assert_eq!(class(5, 0x70_0000, 8), Some(AssetStreamClass::OutsideBlock));
        assert_eq!(class(6, 0x70_0000, 8), None);
    }

    #[test]
    fn the_hook_targets_the_stream_loader_and_is_not_protective() {
        assert_eq!(LOAD_STREAM.target(), game_data::addr::LOAD_STREAM);
        assert!(!Slot::protective(&LOAD_STREAM));
    }
}
