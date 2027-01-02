// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::anchors::{ASSET_BLOCK_ALLOC, ASSET_BLOCK_PUSH, FASTFILE_LOADER};
use game_data::layout::asset_stream::{
    BLOCK_BASE, BLOCK_NAMES, BLOCK_SIZE, BLOCK_STRIDE, BLOCKS, DEFERRED_MAX, STORED_BLOCK_SHIFT,
    STORED_OFFSET_MASK, is_deferred, is_filled_by_loads,
};

use super::matcher::{
    Expect, access, calls_to, direct_target, hex_after, imm, rip, rip_rva, row, via,
};
use super::{Image, controls_miss, function_insns, jump_table, rows_hold};

const DEFERRED_ENTRY: u32 = 0x10;

pub(super) fn rows(delta: u32) -> Vec<Expect> {
    let load = f!(LOAD_STREAM);
    let d = delta as usize;
    let list = addr::LOAD_STREAM_BLOCKS.0 + 8;
    let resolvers = [f!(LOAD_RESOLVE_ADDRESS), f!(LOAD_RESOLVE_ALIAS)];
    let stored = resolvers.into_iter().flat_map(|resolver| {
        [
            row(
                resolver,
                rip(addr::LOAD_STREAM_BLOCKS, delta),
                "the block table",
            ),
            row(
                resolver,
                imm("movabs", STORED_OFFSET_MASK - u64::from(delta)),
                "the offset's bits",
            ),
            row(
                resolver,
                imm("shr", u64::from(STORED_BLOCK_SHIFT + delta)),
                "the block number's bits",
            ),
        ]
    });
    let loads = vec![
        row(
            load,
            rip(addr::LOAD_STREAM_INDEX, delta),
            "the current block",
        ),
        row(
            load,
            rip(addr::LOAD_STREAM_DEFERRED, delta),
            "the count of put-off loads",
        ),
        row(
            load,
            access("QWORD", list as usize + d),
            "the list of put-off loads",
        ),
        row(
            ASSET_BLOCK_PUSH,
            rip(
                addr::LOAD_STREAM_BLOCKS,
                8 + (DEFERRED_MAX + delta) * DEFERRED_ENTRY + 4,
            ),
            "the block stack's depth, just past the list's last entry",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            via("QWORD", "rsi", BLOCK_BASE + d),
            "a block's memory",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            via("QWORD", "rsi", BLOCK_SIZE + d),
            "a block's size",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            imm("add", (BLOCK_STRIDE + d) as u64),
            "the block stride",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            imm("cmp", (BLOCKS + d) as u64),
            "the number of blocks",
        ),
    ];
    loads.into_iter().chain(stored).collect()
}

fn load_switch(l: &super::Loaded, img: &Image) -> (Vec<u32>, u32) {
    let list = function_insns(l, img, addr::LOAD_STREAM.0).expect("the stream loader");
    let at = list
        .iter()
        .position(|i| i.mnemonic() == "ja")
        .expect("the switch's range check");
    let last = hex_after(&list[at - 1].text, ",0x").expect("the last case");
    let rva = |a: u64| u32::try_from(a).expect("an RVA");
    let default = direct_target(&list[at], "ja", img.image_base()).expect("the default case");
    let table = list
        .iter()
        .find_map(|i| hex_after(&i.text, "*4+0x"))
        .map(rva)
        .expect("the jump table");
    let cases = jump_table(img, table, rva(last) as usize + 1).expect("the cases");
    (cases, default)
}

#[test]
fn asset_stream_layout_agrees_with_the_loader() {
    image_or_skip!(l, img);
    rows_hold(l, &img, &rows(0), "asset stream");
    controls_miss(l, &img, &rows(1));

    let base = img.image_base();
    let driver = function_insns(l, &img, FASTFILE_LOADER.1.0).expect("the driver");
    for callee in [addr::LOAD_STREAM, ASSET_BLOCK_ALLOC.1, ASSET_BLOCK_PUSH.1] {
        assert!(
            !calls_to(&driver, callee, base).is_empty(),
            "the driver does not call 0x{:X}",
            callee.0
        );
    }
}

#[test]
fn asset_loads_write_to_the_blocks_the_rule_checks() {
    image_or_skip!(l, img);
    let (cases, default) = load_switch(l, &img);
    let [read, cleared, _, deferred, _, _, _, reserve, streamer] = cases[..] else {
        panic!("{} cases", cases.len());
    };
    let writes = [read, cleared, deferred];
    for other in [reserve, streamer, default] {
        assert!(!writes.contains(&other));
    }
    for index in 0..u32::try_from(BLOCK_NAMES.len()).expect("fits") {
        let case = cases.get(index as usize).copied().unwrap_or(default);
        assert_eq!(writes.contains(&case), is_filled_by_loads(index), "{index}");
        assert_eq!(case == deferred, is_deferred(index), "{index}");
    }
    let names = function_insns(l, &img, ASSET_BLOCK_ALLOC.1.0).expect("the allocator");
    let base = img.image_base();
    let listed = names
        .iter()
        .filter(|i| i.mnemonic() == "lea")
        .filter_map(|i| rip_rva(i, base))
        .any(|table| {
            (0u32..).zip(BLOCK_NAMES).all(|(i, n)| {
                img.ptr_at(table + i * 8).and_then(|p| img.c_str(p)) == Some(n.as_bytes())
            })
        });
    assert!(listed, "no table lists the block names");
}
