// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::consts::literal_consts_in;
use super::runtime_code;
use super::tok::{self, Tok};

#[derive(Clone, Copy, Debug)]
pub struct Image {
    pub rva_end: u64,
    pub base: u64,
}

const RVA_FLOOR: u128 = 0x1_0000;

impl Image {
    pub fn holds(&self, v: u128) -> bool {
        let (end, base) = (u128::from(self.rva_end), u128::from(self.base));
        (RVA_FLOOR..end).contains(&v) || (base..base.saturating_add(end)).contains(&v)
    }
}

type ListedConst = (String, String, Option<u128>);
pub type AddressAllowlist = BTreeSet<ListedConst>;

const EXEMPT: [(&str, &str); 2] = [
    ("crates/contracts/src/game_build.rs", "FINGERPRINTS"),
    ("crates/contracts/src/game_build.rs", "IMAGE_BASE"),
];

pub fn address_image() -> Image {
    let sizes = contracts::game_build::FINGERPRINTS
        .iter()
        .flat_map(|f| f.size_of_image);
    Image {
        rva_end: sizes.max().map_or(0, u64::from),
        base: contracts::game_build::IMAGE_BASE,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddressHit {
    pub line: usize,
    pub text: String,
    pub value: u128,
    pub owner: Option<(String, Option<u128>)>,
}

/// The text of the tokens of an expression.
pub(super) fn joined(t: &[Tok<'_>]) -> String {
    let mut out = String::new();
    for (k, x) in t.iter().enumerate() {
        let prev = k.checked_sub(1).and_then(|p| t.get(p));
        let glued = prev.is_some_and(|p| p.is(x.text) && (x.is("<") || x.is(">")))
            || x.is(",")
            || x.is("]")
            || prev.is_some_and(|p| p.is("["));
        if k > 0 && !glued {
            out.push(' ');
        }
        out.push_str(x.text);
    }
    out
}

fn hex_digits(text: &str) -> usize {
    text.get(2..)
        .unwrap_or("")
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == '_')
        .filter(|c| *c != '_')
        .count()
}

fn in_expr(t: &[Tok<'_>], k: usize) -> usize {
    let Some(x) = t.get(k) else { return 0 };
    let next = t.get(k.saturating_add(1)).map(|n| n.text);
    match x.text {
        "<" if next == Some("<") => 2,
        ">" if next == Some(">") => 2,
        "&" | "|" if next == Some(x.text) => 0,
        "-" if next == Some(">") => 0,
        "(" | ")" | "*" | "/" | "%" | "+" | "-" | "&" | "^" | "|" => 1,
        "as" if next.is_some_and(tok::is_cast_type) => 2,
        _ if x.is_number() && !tok::not_an_int(t, k) => 1,
        _ => 0,
    }
}

/// The parts of `t[a..b]` between empty brackets and brackets whose partner is outside it.
fn balanced_pieces(t: &[Tok<'_>], a: usize, b: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = a;
    for k in a..b {
        let empty = |open: usize| {
            t.get(open).is_some_and(|x| x.is("("))
                && t.get(open.saturating_add(1)).is_some_and(|x| x.is(")"))
        };
        let cut = empty(k)
            || k.checked_sub(1).is_some_and(empty)
            || t.get(k).is_some_and(|x| {
                (x.is("(") && tok::closer(t, k, "(", ")").is_none_or(|c| c >= b))
                    || (x.is(")") && tok::opener(t, k, "(", ")").is_none_or(|o| o < a))
            });
        if cut {
            out.push((from, k));
            from = k.saturating_add(1);
        }
    }
    out.push((from, b));
    out
}

fn expr_runs(t: &[Tok<'_>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut k = 0usize;
    while k < t.len() {
        let mut end = k;
        loop {
            let n = in_expr(t, end);
            if n == 0 {
                break;
            }
            end = end.saturating_add(n);
        }
        if end == k {
            k = k.saturating_add(1);
            continue;
        }
        for (mut a, mut b) in balanced_pieces(t, k, end) {
            while a < b && t.get(a).is_some_and(|x| !(x.is_number() || x.is("("))) {
                a = a.saturating_add(1);
            }
            while b > a
                && t.get(b.saturating_sub(1))
                    .is_some_and(|x| !(x.is_number() || x.is(")") || x.is_ident()))
            {
                b = b.saturating_sub(1);
            }
            let span = t.get(a..b).unwrap_or(&[]);
            if span.iter().filter(|x| x.is_number()).count() >= 2 {
                out.push((a, b));
            }
        }
        k = end;
    }
    out
}

fn byte_array_value(t: &[Tok<'_>], open: usize) -> Option<(u128, usize)> {
    let args = tok::call_args(t, open);
    if args.len() != 4 && args.len() != 8 {
        return None;
    }
    let mut bytes = Vec::with_capacity(args.len());
    for a in &args {
        let [b] = a else { return None };
        let (v, _) = tok::int_literal(b.text)?;
        bytes.push(u8::try_from(v).ok()?);
    }
    let be = open
        .checked_sub(2)
        .and_then(|c| t.get(c))
        .is_some_and(|c| c.is("from_be_bytes"));
    if !be {
        bytes.reverse();
    }
    let v = bytes
        .iter()
        .fold(0u128, |acc, b| (acc << 8) | u128::from(*b));
    let close = tok::closer(t, open, "[", "]")?;
    Some((v, close.saturating_add(1)))
}

pub fn address_literals(contents: &str, image: &Image) -> Vec<AddressHit> {
    let code = runtime_code(contents);
    let t = tok::tokens(&code);
    let consts = tok::const_items(&t);
    let owner = |k: usize| {
        consts
            .iter()
            .filter(|(_, a, b)| (*a..*b).contains(&k))
            .min_by_key(|(_, a, b)| b.saturating_sub(*a))
            .map(|(name, a, b)| {
                let init = t.get(*a..*b).unwrap_or(&[]);
                let whole_array = || {
                    byte_array_value(&t, *a)
                        .filter(|(_, end)| end == b)
                        .map(|(v, _)| v)
                };
                (name.clone(), tok::const_value(init).or_else(whole_array))
            })
    };
    let mut out: Vec<AddressHit> = Vec::new();
    let push = |out: &mut Vec<AddressHit>, k: usize, text: String, value: u128| {
        let line = t.get(k).map_or(0, |x| x.line);
        if !out.iter().any(|h| h.line == line && h.text == text) {
            out.push(AddressHit {
                line,
                text,
                value,
                owner: owner(k),
            });
        }
    };
    for (k, x) in t.iter().enumerate() {
        if !x.is_number() || tok::not_an_int(&t, k) {
            continue;
        }
        let Some((v, radix)) = tok::int_literal(x.text) else {
            continue;
        };
        if (radix == 16 && hex_digits(x.text) >= 5) || image.holds(v) {
            push(&mut out, k, x.text.to_owned(), v);
        }
    }
    let named = literal_consts_in("", &t);
    for (k, x) in t.iter().enumerate() {
        let back = |n: usize| k.checked_sub(n).and_then(|p| t.get(p));
        let ctor = back(2).is_some_and(|c| {
            matches!(c.text, "Rva" | "rva" | "addr" | "from_rva")
                || (c.is("new") && back(4).is_some_and(|r| r.is("Rva")))
        });
        let lone = ctor
            && back(1).is_some_and(|o| o.is("("))
            && t.get(k.saturating_add(1)).is_some_and(|c| c.is(")"));
        let value = if x.is_number() {
            tok::int_literal(x.text).map(|(v, _)| (v, x.text.to_owned()))
        } else {
            named
                .iter()
                .find(|c| c.name == x.text && !c.negative)
                .map(|c| (c.value, format!("{} = {}", c.name, c.literal)))
        };
        if lone
            && let Some((v, text)) = value
            && v < u128::from(image.rva_end)
        {
            push(&mut out, k, text, v);
        }
    }
    for (a, b) in expr_runs(&t) {
        let span = t.get(a..b).unwrap_or(&[]);
        if let Some(v) = tok::const_value(span).filter(|v| image.holds(*v)) {
            push(&mut out, a, joined(span), v);
        }
    }
    for (k, x) in t.iter().enumerate() {
        if x.is("[")
            && let Some((v, end)) = byte_array_value(&t, k)
            && image.holds(v)
        {
            push(&mut out, k, joined(t.get(k..end).unwrap_or(&[])), v);
        }
    }
    out.sort_by_key(|h| h.line);
    out
}

pub fn address_problems(
    rel: &str,
    contents: &str,
    image: &Image,
    allow: &AddressAllowlist,
    used: &mut AddressAllowlist,
) -> Vec<String> {
    let mut out = Vec::new();
    for hit in address_literals(contents, image) {
        if let Some((name, init)) = &hit.owner {
            if EXEMPT.contains(&(rel, name.as_str())) {
                continue;
            }
            let key = |v| (rel.to_owned(), name.clone(), v);
            if let Some(key) = [key(*init), key(None)]
                .into_iter()
                .find(|k| allow.contains(k))
            {
                used.insert(key);
                continue;
            }
        }
        let value = format!("{:#X}", hit.value).replacen("0X", "0x", 1);
        out.push(format!(
            "{rel}:{}: `{}` ({value}) looks like a game address or size. Move it to crates/game-data \
             (addr for RVAs, layout for offsets/strides/sizes, caps for limits) and pin it in \
             xtask/src/locate/real_image/. Only if it is not game-derived: make it the whole \
             initializer of a named const and add `{rel} <NAME> {value} address` to xtask/literal-allowlist.txt",
            hit.line, hit.text
        ));
    }
    out
}

const CHECKS: [&str; 3] = ["address", "layout", "compare"];

fn allowlist_row(l: &str) -> Option<(Vec<&str>, ListedConst)> {
    let words: Vec<&str> = l.split_whitespace().collect();
    let &[file, name, lit, checks] = words.as_slice() else {
        return None;
    };
    let ident = Tok {
        text: name,
        line: 0,
        konst: None,
    }
    .is_ident();
    let value = match lit {
        "table" => None,
        _ => Some(tok::int_literal(lit)?.0),
    };
    let checks: Vec<&str> = checks.split(',').collect();
    let ok = file.ends_with(".rs") && ident && checks.iter().all(|c| CHECKS.contains(c));
    ok.then(|| (checks, (file.to_owned(), name.to_owned(), value)))
}

pub fn parse_allowlist(text: &str, check: &str) -> Result<AddressAllowlist, String> {
    let mut out = BTreeSet::new();
    for (n, raw) in text.lines().enumerate() {
        let l = raw.split('#').next().unwrap_or("").trim();
        if l.is_empty() {
            continue;
        }
        let (checks, key) = allowlist_row(l).ok_or_else(|| {
            format!(
                "literal-allowlist.txt line {}: expected `<file.rs> <CONST_NAME> <literal or \
                 table> <check,...>`, each check one of {}",
                n.saturating_add(1),
                CHECKS.join(", ")
            )
        })?;
        if checks.contains(&check) {
            out.insert(key);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE: Image = Image {
        rva_end: 0x1D75_C000,
        base: 0x1_4000_0000,
    };

    fn hits(src: &str) -> Vec<(usize, String)> {
        address_literals(src, &IMAGE)
            .into_iter()
            .map(|h| (h.line, h.text))
            .collect()
    }

    fn one(rel: &str, name: &str, v: Option<u128>) -> AddressAllowlist {
        [(rel.to_owned(), name.to_owned(), v)].into_iter().collect()
    }

    #[test]
    fn hex_literals_in_code_are_found() {
        let src = "const A: u32 = 0x1EEA560;\nlet b = 0x2728_68be + 0xFFFF;\n";
        assert_eq!(
            hits(src),
            [(1, "0x1EEA560".to_owned()), (2, "0x2728_68be".to_owned())]
        );
    }

    #[test]
    fn an_rva_in_any_radix_is_found() {
        let src = "let a = 32417120;\nlet b = 0o173525140;\nlet c = 0b1_1110_1110_1010_0101_0110_0000;\n\
                   let d = 5368709120u64;\nlet e = 65535;\nlet f = 65536;\nlet g = 494_256_128;\n\
                   let h = 494_255_104;\nlet i = 0..0x1EEA560;\n";
        assert_eq!(
            hits(src).iter().map(|h| h.0).collect::<Vec<_>>(),
            [1, 2, 3, 4, 6, 8, 9]
        );
    }

    #[test]
    fn absolute_addresses_run_from_the_base_to_the_end_of_the_image() {
        let (base, end) = (u128::from(IMAGE.base), u128::from(IMAGE.rva_end));
        assert!(IMAGE.holds(base) && IMAGE.holds(base + end - 1));
        assert!(!IMAGE.holds(base - 1) && !IMAGE.holds(base + end));
    }

    #[test]
    fn an_rva_below_the_floor_is_found_in_an_address_constructor() {
        let src = "const H: Rva = Rva(0x1234);\nlet a = GAME.addr(0xF000);\n\
                   let b = Rva::new(4096);\nlet c = rva(0x2000);\n\
                   let d = vec(0x1234);\nconst S: usize = 0x1234;\nlet e = GAME.addr(addr::X);\n\
                   let f = GAME.addr(Rva(S));\nlet g = vec(S);\n\
                   const N: i32 = -0x1234;\nlet h = rva(N);\n";
        assert_eq!(
            hits(src).into_iter().map(|(l, _)| l).collect::<Vec<_>>(),
            [1, 2, 3, 4, 8]
        );
    }

    #[test]
    fn rvas_built_from_short_pieces_are_found() {
        let src = "let a = (0x1EE << 16) | 0xA560;\nlet b = 0x14 << 24 | 0xEEA5 << 4;\n\
                   let c = 0x1000 * 0x1EEA;\nlet d = u32::from_le_bytes([0x60, 0xA5, 0xEE, 0x01]);\n\
                   let e = u32::from_be_bytes([0x01, 0xEE, 0xA5, 0x60]);\n\
                   let f = [0x56, 0x34, 0x12, 0x40, 0x01, 0, 0, 0];\n\
                   let g = 1 << 4 | 2;\nlet h = [0x90, 0x90, 0x90, 0x90];\nlet i = x[0x10] + 4;\n\
                   let j = 60 * 60 * 1000;\nreturn [0x60, 0xA5, 0xEE, 0x01];\n\
                   let k = &mut [0x60, 0xA5, 0xEE, 0x01];\n\
                   for b in [0x60, 0xA5, 0xEE, 0x01] {}\nlet l = x[0x60];\n\
                   let m = (base + ((0x1EE << 16) | 0xA560)) as usize;\n\
                   let n = read(m, 0x1EE << 16) + 4;\nlet o = ((0x1EE << 16) | 0xA560) as _;\n\
                   let p = (base + 0x1EE * 0x1000) as usize;\n\
                   let q = base() + 0x1EE * 0x1000;\n\
                   let r = base() as usize + ((0x1EE << 16) | 0xA560);\n";
        assert_eq!(
            hits(src).iter().map(|h| h.0).collect::<Vec<_>>(),
            [1, 2, 3, 4, 5, 6, 10, 11, 12, 13, 15, 16, 17, 18, 19, 20]
        );
    }

    #[test]
    fn comments_strings_floats_and_tests_are_skipped() {
        let src = r##"// 0x1EEA560 in a comment
/// doc 32417120
let s = "0x1EEA560 \" 32417120";
let r = r#"0x1EEA562 " still raw"#;
let f = 1.5e9; let g = 3.25;
let c = '"'; let d = 0x12345;
#[cfg(test)]
mod tests { const B: u32 = 0xBBBBB; }
"##;
        assert_eq!(hits(src), [(6, "0x12345".to_owned())]);
    }

    #[test]
    fn hex_literals_stop_at_any_visibility_or_attributed_test_module() {
        for header in [
            "pub(crate) mod tests {",
            "pub mod tests {",
            "pub(super) mod fakes {",
            "#[allow(clippy::x)]\nmod tests {",
        ] {
            let src = format!(
                "let a = 0xAAAAA;\n#[cfg(test)]\n{header}\n  const B: u32 = 0xBBBBB;\n}}\n"
            );
            assert_eq!(hits(&src), [(1, "0xAAAAA".to_owned())], "{header}");
        }
        let src = "#[cfg(test)]\nconst T: u32 = 0x11111;\nconst A: u32 = 0xAAAAA;\n";
        assert_eq!(hits(src), [(3, "0xAAAAA".to_owned())]);
    }

    #[test]
    fn hex_literals_with_suffix_and_typed() {
        assert_eq!(
            hits("let a = 0xC0000005u32; let b = 0x1234usize;"),
            [(1, "0xC0000005u32".to_owned())]
        );
    }

    #[test]
    fn only_the_listed_const_initializer_passes() {
        let rel = "crates/x/src/a.rs";
        let allow = one(rel, "STATUS", Some(0xC000_0005));
        let mut used = BTreeSet::new();
        let ok = "pub const STATUS: u32 = 0xC000_0005;\n";
        assert!(address_problems(rel, ok, &IMAGE, &allow, &mut used).is_empty());
        assert_eq!(used, allow);
        let bad = [
            "const OTHER: u32 = 0xC000_0005;\n",
            "const STATUS: u32 = 0xC000_0006;\n",
            "match c { 0xC000_0005 => 1, _ => 0 }\n",
            "const STATUS: u32 = 0xC000_0005 + x;\n",
            "const STATUS: Pair = Pair(0xC000_0005, 0xC000_0005);\n",
        ];
        for src in bad {
            let mut used = BTreeSet::new();
            assert_eq!(
                address_problems(rel, src, &IMAGE, &allow, &mut used).len(),
                1,
                "{src}"
            );
        }
        let mut used = BTreeSet::new();
        assert_eq!(
            address_problems("crates/y/src/b.rs", ok, &IMAGE, &allow, &mut used).len(),
            1
        );
    }

    #[test]
    fn a_literal_expression_const_can_be_listed() {
        let rel = "a.rs";
        let src = "const DAY_MS: u64 = 24 * 60 * 60 * 1000;\n";
        let mut used = BTreeSet::new();
        assert_eq!(
            address_problems(rel, src, &IMAGE, &BTreeSet::new(), &mut used).len(),
            1
        );
        let allow = one(rel, "DAY_MS", Some(86_400_000));
        assert!(address_problems(rel, src, &IMAGE, &allow, &mut used).is_empty());
    }

    #[test]
    fn byte_array_consts_and_tables_can_be_listed() {
        let rel = "a.rs";
        let src = "const PROLOGUE: [u8; 4] = [0xFC, 0x48, 0x8B, 0x05];\n\
                   const K: [u32; 2] = [0x428a2f98, 0x71374491];\n";
        let mut used = BTreeSet::new();
        let none = BTreeSet::new();
        assert_eq!(
            address_problems(rel, src, &IMAGE, &none, &mut used).len(),
            3
        );
        let mut allow = one(rel, "PROLOGUE", Some(0x058B_48FC));
        allow.extend(one(rel, "K", None));
        assert!(address_problems(rel, src, &IMAGE, &allow, &mut used).is_empty());
        let wrong = one(rel, "PROLOGUE", Some(0x058B_48FD));
        assert_eq!(
            address_problems(rel, src, &IMAGE, &wrong, &mut used).len(),
            3
        );
    }

    #[test]
    fn the_fingerprint_table_is_exempt() {
        let src = "pub const FINGERPRINTS: [F; 1] = [F { size: [0x1D75_BC00, 0x1D75_C000] }];\n";
        let mut used = BTreeSet::new();
        let none = BTreeSet::new();
        assert!(
            address_problems(
                "crates/contracts/src/game_build.rs",
                src,
                &IMAGE,
                &none,
                &mut used
            )
            .is_empty()
        );
        assert_eq!(
            address_problems(
                "crates/contracts/src/other.rs",
                src,
                &IMAGE,
                &none,
                &mut used
            )
            .len(),
            2
        );
    }

    #[test]
    fn an_allowlist_row_exempts_only_from_the_checks_it_names() {
        let text = "# c\na.rs STATUS 0xC000_0005 address,layout  # why\nb.rs DAY 86400000 compare\n\
                    c.rs K table address\n";
        let row = |f: &str, n: &str, v| (f.to_owned(), n.to_owned(), v);
        let status = row("a.rs", "STATUS", Some(0xC000_0005));
        assert_eq!(
            parse_allowlist(text, "address"),
            Ok([status.clone(), row("c.rs", "K", None)].into())
        );
        assert_eq!(parse_allowlist(text, "layout"), Ok([status].into()));
        assert_eq!(
            parse_allowlist(text, "compare"),
            Ok([row("b.rs", "DAY", Some(86_400_000))].into())
        );
        for bad in [
            "0xC0000005 NAME address\n",
            "a.rs 0xC0000005 address\n",
            "a.rs NAME zz address\n",
            "a.rs 1X 5 address\n",
            "a.rs NAME 5\n",
            "a.rs NAME 5 hex\n",
            "a.rs NAME 5 layout,\n",
        ] {
            assert!(parse_allowlist(bad, "address").is_err(), "{bad}");
        }
    }

    #[test]
    fn an_escaped_quote_char_does_not_hide_the_code_after_it() {
        let src = "const Q: [char; 2] = ['\\'','\"'];\nconst A: u32 = 0x12345;\n";
        assert_eq!(hits(src), [(2, "0x12345".to_owned())]);
    }
}
