// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;

use game_data::addr::{self, Rva};
use game_data::patches::{BytePatch, MEMORY_PATCHES, code_hash};

use super::{Image, function_entry, loaded, skip};

fn plausible_original(img: &Image, p: &BytePatch, held: &[u8]) -> bool {
    const PRIORITY_CLASSES: [u32; 5] = [0x20, 0x40, 0x80, 0x100, 0x4000];
    match (p.bytes, held) {
        ([0x90, ..], [0xE8, to @ ..]) => <[u8; 4]>::try_from(to).is_ok_and(|to| {
            let next = p.write_at.0 + held.len() as u32;
            let callee = next.wrapping_add_signed(i32::from_le_bytes(to));
            matches!(function_entry(img, callee), Ok(Some(_)))
        }),
        ([ours @ (0xB6 | 0xB7)], [theirs]) => *theirs == ours | 8,
        ([ours], [theirs]) => theirs > ours && *theirs < 0x80,
        ([_, _, _, _], held) => <[u8; 4]>::try_from(held)
            .is_ok_and(|v| PRIORITY_CLASSES.contains(&u32::from_le_bytes(v))),
        _ => false,
    }
}

/// Whether the image holds the patch, or an error if it holds neither it nor a likely original.
fn is_patched(img: &Image, p: &BytePatch) -> Result<bool, String> {
    let at = p.write_at.0;
    let bytes = |rva, len| img.bytes_at(rva, len).ok_or("not in the image");
    let before = bytes(at - p.around.before as u32, p.around.before)?;
    let after = bytes(at + p.bytes.len() as u32, p.around.after)?;
    if code_hash(before.iter().chain(after)) != p.around.hash {
        return Err(format!("{}: the code around it is not the image's", p.name));
    }
    if matches!(p.bytes, [0xB6 | 0xB7]) && before.last() != Some(&0x0F) {
        return Err(format!("{}: not the second byte of a 0F opcode", p.name));
    }
    match bytes(at, p.bytes.len())? {
        held if held == p.bytes => Ok(true),
        held if plausible_original(img, p, held) => Ok(false),
        held => Err(format!("{}: holds {held:02X?}", p.name)),
    }
}

/// Whether every patch is in the image (true) or none is (false).
fn all_patched(img: &Image) -> Result<bool, String> {
    let held: HashSet<bool> = MEMORY_PATCHES
        .iter()
        .map(|p| is_patched(img, p))
        .collect::<Result<_, _>>()?;
    let patched = held.contains(&true);
    if patched && held.contains(&false) {
        return Err(String::from("only some patches are in the image"));
    }
    let callee = |call: Rva| {
        let to = img.bytes_at(call.0 + 1, 4)?.try_into().ok()?;
        Some((call.0 + 5).wrapping_add_signed(i32::from_le_bytes(to)))
    };
    if !patched && callee(addr::SL_FIX_COM_ERROR_1) != callee(addr::SL_FIX_COM_ERROR_2) {
        return Err(String::from("the two error calls differ"));
    }
    Ok(patched)
}

#[test]
fn every_byte_patch_holds_its_bytes_over_the_expected_opcode() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let patched = all_patched(&img).unwrap_or_else(|why| panic!("{why}"));

    let start = l.bytes.as_ptr().addr();
    let offset = |p: &BytePatch| {
        let held = img.bytes_at(p.write_at.0, p.bytes.len()).expect("mapped");
        held.as_ptr().addr() - start
    };
    let error = addr::SYS_ERROR.0;
    let other: Vec<Vec<u8>> = MEMORY_PATCHES
        .iter()
        .map(|p| match p.bytes {
            ours if !patched => ours.to_vec(),
            [0x90, ..] => {
                let to = error.wrapping_sub(p.write_at.0 + 5);
                [&[0xE8][..], &to.to_le_bytes()].concat()
            }
            [b @ (0xB6 | 0xB7)] => vec![b | 8],
            [b] => vec![b + 1],
            _ => 0x80u32.to_le_bytes().to_vec(),
        })
        .collect();
    let mut copy = l.bytes.clone();
    let put = |copy: &mut Vec<u8>, p: &BytePatch, b: &[u8]| {
        let at = offset(p);
        copy[at..at + b.len()].copy_from_slice(b);
    };
    let read = |copy: &[u8]| all_patched(&Image::parse(copy).expect("still a PE image"));
    put(&mut copy, &MEMORY_PATCHES[0], &other[0]);
    assert!(read(&copy).is_err(), "control: a half-patched image passed");
    for (p, b) in MEMORY_PATCHES.iter().zip(&other) {
        put(&mut copy, p, b);
    }
    assert_eq!(read(&copy), Ok(!patched), "the other kind of dump");
    for (p, b) in MEMORY_PATCHES.iter().zip(&other) {
        put(&mut copy, p, &vec![0xCC; b.len()]);
        assert!(read(&copy).is_err(), "control: {} held junk", p.name);
        put(&mut copy, p, b);
    }
}
