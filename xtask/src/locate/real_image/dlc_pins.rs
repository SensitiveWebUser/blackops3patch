// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};

use game_data::anchors::{MODE_CONTENT_LOOKUP, MODE_CONTENT_OWNERSHIP};
use game_data::steam::mode_content::{CAMPAIGN, MULTIPLAYER, ZOMBIES};

use super::function_insns;
use super::matcher::{Insn, lea_rva, rip_target};

/// What a call goes to: its operand, or the slot a RIP-relative one reads.
fn callee(call: &Insn) -> Option<String> {
    let operand = || Some(call.text.split_once('\t')?.1.to_owned());
    rip_target(call).map_or_else(operand, |slot| Some(format!("{slot:#x}")))
}

fn ids_per_callee(list: &[Insn]) -> BTreeMap<String, BTreeSet<i64>> {
    const REACH: usize = 3;
    let mut out: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for (i, load) in list.iter().enumerate() {
        let Some(imm) = load.text.strip_prefix("mov\tecx,0x") else {
            continue;
        };
        let Ok(v) = i64::from_str_radix(imm.trim(), 16) else {
            continue;
        };
        let call = list
            .iter()
            .skip(i + 1)
            .take(REACH)
            .take_while(|n| !n.text.starts_with("mov\tecx,"))
            .find(|n| n.mnemonic() == "call");
        if let Some(callee) = call.and_then(callee) {
            out.entry(callee).or_default().insert(v);
        }
    }
    out
}

#[test]
fn the_mode_content_app_ids_are_the_ones_the_game_checks() {
    image_or_skip!(l, img);
    let list = function_insns(l, &img, MODE_CONTENT_OWNERSHIP.0).expect("ownership check");
    let groups = ids_per_callee(&list);
    let ids = |shift: i64| -> BTreeSet<i64> {
        [CAMPAIGN, MULTIPLAYER, ZOMBIES]
            .into_iter()
            .map(|v| i64::from(v) + shift)
            .collect()
    };
    let has = |want: &BTreeSet<i64>| groups.values().any(|g| g == want);
    assert!(has(&ids(0)), "the ownership calls pass {groups:?}");
    for shift in [-1, 1] {
        assert!(!has(&ids(shift)), "control: ids shifted by {shift} matched");
    }
}

const TABLE_MULTIPLAYER: usize = 2;
const TABLE_CAMPAIGN: usize = 3;
const TABLE_ZOMBIES: usize = 4;

#[test]
fn each_mode_content_app_id_is_its_modes_entry() {
    image_or_skip!(l, img);
    let list = function_insns(l, &img, MODE_CONTENT_LOOKUP.0).expect("mode lookup");
    let table = lea_rva(&list, "rcx", img.image_base()).expect("the lookup's table");
    let entry = |i: usize| -> i32 {
        let at = u32::try_from(i * 4).ok().and_then(|o| table.checked_add(o));
        let b = at.and_then(|a| img.raw(a, 4)).expect("table entry");
        i32::from_le_bytes(b.try_into().expect("four bytes"))
    };
    let rows = [
        (TABLE_MULTIPLAYER, MULTIPLAYER),
        (TABLE_CAMPAIGN, CAMPAIGN),
        (TABLE_ZOMBIES, ZOMBIES),
    ];
    for (i, id) in rows {
        assert_eq!(entry(i), id, "entry {i}");
    }
}
