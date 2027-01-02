// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::Rva;

#[derive(Debug)]
pub(super) struct Insn {
    pub(super) rva: u32,
    pub(super) text: String,
}

impl Insn {
    pub(super) fn mnemonic(&self) -> &str {
        self.text.split_whitespace().next().unwrap_or("")
    }
}

/// objdump's text with exactly one tab after the mnemonic, and without a prefix that leaves the
/// operands as they are. `rep` stays on a string instruction.
pub(super) fn insn_text(raw: &str) -> String {
    let raw = raw.trim();
    match raw.split_once(char::is_whitespace) {
        Some(("lock" | "bnd" | "notrack" | "rex.W" | "rex64", rest)) => insn_text(rest),
        Some(("rep" | "repz", rest)) if rest.trim_start().starts_with("ret") => insn_text(rest),
        Some((mnemonic, operands)) => format!("{mnemonic}\t{}", operands.trim_start()),
        None => raw.to_owned(),
    }
}

/// The size of a negative immediate, printed by GNU as `0xffffffff` and by llvm-objdump as `-0x1`.
pub(super) fn negative_imm(src: &str) -> Option<u64> {
    if let Some(size) = src.strip_prefix("-0x") {
        return u64::from_str_radix(size, 16).ok();
    }
    let v = u64::from_str_radix(src.strip_prefix("0x")?, 16).ok()?;
    let v = u32::try_from(v).map_or(v.cast_signed(), |v| i64::from(v.cast_signed()));
    (v < 0).then_some(v.unsigned_abs())
}

pub(super) fn leaves_the_run(mnemonic: &str) -> bool {
    mnemonic.starts_with("ret")
        || mnemonic.starts_with("loop")
        || matches!(mnemonic, "jmp" | "jrcxz" | "jecxz" | "int3" | "ud2" | "hlt")
}

pub(super) enum Shows {
    Access {
        width: &'static str,
        disp: usize,
        imm: Option<u64>,
    },
    Imm {
        mnemonic: &'static str,
        imm: u64,
    },
    Via {
        op: &'static str,
        base: &'static str,
        disp: usize,
    },
    LeaTimes(u64),
    LeaScaled(u64),
    VCall(usize),
    Rip {
        target: Rva,
        plus: u32,
    },
    InCallee(Box<Shows>),
}

pub(super) struct Expect {
    pub(super) func: (&'static str, Rva),
    pub(super) shows: Shows,
    pub(super) proves: &'static str,
}

pub(super) fn row(func: (&'static str, Rva), shows: Shows, proves: &'static str) -> Expect {
    Expect {
        func,
        shows,
        proves,
    }
}

pub(super) fn off(func: (&'static str, Rva), shows: Shows) -> Expect {
    row(func, shows, "off by one")
}

pub(super) fn imm(mnemonic: &'static str, imm: u64) -> Shows {
    Shows::Imm { mnemonic, imm }
}

pub(super) fn via(op: &'static str, base: &'static str, disp: usize) -> Shows {
    Shows::Via { op, base, disp }
}

pub(super) fn access(width: &'static str, disp: usize) -> Shows {
    Shows::Access {
        width,
        disp,
        imm: None,
    }
}

pub(super) fn rip(target: Rva, plus: u32) -> Shows {
    Shows::Rip { target, plus }
}

pub(super) fn callee(s: Shows) -> Shows {
    Shows::InCallee(Box::new(s))
}

pub(super) fn displacement(text: &str) -> Option<u64> {
    let inner = text.split_once('[')?.1.split_once(']')?.0;
    if inner.contains("rip") || inner.contains('-') {
        return None;
    }
    match inner.rsplit_once('+') {
        Some((_, d)) if d.starts_with("0x") => u64::from_str_radix(&d[2..], 16).ok(),
        _ => Some(0),
    }
}

/// Whether `text` has an operand of exactly `width` that starts with `operand`.
fn has_operand(text: &str, width: &str, operand: &str) -> bool {
    let whole = format!("{width} PTR {operand}");
    text.match_indices(&whole)
        .any(|(at, _)| !text[..at].ends_with(|c: char| c.is_ascii_alphabetic()))
}

pub(super) fn shows(insn: &Insn, s: &Shows, base: u64) -> bool {
    let t = insn.text.as_str();
    match *s {
        Shows::Access { width, disp, imm } => {
            has_operand(t, width, "[")
                && displacement(t) == Some(disp as u64)
                && imm.is_none_or(|v| t.ends_with(&format!("],{v:#x}")))
        }
        Shows::Imm { mnemonic, imm } => {
            insn.mnemonic() == mnemonic && t.ends_with(&format!(",{imm:#x}"))
        }
        Shows::Rip { target, plus } => {
            rip_target(insn) == Some(base + u64::from(target.0) + u64::from(plus))
        }
        Shows::Via { op, base, disp } => {
            let operand = if disp == 0 {
                format!("[{base}]")
            } else {
                format!("[{base}+{disp:#x}]")
            };
            if op == "lea" {
                insn.mnemonic() == "lea" && t.contains(&operand)
            } else {
                has_operand(t, op, &operand)
            }
        }
        Shows::LeaTimes(n) => insn.mnemonic() == "lea" && is_times(t, n),
        Shows::LeaScaled(scale) => {
            insn.mnemonic() == "lea"
                && inner_operand(t).is_some_and(|i| {
                    i.split_once('+')
                        .is_some_and(|(_, idx)| idx.ends_with(&format!("*{scale}")))
                })
        }
        Shows::VCall(disp) => {
            insn.mnemonic() == "call"
                && t.contains("QWORD PTR [")
                && displacement(t) == Some(disp as u64)
        }
        Shows::InCallee(_) => false,
    }
}

fn is_times(text: &str, n: u64) -> bool {
    let suffix = format!("*{}", n.saturating_sub(1));
    inner_operand(text)
        .and_then(|inner| inner.split_once('+'))
        .is_some_and(|(base, index)| index.strip_suffix(suffix.as_str()) == Some(base))
}

pub(super) fn inner_operand(text: &str) -> Option<&str> {
    Some(text.split_once('[')?.1.split_once(']')?.0)
}

pub(super) fn call_target(insn: &Insn, base: u64) -> Option<u32> {
    direct_target(insn, "call", base)
}

/// Where `list` calls `target`.
pub(super) fn calls_to(list: &[Insn], target: Rva, base: u64) -> Vec<usize> {
    let calls = list.iter().enumerate();
    calls
        .filter(|(_, i)| call_target(i, base) == Some(target.0))
        .map(|(at, _)| at)
        .collect()
}

/// The first call of `target` in `list`, from `at` on.
pub(super) fn call_from(list: &[Insn], at: usize, target: Rva, base: u64) -> Option<usize> {
    (at..list.len()).find(|&i| list.get(i).and_then(|i| call_target(i, base)) == Some(target.0))
}

pub(super) fn next_call(list: &[Insn], at: usize) -> Option<usize> {
    (at + 1..list.len()).find(|&j| list.get(j).is_some_and(|i| i.mnemonic() == "call"))
}

pub(super) fn jmp_target(insn: &Insn, base: u64) -> Option<u32> {
    direct_target(insn, "jmp", base)
}

pub(super) fn direct_target(insn: &Insn, mnemonic: &str, base: u64) -> Option<u32> {
    if insn.mnemonic() != mnemonic {
        return None;
    }
    let t = insn.text.split_whitespace().nth(1)?.strip_prefix("0x")?;
    u32::try_from(u64::from_str_radix(t, 16).ok()?.checked_sub(base)?).ok()
}

pub(super) fn operands(text: &str) -> Option<(&str, &str, &str)> {
    let (m, rest) = text.split_once(char::is_whitespace)?;
    let rest = rest.split('#').next()?.trim();
    let (dst, src) = rest.split_once(',')?;
    Some((m, dst.trim(), src.trim()))
}

pub(super) fn hex(t: &str) -> Option<i64> {
    let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
    let v = i64::from_str_radix(t.strip_prefix("0x")?, 16).ok()?;
    Some(if neg { -v } else { v })
}

/// The address of a memory operand, without its last displacement, and that displacement.
pub(super) fn mem(op: &str) -> Option<(&str, i64)> {
    let inner = op.split_once('[')?.1.strip_suffix(']')?;
    match inner.rfind(['+', '-']) {
        Some(i) if inner.get(i + 1..)?.starts_with("0x") => Some((
            inner.get(..i)?,
            hex(inner.get(i..)?.trim_start_matches('+'))?,
        )),
        _ => Some((inner, 0)),
    }
}

fn base_and_disp(op: &str) -> Option<(&str, i64)> {
    mem(op).filter(|(r, _)| is_register(r) && *r != "rip")
}

fn is_register(op: &str) -> bool {
    op.starts_with(|c: char| c.is_ascii_lowercase())
        && op.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The 64-bit name of a register of any width; any other word is left alone.
pub(super) fn full_reg(word: &str) -> String {
    match word {
        "al" | "bl" | "cl" | "dl" => format!("r{}x", &word[..1]),
        "ax" | "bx" | "cx" | "dx" | "si" | "di" | "bp" | "sp" => format!("r{word}"),
        "sil" | "dil" | "bpl" | "spl" => format!("r{}", &word[..2]),
        _ if word.len() == 3 && word.starts_with('e') => format!("r{}", &word[1..]),
        _ if word.starts_with('r') => word.trim_end_matches(['d', 'w', 'b']).to_owned(),
        _ => word.to_owned(),
    }
}

/// The 32-bit name of a register of any width.
pub(super) fn low_reg(word: &str) -> String {
    match full_reg(word) {
        r if r.ends_with(|c: char| c.is_ascii_digit()) => format!("{r}d"),
        r => r.replacen('r', "e", 1),
    }
}

/// Whether a write of the operand `op` changes the 64-bit register `reg`.
fn changes(op: &str, reg: &str) -> bool {
    match op.trim() {
        "ah" => reg == "rax",
        "bh" => reg == "rbx",
        "ch" => reg == "rcx",
        "dh" => reg == "rdx",
        op => full_reg(op) == reg,
    }
}

fn writes(insn: &Insn, reg: &str) -> bool {
    const VOLATILE: [&str; 7] = ["rax", "rcx", "rdx", "r8", "r9", "r10", "r11"];
    let ops = insn
        .text
        .split_once(char::is_whitespace)
        .map_or("", |t| t.1);
    match insn.mnemonic() {
        "call" => VOLATILE.contains(&reg),
        "cmp" | "test" | "bt" | "push" => false,
        "mul" | "div" | "idiv" => matches!(reg, "rax" | "rdx"),
        "imul" if !ops.contains(',') => matches!(reg, "rax" | "rdx"),
        "cdq" | "cqo" => reg == "rdx",
        "cwde" | "cdqe" => reg == "rax",
        "cpuid" | "rdtsc" | "rdtscp" => matches!(reg, "rax" | "rbx" | "rcx" | "rdx"),
        "xchg" | "xadd" => ops.split(',').any(|op| changes(op, reg)),
        m if m.starts_with("rep") => matches!(reg, "rcx" | "rsi" | "rdi"),
        m if m.starts_with("cmpxchg") && matches!(reg, "rax" | "rdx") => true,
        m if m.starts_with('j') => false,
        _ => changes(ops.split([',', '#']).next().unwrap_or(""), reg),
    }
}

/// The last write of `reg` before `list[before]`, passing over one whose straight-line run ends in
/// a `ret`, or in a `jmp` past `list[before]` or out of the list.
fn last_write(list: &[Insn], before: usize, reg: &str, base: u64) -> Option<usize> {
    let mut gone = false;
    (0..before).rev().find(|&j| {
        let Some(i) = list.get(j) else {
            return false;
        };
        let m = i.mnemonic();
        if m.starts_with("ret") {
            gone = true;
        } else if m == "jmp" {
            let to = jmp_target(i, base).and_then(|t| list.iter().position(|x| x.rva == t));
            gone = to.is_none_or(|to| to > before);
        } else if m.starts_with('j') {
            gone = false;
        }
        !gone && writes(i, reg)
    })
}

/// The register and displacement `insn` puts in `reg` with `mov reg,src` or `lea reg,[src+d]`.
fn moved_from<'a>(insn: &'a Insn, reg: &str) -> Option<(&'a str, i64)> {
    match operands(&insn.text)? {
        ("mov", dst, src) if dst == reg && is_register(src) => Some((src, 0)),
        ("lea", dst, src) if dst == reg => base_and_disp(src),
        _ => None,
    }
}

/// What `reg` holds just before `list[at]`, as a displacement from `root`, traced through `mov` and
/// `lea`. `None` when anything else wrote it, or when `root` (unless `rsp`) was written earlier.
pub(super) fn traced_from(
    list: &[Insn],
    at: usize,
    reg: &str,
    root: &str,
    base: u64,
) -> Option<i64> {
    let (mut reg, mut acc, mut before) = (reg, 0i64, at);
    while reg != root {
        before = last_write(list, before, reg, base)?;
        let (src, d) = moved_from(list.get(before)?, reg)?;
        reg = src;
        acc = acc.checked_add(d)?;
    }
    let written = |k: usize| writes(&list[k], root) && !is_stack_probe(list, k);
    (root == "rsp" || !(0..before).any(written)).then_some(acc)
}

/// Whether `list[at]` is the call that grows the stack for a large frame. It keeps every register.
fn is_stack_probe(list: &[Insn], at: usize) -> bool {
    matches!(list.get(at..at + 2), Some([probe, frame])
        if probe.mnemonic() == "call" && frame.text == "sub\trsp,rax")
}

/// Like [`traced_from`], but to wherever the trace stops: the register, or the scaled index of a
/// `lea`, and the displacement from it.
pub(super) fn slot_of(list: &[Insn], at: usize, reg: &str, base: u64) -> Option<(String, i64)> {
    let (mut reg, mut acc, mut before) = (reg, 0i64, at);
    while let Some(j) = last_write(list, before, reg, base) {
        let insn = list.get(j)?;
        let (src, d) = match (moved_from(insn, reg), operands(&insn.text)) {
            (Some(from), _) => from,
            (None, Some(("lea", dst, src))) if dst == reg => {
                let (index, d) = mem(src).filter(|(r, _)| r.contains('*'))?;
                return Some((index.to_owned(), acc.checked_add(d)?));
            }
            _ => break,
        };
        reg = src;
        acc = acc.checked_add(d)?;
        before = j;
    }
    Some((reg.to_owned(), acc))
}

fn carried_into<'a>(
    list: &'a [Insn],
    at: usize,
    reg: &'a str,
    head: usize,
    base: u64,
) -> Option<&'a str> {
    let (mut reg, mut before) = (reg, at);
    while let Some(j) = last_write(list, before, reg, base).filter(|j| *j >= head) {
        reg = moved_from(list.get(j)?, reg)?.0;
        before = j;
    }
    Some(reg)
}

pub(super) fn trip_count(list: &[Insn], head: usize, back: usize) -> Option<i64> {
    let jne = list.get(back)?;
    let dec = list.get(back.checked_sub(1)?)?;
    if !matches!(jne.mnemonic(), "jne" | "jnz") || dec.mnemonic() != "dec" {
        return None;
    }
    let counter = full_reg(dec.text.split_whitespace().nth(1)?);
    let in_body = list.get(head..back)?.iter().filter(|i| writes(i, &counter));
    if in_body.count() != 1 {
        return None;
    }
    let init = list
        .get(..head)?
        .iter()
        .rev()
        .find(|i| writes(i, &counter))?;
    let (m, _, src) = operands(&init.text)?;
    let n = hex(src)?;
    (m == "mov" && n >= 1).then_some(n)
}

/// What one pass of the loop adds to `reg`; `None` when it writes `reg` twice, or in a loop inside.
fn stride(list: &[Insn], head: usize, back: usize, reg: &str, base: u64) -> Option<i64> {
    let mut w = (head..=back).filter(|&k| list.get(k).is_some_and(|i| writes(i, reg)));
    let Some(at) = w.next() else {
        return Some(0);
    };
    let repeats = |i: &Insn| {
        let to = direct_target(i, i.mnemonic(), base);
        list.iter().take(at + 1).any(|i| Some(i.rva) == to)
    };
    if w.next().is_some() || list.get(at..back)?.iter().any(repeats) {
        return None;
    }
    let one = list.get(at)?;
    match (one.mnemonic(), operands(&one.text)) {
        ("inc", _) => Some(1),
        ("dec", _) => Some(-1),
        (_, Some((m @ ("add" | "sub"), _, src))) => {
            let n = hex(src)?;
            Some(if m == "sub" { -n } else { n })
        }
        _ => None,
    }
}

/// [`traced_from`] at its furthest over every pass of each counted loop around `list[at]`; `None`
/// when a loop around it is not a counted `dec; jne` loop with a fixed stride.
pub(super) fn traced_furthest(
    list: &[Insn],
    at: usize,
    reg: &str,
    root: &str,
    base: u64,
) -> Option<i64> {
    let mut v = traced_from(list, at, reg, root, base)?;
    for (back, insn) in list.iter().enumerate().skip(at) {
        let m = insn.mnemonic();
        if !m.starts_with('j') {
            continue;
        }
        let Some(target) = direct_target(insn, m, base) else {
            continue;
        };
        let Some(head) = list
            .iter()
            .position(|i| i.rva == target)
            .filter(|h| *h <= at)
        else {
            continue;
        };
        let carried = carried_into(list, at, reg, head, base)?;
        let passes = trip_count(list, head, back)?;
        let more = stride(list, head, back, carried, base)?.max(0);
        v = v.checked_add(more.checked_mul(passes.checked_sub(1)?)?)?;
    }
    Some(v)
}

pub(super) fn ptr_width(op: &str) -> Option<i64> {
    Some(match op.split_whitespace().next()? {
        "BYTE" => 1,
        "WORD" => 2,
        "DWORD" => 4,
        "QWORD" => 8,
        _ => return None,
    })
}

pub(super) fn load_width(insns: &[Insn], reg: &str) -> Option<i64> {
    let at = format!("[{reg}]");
    agreed(insns.iter().filter_map(|i| {
        let (m, _, src) = operands(&i.text)?;
        (matches!(m, "mov" | "movzx" | "movsx") && src.ends_with(&at)).then(|| ptr_width(src))
    }))
}

pub(super) fn store_width(insns: &[Insn], reg: &str) -> Option<i64> {
    let at = format!("[{reg}]");
    agreed(insns.iter().filter_map(|i| {
        let (m, dst, _) = operands(&i.text)?;
        (m == "mov" && dst.ends_with(&at)).then(|| ptr_width(dst))
    }))
}

fn agreed(mut widths: impl Iterator<Item = Option<i64>>) -> Option<i64> {
    let first = widths.next()??;
    widths.all(|w| w == Some(first)).then_some(first)
}

pub(super) fn rip_target(insn: &Insn) -> Option<u64> {
    if !insn.text.contains("[rip") {
        return None;
    }
    let c = insn.text.split_once('#')?.1.trim();
    u64::from_str_radix(c.strip_prefix("0x")?, 16).ok()
}

/// [`rip_target`] as an address in the image.
pub(super) fn rip_rva(insn: &Insn, base: u64) -> Option<u32> {
    u32::try_from(rip_target(insn)?.checked_sub(base)?).ok()
}

/// What the first `lea` of `reg` from a RIP-relative address loads.
pub(super) fn lea_rva(list: &[Insn], reg: &str, base: u64) -> Option<u32> {
    list.iter().find_map(|i| match operands(&i.text)? {
        ("lea", dst, _) if dst == reg => rip_rva(i, base),
        _ => None,
    })
}

pub(super) fn hex_after(text: &str, prefix: &str) -> Option<u64> {
    let v = text.split_once(prefix)?.1;
    let v: String = v.chars().take_while(char::is_ascii_hexdigit).collect();
    u64::from_str_radix(&v, 16).ok()
}

pub(super) fn call_setup(list: &[Insn], at: usize) -> &[Insn] {
    let from = (0..at)
        .rev()
        .find(|&j| list.get(j).is_some_and(|i| i.mnemonic() == "call"))
        .map_or(0, |j| j.saturating_add(1));
    list.get(from..at).unwrap_or(&[])
}

/// Whether the last thing put in the register `dst` is `imm`.
pub(super) fn sets(setup: &[Insn], dst: &str, imm: u64) -> bool {
    last_imm(setup, dst).and_then(|n| u64::try_from(n).ok()) == Some(imm)
}

/// Where `reg` is last written in `setup`.
pub(super) fn last_writer(setup: &[Insn], reg: &str) -> Option<usize> {
    setup.iter().rposition(|i| writes(i, &full_reg(reg)))
}

/// The operands of the last instruction that writes `reg`.
pub(super) fn last_put<'a>(setup: &'a [Insn], reg: &str) -> Option<(&'a str, &'a str, &'a str)> {
    operands(&setup.get(last_writer(setup, reg)?)?.text)
}

/// The immediate last put in the register `reg`; `None` when anything else wrote it last.
pub(super) fn last_imm(setup: &[Insn], reg: &str) -> Option<i64> {
    match last_put(setup, reg)? {
        ("mov", dst, src) if dst == reg => hex(src).filter(|n| *n >= 0),
        _ => None,
    }
}

/// The immediate last stored to the operand `slot`; `None` when anything else wrote it last.
pub(super) fn last_stored(setup: &[Insn], slot: &str) -> Option<i64> {
    let mut puts = setup.iter().rev().filter_map(|i| operands(&i.text));
    match puts.find(|(_, dst, _)| mem(dst) == mem(slot))? {
        ("mov", dst, src) if dst == slot => hex(src),
        _ => None,
    }
}

/// The stack slot that `mov` or `lea` last put in `reg`, as its base register and displacement.
pub(super) fn stack_argument<'a>(setup: &'a [Insn], reg: &str) -> Option<(&'a str, i64)> {
    match last_put(setup, reg)? {
        ("mov" | "lea", dst, src) if dst == reg => {
            mem(src).filter(|(base, _)| matches!(*base, "rsp" | "rbp"))
        }
        _ => None,
    }
}

/// Like [`last_imm`] for a 32-bit `reg`, and also through an `xor` with itself and a `lea` from such
/// a register.
pub(super) fn last_fixed(setup: &[Insn], reg: &str) -> Option<i64> {
    match last_put(setup, reg)? {
        ("xor", dst, src) if dst == reg && src == reg => Some(0),
        ("lea", dst, src) if dst == reg => {
            let (from, d) = base_and_disp(src)?;
            let before = setup.get(..last_writer(setup, reg)?)?;
            last_fixed(before, &low_reg(from))?.checked_add(d)
        }
        _ => last_imm(setup, reg),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn insn(text: &str) -> Insn {
        Insn {
            rva: 0,
            text: insn_text(text),
        }
    }

    /// Made-up instructions, one byte each from 0x10 on.
    pub(in super::super) fn insns(texts: &[&str]) -> Vec<Insn> {
        (0x10..)
            .zip(texts)
            .map(|(rva, t)| Insn { rva, ..insn(t) })
            .collect()
    }

    #[test]
    fn both_objdump_forms_read_the_same() {
        assert_eq!(
            insn_text("mov    rax,QWORD PTR [rcx] "),
            "mov\trax,QWORD PTR [rcx]"
        );
        assert_eq!(
            insn_text("mov\trax,QWORD PTR [rcx]"),
            "mov\trax,QWORD PTR [rcx]"
        );
        for (raw, text) in [
            ("ret", "ret"),
            ("repz ret", "ret"),
            ("bnd jmp 0x10", "jmp\t0x10"),
            ("rex.W jmp rax", "jmp\trax"),
            ("rex64\tjmp\trax", "jmp\trax"),
            ("lock xadd DWORD PTR [rcx],eax", "xadd\tDWORD PTR [rcx],eax"),
            (
                "rep stos QWORD PTR es:[rdi],rax",
                "rep\tstos QWORD PTR es:[rdi],rax",
            ),
        ] {
            assert_eq!(insn_text(raw), text);
        }
        for minus_five in ["-0x5", "0xfffffffb", "0xfffffffffffffffb"] {
            assert_eq!(negative_imm(minus_five), Some(5), "{minus_five}");
        }
        for not_negative in ["0x5", "0x7fffffff", "0x100000000", "edx"] {
            assert_eq!(negative_imm(not_negative), None, "{not_negative}");
        }
    }

    #[test]
    fn a_register_of_any_width_has_one_name() {
        for (short, full) in [
            ("al", "rax"),
            ("cx", "rcx"),
            ("sil", "rsi"),
            ("ebp", "rbp"),
            ("r8", "r8"),
            ("r9b", "r9"),
            ("r14d", "r14"),
            ("rbx", "rbx"),
            ("0x8", "0x8"),
        ] {
            assert_eq!(full_reg(short), full);
        }
        for (reg, low) in [("rbx", "ebx"), ("r15w", "r15d"), ("si", "esi")] {
            assert_eq!(low_reg(reg), low);
        }
    }

    #[test]
    fn branch_targets() {
        assert_eq!(jmp_target(&insn("jmp    0x1010"), 0x1000), Some(0x10));
        assert_eq!(
            jmp_target(&insn("jmp    QWORD PTR [rip+0x10]"), 0x1000),
            None
        );
        assert_eq!(jmp_target(&insn("jmp    0x10"), 0x1000), None);
        assert_eq!(jmp_target(&insn("call   0x1010"), 0x1000), None);
        assert_eq!(call_target(&insn("call   0x1010"), 0x1000), Some(0x10));
    }

    #[test]
    fn register_tracing() {
        let list = insns(&[
            "mov    rdi,rcx",
            "mov    rcx,rbx",
            "lea    rbx,[rdi+0x78]",
            "mov    r8,rbx",
            "call   0x10",
            "lea    r8,[rbx+0x20]",
            "lea    r9,[rsi-0x1]",
            "mov    r10,QWORD PTR [rdi+0x8]",
            "lea    r11,[rdi+rax*4+0x8]",
        ]);
        assert_eq!(traced_from(&list, 4, "r8", "rcx", 0), Some(0x78));
        assert_eq!(traced_from(&list, 6, "r8", "rcx", 0), Some(0x98));
        assert_eq!(traced_from(&list, 7, "r9", "rsi", 0), Some(-1));
        assert_eq!(traced_from(&list, 8, "r10", "rcx", 0), None);
        assert_eq!(traced_from(&list, 9, "r11", "rcx", 0), None);
        assert_eq!(traced_from(&list, 4, "r8", "rdx", 0), None);
        assert_eq!(call_setup(&list, 4).len(), 4);
        assert_eq!(call_setup(&list, 6).len(), 1);
        let rip = insn("lea    rdx,[rip+0x10d710e]        # 0x142f9f558");
        assert_eq!(rip_target(&rip), Some(0x1_42f9_f558));
        assert_eq!(rip_target(&list[0]), None);
        let set = insns(&["mov    r9d,0x20"]);
        assert!(sets(&set, "r9d", 0x20) && !sets(&set, "r9d", 0x21) && !sets(&set, "r8d", 0x20));
    }

    #[test]
    fn the_last_write_decides_an_immediate() {
        let mut setup = insns(&["mov    r9d,0x20", "mov    r9d,0x40", "mov    edx,0x1"]);
        assert_eq!(last_imm(&setup, "r9d"), Some(0x40));
        assert_eq!(last_imm(&setup, "r8d"), None);
        assert!(sets(&setup, "r9d", 0x40) && !sets(&setup, "r9d", 0x20));
        for later in [
            "mov    r9d,eax",
            "xor    r9d,r9d",
            "mov    r9b,0x1",
            "pop    r9",
        ] {
            setup.extend(insns(&[later]));
            assert_eq!(last_imm(&setup, "r9d"), None, "{later}");
            setup.pop();
        }
        let slot = "QWORD PTR [rsp+0x20]";
        let stored = |later: &str| {
            let first = format!("mov    {slot},0x10");
            last_stored(&insns(&[&first, later]), slot)
        };
        assert_eq!(stored("nop"), Some(0x10));
        assert_eq!(stored("mov    QWORD PTR [rsp+0x20],0x40"), Some(0x40));
        assert_eq!(stored("mov    QWORD PTR [rsp+0x20],rax"), None);
        assert_eq!(stored("mov    DWORD PTR [rsp+0x20],0x40"), None);
    }

    #[test]
    fn a_fixed_value_is_the_last_one_written() {
        for (setup, want) in [
            (&["mov    edx,0x1"][..], Some(1)),
            (&["xor    edx,edx"], Some(0)),
            (&["xor    ebx,ebx", "lea    edx,[rbx+0x1]"], Some(1)),
            (&["mov    edx,0x1", "xor    edx,edx"], Some(0)),
            (&["xor    edx,edx", "mov    edx,esi"], None),
            (&["xor    edx,edx", "call   0x10"], None),
            (&["xor    edx,eax"], None),
            (&["xor    dl,dl"], None),
            (&["lea    edx,[rbx+0x1]"], None),
            (&["lea    edx,[rbx+0x1]", "xor    ebx,ebx"], None),
            (
                &["xor    ebx,ebx", "mov    ebx,eax", "lea    edx,[rbx+0x1]"],
                None,
            ),
            (
                &["xor    ebx,ebx", "lea    edx,[rbx+0x1]", "mov    edx,esi"],
                None,
            ),
        ] {
            assert_eq!(last_fixed(&insns(setup), "edx"), want, "{setup:?}");
        }
    }

    #[test]
    fn a_stack_argument_is_the_last_slot_with_its_base() {
        let mut setup = insns(&[
            "mov    r8,QWORD PTR [rsp+0x50]",
            "lea    r9,[rbp+0x50]",
            "mov    rdx,QWORD PTR [rbx+0x50]",
        ]);
        assert_eq!(stack_argument(&setup, "r8"), Some(("rsp", 0x50)));
        assert_eq!(stack_argument(&setup, "r9"), Some(("rbp", 0x50)));
        assert_eq!(stack_argument(&setup, "rdx"), None);
        for later in ["xor    r8d,r8d", "mov    r8,rdi", "or     r8,-0x1"] {
            setup.extend(insns(&[later]));
            assert_eq!(stack_argument(&setup, "r8"), None, "{later}");
            setup.pop();
        }
    }

    #[test]
    fn a_trace_needs_the_root_unwritten_before_it() {
        let list = insns(&[
            "mov    rcx,rbx",
            "mov    rdi,rcx",
            "lea    r8,[rdi+0x8]",
            "call   0x10",
        ]);
        assert_eq!(traced_from(&list, 3, "r8", "rcx", 0), None);
        assert_eq!(traced_from(&list, 3, "r8", "rdi", 0), None);
        assert_eq!(traced_from(&list[1..], 2, "r8", "rcx", 0), Some(8));
        let list = insns(&["call   0x10", "mov    rdi,rcx", "lea    r8,[rdi+0x8]"]);
        assert_eq!(traced_from(&list, 2, "r8", "rcx", 0), None);
        let large = [
            "call   0x10",
            "sub    rsp,rax",
            "mov    rdi,rcx",
            "call   0x20",
        ];
        assert_eq!(traced_from(&insns(&large), 3, "rdi", "rcx", 0), Some(0));
        let list = insns(&["mov    ecx,0x1", "lea    r8,[rcx+0x8]"]);
        assert_eq!(traced_from(&list, 1, "r8", "rcx", 0), None);
    }

    #[test]
    fn a_trace_stops_at_any_later_write_of_the_register() {
        for write in [
            "mov    r8d,0x5",
            "call   0x100",
            "pop    r8",
            "inc    r8",
            "sete   r8b",
            "shl    r8",
        ] {
            let list = insns(&["lea    r8,[rcx+0x10]", write, "call   0x200"]);
            assert_eq!(traced_from(&list, 2, "r8", "rcx", 0), None, "{write}");
            assert_eq!(slot_of(&list, 2, "r8", 0), Some(("r8".into(), 0)));
        }
        for write in ["sete   cl", "mov    ecx,0x5", "xor    ecx,ecx"] {
            let list = insns(&[write, "lea    r8,[rcx+0x10]", "call   0x200"]);
            assert_eq!(traced_from(&list, 2, "r8", "rcx", 0), None, "{write}");
        }
        for (reg, write) in [
            ("rdx", "cqo"),
            ("rax", "cdqe"),
            ("rax", "mov    ah,0x1"),
            ("rbx", "cpuid"),
            ("rdx", "rdtsc"),
            ("r8", "xchg   rax,r8"),
            ("r8", "lock xadd DWORD PTR [rbx],r8d"),
            ("rax", "cmpxchg QWORD PTR [rbx],rcx"),
            ("rdx", "lock cmpxchg16b XMMWORD PTR [rbx]"),
            ("rdi", "rep stos QWORD PTR es:[rdi],rax"),
        ] {
            let list = insns(&[&format!("lea    {reg},[rbp+0x10]"), write, "call   0x200"]);
            assert_eq!(traced_from(&list, 2, reg, "rbp", 0), None, "{write}");
        }
        for read in ["cmp    r8,0x5", "push   r8", "mul    rbx", "jne    0x100"] {
            let list = insns(&["lea    r8,[rcx+0x10]", read, "call   0x200"]);
            assert_eq!(traced_from(&list, 2, "r8", "rcx", 0), Some(0x10), "{read}");
        }
    }

    #[test]
    fn a_trace_passes_over_an_early_exit() {
        let after = |leave: &str| {
            let list = insns(&[
                "lea    rdi,[rcx+0x10]",
                "jne    0x14",
                "lea    rdi,[rcx+0x20]",
                leave,
                "mov    r8,rdi",
                "call   0x200",
            ]);
            traced_from(&list, 5, "r8", "rcx", 0)
        };
        for gone in ["ret", "jmp    0x15", "jmp    0x300"] {
            assert_eq!(after(gone), Some(0x10), "{gone}");
        }
        assert_eq!(after("jmp    0x14"), Some(0x20));
        let list = insns(&[
            "lea    rdi,[rcx+0x10]",
            "jne    0x14",
            "pop    rdi",
            "ret",
            "mov    r8,rdi",
            "call   0x200",
        ]);
        assert_eq!(traced_from(&list, 5, "r8", "rcx", 0), Some(0x10));
    }

    #[test]
    fn a_slot_keeps_its_scaled_index() {
        let list = insns(&[
            "lea    rax,[rdi+rcx*4+0x8]",
            "lea    rdx,[rdi+rcx*8]",
            "lea    r8,[rax+0x10]",
            "lea    r9,[rip+0x10]        # 0x200",
            "lea    r10,[rsp-0x8]",
        ]);
        let slot = |reg| slot_of(&list, 5, reg, 0);
        assert_eq!(slot("r8"), Some(("rdi+rcx*4".into(), 0x18)));
        assert_eq!(slot("rdx"), Some(("rdi+rcx*8".into(), 0)));
        assert_eq!(slot("r9"), None);
        assert_eq!(slot("r10"), Some(("rsp".into(), -8)));
        assert_eq!(traced_from(&list, 5, "r8", "rdi", 0), None);
    }

    #[test]
    fn a_counted_loop_traces_to_its_last_pass() {
        let list = insns(&[
            "mov    rdi,rcx",
            "lea    rsi,[rdi+0xf]",
            "mov    r14d,0x3",
            "lea    r8,[rsi-0x1]",
            "call   0x10",
            "mov    r8,rbp",
            "call   0x10",
            "add    rsi,0x6",
            "dec    r14",
            "jne    0x13",
        ]);
        assert_eq!(traced_furthest(&list, 4, "r8", "rcx", 0), Some(0xe + 12));
        assert_eq!(traced_furthest(&list, 6, "r8", "rcx", 0), None);
        let mut twice = insns(&[
            "mov    rdi,rcx",
            "lea    rsi,[rdi+0xf]",
            "mov    r14d,0x3",
            "lea    r8,[rsi-0x1]",
            "call   0x10",
            "add    rsi,0x6",
            "add    rsi,0x2",
            "dec    r14",
            "jne    0x13",
        ]);
        assert_eq!(traced_furthest(&twice, 4, "r8", "rcx", 0), None);
        twice.remove(6);
        assert_eq!(traced_furthest(&twice, 4, "r8", "rcx", 0), Some(0xe + 12));
        twice[2].text = "mov    r14d,eax".to_owned();
        assert_eq!(traced_furthest(&twice, 4, "r8", "rcx", 0), None);
    }

    #[test]
    fn a_step_in_an_inner_loop_has_no_fixed_stride() {
        let nested = |reset: &str| {
            let list = insns(&[
                "mov    rdi,rcx",
                "lea    rsi,[rdi+0x8]",
                "mov    r14d,0x3",
                reset,
                "mov    r15d,0x4",
                "mov    r8,rsi",
                "call   0x200",
                "add    rsi,0x6",
                "dec    r15",
                "jne    0x15",
                "dec    r14",
                "jne    0x13",
            ]);
            traced_furthest(&list, 6, "r8", "rcx", 0)
        };
        assert_eq!(nested("nop"), None);
        assert_eq!(nested("lea    rsi,[rdi+0x8]"), Some(8 + 3 * 6));
    }

    #[test]
    fn a_loop_closed_by_a_jmp_has_no_furthest_pass() {
        let list = insns(&[
            "lea    rsi,[rcx+0x8]",
            "cmp    rbx,0x3",
            "je     0x17",
            "mov    r8,rsi",
            "call   0x200",
            "add    rsi,0x6",
            "jmp    0x11",
            "ret",
        ]);
        assert_eq!(traced_from(&list, 4, "r8", "rcx", 0), Some(8));
        assert_eq!(traced_furthest(&list, 4, "r8", "rcx", 0), None);
    }

    #[test]
    fn load_and_store_widths_must_agree() {
        let w = insns(&["movzx  r8d,WORD PTR [r8]", "mov    WORD PTR [rdi],ax"]);
        assert_eq!(load_width(&w, "r8"), Some(2));
        assert_eq!(store_width(&w, "rdi"), Some(2));
        let mixed = insns(&["mov    BYTE PTR [rdi],al", "mov    DWORD PTR [rdi],eax"]);
        assert_eq!(store_width(&mixed, "rdi"), None);
        assert_eq!(load_width(&mixed, "r8"), None);
    }

    #[test]
    fn operand_parsers() {
        assert_eq!(displacement("mov    DWORD PTR [rcx+0x40],0x2"), Some(0x40));
        assert_eq!(displacement("mov    DWORD PTR [r8],0x1"), Some(0));
        assert_eq!(displacement("cmp    DWORD PTR [rcx+rax*4],0x4"), Some(0));
        assert_eq!(
            displacement("mov    ecx,DWORD PTR [rdx+r14*1+0x128]"),
            Some(0x128)
        );
        assert_eq!(displacement("lea    rsp,[rsp-0x8]"), None);
        assert_eq!(
            displacement("mov    rax,QWORD PTR [rip+0x17]        # 0x1"),
            None
        );
        assert_eq!(displacement("xor    eax,eax"), None);
        let access = Shows::Access {
            width: "DWORD",
            disp: 0x40,
            imm: Some(2),
        };
        assert!(shows(&insn("mov    DWORD PTR [rcx+0x40],0x2"), &access, 0));
        assert!(!shows(
            &insn("mov    DWORD PTR [rcx+0x40],0x20"),
            &access,
            0
        ));
        assert!(!shows(&insn("mov    BYTE PTR [rcx+0x40],0x2"), &access, 0));
        for s in [super::access("WORD", 0x40), super::via("WORD", "rcx", 0x40)] {
            for wider in ["DWORD", "QWORD", "XMMWORD"] {
                let text = format!("mov    eax,{wider} PTR [rcx+0x40]");
                assert!(!shows(&insn(&text), &s, 0), "{text}");
            }
            assert!(shows(&insn("movzx  eax,WORD PTR [rcx+0x40]"), &s, 0));
            assert!(shows(&insn("mov    WORD PTR [rcx+0x40],ax"), &s, 0));
        }
        let imm = Shows::Imm {
            mnemonic: "cmp",
            imm: 0x40,
        };
        assert!(shows(&insn("cmp    rbx,0x40"), &imm, 0));
        assert!(!shows(&insn("cmp    rbx,0x400"), &imm, 0));
        let rip = Shows::Rip {
            target: Rva(0x10),
            plus: 4,
        };
        for at in ["[rip+0x1]", "[rip-0x10]"] {
            let lea = insns(&[&format!("lea    rax,{at}        # 0x140000014")]);
            assert!(shows(&lea[0], &rip, 0x1_4000_0000), "{at}");
            assert_eq!(lea_rva(&lea, "rax", 0x1_4000_0000), Some(0x14), "{at}");
            assert_eq!(lea_rva(&lea, "rcx", 0x1_4000_0000), None, "{at}");
        }
        let via = Shows::Via {
            op: "QWORD",
            base: "rdi",
            disp: 8,
        };
        assert!(shows(&insn("mov    rcx,QWORD PTR [rdi+0x8]"), &via, 0));
        assert!(!shows(&insn("mov    QWORD PTR [rsp+0x8],rbx"), &via, 0));
        assert!(!shows(&insn("mov    rcx,QWORD PTR [rdi+0x80]"), &via, 0));
        assert!(!shows(&insn("mov    rcx,DWORD PTR [rdi+0x8]"), &via, 0));
        let lea = Shows::Via {
            op: "lea",
            base: "r8",
            disp: 0xf8,
        };
        assert!(shows(&insn("lea    rax,[r8+0xf8]"), &lea, 0));
        assert!(!shows(&insn("mov    rax,QWORD PTR [r8+0xf8]"), &lea, 0));
        let bare = Shows::Via {
            op: "BYTE",
            base: "rax",
            disp: 0,
        };
        assert!(shows(&insn("cmp    BYTE PTR [rax],0x0"), &bare, 0));
        assert!(!shows(&insn("cmp    BYTE PTR [rax+0x1],0x0"), &bare, 0));
        assert!(shows(
            &insn("lea    rcx,[rax+rax*2]"),
            &Shows::LeaTimes(3),
            0
        ));
        assert!(!shows(
            &insn("lea    rcx,[rax+0x2]"),
            &Shows::LeaTimes(3),
            0
        ));
        assert!(!shows(
            &insn("lea    rcx,[rdx+rax*2]"),
            &Shows::LeaTimes(3),
            0
        ));
        assert!(!shows(
            &insn("lea    rcx,[rax+rax*2+0x8]"),
            &Shows::LeaTimes(3),
            0
        ));
        assert!(!shows(
            &insn("mov    rcx,QWORD PTR [rax+rax*2]"),
            &Shows::LeaTimes(3),
            0
        ));
        assert!(shows(
            &insn("lea    rcx,[rax+rax*8]"),
            &Shows::LeaTimes(9),
            0
        ));
        assert!(!shows(
            &insn("lea    rcx,[rdx+rax*8]"),
            &Shows::LeaTimes(9),
            0
        ));
        assert!(!shows(
            &insn("lea    rcx,[rax+rax*4]"),
            &Shows::LeaTimes(9),
            0
        ));
        assert!(shows(
            &insn("lea    rsi,[rdi+rcx*4]"),
            &Shows::LeaScaled(4),
            0
        ));
        assert!(!shows(
            &insn("lea    rsi,[rdi+rcx*8]"),
            &Shows::LeaScaled(4),
            0
        ));
        assert!(!shows(
            &insn("lea    rsi,[rdi+rcx*4+0x8]"),
            &Shows::LeaScaled(4),
            0
        ));
        assert!(shows(
            &insn("call   QWORD PTR [rax+0x10]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(!shows(
            &insn("call   QWORD PTR [rax+0x18]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(!shows(
            &insn("mov    rcx,QWORD PTR [rax+0x10]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(leaves_the_run("jmp") && leaves_the_run("ret") && leaves_the_run("loopne"));
        assert!(!leaves_the_run("call") && !leaves_the_run("jne") && !leaves_the_run("push"));
    }
}
