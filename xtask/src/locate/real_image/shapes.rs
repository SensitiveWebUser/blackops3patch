// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::LowerHex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use game_data::addr::Rva;

use super::matcher::Insn;
use super::{Image, Loaded, disasm, function_insns};

pub(super) type Captures = HashMap<&'static str, String>;

/// An instruction with branch and data targets written as RVAs.
#[derive(Debug)]
pub(super) struct Line {
    rva: u32,
    text: String,
}

/// `shape` lists instructions in order. `$x` captures a word that must be the same each time (a
/// register at any width), `_` is any word, `?` the rest of the line, `x: ` names the address of
/// its line, and `..` skips ahead to the first place the lines after it fit.
pub(super) struct Pin {
    what: &'static str,
    func: Rva,
    names: &'static str,
    given: &'static [(&'static str, Rva)],
    strings: &'static [(&'static str, &'static str)],
    pub(super) sites: Vec<(&'static str, Rva)>,
    into: u32,
    shows: Vec<(&'static str, String)>,
    shape: Vec<&'static str>,
}

impl Pin {
    /// The shape is in `func`.
    pub(super) fn of(what: &'static str, func: Rva, shape: &[&'static str]) -> Self {
        Self {
            what,
            func,
            names: "",
            given: &[],
            strings: &[],
            sites: Vec::new(),
            into: 0,
            shows: Vec::new(),
            shape: shape.to_vec(),
        }
    }

    /// The shape is in the function of the first of `sites`, and its labels are at the sites.
    pub(super) fn at(
        what: &'static str,
        sites: &[(&'static str, Rva)],
        shape: &[&'static str],
    ) -> Self {
        let mut pin = Self::of(what, sites[0].1, shape);
        pin.sites = sites.to_vec();
        pin
    }

    /// The function names a string that starts like this.
    pub(super) fn naming(mut self, s: &'static str) -> Self {
        self.names = s;
        self
    }

    /// Captures that must be these addresses for the shape to fit.
    pub(super) fn given(mut self, given: &'static [(&'static str, Rva)]) -> Self {
        self.given = given;
        self
    }

    /// Captures that must point at these strings for the shape to fit.
    pub(super) fn strings(mut self, strings: &'static [(&'static str, &'static str)]) -> Self {
        self.strings = strings;
        self
    }

    /// Captures that have these values in every place the shape fits.
    pub(super) fn shows(mut self, values: &[(&'static str, usize)]) -> Self {
        self.shows = values.iter().map(|&(n, v)| (n, hex(v))).collect();
        self
    }

    /// The sites are this many bytes into their instructions.
    pub(super) fn into_insn(mut self, bytes: u32) -> Self {
        self.into = bytes;
        self
    }

    pub(super) fn within(mut self, func: Rva) -> Self {
        self.func = func;
        self
    }
}

fn hex(v: impl LowerHex) -> String {
    format!("{v:#x}")
}

pub(super) fn rva_of(text: &str, base: u64) -> Option<u32> {
    let v = u64::from_str_radix(text.strip_prefix("0x")?, 16).ok()?;
    u32::try_from(v.checked_sub(base)?).ok()
}

fn line(i: &Insn, base: u64) -> Line {
    let (code, note) = i.text.split_once('#').unwrap_or((&i.text, ""));
    let mut text = code.split_whitespace().collect::<Vec<_>>().join(" ");
    text = text
        .replace("*1+", "+")
        .replace("*1-", "-")
        .replace("*1]", "]");
    if let Some((head, index)) = text.strip_suffix("+0x0]").and_then(|t| t.split_once('['))
        && let Some((reg, scale)) = index.split_once('*')
        && !reg.contains('+')
    {
        text = format!("{head}[{scale}*{reg}]");
    }
    if let (Some((head, rest)), Some(rva)) = (text.split_once("[rip"), rva_of(note.trim(), base))
        && let Some((_, tail)) = rest.split_once(']')
    {
        text = format!("{head}[rip:{rva:#x}]{tail}");
    } else if (text.starts_with('j') || text.starts_with("call "))
        && let Some((m, to)) = text.split_once(' ')
        && let Some(rva) = rva_of(to, base)
    {
        text = format!("{m} {rva:#x}");
    }
    Line { rva: i.rva, text }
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

fn agrees(caps: &mut Captures, name: &'static str, value: String) -> bool {
    *caps.entry(name).or_insert_with(|| value.clone()) == value
}

fn split_word(text: &str) -> (&str, &str) {
    let end = text.find(|c: char| !c.is_ascii_alphanumeric());
    text.split_at(end.unwrap_or(text.len()))
}

fn fits(shape: &'static str, text: &str, caps: &mut Captures) -> bool {
    let Some(at) = shape.find(['$', '_', '?']) else {
        return shape == text;
    };
    let (literal, rest) = shape.split_at(at);
    let Some(text) = text.strip_prefix(literal) else {
        return false;
    };
    let (mark, rest) = rest.split_at(1);
    if mark == "?" {
        return true;
    }
    let (word, text) = split_word(text);
    let (name, rest) = if mark == "$" {
        split_word(rest)
    } else {
        ("", rest)
    };
    !word.is_empty()
        && (name.is_empty() || agrees(caps, name, full_reg(word)))
        && fits(rest, text, caps)
}

fn run_fits(run: &[&'static str], list: &[Line], caps: &Captures) -> Option<Captures> {
    let mut caps = caps.clone();
    let list = list.get(..run.len())?;
    run.iter()
        .zip(list)
        .all(|(&shape, l)| match shape.split_once(": ") {
            Some((label, shape)) => {
                agrees(&mut caps, label, hex(l.rva)) && fits(shape, &l.text, &mut caps)
            }
            None => fits(shape, &l.text, &mut caps),
        })
        .then_some(caps)
}

pub(super) fn all_fits(shape: &[&'static str], list: &[Line], given: &Captures) -> Vec<Captures> {
    let mut runs = shape.split(|s| *s == "..");
    let first = runs.next().unwrap_or(&[]);
    let rest: Vec<_> = runs.collect();
    (0..list.len())
        .filter_map(|start| {
            let mut caps = run_fits(first, list.get(start..)?, given)?;
            let mut at = start + first.len();
            for run in &rest {
                let (next, c) = (at..list.len())
                    .find_map(|i| Some((i, run_fits(run, list.get(i..)?, &caps)?)))?;
                (at, caps) = (next + run.len(), c);
            }
            Some(caps)
        })
        .collect()
}

pub(super) fn listing(l: &Loaded, img: &Image, rva: u32) -> Result<Vec<Line>, String> {
    static CHUNKS: OnceLock<HashMap<u32, Vec<pe::RuntimeFunction>>> = OnceLock::new();
    let chunks = CHUNKS.get_or_init(|| img.chunks_by_root());
    let insns = match img.function_of(rva).and_then(|root| chunks.get(&root)) {
        Some(chunks) => chunks
            .iter()
            .flat_map(|c| disasm(l, img, c.begin, c.end - c.begin))
            .collect(),
        None => function_insns(l, img, rva)?,
    };
    Ok(lines(&insns, img))
}

pub(super) fn lines(insns: &[Insn], img: &Image) -> Vec<Line> {
    insns.iter().map(|i| line(i, img.image_base())).collect()
}

/// The functions a listing calls directly, in order.
pub(super) fn callees(list: &[Line]) -> impl Iterator<Item = u32> {
    list.iter()
        .filter_map(|l| rva_of(l.text.strip_prefix("call ")?, 0))
}

pub(super) fn names(img: &Image, list: &[Line], s: &str) -> bool {
    list.iter()
        .filter_map(|l| Some(l.text.split_once("[rip:")?.1.split_once(']')?.0))
        .any(|target| holds(img, target, s))
}

fn holds(img: &Image, rva: &str, s: &str) -> bool {
    rva_of(rva, 0).and_then(|r| img.bytes_at(r, s.len())) == Some(s.as_bytes())
}

fn captured(l: &Loaded, img: &Image, pin: &Pin) -> Result<Captures, String> {
    let what = pin.what;
    let list = listing(l, img, pin.func.0).map_err(|why| format!("{what}: {why}"))?;
    if !pin.names.is_empty() && !names(img, &list, pin.names) {
        return Err(format!(
            "{what}: its function does not name {:?}",
            pin.names
        ));
    }
    let given: Captures = pin.given.iter().map(|&(n, r)| (n, hex(r.0))).collect();
    let mut found = all_fits(&pin.shape, &list, &given);
    found.retain(|c| pin.strings.iter().all(|(n, s)| holds(img, &c[n], s)));
    let sites = pin.sites.iter().map(|&(n, r)| (n, hex(r.0 - pin.into)));
    for (name, want) in sites.chain(pin.shows.iter().cloned()) {
        let got: HashSet<&String> = found.iter().map(|c| &c[name]).collect();
        if got != HashSet::from([&want]) {
            return Err(format!("{what}: {name} is {got:?}, not {want}"));
        }
    }
    found
        .into_iter()
        .next()
        .ok_or_else(|| format!("{what}: its shape is not in its function"))
}

/// The captures of each pin's first fit, once every pin holds.
pub(super) fn proved(l: &Loaded, img: &Image, pins: &[Pin]) -> Vec<Captures> {
    let (found, bad): (Vec<_>, Vec<_>) = pins
        .iter()
        .map(|pin| captured(l, img, pin))
        .partition(Result::is_ok);
    let bad: Vec<_> = bad.into_iter().filter_map(Result::err).collect();
    assert!(bad.is_empty(), "{} off:\n{}", bad.len(), bad.join("\n"));
    found.into_iter().flatten().collect()
}

#[test]
fn shapes_capture_skip_and_label() {
    let list: Vec<Line> = [
        "mov    rdi,rcx",
        "mov    eax,DWORD PTR [rcx+rdx*1+0x8]",
        "test   al,al",
        "je     0x140000005",
        "lea    rcx,[rip+0x10]        # 0x140000020",
        "xor    eax,eax",
        "ret",
    ]
    .iter()
    .zip(0..)
    .map(|(t, rva)| {
        let text = (*t).to_owned();
        line(&Insn { rva, text }, 0x1_4000_0000)
    })
    .collect();
    let given = Captures::from([("eight", hex(8))]);
    let count = |shape: &[&'static str]| all_fits(shape, &list, &given).len();
    assert_eq!(count(&["mov $v,DWORD PTR [_+_+$eight]", "test $v,$v"]), 1);
    assert_eq!(count(&["mov $v,DWORD PTR [$v+?"]), 0);
    assert_eq!(count(&["je $out", "..", "out: xor eax,eax", "ret"]), 1);
    assert_eq!(count(&["je $out", "..", "out: ret"]), 0);
    assert_eq!(count(&["lea rcx,[rip:0x20]"]), 1);
    assert_eq!(count(&["mov _,?"]), 2);
    for (gnu, same) in [
        (
            "mov    BYTE PTR [rbx+rcx*1-0x1],al",
            "mov BYTE PTR [rbx+rcx-0x1],al",
        ),
        ("lea    eax,[rcx*8+0x0]", "lea eax,[8*rcx]"),
        ("lea    eax,[rbx+rcx*8+0x0]", "lea eax,[rbx+rcx*8+0x0]"),
    ] {
        let text = gnu.to_owned();
        assert_eq!(line(&Insn { rva: 0, text }, 0).text, same);
    }
    assert_eq!(count(&["ret", "?"]), 0);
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
}
