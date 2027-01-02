// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::live::{USER_NAME_ASCII_ONLY, system_info};

use super::matcher::{Insn, call_from, call_setup, sets};
use super::{Image, function_insns, jump_table};

#[test]
fn the_user_name_hook_passes_the_games_ascii_only_flag() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let list = function_insns(l, &img, addr::LIVE_USER_GET_NAME.0).expect("user-name getter");
    let at = call_from(&list, 0, addr::LIVE_BASE_USER_GET_NAME, base)
        .expect("the getter calls the base getter");
    let setup = call_setup(&list, at);
    let flag = u64::from(USER_NAME_ASCII_ONLY);
    assert!(
        sets(setup, "r8b", flag),
        "the base call's flag is not {flag}"
    );
    for off in [flag.wrapping_sub(1), flag.wrapping_add(1)] {
        assert!(!sets(setup, "r8b", off), "control: flag {off} matched");
    }
}

fn system_info_cases(list: &[Insn], img: &Image, last: i32) -> Option<Vec<u32>> {
    let bound = format!("cmp\tebx,{last:#x}");
    list.iter().find(|i| i.text == bound)?;
    let table = list.iter().find_map(|i| {
        let t = i.text.strip_prefix("mov\tecx,DWORD PTR [rdx+rbx*4+0x")?;
        u32::from_str_radix(t.strip_suffix(']')?, 16).ok()
    })?;
    jump_table(img, table, usize::try_from(last).ok()?.checked_add(1)?)
}

/// The function's instructions from `at` up to its next case.
fn case_block<'a>(list: &'a [Insn], at: u32, cases: &[u32]) -> impl Iterator<Item = &'a Insn> {
    const WINDOW: u32 = 0x200;
    let starts = list.iter().any(|i| i.rva == at);
    assert!(starts, "no instruction of the function starts at {at:#x}");
    let end = cases
        .iter()
        .copied()
        .filter(|&t| t > at)
        .min()
        .unwrap_or(at.saturating_add(WINDOW));
    list.iter().filter(move |i| (at..end).contains(&i.rva))
}

fn formats_the_build_number<'a>(mut block: impl Iterator<Item = &'a Insn>) -> bool {
    block.any(|i| i.mnemonic() == "imul" && i.text.ends_with(",0x2710"))
}

#[test]
fn the_system_info_hook_replaces_the_version_case() {
    image_or_skip!(l, img);
    let list = function_insns(l, &img, addr::LIVE_SYSTEM_INFO.0).expect("system info");
    let cases = system_info_cases(&list, &img, system_info::LAST).expect("the info-type switch");
    for off in [system_info::LAST - 1, system_info::LAST + 1] {
        assert!(
            system_info_cases(&list, &img, off).is_none(),
            "control: bound {off} matched"
        );
    }
    let version = usize::try_from(system_info::VERSION).expect("a case index");
    let marked: Vec<usize> = cases
        .iter()
        .enumerate()
        .filter(|(_, t)| formats_the_build_number(case_block(&list, **t, &cases)))
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        marked,
        [version],
        "the version case is not the only build-number case"
    );
}
