// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::anchors::{ASSET_BLOCK_ALLOC, ASSET_BLOCK_PUSH, FASTFILE_LOADER};
use game_data::layout::asset_stream::{
    BLOCK_BASE, BLOCK_NAMES, BLOCK_SIZE, BLOCK_STRIDE, BLOCKS, DEFERRED_MAX, STORED_BLOCK_SHIFT,
    STORED_OFFSET_MASK, is_deferred, is_filled_by_loads,
};

use super::matcher::{Expect, Shows, call_target};
use super::{Image, check, function_insns, hex_after, loaded, skip};

const DEFERRED_ENTRY: u32 = 0x10;

fn rows(delta: u32) -> Vec<Expect> {
    let load = ("LOAD_STREAM", addr::LOAD_STREAM);
    let d = delta as usize;
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let rip = |target, plus| Shows::Rip { target, plus };
    let list = addr::LOAD_STREAM_BLOCKS.0 + 8;
    let resolvers = [
        ("LOAD_RESOLVE_ADDRESS", addr::LOAD_RESOLVE_ADDRESS),
        ("LOAD_RESOLVE_ALIAS", addr::LOAD_RESOLVE_ALIAS),
    ];
    let stored = resolvers.into_iter().flat_map(|resolver| {
        [
            row(
                resolver,
                rip(addr::LOAD_STREAM_BLOCKS, delta),
                "the block table",
            ),
            row(
                resolver,
                Shows::Imm {
                    mnemonic: "movabs",
                    imm: STORED_OFFSET_MASK - u64::from(delta),
                },
                "the offset's bits",
            ),
            row(
                resolver,
                Shows::Imm {
                    mnemonic: "shr",
                    imm: u64::from(STORED_BLOCK_SHIFT + delta),
                },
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
            Shows::Access {
                width: "QWORD",
                disp: list as usize + d,
                imm: None,
            },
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
            Shows::Via {
                op: "QWORD",
                base: "rsi",
                disp: BLOCK_BASE + d,
            },
            "a block's memory",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            Shows::Via {
                op: "QWORD",
                base: "rsi",
                disp: BLOCK_SIZE + d,
            },
            "a block's size",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            Shows::Imm {
                mnemonic: "add",
                imm: (BLOCK_STRIDE + d) as u64,
            },
            "the block stride",
        ),
        row(
            ASSET_BLOCK_ALLOC,
            Shows::Imm {
                mnemonic: "cmp",
                imm: (BLOCKS + d) as u64,
            },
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
    let default = rva(hex_after(&list[at].text, "0x").expect("target") - img.image_base());
    let table = list
        .iter()
        .find_map(|i| hex_after(&i.text, "*4+0x"))
        .map(rva)
        .expect("the jump table");
    let cases = (0..=rva(last))
        .map(|i| {
            let b = img.bytes_at(table + i * 4, 4).expect("a table entry");
            u32::from_le_bytes(b.try_into().expect("4 bytes"))
        })
        .collect();
    (cases, default)
}

#[test]
fn asset_stream_layout_agrees_with_the_loader() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let bad = check(l, &img, &rows(0));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let off = rows(1);
    assert_eq!(check(l, &img, &off).len(), off.len(), "a control matched");

    let base = img.image_base();
    let driver = function_insns(l, &img, FASTFILE_LOADER.1.0).expect("the driver");
    for callee in [addr::LOAD_STREAM, ASSET_BLOCK_ALLOC.1, ASSET_BLOCK_PUSH.1] {
        assert!(
            driver
                .iter()
                .any(|i| call_target(i, base) == Some(callee.0)),
            "the driver does not call 0x{:X}",
            callee.0
        );
    }
}

#[test]
fn asset_loads_write_to_the_blocks_the_rule_checks() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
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
    let ptr_at = |rva: u32| {
        let b = img.bytes_at(rva, 8)?;
        let va = u64::from_le_bytes(b.try_into().ok()?);
        u32::try_from(va.checked_sub(base)?).ok()
    };
    let is_name = |rva: u32, want: &str| {
        img.bytes_at(rva, want.len() + 1)
            .is_some_and(|b| b.split_last() == Some((&0, want.as_bytes())))
    };
    let listed = names
        .iter()
        .filter(|i| i.mnemonic() == "lea")
        .filter_map(|i| hex_after(&i.text, "# 0x")?.checked_sub(base))
        .filter_map(|a| u32::try_from(a).ok())
        .any(|table| {
            (0u32..)
                .zip(BLOCK_NAMES)
                .all(|(i, n)| ptr_at(table + i * 8).is_some_and(|p| is_name(p, n)))
        });
    assert!(listed, "no table lists the block names");
}
