// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr::Rva;

use super::shapes::full_reg;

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

/// objdump's text with one tab after the mnemonic: GNU pads with spaces, llvm-objdump does not.
pub(super) fn insn_text(raw: &str) -> String {
    let raw = raw.trim();
    match raw.split_once(char::is_whitespace) {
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
    Lea3,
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

pub(super) fn shows(insn: &Insn, s: &Shows, base: u64) -> bool {
    let t = insn.text.as_str();
    match *s {
        Shows::Access { width, disp, imm } => {
            t.contains(&format!("{width} PTR ["))
                && displacement(t) == Some(disp as u64)
                && imm.is_none_or(|v| t.ends_with(&format!("],{v:#x}")))
        }
        Shows::Imm { mnemonic, imm } => {
            insn.mnemonic() == mnemonic && t.ends_with(&format!(",{imm:#x}"))
        }
        Shows::Rip { target, plus } => {
            t.contains("rip+")
                && t.ends_with(&format!(
                    "# {:#x}",
                    base + u64::from(target.0) + u64::from(plus)
                ))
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
                t.contains(&format!("{op} PTR {operand}"))
            }
        }
        Shows::Lea3 => insn.mnemonic() == "lea" && is_times_three(t),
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

pub(super) fn is_times_three(text: &str) -> bool {
    is_times(text, 3)
}

fn is_times(text: &str, n: u64) -> bool {
    let suffix = format!("*{}", n.saturating_sub(1));
    inner_operand(text)
        .and_then(|inner| inner.split_once('+'))
        .is_some_and(|(base, index)| index.strip_suffix(suffix.as_str()) == Some(base))
}

fn inner_operand(text: &str) -> Option<&str> {
    Some(text.split_once('[')?.1.split_once(']')?.0)
}

pub(super) fn call_target(insn: &Insn, base: u64) -> Option<u32> {
    direct_target(insn, "call", base)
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

fn base_and_disp(op: &str) -> Option<(&str, i64)> {
    let inner = op.strip_prefix('[')?.strip_suffix(']')?;
    if inner.contains('*') || inner.contains("rip") {
        return None;
    }
    let (reg, sign, d) = match inner.find(['+', '-']) {
        Some(i) => (
            inner.get(..i)?,
            inner.get(i..=i)?,
            inner.get(i.checked_add(1)?..)?,
        ),
        None => return Some((inner, 0)),
    };
    let d = i64::from_str_radix(d.strip_prefix("0x")?, 16).ok()?;
    Some((reg, if sign == "-" { -d } else { d }))
}

fn is_register(op: &str) -> bool {
    op.starts_with(|c: char| c.is_ascii_lowercase())
        && op.chars().all(|c| c.is_ascii_alphanumeric())
}

fn writes(insn: &Insn, reg: &str) -> bool {
    const VOLATILE: [&str; 7] = ["rax", "rcx", "rdx", "r8", "r9", "r10", "r11"];
    let m = insn.mnemonic();
    if m == "call" {
        return VOLATILE.contains(&reg);
    }
    if let Some((m, dst, _)) = operands(&insn.text) {
        return full_reg(dst) == reg && !matches!(m, "cmp" | "test");
    }
    matches!(m, "pop" | "inc" | "dec" | "neg" | "not")
        && insn.text.split_whitespace().nth(1).map(full_reg).as_deref() == Some(reg)
}

/// The value of `reg` just before `list[at]` as `root` plus a displacement, traced back through
/// `mov reg,src` and `lea reg,[src+d]`; `None` when another write defines it first, or when
/// `root` is written before the trace reaches it (`rsp` is the frame, so its prologue may move it).
pub(super) fn traced_from(list: &[Insn], at: usize, reg: &str, root: &str) -> Option<i64> {
    let (mut reg, mut acc, mut before) = (reg, 0i64, at);
    loop {
        if reg == root {
            let entry = root == "rsp" || !list.get(..before)?.iter().any(|i| writes(i, root));
            return entry.then_some(acc);
        }
        let (j, (m, src)) = (0..before).rev().find_map(|j| {
            let (m, dst, src) = operands(&list.get(j)?.text)?;
            (dst == reg && !matches!(m, "cmp" | "test")).then_some((j, (m, src)))
        })?;
        match m {
            "mov" if is_register(src) => reg = src,
            "lea" => {
                let (b, d) = base_and_disp(src)?;
                reg = b;
                acc = acc.checked_add(d)?;
            }
            _ => return None,
        }
        before = j;
    }
}

fn carried_into<'a>(list: &'a [Insn], at: usize, reg: &'a str, head: usize) -> Option<&'a str> {
    let (mut reg, mut before) = (reg, at);
    loop {
        let found = (0..before).rev().find_map(|j| {
            let (m, dst, src) = operands(&list.get(j)?.text)?;
            (dst == reg && !matches!(m, "cmp" | "test")).then_some((j, m, src))
        });
        let Some((j, m, src)) = found.filter(|(j, ..)| *j >= head) else {
            return Some(reg);
        };
        reg = match m {
            "mov" if is_register(src) => src,
            "lea" => base_and_disp(src)?.0,
            _ => return None,
        };
        before = j;
    }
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
    let n = i64::from_str_radix(src.strip_prefix("0x")?, 16).ok()?;
    (m == "mov" && n >= 1).then_some(n)
}

fn stride(list: &[Insn], head: usize, back: usize, reg: &str) -> Option<i64> {
    let body = list.get(head..=back)?;
    let mut w = body.iter().filter(|i| writes(i, reg));
    let (Some(one), None) = (w.next(), w.next()) else {
        return body.iter().all(|i| !writes(i, reg)).then_some(0);
    };
    match (one.mnemonic(), operands(&one.text)) {
        ("inc", _) => Some(1),
        ("dec", _) => Some(-1),
        (_, Some((m @ ("add" | "sub"), _, src))) => {
            let n = i64::from_str_radix(src.strip_prefix("0x")?, 16).ok()?;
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
    let mut v = traced_from(list, at, reg, root)?;
    for (back, insn) in list.iter().enumerate().skip(at) {
        let m = insn.mnemonic();
        if !m.starts_with('j') || m == "jmp" {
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
        let carried = carried_into(list, at, reg, head)?;
        let passes = trip_count(list, head, back)?;
        let more = stride(list, head, back, carried)?.max(0);
        v = v.checked_add(more.checked_mul(passes.checked_sub(1)?)?)?;
    }
    Some(v)
}

fn ptr_width(op: &str) -> Option<i64> {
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

pub(super) fn call_setup(list: &[Insn], at: usize) -> &[Insn] {
    let from = (0..at)
        .rev()
        .find(|&j| list.get(j).is_some_and(|i| i.mnemonic() == "call"))
        .map_or(0, |j| j.saturating_add(1));
    list.get(from..at).unwrap_or(&[])
}

pub(super) fn sets(setup: &[Insn], dst: &str, imm: u64) -> bool {
    setup.iter().any(|i| {
        operands(&i.text)
            .is_some_and(|(m, d, s)| m == "mov" && d == dst && s == format!("{imm:#x}"))
    })
}

pub(super) fn callee(s: Shows) -> Shows {
    Shows::InCallee(Box::new(s))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(insn_text("ret"), "ret");
        for minus_five in ["-0x5", "0xfffffffb", "0xfffffffffffffffb"] {
            assert_eq!(negative_imm(minus_five), Some(5), "{minus_five}");
        }
        for not_negative in ["0x5", "0x7fffffff", "0x100000000", "edx"] {
            assert_eq!(negative_imm(not_negative), None, "{not_negative}");
        }
    }

    #[test]
    fn branch_targets() {
        let i = |t: &str| Insn {
            rva: 0,
            text: t.to_owned(),
        };
        assert_eq!(jmp_target(&i("jmp    0x1010"), 0x1000), Some(0x10));
        assert_eq!(jmp_target(&i("jmp    QWORD PTR [rip+0x10]"), 0x1000), None);
        assert_eq!(jmp_target(&i("jmp    0x10"), 0x1000), None);
        assert_eq!(jmp_target(&i("call   0x1010"), 0x1000), None);
        assert_eq!(call_target(&i("call   0x1010"), 0x1000), Some(0x10));
    }

    #[test]
    fn register_tracing() {
        let list: Vec<Insn> = [
            "mov    rdi,rcx",
            "mov    rcx,rbx",
            "lea    rbx,[rdi+0x78]",
            "mov    r8,rbx",
            "call   0x10",
            "lea    r8,[rbx+0x20]",
            "lea    r9,[rsi-0x1]",
            "mov    r10,QWORD PTR [rdi+0x8]",
            "lea    r11,[rdi+rax*4+0x8]",
        ]
        .iter()
        .map(|t| Insn {
            rva: 0,
            text: (*t).to_owned(),
        })
        .collect();
        assert_eq!(traced_from(&list, 4, "r8", "rcx"), Some(0x78));
        assert_eq!(traced_from(&list, 6, "r8", "rcx"), Some(0x98));
        assert_eq!(traced_from(&list, 7, "r9", "rsi"), Some(-1));
        assert_eq!(traced_from(&list, 8, "r10", "rcx"), None);
        assert_eq!(traced_from(&list, 9, "r11", "rcx"), None);
        assert_eq!(traced_from(&list, 4, "r8", "rdx"), None);
        assert_eq!(call_setup(&list, 4).len(), 4);
        assert_eq!(call_setup(&list, 6).len(), 1);
        let rip = Insn {
            rva: 0,
            text: "lea    rdx,[rip+0x10d710e]        # 0x142f9f558".to_owned(),
        };
        assert_eq!(rip_target(&rip), Some(0x1_42f9_f558));
        assert_eq!(rip_target(&list[0]), None);
        let set = [Insn {
            rva: 0,
            text: "mov    r9d,0x20".to_owned(),
        }];
        assert!(sets(&set, "r9d", 0x20) && !sets(&set, "r9d", 0x21) && !sets(&set, "r8d", 0x20));
    }

    fn insns(texts: &[&str]) -> Vec<Insn> {
        texts
            .iter()
            .enumerate()
            .map(|(k, t)| Insn {
                rva: 0x10 + k as u32,
                text: (*t).to_owned(),
            })
            .collect()
    }

    #[test]
    fn a_trace_needs_the_root_unwritten_before_it() {
        let list = insns(&[
            "mov    rcx,rbx",
            "mov    rdi,rcx",
            "lea    r8,[rdi+0x8]",
            "call   0x10",
        ]);
        assert_eq!(traced_from(&list, 3, "r8", "rcx"), None);
        assert_eq!(traced_from(&list, 3, "r8", "rdi"), None);
        assert_eq!(traced_from(&list[1..], 2, "r8", "rcx"), Some(8));
        let list = insns(&["call   0x10", "mov    rdi,rcx", "lea    r8,[rdi+0x8]"]);
        assert_eq!(traced_from(&list, 2, "r8", "rcx"), None);
        let list = insns(&["mov    ecx,0x1", "lea    r8,[rcx+0x8]"]);
        assert_eq!(traced_from(&list, 1, "r8", "rcx"), None);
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
        let i = |t: &str| Insn {
            rva: 0,
            text: t.to_owned(),
        };
        let access = Shows::Access {
            width: "DWORD",
            disp: 0x40,
            imm: Some(2),
        };
        assert!(shows(&i("mov    DWORD PTR [rcx+0x40],0x2"), &access, 0));
        assert!(!shows(&i("mov    DWORD PTR [rcx+0x40],0x20"), &access, 0));
        assert!(!shows(&i("mov    BYTE PTR [rcx+0x40],0x2"), &access, 0));
        let imm = Shows::Imm {
            mnemonic: "cmp",
            imm: 0x40,
        };
        assert!(shows(&i("cmp    rbx,0x40"), &imm, 0));
        assert!(!shows(&i("cmp    rbx,0x400"), &imm, 0));
        let rip = Shows::Rip {
            target: Rva(0x10),
            plus: 4,
        };
        assert!(shows(
            &i("lea    rax,[rip+0x1]        # 0x140000014"),
            &rip,
            0x1_4000_0000
        ));
        let via = Shows::Via {
            op: "QWORD",
            base: "rdi",
            disp: 8,
        };
        assert!(shows(&i("mov    rcx,QWORD PTR [rdi+0x8]"), &via, 0));
        assert!(!shows(&i("mov    QWORD PTR [rsp+0x8],rbx"), &via, 0));
        assert!(!shows(&i("mov    rcx,QWORD PTR [rdi+0x80]"), &via, 0));
        assert!(!shows(&i("mov    rcx,DWORD PTR [rdi+0x8]"), &via, 0));
        let lea = Shows::Via {
            op: "lea",
            base: "r8",
            disp: 0xf8,
        };
        assert!(shows(&i("lea    rax,[r8+0xf8]"), &lea, 0));
        assert!(!shows(&i("mov    rax,QWORD PTR [r8+0xf8]"), &lea, 0));
        let bare = Shows::Via {
            op: "BYTE",
            base: "rax",
            disp: 0,
        };
        assert!(shows(&i("cmp    BYTE PTR [rax],0x0"), &bare, 0));
        assert!(!shows(&i("cmp    BYTE PTR [rax+0x1],0x0"), &bare, 0));
        assert!(shows(&i("lea    rcx,[rax+rax*2]"), &Shows::Lea3, 0));
        assert!(!shows(&i("lea    rcx,[rax+0x2]"), &Shows::Lea3, 0));
        assert!(!shows(&i("lea    rcx,[rdx+rax*2]"), &Shows::Lea3, 0));
        assert!(!shows(&i("lea    rcx,[rax+rax*2+0x8]"), &Shows::Lea3, 0));
        assert!(!shows(
            &i("mov    rcx,QWORD PTR [rax+rax*2]"),
            &Shows::Lea3,
            0
        ));
        assert!(shows(&i("lea    rcx,[rax+rax*8]"), &Shows::LeaTimes(9), 0));
        assert!(!shows(&i("lea    rcx,[rdx+rax*8]"), &Shows::LeaTimes(9), 0));
        assert!(!shows(&i("lea    rcx,[rax+rax*4]"), &Shows::LeaTimes(9), 0));
        assert!(shows(&i("lea    rsi,[rdi+rcx*4]"), &Shows::LeaScaled(4), 0));
        assert!(!shows(
            &i("lea    rsi,[rdi+rcx*8]"),
            &Shows::LeaScaled(4),
            0
        ));
        assert!(!shows(
            &i("lea    rsi,[rdi+rcx*4+0x8]"),
            &Shows::LeaScaled(4),
            0
        ));
        assert!(shows(
            &i("call   QWORD PTR [rax+0x10]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(!shows(
            &i("call   QWORD PTR [rax+0x18]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(!shows(
            &i("mov    rcx,QWORD PTR [rax+0x10]"),
            &Shows::VCall(0x10),
            0
        ));
        assert!(leaves_the_run("jmp") && leaves_the_run("ret") && leaves_the_run("loopne"));
        assert!(!leaves_the_run("call") && !leaves_the_run("jne") && !leaves_the_run("push"));
    }
}
