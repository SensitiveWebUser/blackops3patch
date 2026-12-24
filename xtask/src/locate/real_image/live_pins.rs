// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::live::{USER_NAME_ASCII_ONLY, system_info};

use super::matcher::{Insn, call_setup, call_target, sets};
use super::{Image, disasm, function_insns, loaded, skip};

#[test]
fn the_user_name_hook_passes_the_games_ascii_only_flag() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let list = function_insns(l, &img, addr::LIVE_USER_GET_NAME.0).expect("user-name getter");
    let at = list
        .iter()
        .position(|i| call_target(i, base) == Some(addr::LIVE_BASE_USER_GET_NAME.0))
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
    let count = usize::try_from(last).ok()?.checked_add(1)?;
    let bytes = img.bytes_at(table, count.checked_mul(4)?)?;
    Some(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect(),
    )
}

fn case_block(l: &super::Loaded, img: &Image, at: u32, cases: &[u32]) -> Vec<Insn> {
    const WINDOW: u32 = 0x200;
    let end = cases
        .iter()
        .copied()
        .filter(|&t| t > at)
        .min()
        .unwrap_or(at.saturating_add(WINDOW));
    disasm(l, img, at, end.saturating_sub(at))
        .into_iter()
        .filter(|i| i.rva < end)
        .collect()
}

fn formats_the_build_number(block: &[Insn]) -> bool {
    block
        .iter()
        .any(|i| i.mnemonic() == "imul" && i.text.ends_with(",0x2710"))
}

#[test]
fn the_system_info_hook_replaces_the_version_case() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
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
        .filter(|(_, t)| formats_the_build_number(&case_block(l, &img, **t, &cases)))
        .map(|(k, _)| k)
        .collect();
    assert_eq!(
        marked,
        [version],
        "the version case is not the only build-number case"
    );
}
