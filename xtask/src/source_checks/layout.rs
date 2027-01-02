// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::consts::{ConstTable, LiteralConst, literal_const, substituted};
use super::hex::AddressAllowlist;
use super::patterns::pattern_spans;
use super::runtime_code;
use super::tok::{KEYWORDS, Tok, call_args, const_items, opener, operand, tokens, turbofish_start};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LayoutHit {
    pub line: usize,
    pub what: String,
    pub konst: Option<LiteralConst>,
}

impl LayoutHit {
    pub(super) fn at(lit: &Tok<'_>, what: String) -> Self {
        let what = match lit.konst {
            Some(k) => format!("{what} (const {})", k.name),
            None => what,
        };
        Self {
            line: lit.line,
            what,
            konst: lit.konst.cloned(),
        }
    }
}

const KEYED: [&str; 10] = [
    "int", "uint", "uchar", "boolean", "short", "u64", "float", "xuid", "string", "glob",
];
const OFFSET_FIRST: [&str; 3] = ["mutable_client_info", "i32_at", "u64_at"];
const ADDS: [&str; 10] = [
    "wrapping_add",
    "checked_add",
    "saturating_add",
    "add",
    "offset",
    "wrapping_offset",
    "sub",
    "wrapping_sub",
    "checked_sub",
    "saturating_sub",
];
const CASTS: [&str; 3] = ["cast", "cast_mut", "cast_const"];
const BYTE_ADDS: [&str; 5] = [
    "byte_add",
    "wrapping_byte_add",
    "byte_offset",
    "wrapping_byte_offset",
    "byte_sub",
];

fn pointerish(t: &Tok<'_>) -> bool {
    let l = t.text.to_ascii_lowercase();
    t.is_ident()
        && (["base", "ptr", "addr", "vtable", "vtbl"]
            .iter()
            .any(|w| l.contains(w))
            || l == "vt")
}

fn literal<'t, 'a>(arg: &'t [Tok<'a>]) -> Option<&'t Tok<'a>> {
    match arg {
        [n] if n.is_number() => Some(n),
        [n, a, _] if n.is_number() && a.is("as") => Some(n),
        [minus, rest @ ..] if minus.is("-") => literal(rest),
        _ => None,
    }
}

/// The number in a one-argument call such as `at(8)`.
fn wrapped<'t, 'a>(arg: &'t [Tok<'a>]) -> Option<&'t Tok<'a>> {
    match arg {
        [f, o, n @ .., c] if f.is_ident() && o.is("(") && c.is(")") => literal(n),
        _ => None,
    }
}

fn callee_before<'t, 'a>(t: &'t [Tok<'a>], at: usize) -> Option<&'t Tok<'a>> {
    let close = at.checked_sub(1)?;
    t.get(close).filter(|c| c.is(")"))?;
    let mut name = opener(t, close, "(", ")")?.checked_sub(1)?;
    if t.get(name)?.is(">") {
        let lt = opener(t, name, "<", ">")?;
        name = lt
            .checked_sub(1)
            .filter(|&c| t.get(c).is_some_and(|c| c.is("::")))?;
        name = name.checked_sub(1)?;
    }
    t.get(name).filter(|c| c.is_ident())
}

fn pointer_before(t: &[Tok<'_>], at: usize, vars: &BTreeSet<&str>) -> bool {
    let Some(last) = at.checked_sub(1).and_then(|k| t.get(k)) else {
        return false;
    };
    if last.is_ident() {
        return pointerish(last) || vars.contains(last.text);
    }
    if !last.is(")") {
        return false;
    }
    if callee_before(t, at).is_some_and(|c| pointerish(c) || CASTS.contains(&c.text)) {
        return true;
    }
    let close = at.saturating_sub(1);
    opener(t, close, "(", ")").is_some_and(|open| {
        let inner = t.get(open.saturating_add(1)..close).unwrap_or(&[]);
        inner
            .windows(2)
            .any(|w| matches!(w, [a, s] if a.is("as") && s.is("*")))
    })
}

fn hex_index<'t, 'a>(arg: &'t [Tok<'a>]) -> Option<&'t Tok<'a>> {
    let only = arg.iter().all(|x| x.is_number() || x.is(".") || x.is("="));
    only.then(|| arg.iter().find(|x| x.is_hex())).flatten()
}

fn layout_name(name: &str) -> bool {
    name == "OFF"
        || name.starts_with("OFF_")
        || name.ends_with("_AT")
        || name
            .split('_')
            .any(|w| matches!(w, "OFFSET" | "STRIDE" | "DISP" | "SLOT"))
}

#[cfg(test)]
pub fn layout_literals(contents: &str) -> Vec<(usize, String)> {
    layout_hits("", contents, &ConstTable::default())
        .into_iter()
        .map(|h| (h.line, h.what))
        .collect()
}

pub fn layout_hits(file: &str, contents: &str, table: &ConstTable) -> Vec<LayoutHit> {
    let code = runtime_code(contents);
    let raw = tokens(&code);
    let t = substituted(file, &raw, table);
    let mut out = shape_literals(&t, &pointer_vars(&t));
    out.extend(layout_consts(file, &t));
    out.sort();
    out.dedup();
    out
}

/// Consts and statics with a layout name and a value made only of numbers.
fn layout_consts(file: &str, t: &[Tok<'_>]) -> Vec<LayoutHit> {
    const_items(t)
        .into_iter()
        .filter(|(name, ..)| layout_name(name))
        .filter_map(|(name, start, end)| {
            let init = t.get(start..end)?;
            let konst = literal_const(file, name, init)?;
            let sign = if konst.negative { "-" } else { "" };
            Some(LayoutHit {
                line: init.first()?.line,
                what: format!("const {} = {sign}{}", konst.name, konst.literal),
                konst: Some(konst),
            })
        })
        .collect()
}

/// The hits that no row in `own` covers, each with its file, and the rows that cover no hit. Hits on
/// constants defined under `exempt_dirs` are dropped.
pub(super) fn unlisted<'f>(
    files: &'f [(String, String)],
    exempt_dirs: &[&str],
    own: &AddressAllowlist,
    hits: impl Fn(&str, &str) -> Vec<LayoutHit>,
) -> (Vec<(&'f str, LayoutHit)>, AddressAllowlist) {
    let mut stale = own.clone();
    let mut out = Vec::new();
    for (rel, text) in files {
        for hit in hits(rel, text) {
            if let Some(d) = &hit.konst {
                if exempt_dirs.iter().any(|dir| d.file.starts_with(dir)) {
                    continue;
                }
                let key = (d.file.clone(), d.name.clone(), Some(d.value));
                if own.contains(&key) {
                    stale.remove(&key);
                    continue;
                }
            }
            out.push((rel.as_str(), hit));
        }
    }
    (out, stale)
}

pub fn layout_problems(
    files: &[(String, String)],
    table: &ConstTable,
    own_path: &str,
    own: &AddressAllowlist,
) -> Vec<String> {
    let (hits, stale) = unlisted(files, &[], own, |rel, text| layout_hits(rel, text, table));
    let new = hits.into_iter().map(|(rel, hit)| {
        format!(
            "{rel}:{}: layout literal in `{}`. Game offsets, strides, sizes, ids and vtable slots \
             belong in crates/game-data (layout, or steam for Steam vtable slots), pinned in \
             xtask/src/locate/real_image/; use the named value here. A const that is not a game \
             value gets a `layout` row in {own_path}",
            hit.line, hit.what
        )
    });
    let stale = stale.into_iter().map(|(file, name, value)| {
        let value = value.map_or("table".to_owned(), |v| format!("{v:#X}"));
        format!("{own_path}: `{file} {name} {value}` is used as no layout literal; remove `layout`")
    });
    new.chain(stale).collect()
}

fn pointer_vars<'a>(t: &[Tok<'a>]) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    for (k, x) in t.iter().enumerate() {
        let next = |n: usize| t.get(k.saturating_add(n));
        if x.is_ident()
            && next(1).is_some_and(|c| c.is(":"))
            && next(2).is_some_and(|s| s.is("*") || s.is("NonNull"))
        {
            out.insert(x.text);
        }
        if x.is("let") {
            let mut n = k.saturating_add(1);
            if t.get(n).is_some_and(|m| m.is("mut")) {
                n = n.saturating_add(1);
            }
            let Some(name) = t.get(n).filter(|v| v.is_ident()) else {
                continue;
            };
            let Some(end) = (n..t.len()).find(|&j| t.get(j).is_some_and(|e| e.is(";"))) else {
                continue;
            };
            let init = t.get(n..end).unwrap_or(&[]);
            let pointer = init.windows(3).any(|w| match w {
                [a, s, _] if a.is("as") && s.is("*") => true,
                [d, a, o] if d.is(".") && o.is("(") => a.is("addr") || CASTS.contains(&a.text),
                [c, s, _] if c.is(":") && s.is("*") => true,
                _ => false,
            });
            if pointer {
                out.insert(name.text);
            }
        }
    }
    out
}

fn has_addr(arg: &[Tok<'_>]) -> bool {
    arg.windows(2).any(|w| match w {
        [a, c] => a.is("addr") && c.is("::"),
        _ => false,
    }) || arg.windows(3).any(|w| match w {
        [d, a, o] => d.is(".") && a.is("addr") && o.is("("),
        _ => false,
    })
}

fn offset_parts<'t, 'a>(arg: &'t [Tok<'a>], decimal: bool) -> Vec<&'t Tok<'a>> {
    let mut out = Vec::new();
    let keep = |l: &Tok<'_>| l.is_hex() || decimal;
    if let Some(l) = literal(arg).filter(|l| keep(l)) {
        out.push(l);
    }
    for (k, x) in arg.iter().enumerate() {
        if !x.is_number() {
            continue;
        }
        let prev = k.checked_sub(1).and_then(|p| arg.get(p));
        let prev2 = k.checked_sub(2).and_then(|p| arg.get(p));
        let next = arg.get(k.saturating_add(1));
        let next2 = arg.get(k.saturating_add(2));
        let operand = |o: Option<&Tok<'_>>| o.is_some_and(|o| o.is_ident() || o.is(")"));
        let stride = (prev.is_some_and(|p| p.is("*")) && operand(prev2))
            || (next.is_some_and(|n| n.is("*")) && operand(next2));
        let named = (prev.is_some_and(|p| p.is("+") || p.is("-"))
            && prev2.is_some_and(Tok::is_const_name))
            || (next.is_some_and(|n| n.is("+")) && next2.is_some_and(Tok::is_const_name));
        let small = matches!(x.text, "0" | "1");
        if keep(x) && ((stride && !small) || (named && !x.is("0"))) {
            out.push(x);
        }
    }
    out
}

/// Layout literals by the shape of the code around them. Each literal is reported once, by the
/// first rule that matches it.
fn shape_literals(t: &[Tok<'_>], vars: &BTreeSet<&str>) -> Vec<LayoutHit> {
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    let mut flag = |lit: &Tok<'_>, what: String| {
        if seen.insert(std::ptr::from_ref(lit).addr()) {
            out.push(LayoutHit::at(lit, what));
        }
    };
    let at = |k: Option<usize>| k.and_then(|k| t.get(k));
    let mut repr_c_from = None;
    let in_assert = marked(t, assert_args(t));
    let in_pattern = marked(t, pattern_spans(t));
    for (i, tok) in t.iter().enumerate() {
        let back = |n: usize| at(i.checked_sub(n));
        let fwd = |n: usize| at(i.checked_add(n));
        if tok.is("(") {
            let args = call_args(t, i);
            let direct = back(1).filter(|n| n.is_ident() && !KEYWORDS.contains(&n.text));
            let name = turbofish_callee(t, i).or(direct);
            let n = name.map_or(String::new(), |n| n.text.to_ascii_lowercase());
            let dotted = name.is_some() && {
                let k = turbofish_start(t, i);
                k.checked_sub(2)
                    .and_then(|d| t.get(d))
                    .is_some_and(|d| d.is("."))
            };
            let first = args.first().copied().unwrap_or(&[]);
            if dotted && (ADDS.contains(&n.as_str()) || BYTE_ADDS.contains(&n.as_str())) {
                let recv = turbofish_start(t, i).saturating_sub(2);
                let bytes = BYTE_ADDS.contains(&n.as_str());
                let decimal = bytes
                    || pointer_before(t, recv, vars)
                    || matches!(n.as_str(), "add" | "offset" | "wrapping_offset" | "sub")
                    || dereferenced(t, i);
                let step = !bytes && literal(first).is_some_and(|l| matches!(l.text, "0" | "1"));
                for lit in offset_parts(first, decimal).into_iter().filter(|_| !step) {
                    flag(lit, format!("{n}({}", lit.text));
                }
            }
            let field_ctor =
                back(2).is_some_and(|d| d.is("::")) && back(3).is_some_and(|f| f.is("Field"));
            let offsets: Vec<&[Tok<'_>]> = if dotted && KEYED.contains(&n.as_str()) {
                args.get(1).copied().into_iter().collect()
            } else if dotted && OFFSET_FIRST.contains(&n.as_str()) {
                vec![first]
            } else if field_ctor {
                args.clone()
            } else {
                Vec::new()
            };
            let before = if args.len() == 1 { "" } else { ".., " };
            for a in offsets {
                for lit in wrapped(a).into_iter().chain(offset_parts(a, true)) {
                    flag(lit, format!("{n}({before}{}", lit.text));
                }
            }
            if dotted
                && matches!(n.as_str(), "string" | "glob")
                && let Some(lit) = args.get(2).and_then(|a| literal(a).or(wrapped(a)))
            {
                flag(lit, format!("{n}(.., {}", lit.text));
            }
            if ["vfn", "vtable", "vtbl", "vcall", "slot"]
                .iter()
                .any(|w| n.contains(w))
            {
                for lit in args.iter().filter_map(|a| literal(a)) {
                    flag(lit, format!("{n}(.., {}) vtable slot", lit.text));
                }
            }
            let size = match n.as_str() {
                "copy_nonoverlapping" | "copy" | "write_bytes" if dotted && args.len() == 2 => {
                    args.get(1)
                }
                "copy_nonoverlapping" | "copy" | "write_bytes" => args.get(2),
                "copy_to" | "copy_to_nonoverlapping" | "copy_from" | "copy_from_nonoverlapping" => {
                    args.get(1)
                }
                "from_raw_parts" | "from_raw_parts_mut" => args.get(1),
                _ => None,
            };
            if let Some(lit) = size
                .and_then(|a| literal(a))
                .filter(|l| !matches!(l.text, "0" | "1"))
            {
                flag(lit, format!("{n}(.., {}) size", lit.text));
            }
            if matches!(n.as_str(), "get" | "get_mut")
                && dotted
                && let Some(lit) = field_range(first)
            {
                flag(lit, format!("{n}({}..)", lit.text));
            }
            let helper = matches!(n.as_str(), "read" | "write")
                || n.starts_with("read_")
                || (n.starts_with("write_") && n != "write_bytes");
            if helper && let Some(off) = args.get(1) {
                let wrapped = wrapped(off).filter(|_| n.starts_with("read_") && args.len() == 2);
                for lit in wrapped.into_iter().chain(offset_parts(off, true)) {
                    flag(lit, format!("{n}(<ptr>, {}", lit.text));
                }
            }
            if args.len() >= 2 && args.iter().any(|a| has_addr(a)) {
                for a in args.iter().filter(|a| !has_addr(a)) {
                    let offset = literal(a).filter(|l| !l.is("0"));
                    for lit in offset.into_iter().chain(offset_parts(a, false)) {
                        flag(lit, format!("({{addr}}, {})", lit.text));
                    }
                }
            }
            if let (Some(name), [arg]) = (direct, args.as_slice())
                && let Some(lit) = literal(arg).filter(|l| l.is_hex()).or(hex_index(arg))
            {
                flag(lit, format!("{}({}", name.text, lit.text));
            }
        }
        if tok.is("[") {
            let prev = back(1);
            let indexing = prev.is_some_and(|b| {
                (b.is_ident() && !KEYWORDS.contains(&b.text)) || b.is(")") || b.is("]")
            });
            let view = prev.is_some_and(|b| pointerish(b) || vars.contains(b.text))
                || (prev.is_some_and(|b| b.is(")")) && pointer_before(t, i, vars));
            if indexing && let Some(arg) = call_args(t, i).first() {
                let range = hex_index(arg).into_iter().chain(field_range(arg));
                for lit in range.chain(offset_parts(arg, view)) {
                    flag(lit, format!("[{}]", lit.text));
                }
            }
        }
        if (tok.is("+") || tok.is("-")) && !fwd(1).is_some_and(|g| g.is(">")) {
            let from = if fwd(1).is_some_and(|e| e.is("=")) {
                i.saturating_add(2)
            } else {
                i.saturating_add(1)
            };
            let rhs = t
                .get(from..from.saturating_add(3).min(t.len()))
                .unwrap_or(&[]);
            let ends = [rhs.first(), back(1)];
            let pointer = ends
                .into_iter()
                .flatten()
                .any(|x| pointerish(x) || vars.contains(x.text))
                || callee_before(t, i).is_some_and(pointerish);
            let near = ends
                .into_iter()
                .flatten()
                .filter(|x| x.is_number() && (x.is_hex() || pointer));
            for lit in near.chain(offset_parts(rhs, pointer_before(t, i, vars))) {
                flag(lit, format!("{} {}", tok.text, lit.text));
            }
        }
        if (tok.is("parse_copy") || tok.is("filter_carried"))
            && fwd(1).is_some_and(|c| c.is("::"))
            && fwd(2).is_some_and(|c| c.is("<"))
            && let Some(lit) = fwd(3).filter(|n| n.is_number())
        {
            flag(lit, format!("{}::<literal>", tok.text));
        }
        if tok.is_hex() && !in_assert.get(i).copied().unwrap_or(false) {
            let cmp = |k: Option<usize>, other: Option<usize>| {
                let op = k.and_then(|k| t.get(k)).map_or("", |x| x.text);
                let o2 = other.and_then(|k| t.get(k)).map_or("", |x| x.text);
                matches!(op, "<" | ">") && !matches!(o2, "<" | ">" | "-")
                    || matches!((op, o2), ("=", "=" | "!" | "<" | ">"))
            };
            let whole = operand(t, i);
            let (from, to) = whole.as_ref().map_or((i, i), |o| (o.from, o.to));
            let left = |n: usize| at(from.checked_sub(n));
            let right = |n: usize| at(to.checked_add(n));
            let before = cmp(from.checked_sub(1), from.checked_sub(2))
                || whole.is_some_and(|o| o.bounds_contains(t));
            let masked = left(1).is_some_and(|x| x.is("&")) && !left(2).is_some_and(|x| x.is("&"));
            let after = right(1).is_some_and(|x| x.is("<") || x.is(">") || x.is("="))
                && cmp(to.checked_add(1), to.checked_add(2))
                || right(1).is_some_and(|x| x.is("!"))
                    && right(2).is_some_and(|x| x.is("="))
                    && !masked
                || fwd(1).is_some_and(|x| x.is("=")) && fwd(2).is_some_and(|x| x.is(">"))
                || fwd(1).is_some_and(|x| x.is("|"));
            if before || after || in_pattern.get(i).copied().unwrap_or(false) {
                flag(tok, format!("{} compared or matched", tok.text));
            }
        }
        if tok.is("/")
            && back(1).is_some_and(Tok::is_hex)
            && let Some(lit) = back(1)
        {
            flag(lit, format!("{} / ..", lit.text));
        }
        if tok.is("#")
            && fwd(1).is_some_and(|b| b.is("["))
            && fwd(2).is_some_and(|r| r.is("repr"))
            && fwd(4).is_some_and(|c| c.is("C"))
        {
            repr_c_from = Some(i);
        }
        if tok.is("struct")
            && let Some(from) = repr_c_from.take()
            && t.get(from..i)
                .is_some_and(|g| !g.iter().any(|x| x.is(";") || x.is("}")))
            && let Some(body) = struct_body(t, i)
        {
            for (k, _) in body.iter().enumerate().filter(|(_, x)| x.is(";")) {
                let end = super::tok::closer(body, k, "[", "]").unwrap_or(k);
                let len = body.get(k..end).unwrap_or(&[]);
                let what = || {
                    let texts: Vec<&str> = len.iter().skip(1).map(|x| x.text).collect();
                    format!("#[repr(C)] field [_; {}]", texts.join(" "))
                };
                for (n, x) in len.iter().enumerate() {
                    if x.is_number() && !super::tok::not_an_int(len, n) {
                        flag(x, what());
                    }
                }
            }
        }
    }
    out
}

fn struct_body<'t, 'a>(t: &'t [Tok<'a>], at: usize) -> Option<&'t [Tok<'a>]> {
    let is = |k: usize, s: &str| t.get(k).is_some_and(|x| x.is(s));
    let mut from = at.saturating_add(2);
    if is(from, "<") {
        from = super::tok::closer(t, from, "<", ">")?.saturating_add(1);
    }
    if is(from, "(") {
        return t.get(from..super::tok::closer(t, from, "(", ")")?);
    }
    let open = (from..t.len()).find(|&k| is(k, "{") || is(k, ";"))?;
    t.get(open..super::tok::closer(t, open, "{", "}").filter(|_| is(open, "{"))?)
}

/// Which tokens of `t` are in one of `spans`.
fn marked(t: &[Tok<'_>], spans: Vec<(usize, usize)>) -> Vec<bool> {
    let mut out = vec![false; t.len()];
    for (from, to) in spans {
        for f in out.get_mut(from..to).into_iter().flatten() {
            *f = true;
        }
    }
    out
}

fn assert_args(t: &[Tok<'_>]) -> Vec<(usize, usize)> {
    let asserts = t.iter().enumerate().filter(|(k, x)| {
        x.text.contains("assert") && t.get(k.saturating_add(1)).is_some_and(|b| b.is("!"))
    });
    asserts
        .filter_map(|(k, _)| {
            let open = k.saturating_add(2);
            t.get(open).filter(|o| o.is("("))?;
            Some((open, super::tok::closer(t, open, "(", ")")?))
        })
        .collect()
}

fn field_range<'t, 'a>(arg: &'t [Tok<'a>]) -> Option<&'t Tok<'a>> {
    match arg {
        [a, d1, d2, b] | [a, d1, d2, _, b]
            if a.is_number() && b.is_number() && d1.is(".") && d2.is(".") && !a.is("0") =>
        {
            Some(a)
        }
        _ => None,
    }
}

fn memory_call(name: &str) -> bool {
    matches!(
        name,
        "read" | "write" | "is_bad_read_ptr" | "is_bad_write_ptr" | "from_raw_parts"
    ) || name.starts_with("read_")
        || name.starts_with("write_")
        || name.starts_with("from_raw_parts")
        || name.starts_with("copy")
}

fn dereferenced(t: &[Tok<'_>], open: usize) -> bool {
    let Some(close) = super::tok::closer(t, open, "(", ")") else {
        return false;
    };
    let after = |n: usize| t.get(close.saturating_add(n));
    if after(1).is_some_and(|a| a.is("as")) && after(2).is_some_and(|s| s.is("*")) {
        return true;
    }
    let mut start = open.saturating_sub(1);
    while start >= 2
        && t.get(start.saturating_sub(1)).is_some_and(|d| d.is("."))
        && t.get(start.saturating_sub(2)).is_some_and(|r| r.is_ident())
    {
        start = start.saturating_sub(2);
    }
    let before = start.checked_sub(1).and_then(|k| t.get(k));
    if before.is_some_and(|b| b.is("("))
        && after(1).is_some_and(|a| a.is(",") || a.is(")"))
        && let Some(callee) = start.checked_sub(2).and_then(|k| t.get(k))
        && memory_call(&callee.text.to_ascii_lowercase())
    {
        return true;
    }
    let end = if after(1).is_some_and(|q| q.is("?")) {
        2
    } else {
        1
    };
    if before.is_some_and(|b| b.is("="))
        && after(end).is_some_and(|a| a.is(";"))
        && start
            .checked_sub(3)
            .and_then(|k| t.get(k))
            .is_some_and(|l| l.is("let") || l.is("mut"))
        && let Some(name) = start.checked_sub(2).and_then(|k| t.get(k))
    {
        return deref_names(t).contains(name.text);
    }
    false
}

fn deref_names<'a>(t: &[Tok<'a>]) -> BTreeSet<&'a str> {
    let mut out = BTreeSet::new();
    for (k, x) in t.iter().enumerate() {
        let next = |n: usize| t.get(k.saturating_add(n));
        if !x.is_ident() {
            continue;
        }
        if next(1).is_some_and(|a| a.is("as")) && next(2).is_some_and(|s| s.is("*")) {
            out.insert(x.text);
        }
        let prev = |n: usize| k.checked_sub(n).and_then(|p| t.get(p));
        if prev(1).is_some_and(|o| o.is("("))
            && next(1).is_some_and(|c| c.is(",") || c.is(")"))
            && prev(2).is_some_and(|c| memory_call(&c.text.to_ascii_lowercase()))
        {
            out.insert(x.text);
        }
    }
    out
}

fn turbofish_callee<'t, 'a>(t: &'t [Tok<'a>], open: usize) -> Option<&'t Tok<'a>> {
    let k = turbofish_start(t, open);
    (k != open)
        .then(|| k.checked_sub(1).and_then(|n| t.get(n)))
        .flatten()
        .filter(|n| n.is_ident())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flagged(src: &str) -> Vec<usize> {
        let mut lines: Vec<usize> = layout_literals(src).into_iter().map(|(l, _)| l).collect();
        lines.dedup();
        lines
    }

    #[test]
    fn literal_offsets_are_flagged() {
        let src = "let a = p.int(c\"statenum\", 0x0);\n\
                   let b = base.wrapping_add(0x18);\n\
                   let c = p.string(c\"key\", 36, 0x20);\n\
                   let d = p.mutable_client_info(0x40);\n\
                   let e = p.i32_at(0x60);\n\
                   let f = x.checked_add(0x410)?;\n\
                   let g = parse_copy::<0x8, _>(lm, f);\n\
                   filter_carried::<0x8, _>(&HOOK, args, f, m, g);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn one_literal_is_reported_once() {
        for src in [
            "p.int(c\"k\", 0x8);\n",
            "p.mutable_client_info(0x40);\n",
            "Field::int(c\"x\", 0x4);\n",
            "let a = base + 0x18;\n",
            "let a = base + 0x18 as usize;\n",
            "let a = b.get(0x18..0x20);\n",
            "let a = slot_at(0x18);\n",
            "let a = read_u32(GAME.addr(X), 0x18);\n",
        ] {
            assert_eq!(layout_literals(src).len(), 1, "{:?}", layout_literals(src));
        }
        assert_eq!(layout_literals("p.string(c\"k\", 0x8, 0x40);\n").len(), 2);
    }

    #[test]
    fn a_byte_step_and_a_literal_on_either_side_are_flagged() {
        let src = "let a = ptr.byte_add(0);\nlet b = ptr.byte_sub(1);\nlet c = 24 + base;\n\
                   let d = ptr.add(1);\n";
        assert_eq!(flagged(src), [1, 2, 3]);
    }

    #[test]
    fn calls_split_over_lines_are_flagged() {
        let src = "let a = p.string(\n    c\"sessionid\",\n    0x5320,\n    0x40,\n);\n\
                   let b = base.wrapping_add(\n    0x18,\n);\n\
                   let g = parse_copy::<\n    0x8,\n    _,\n>(lm, f);\n\
                   let h = parse_copy\n    ::<8, _>(lm, f);\n";
        assert_eq!(flagged(src), [3, 4, 7, 10, 14]);
    }

    #[test]
    fn a_literal_through_a_one_argument_call_is_flagged() {
        let src = "let a = p.int(c\"k\", at(0x8));\nlet b = at(0x8);\nlet c = p.int(K, at(8));\n";
        assert_eq!(flagged(src), [1, 2, 3]);
    }

    #[test]
    fn pointer_arithmetic_with_a_literal_is_flagged() {
        let src = "let a = base + 0x18;\n\
                   let b = ptr.byte_add(0x18);\n\
                   let c = ptr.byte_add(24);\n\
                   let d = base.wrapping_add(24);\n\
                   let e = (p as usize) + 0x18;\n\
                   let f = 24 + session_ptr;\n\
                   let g = ptr.wrapping_byte_add(8);\n\
                   addr += 0x10;\n\
                   let h = client_base.add(3);\n\
                   let i = GAME.addr(addr::X) + 35392 * inst;\n\
                   let j = f(GAME.addr(x::Y(1)) + 8);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    #[test]
    fn a_decimal_added_to_a_call_or_cast_pointer_is_flagged() {
        let src = "let a = GAME.addr(addr::X).wrapping_add(24);\n\
                   let b = (client as *const u8).add(24);\n\
                   let c = p.cast::<u8>().add(24);\n\
                   let d = p.cast_mut::<u8>().wrapping_add(24);\n\
                   let e = GAME.addr(X).checked_sub(8);\n\
                   let f = len(x).saturating_add(24);\n\
                   let g = (n as usize).wrapping_add(24);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn string_and_glob_sizes_are_flagged() {
        let src = "let a = p.string(c\"k\", OFF, 64);\n\
                   let b = p.glob(c\"k\", OFF, 0x40);\n\
                   let c = p.glob(c\"k\", OFF, at(64));\n\
                   let d = p.string(c\"k\", OFF, SIZE);\n\
                   let e = p.int(c\"k\", OFF, 64);\n";
        assert_eq!(flagged(src), [1, 2, 3]);
    }

    #[test]
    fn subtraction_indexing_read_helpers_and_local_consts_are_flagged() {
        let src = "let a = ptr.sub(24);\n\
                   let b = base - 0x18;\n\
                   let c = buf[0x18];\n\
                   let d = buf.get(0x18..);\n\
                   let e = read_u32(p, 0x18);\n\
                   fn f() { const OFF: usize = 0x18; }\n\
                   let g = &bytes[0x4..0x8];\n\
                   addr -= 24;\n\
                   let h = read_u64(p, at(8));\n\
                   fn i() { let s = || { const NAME_OFFSET: usize = 24; }; }\n\
                   fn j() { const ENTRY_AT: u32 = 8 as u32; }\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
    }

    #[test]
    fn counters_arrays_types_and_item_consts_pass() {
        let src = "let a = n.sub(1);\n\
                   let b = len - 1;\n\
                   let c = buf[1];\n\
                   let d = [0x18; 4];\n\
                   let e: [u8; 0x10] = x;\n\
                   let f = vec![0x18];\n\
                   fn g() -> usize { 0 }\n\
                   const OFF: usize = layout::X;\n\
                   fn h() { const PAGE: usize = 0x1000; const SEEN_OFF: u8 = 1; }\n\
                   let i = read_u32(p, OFF);\n\
                   let j = buf[i..i + 4];\n\
                   let k = x.get(OFF..);\n\
                   #[repr(C)]\n\
                   let m = read_u32(p);\n";
        assert!(flagged(src).is_empty(), "{:?}", layout_literals(src));
    }

    #[test]
    fn field_rows_with_a_literal_are_flagged() {
        let src = "const R: [Field; 2] = [\n    Field::int(c\"x\", 0x4),\n    Field::string(\n        \
                   c\"y\",\n        OFF,\n        16,\n    ),\n];\n";
        assert_eq!(flagged(src), [2, 6]);
    }

    #[test]
    fn named_offsets_and_counters_pass() {
        let src = "let a = p.int(c\"statenum\", ls::HEADER_OFF);\n\
                   let b = base.wrapping_add(lobby_state::CLIENTS);\n\
                   let i = i.wrapping_add(1);\n\
                   let s = p.string(c\"key\", KEY, SIZE);\n\
                   let g = parse_copy::<{ frame::SIZE }, _>(lm, f);\n\
                   filter_carried::<{ frame::SIZE }, _>(&HOOK, args, f, m, g);\n\
                   let n = walk(p, 0, rows);\n\
                   let w = word.int(4);\n\
                   let k = n + 1;\n\
                   let m = count.saturating_add(2);\n\
                   let o = len(x) + 4;\n\
                   let q = base.wrapping_add(at(OFF));\n\
                   let r = Field::int(c\"x\", OFF);\n\
                   if (0x1 & flags) != 0 {}\n\
                   // p.int(c\"x\", 0x4)\n\
                   let t = \"p.int(c\\\"x\\\", 0x4)\";\n";
        assert!(flagged(src).is_empty(), "{:?}", layout_literals(src));
    }

    #[test]
    fn decimal_offsets_on_pointer_variables_are_flagged() {
        let src = "fn f(client: *const u8, n: usize) {\n\
                   let a = client.wrapping_add(40);\n\
                   let p = GAME.addr(addr::X);\n\
                   let b = p.wrapping_add(1234);\n\
                   let q = raw as *const u8;\n\
                   let c = q.checked_add(8);\n\
                   let d = n.wrapping_add(4);\n\
                   let e = x.add(1234);\n\
                   let g = x.offset(8);\n}\n";
        assert_eq!(flagged(src), [2, 4, 6, 8, 9]);
    }

    #[test]
    fn index_strides_are_flagged() {
        let src = "let a = base + i * 0x490;\n\
                   let b = p.add(i * 0x490);\n\
                   let c = buf[i * 0x24];\n\
                   let d = q.wrapping_add(0x490 * i);\n\
                   let e = ptr.wrapping_add(slot * 24);\n\
                   let f = p.byte_add(n * 36);\n\
                   let g = v[i * 4];\n\
                   let h = count.saturating_add(i * 2);\n\
                   let k = p.add(i * 1);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn named_offsets_with_a_literal_are_flagged() {
        let src = "let a = read_u32(base, OFF + 4);\n\
                   let b = p.int(c\"k\", layout::NAME + 8);\n\
                   let c = base.wrapping_add(CLIENTS - 4);\n\
                   let d = p.i32_at(HEADER + 2);\n\
                   let e = Field::int(c\"x\", OFF + 0x10);\n\
                   let f = read_u32(base, OFF + n);\n\
                   let g = n.wrapping_add(MAX + 0);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn vtable_slots_are_flagged() {
        let src = "let a = call_vfn(obj, 27);\n\
                   let b = slot_at(vt, 13);\n\
                   let c = vtable_entry(obj, 0x88 / 8);\n\
                   let d = 0x88 / 8;\n\
                   let e = vt[13];\n\
                   let f = len / 8;\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn helpers_and_tuples_that_pair_an_address_with_a_literal_are_flagged() {
        let src = "let a = game.read::<u32>(base, 40);\n\
                   let b = GAME.read_at(GAME.addr(addr::X), 8);\n\
                   const N: [(Rva, usize); 1] = [(game_data::addr::USER_DATA, 8)];\n\
                   let c = write_u8(p, 16, v);\n\
                   let d = peek(addr::X, 24);\n\
                   let e = (addr::X, layout::Y);\n\
                   let f = GAME.addr(addr::X);\n\
                   let g = [(addr::X, 0), (addr::Y, 0)];\n\
                   write_bytes(at as *mut u8, 0, CAP);\n\
                   VirtualProtect(slot as *const c_void, 8, PAGE, &mut old);\n\
                   fn h(saved: *mut u64) { saved.add(1).write(x); saved.add(0); }\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn array_views_and_repr_c_padding_are_flagged() {
        let src = "let a = (*(p as *const [u32; 64]))[27];\n\
                   let view = unsafe { &*(GAME.addr(addr::T) as *const [u64; 32]) };\n\
                   let b = view[13];\n\
                   #[repr(C)]\n\
                   struct S {\n    a: u32,\n    _pad: [u8; 0x5030],\n    name: [u8; 16],\n    \
                   n: [u8; N],\n}\n\
                   struct T {\n    _pad: [u8; 8],\n}\n\
                   let c = list[3];\n";
        assert_eq!(flagged(src), [1, 3, 7, 8]);
    }

    #[test]
    fn repr_c_tuple_and_nested_arrays_are_flagged() {
        let src = "#[repr(C, align(8))]\npub struct A(pub [u8; 72]);\n\
                   #[repr(C)]\nstruct B {\n    rows: [[u8; 36];\n    8],\n    p: [*mut u8; 9],\n}\n\
                   #[repr(C)]\nstruct C<const N: usize>(UnsafeCell<[u8; 4096]>);\n\
                   #[repr(C)]\nstruct D<T>\nwhere\n    T: Fn(u8),\n{\n    a: [T; 5],\n}\n\
                   struct E([u8; 72]);\n\
                   #[repr(C)]\nstruct F([u8; SIZE]);\nfn f() { let x = [0; 72]; }\n\
                   #[repr(C)]\nstruct G;\nfn g() { let x = [0; 72]; }\n";
        assert_eq!(flagged(src), [2, 5, 6, 7, 10, 16]);
    }

    #[test]
    fn repr_c_array_length_expressions_are_flagged() {
        let src = "#[repr(C)]\nstruct A {\n    a: [u8; 72 * 2],\n    b: [u8; (72)],\n    \
                   c: [u8; N + 72],\n    d: [u8; N],\n}\n\
                   #[repr(C)]\nstruct B(pub [u8; 72 + 4]);\n";
        let mut lines = flagged(src);
        lines.dedup();
        assert_eq!(lines, [3, 4, 5, 9]);
    }

    #[test]
    fn repr_c_array_length_hits_name_the_whole_length() {
        let whats = |src: &str| -> Vec<String> {
            layout_literals(src).into_iter().map(|(_, w)| w).collect()
        };
        assert!(whats("#[repr(C)]\nstruct A([u8; X.0]);\n").is_empty());
        assert_eq!(
            whats("#[repr(C)]\nstruct A([u8; SIZE - 1]);\n"),
            ["#[repr(C)] field [_; SIZE - 1]"]
        );
        assert_eq!(
            whats("#[repr(C)]\nstruct A([u8; 0]);\n"),
            ["#[repr(C)] field [_; 0]"]
        );
    }

    fn hits_in(files: &[(&str, &str)]) -> Vec<(String, usize, Option<String>)> {
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(f, s)| ((*f).to_owned(), (*s).to_owned()))
            .collect();
        let table = ConstTable::from_files(&files);
        let mut out = Vec::new();
        for (f, s) in &files {
            for h in layout_hits(f, s, &table) {
                out.push((f.clone(), h.line, h.konst.map(|k| k.name)));
            }
        }
        out.dedup();
        out
    }

    #[test]
    fn a_named_layout_const_is_flagged_at_module_level_too() {
        let src = "pub const NAME_OFFSET: usize = 8;\nconst ROW_STRIDE: u32 = 0x24;\n\
                   const VT_SLOT: usize = 27;\nconst ENTRY_AT: usize = 4 as usize;\n\
                   const NAME_LEN: usize = 16;\nconst OFFSET_FROM: usize = layout::X;\n";
        assert_eq!(flagged(src), [1, 2, 3, 4]);
        let src = "const X_OFFSET: isize = -8;\nconst Y_OFFSET: usize = 4 * 8;\n\
                   const Z_OFFSET: usize = NAME + 8;\nconst NAME: usize = 8;\n";
        let found = hits_in(&[("net/a.rs", src)]);
        let names: Vec<_> = found.into_iter().filter_map(|(_, _, name)| name).collect();
        assert_eq!(names, ["X_OFFSET", "Y_OFFSET"]);
    }

    #[test]
    fn negative_offsets_are_flagged() {
        let src = "let a = ptr.offset(-8);\nlet b = ptr.byte_offset(-24);\n\
                   let c = p.int(c\"k\", at(-8));\nlet d = p.offset(-1);\nlet e = p.offset(PREV);\n\
                   const PREV: isize = -8;\n";
        let lines: Vec<usize> = hits_in(&[("net/a.rs", src)]).iter().map(|h| h.1).collect();
        assert_eq!(lines, [1, 2, 3, 5]);
    }

    #[test]
    fn method_copy_sizes_and_mutable_field_ranges_are_flagged() {
        let src = "src.copy_to_nonoverlapping(dst, 72);\nsrc.copy_to(dst, 72);\n\
                   dst.copy_from(src, 72);\ndst.copy_from_nonoverlapping(src, 72);\n\
                   dst.write_bytes(0, 64);\nb.get_mut(24..28);\n\
                   dst.write_bytes(0, n);\nsrc.copy_to(dst, 1);\nb.get_mut(i..28);\nb.get_mut(0..4);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_literal_const_counts_where_it_is_used() {
        let src = "const NAME: usize = 8;\nconst CAP: u32 = 0x400;\nconst N: usize = 3;\n\
                   fn f(p: *const u8, n: u32) {\n\
                   let a = p.add(NAME);\n\
                   let b = n > CAP;\n\
                   let c = n.wrapping_add(N);\n\
                   const MSG_LEN: usize = 0x48;\n\
                   copy_nonoverlapping(p, q, MSG_LEN);\n}\n";
        assert_eq!(
            hits_in(&[("net/a.rs", src)]),
            [
                ("net/a.rs".to_owned(), 5, Some("NAME".to_owned())),
                ("net/a.rs".to_owned(), 6, Some("CAP".to_owned())),
                ("net/a.rs".to_owned(), 9, Some("MSG_LEN".to_owned())),
            ]
        );
    }

    #[test]
    fn a_const_from_another_module_counts_where_it_is_used() {
        let def = "pub const P2P_PAYLOAD_CAPACITY: u32 = 0x400;\npub const COUNT: usize = 9;\n";
        let user = "use super::instant::COUNT;\n\
                    fn f(n: u32) -> bool { n > instant::P2P_PAYLOAD_CAPACITY }\n\
                    fn g(p: *const u8) { p.add(COUNT); p.add(other::COUNT); }\n";
        assert_eq!(
            hits_in(&[("net/instant.rs", def), ("net/menu.rs", user)]),
            [
                (
                    "net/menu.rs".to_owned(),
                    2,
                    Some("P2P_PAYLOAD_CAPACITY".to_owned())
                ),
                ("net/menu.rs".to_owned(), 3, Some("COUNT".to_owned())),
            ]
        );
    }

    #[test]
    fn a_decimal_added_to_an_address_is_flagged_whatever_its_name() {
        let src = "let a = (client.wrapping_add(40) as *const u32).read();\n\
                   let b = read_u32(client.wrapping_add(4));\n\
                   let c = mem.read(rec.dispatcher.wrapping_add(4), &mut d);\n\
                   let e = obj.wrapping_add(24);\nlet v = (e as *const u8).read();\n\
                   let g = slot.checked_sub(8)?;\nlet w = is_bad_read_ptr(g);\n";
        assert_eq!(flagged(src), [1, 2, 3, 4, 6]);
    }

    #[test]
    fn integer_arithmetic_with_a_decimal_passes() {
        let src = "let a = mp.wrapping_add(3);\n\
                   let b = window_ms.saturating_add(500).saturating_div(1000);\n\
                   let c = self.seq.wrapping_add(2);\n\
                   let d = len(x).wrapping_add(read_u32(p));\n\
                   let e = n.wrapping_add(4);\nlet f = vec![0u8; e];\n\
                   let g = i.wrapping_add(2);\nlet h = buf.get(g);\n";
        assert!(flagged(src).is_empty(), "{:?}", layout_literals(src));
    }

    #[test]
    fn sizes_field_ranges_and_hex_comparisons_are_flagged() {
        let src = "copy_nonoverlapping(src, dst, 0x48);\n\
                   let s = from_raw_parts(p, 72);\n\
                   write_bytes(p, 0, 64);\n\
                   let a = u32::from_le_bytes(b[24..28].try_into()?);\n\
                   let c = b.get(24..=27);\n\
                   if n > 0x48 {}\n\
                   match t { 0x68 => {}, _ => {} }\n\
                   if t == 0x10 {}\n\
                   if 0x20 != t {}\n\
                   if a && 0x20 != t {}\n\
                   if 0x410 as usize <= n {}\n\
                   if (0x410 as usize) < n {}\n\
                   if (0x10..0x20).contains(&n) {}\n\
                   let d = matches!(t, 0x68);\n\
                   let e = matches!(t, 1 | 0x1E);\n\
                   match t { S { kind: 0x68 } => {} _ => {} }\n\
                   match t { 0x68 if c => {} _ => {} }\n\
                   if let 0x68 = t {}\n\
                   if let 0x09..=0x0D = t {}\n";
        assert_eq!(flagged(src), (1..=19).collect::<Vec<_>>());
    }

    #[test]
    fn counts_asserts_and_small_comparisons_pass() {
        let src = "copy_nonoverlapping(src, dst, n);\n\
                   copy_nonoverlapping(src, dst, 1);\n\
                   let a = &b[0..4];\nlet c = b.get(i..i + 4);\n\
                   if n > 4 {}\nlet v: Vec<u8> = x;\n\
                   assert!(size_of::<CONTEXT>() == 0x4D0);\n\
                   const _: () = assert!(X + Y <= 0x400);\n\
                   match t { 4 => {}, _ => {} }\n\
                   if t & 0x20 != 0 {}\n\
                   let r = a -> 0x10;\n\
                   if t & (0x20 as u32) != 0 {}\n\
                   assert!(matches!(t, 0x68));\n\
                   let u = matches!(t, 1 if f(2) == x);\n";
        assert!(flagged(src).is_empty(), "{:?}", layout_literals(src));
    }

    #[test]
    fn listed_consts_pass_and_unused_entries_are_reported() {
        let src = "const PAGE: usize = 0x1000;\nconst CAP: usize = 0x400;\n\
                   fn f(n: usize, p: *const u8) -> bool { p.add(PAGE); n > CAP }\n";
        let files = [("crates/a/src/x.rs".to_owned(), src.to_owned())];
        let entry =
            |name: &str, v: u128| ("crates/a/src/x.rs".to_owned(), name.to_owned(), Some(v));
        let table = ConstTable::from_files(&files);
        let own: AddressAllowlist =
            [entry("PAGE", 0x1000), entry("CAP", 0x400), entry("GONE", 1)].into();
        let out = layout_problems(&files, &table, "allow.txt", &own);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out.iter().any(|p| p.contains("GONE")), "{out:?}");
        let own: AddressAllowlist = [entry("PAGE", 0x2000)].into();
        let out = layout_problems(&files, &table, "allow.txt", &own);
        assert_eq!(out.len(), 3, "{out:?}");
    }

    #[test]
    fn only_the_test_items_are_not_scanned() {
        let src = "fn a() {}\n#[cfg(test)]\nmod tests;\n#[cfg(test)]\nmod t {\n    \
                   fn b() { p.int(c\"x\", 0x4); }\n}\nfn c() { p.int(c\"x\", 0x4); }\n";
        assert_eq!(flagged(src), [8]);
    }
}
