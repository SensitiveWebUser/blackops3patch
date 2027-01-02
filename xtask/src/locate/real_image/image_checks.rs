// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Kind, Rva};
use game_data::anchors::LUA_ENUM_REGISTRAR;
use game_data::patches::MEMORY_PATCHES;

use super::matcher::{Insn, direct_target, leaves_the_run};
use super::{
    MAX_INSN_LEN, Site, chunks_by_root, disasm, function_entry, insns, is_boundary, none_off,
    undecodable,
};

const HOOK_LEN: u32 = 5;

fn insn_end(list: &[Insn], i: usize) -> Option<u32> {
    list.get(i.checked_add(1)?).map(|n| n.rva)
}

fn mid_instruction_patch(rva: Rva) -> bool {
    MEMORY_PATCHES
        .iter()
        .any(|p| p.write_at == rva && p.write_at != p.protect_at)
        || [
            addr::PROCESS_PRIORITY_PATCH_1,
            addr::PROCESS_PRIORITY_PATCH_2,
            addr::MOVZX_PATCH_1,
            addr::MOVZX_PATCH_2,
            addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        ]
        .contains(&rva)
}

#[test]
fn every_address_entry_lands_on_its_kind() {
    image_or_skip!(l, img);
    let mut bad = Vec::new();
    for e in addr::ALL {
        let rva = e.rva.0;
        let Some((section, exec)) = img.section_at(rva) else {
            bad.push(format!("{}: 0x{rva:X} is in no section", e.name));
            continue;
        };
        let why = match e.kind {
            Kind::Hook | Kind::Function if !exec => Some(String::from("not in executable code")),
            Kind::Hook | Kind::Function => function_entry(&img, rva).err(),
            Kind::Data | Kind::SteamInterface if exec => {
                Some(format!("in executable section {:?}", section.name))
            }
            Kind::SteamInterface if !rva.is_multiple_of(8) => {
                Some(String::from("not pointer-aligned"))
            }
            Kind::Data | Kind::SteamInterface => None,
            Kind::CodeSite if !exec => Some(String::from("not in executable code")),
            Kind::CodeSite if mid_instruction_patch(e.rva) => None,
            Kind::CodeSite => match img.site(rva) {
                Site::Code { chunk, .. } if img.encrypted(rva).is_none() => {
                    (!is_boundary(l, &img, chunk.begin, rva))
                        .then(|| String::from("not an instruction start"))
                }
                _ => None,
            },
        };
        if let Some(why) = why {
            bad.push(format!("{} ({:?}) at 0x{rva:X}: {why}", e.name, e.kind));
        }
    }
    none_off(&bad, "entries");
}

/// A jump or call in the function at `entry` that lands inside the bytes a hook there replaces.
fn lands_in_hook(list: &[Insn], entry: u32, base: u64) -> Option<&Insn> {
    list.iter().find(|i| {
        direct_target(i, i.mnemonic(), base)
            .is_some_and(|to| (entry + 1..entry + HOOK_LEN).contains(&to))
    })
}

#[test]
fn a_loop_into_the_hooked_bytes_is_found() {
    let lands = |text: &str| {
        let text = text.to_owned();
        lands_in_hook(&[Insn { rva: 0x40, text }], 0x10, 0x1000).is_some()
    };
    for inside in ["jmp\t0x1011", "jne\t0x1014", "loop\t0x1012"] {
        assert!(lands(inside), "{inside}");
    }
    for outside in ["jmp\t0x1010", "jne\t0x1015", "jmp\trax"] {
        assert!(!lands(outside), "{outside}");
    }
}

#[test]
fn every_hook_target_is_a_hookable_function_entry() {
    image_or_skip!(l, img);
    let mut bad = Vec::new();
    for e in addr::ALL.iter().filter(|e| e.kind == Kind::Hook) {
        let rva = e.rva.0;
        let chunk = match function_entry(&img, rva) {
            Ok(c) => c,
            Err(why) => {
                bad.push(format!("{}: {why}", e.name));
                continue;
            }
        };
        if chunk.is_some_and(|c| c.end - c.begin < HOOK_LEN) {
            bad.push(format!("{}: function shorter than a 5-byte jump", e.name));
            continue;
        }
        let list = disasm(l, &img, rva, 16);
        if list.is_empty() {
            bad.push(format!("{}: nothing decodes", e.name));
            continue;
        }
        for (i, insn) in list.iter().enumerate() {
            if insn.rva >= rva + HOOK_LEN {
                break;
            }
            if undecodable(&insn.text) || leaves_the_run(insn.mnemonic()) {
                bad.push(format!(
                    "{}: `{}` within the first 5 bytes",
                    e.name,
                    insn.mnemonic()
                ));
                break;
            }
            if let (Some(c), Some(n)) = (chunk, insn_end(&list, i))
                && n > c.end
            {
                bad.push(format!("{}: prologue runs past the function", e.name));
            }
        }
        let whole = insns(l, &img, (e.name, e.rva));
        if let Some(i) = lands_in_hook(&whole, rva, img.image_base()) {
            bad.push(format!(
                "{}: `{}` at 0x{:X} lands within the first 5 bytes",
                e.name,
                i.mnemonic(),
                i.rva
            ));
        }
        if let Site::Code { chunk: next, .. } = img.site(rva + HOOK_LEN - 1)
            && next.begin != rva
        {
            bad.push(format!(
                "{}: another function starts inside the patch",
                e.name
            ));
        }
    }
    none_off(&bad, "hook targets");
}

#[test]
fn a_long_function_is_read_to_the_end_of_its_last_chunk() {
    image_or_skip!(l, img);
    let chunks = &chunks_by_root(&img)[&LUA_ENUM_REGISTRAR.1.0];
    let end = chunks.iter().map(|c| c.end).max().expect("a chunk");
    let list = insns(l, &img, LUA_ENUM_REGISTRAR);
    let last = list.iter().map(|i| i.rva).max().expect("an instruction");
    assert!((1..=MAX_INSN_LEN).contains(&(end - last)));
}

fn dsound_import_ordinals(bytes: &[u8]) -> Vec<u16> {
    let pe = pe::Pe::parse(bytes, pe::Layout::File).expect("BO3P_EXE is not a PE image");
    let dsound: Vec<_> = pe
        .imports()
        .expect("import directory")
        .into_iter()
        .filter(|i| {
            i.dll
                .eq_ignore_ascii_case(contracts::files::PROXY_DLL.as_bytes())
        })
        .collect();
    assert_eq!(dsound.len(), 1, "one DSOUND.dll import descriptor");
    dsound
        .into_iter()
        .flat_map(|i| i.functions)
        .map(|f| match f {
            pe::ImportedFunction::Ordinal(o) => o,
            pe::ImportedFunction::Name(_) => {
                panic!("the game imports DSOUND.dll by name too; pin those names")
            }
        })
        .collect()
}

#[test]
fn the_game_binds_the_proxy_by_ordinal_to_direct_sound_create8() {
    image_or_skip!(l, _img);
    let ordinals = dsound_import_ordinals(&l.bytes);
    assert_eq!(ordinals.len(), 1, "the game imports one DSOUND.dll ordinal");
    let names: Vec<&str> = contracts::exports::DSOUND_EXPORTS
        .iter()
        .filter(|(o, _)| ordinals.contains(o))
        .map(|(_, n)| *n)
        .collect();
    assert_eq!(names, ["DirectSoundCreate8"]);
    let mut alphabetical: Vec<&str> = contracts::exports::DSOUND_EXPORTS
        .iter()
        .map(|(_, n)| *n)
        .collect();
    alphabetical.sort_unstable();
    let by_name = ordinals
        .first()
        .and_then(|o| alphabetical.get(usize::from(*o).checked_sub(1)?));
    assert_ne!(by_name, Some(&"DirectSoundCreate8"));
}

#[test]
fn the_address_check_windows_hold_every_game_address() {
    image_or_skip!(img);
    assert_eq!(img.image_base(), contracts::game_build::IMAGE_BASE);
    let image = crate::source_checks::address_image();
    for e in addr::ALL.iter().filter(|e| u128::from(e.rva.0) >= 0x1_0000) {
        let rva = u128::from(e.rva.0);
        assert!(image.holds(rva), "{}: RVA outside the window", e.name);
        assert!(
            image.holds(u128::from(img.image_base()) + rva),
            "{}: absolute address outside the window",
            e.name
        );
    }
}
