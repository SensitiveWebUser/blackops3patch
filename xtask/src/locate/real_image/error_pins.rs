// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;
use std::sync::Arc;

use game_data::addr::{self, Rva};

use super::function_insns;
use super::matcher::{Insn, call_target, jmp_target, rip, shows};
use super::return_checks::{Scan, checks_its_return_address, unwound_sections};

#[test]
fn the_runtime_error_redirect_target_accepts_a_foreign_return_address() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let unwound = unwound_sections(&img);
    let target = addr::SCRVM_RUNTIME_ERROR.0;
    let error = addr::SCRVM_ERROR.0;
    let tail_jumps_to = |to: u32| {
        function_insns(l, &img, target)
            .expect("the redirect target is a function")
            .iter()
            .any(|i| jmp_target(i, base) == Some(to))
    };
    assert!(tail_jumps_to(error), "no tail jump to the error routine");
    assert!(
        !tail_jumps_to(error + 1),
        "control: an off-by-one target matched"
    );
    for rva in [target, error] {
        assert!(
            matches!(
                checks_its_return_address(l, &img, &unwound, rva),
                Scan::Checked(false)
            ),
            "0x{rva:X} checks its return address or cannot be scanned"
        );
    }
    let checked = addr::RETURN_CHECKED[0].0;
    assert!(
        matches!(
            checks_its_return_address(l, &img, &unwound, checked),
            Scan::Checked(true)
        ),
        "control: a known return-checked function scanned clean"
    );
}

#[test]
fn sys_error_format_buffers_are_the_games() {
    image_or_skip!(l, img);
    let base = img.image_base();
    let passes = |list: &[Insn], target: Rva| {
        list.windows(2).any(|w| {
            w[0].mnemonic() == "lea"
                && w[0].text.contains("rcx,")
                && shows(&w[0], &rip(target, 0), base)
                && call_target(&w[1], base) == Some(addr::SYS_ERROR.0)
        })
    };
    let insns = function_insns(l, &img, addr::SYS_ERROR.0).expect("Sys_Error is a function");
    let reraises = |target: Rva| passes(&insns, target);
    assert!(
        reraises(addr::SYS_ERROR_REQUESTED_MESSAGE),
        "Sys_Error does not re-raise the requested message as its format"
    );
    assert!(
        !reraises(Rva(addr::SYS_ERROR_REQUESTED_MESSAGE.0 + 1)),
        "control: an off-by-one buffer matched"
    );
    assert!(
        !reraises(addr::COM_ERROR_MESSAGE),
        "control: the other buffer matched the re-raise"
    );
    let message = addr::COM_ERROR_MESSAGE;
    let readers: Vec<Arc<[Insn]>> = img
        .disp32_sites(&HashSet::from([message.0]))
        .into_values()
        .flatten()
        .filter_map(|site| img.function_of(site))
        .collect::<HashSet<_>>()
        .into_iter()
        .filter_map(|f| function_insns(l, &img, f).ok())
        .collect();
    let lands = |target: Rva| readers.iter().any(|list| passes(list, target));
    assert!(
        lands(message),
        "no function passes the Com_Error message to Sys_Error as its format"
    );
    assert!(
        !lands(Rva(message.0 + 1)),
        "control: an off-by-one message matched"
    );
}
