// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::{self, Rva};
use game_data::exceptions::{REDIRECTS, RedirectAction, Reg};

use super::super::redirects::{Verdict, describe_verdict};
use super::{
    Image, Insn, LEAF_WINDOW, Loaded, Site, disasm, is_boundary, loaded, skip, undecodable,
};

const LEAF_ROWS: &[Rva] = &[addr::CHARACTER_INDEX_CRASH];

fn insn_at(l: &Loaded, img: &Image, rva: u32) -> Option<Insn> {
    disasm(l, img, rva, 16)
        .into_iter()
        .next()
        .filter(|i| i.rva == rva && !undecodable(&i.text))
}

fn memory_operand(text: &str) -> Option<&str> {
    let inner = text.split_once('[')?.1.split_once(']')?.0;
    (!inner.contains("rip")).then_some(inner)
}

fn direct_branch_target(insn: &Insn, base: u64) -> Option<u32> {
    if !insn.mnemonic().starts_with('j') || insn.mnemonic() == "jmp" {
        return None;
    }
    let t = insn.text.split_whitespace().nth(1)?.strip_prefix("0x")?;
    u32::try_from(u64::from_str_radix(t, 16).ok()?.checked_sub(base)?).ok()
}

fn moves_rsp(insn: &Insn) -> bool {
    let m = insn.mnemonic();
    matches!(m, "push" | "pop" | "call" | "enter" | "leave")
        || insn
            .text
            .split_whitespace()
            .nth(1)
            .is_some_and(|ops| ops.starts_with("rsp,") || ops == "rsp")
}

fn leaf_problem(l: &Loaded, img: &Image, fault: u32, resume: u32) -> Option<String> {
    if img.function_of(fault).is_some() || img.function_of(resume).is_some() {
        return Some(String::from("a leaf row inside a .pdata function"));
    }
    let Some(span) = resume
        .checked_sub(fault)
        .filter(|s| (1..LEAF_WINDOW).contains(s))
    else {
        return Some(String::from(
            "the resume is not after the fault within the leaf window",
        ));
    };
    let list = disasm(l, img, fault, span.saturating_add(1));
    let Some(end) = list.iter().position(|i| i.rva == resume) else {
        return Some(format!("resume 0x{resume:X} is not an instruction start"));
    };
    let body = list.get(..end)?;
    if let Some(i) = body.iter().find(|i| {
        undecodable(&i.text) || super::matcher::leaves_the_run(i.mnemonic()) || moves_rsp(i)
    }) {
        return Some(format!(
            "0x{:X} `{}` lies between fault and resume",
            i.rva, i.text
        ));
    }
    let base = img.image_base();
    (!body
        .iter()
        .any(|i| direct_branch_target(i, base) == Some(resume)))
    .then(|| String::from("no branch between fault and resume reaches the resume"))
}

fn jump_problem(l: &Loaded, img: &Image, fault: u32, resume: u32) -> Option<String> {
    let boundary = |chunk: u32, rva: u32| Some(is_boundary(l, img, chunk, rva));
    match img.check_pair(fault, resume, &boundary) {
        Verdict::SameFunction | Verdict::SameChainedRoot => None,
        Verdict::Unverifiable(_) if LEAF_ROWS.contains(&Rva(fault)) => {
            leaf_problem(l, img, fault, resume)
        }
        v => Some(describe_verdict(&v)),
    }
}

fn fault_problem(l: &Loaded, img: &Image, fault: u32) -> Option<String> {
    if let Site::Code { chunk, .. } = img.site(fault)
        && !is_boundary(l, img, chunk.begin, fault)
    {
        return Some(String::from("not an instruction start in its function"));
    }
    match insn_at(l, img, fault) {
        Some(i) if memory_operand(&i.text).is_some() => None,
        Some(i) => Some(format!("`{}` dereferences no register", i.text)),
        None => Some(String::from("not an instruction start")),
    }
}

fn reg_name(r: Reg) -> &'static str {
    match r {
        Reg::Rcx => "rcx",
        Reg::Rdx => "rdx",
        Reg::Rsi => "rsi",
    }
}

fn empty_string_problem(l: &Loaded, img: &Image, fault: u32, reg: Reg) -> Option<String> {
    let insn = insn_at(l, img, fault)?;
    let base = memory_operand(&insn.text)?
        .split(['+', '-', '*'])
        .next()
        .unwrap_or("");
    (base != reg_name(reg)).then(|| format!("`{}` dereferences {base}", insn.text))
}

#[test]
fn every_redirect_row_resumes_in_its_own_frame_on_its_own_register() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let mut bad = Vec::new();
    for (i, row) in REDIRECTS.iter().enumerate() {
        let n = i.saturating_add(1);
        for &f in row.faults {
            let problem = fault_problem(l, &img, f.0).or_else(|| match row.action {
                RedirectAction::Jump { rip, .. } => jump_problem(l, &img, f.0, rip.0),
                RedirectAction::EmptyStringInto(r) => empty_string_problem(l, &img, f.0, r),
                RedirectAction::ScriptRuntimeError { .. } => None,
            });
            if let Some(why) = problem {
                bad.push(format!("row {n} fault 0x{:X}: {why}", f.0));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "{} rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    for &f in LEAF_ROWS {
        assert!(
            REDIRECTS
                .iter()
                .any(|r| r.faults.contains(&f) && matches!(r.action, RedirectAction::Jump { .. })),
            "a leaf allowance names no jump row"
        );
    }

    let jumps: Vec<(u32, u32)> = REDIRECTS
        .iter()
        .filter_map(|r| match r.action {
            RedirectAction::Jump { rip, .. } => Some((r.faults.first()?.0, rip.0)),
            _ => None,
        })
        .collect();
    let (f0, r0) = jumps[0];
    let (_, r1) = jumps[1];
    assert!(
        jump_problem(l, &img, f0, r1).is_some(),
        "a cross-function resume passed"
    );
    let (leaf, leaf_resume) = (
        addr::CHARACTER_INDEX_CRASH.0,
        addr::CHARACTER_INDEX_CRASH_RESUME.0,
    );
    assert!(jump_problem(l, &img, leaf, leaf_resume + 1).is_some());
    assert!(jump_problem(l, &img, leaf, r0).is_some());
    assert!(
        jump_problem(l, &img, leaf, leaf).is_some(),
        "a resume at the fault passed"
    );
    assert!(
        fault_problem(l, &img, leaf_resume).is_some(),
        "a RIP-relative load passed"
    );
    assert!(
        fault_problem(l, &img, f0 + 1).is_some(),
        "a mid-instruction fault passed"
    );
    for r in REDIRECTS {
        if let RedirectAction::EmptyStringInto(reg) = r.action {
            for wrong in [Reg::Rcx, Reg::Rdx, Reg::Rsi]
                .into_iter()
                .filter(|w| *w != reg)
            {
                assert!(
                    empty_string_problem(l, &img, r.faults[0].0, wrong).is_some(),
                    "{wrong:?} passed for the {reg:?} row"
                );
            }
        }
    }
}
