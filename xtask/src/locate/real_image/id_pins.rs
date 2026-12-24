// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::anchors::{LOCAL_ID_BUILDER, LOCAL_SIGN_IN, STRING_HASH_64};

use super::matcher::{Insn, call_target, direct_target};
use super::{Image, function_insns, loaded, skip};

fn guests_take_the_hash(list: &[Insn], base: u64, hash: u32) -> Result<(), &'static str> {
    let hashes: Vec<usize> = (0..list.len())
        .filter(|&i| call_target(&list[i], base) == Some(hash))
        .collect();
    let [at] = hashes[..] else {
        return Err("not exactly one call to the hash");
    };
    let [store, after] = list.get(at + 1..at + 3).ok_or("the hash call is last")? else {
        return Err("the hash call is last");
    };
    if !store.text.starts_with("mov") || !store.text.ends_with("],rax") {
        return Err("the hash's result is not stored");
    }
    let controller = list
        .iter()
        .find_map(|i| i.text.strip_prefix("mov")?.trim().strip_suffix(",ecx"))
        .ok_or("the controller is not kept")?;
    let test = format!("{controller},{controller}");
    let branch = (1..at)
        .find(|&i| {
            list[i - 1].mnemonic() == "test"
                && list[i - 1].text.ends_with(&test)
                && direct_target(&list[i], "je", base) == Some(after.rva)
        })
        .ok_or("controller 0 does not skip the hash")?;
    let run = list[branch + 1].rva..=list[at].rva;
    let strays = list[branch + 1..at].iter().any(|i| {
        let m = i.mnemonic();
        m == "ret"
            || (m.starts_with('j')
                && direct_target(i, m, base).is_none_or(|t| !run.contains(&t) || t <= i.rva))
    });
    if strays {
        return Err("a guest can leave before the hash");
    }
    Ok(())
}

#[test]
fn a_guests_id_is_a_hash() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let insns = |rva| function_insns(l, &img, rva).expect("a function entry");
    let builder = insns(LOCAL_ID_BUILDER.1.0);
    assert_eq!(
        guests_take_the_hash(&builder, base, STRING_HASH_64.1.0),
        Ok(())
    );
    assert!(
        insns(LOCAL_SIGN_IN.1.0)
            .iter()
            .any(|i| call_target(i, base) == Some(LOCAL_ID_BUILDER.1.0)),
        "sign-in does not build the id there"
    );
    for other in builder.iter().filter_map(|i| call_target(i, base)) {
        if other != STRING_HASH_64.1.0 {
            assert!(
                guests_take_the_hash(&builder, base, other).is_err(),
                "{other:#x} passes for the hash"
            );
        }
    }
}
