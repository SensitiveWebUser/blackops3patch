// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::consts::{ConstTable, literal_consts, substituted};
use super::hex::AddressAllowlist;
use super::layout::LayoutHit;
use super::tok::{self, Tok, call_args, tokens};
use super::{lex, strip_test_items};

const FLOOR: u128 = 1000;

fn big_decimal(t: &[Tok<'_>], k: usize) -> bool {
    let Some(x) = t.get(k) else {
        return false;
    };
    x.is_number()
        && !tok::not_an_int(t, k)
        && matches!(tok::int_literal(x.text), Some((v, 10)) if v >= FLOOR)
}

/// Whether the number at `k` is an operand of `==`, `!=`, `<`, `<=`, `>` or `>=`. Shifts,
/// arrows, match arrows and const generics (`Line::<1200>`, `Line<1200>`) do not count.
fn compared(t: &[Tok<'_>], k: usize) -> bool {
    let at = |n: Option<usize>| n.and_then(|n| t.get(n));
    let is = |n: Option<usize>, s: &str| at(n).is_some_and(|x| x.is(s));
    let start = (0..k)
        .rev()
        .take_while(|&m| is(Some(m), "-"))
        .last()
        .unwrap_or(k);
    let b = |n: usize| start.checked_sub(n);
    let f = |n: usize| k.checked_add(n);
    let type_name = at(b(2)).is_some_and(|x| {
        x.text.starts_with(|c: char| c.is_ascii_uppercase()) && !x.is_const_name()
    });
    let generic_open =
        is(b(1), "<") && (is(b(2), "::") || is(f(1), ">") || (is(f(1), ",") && type_name));
    let before = if is(b(1), "=") {
        ["=", "!", "<", ">"].iter().any(|s| is(b(2), s))
            && !(is(b(2), "<") && is(b(3), "<"))
            && !(is(b(2), ">") && is(b(3), ">"))
    } else if is(b(1), "<") {
        !is(b(2), "<") && !generic_open
    } else if is(b(1), ">") {
        !is(b(2), ">") && !is(b(2), "-") && !is(b(2), "=")
    } else {
        false
    };
    let after = if is(f(1), "=") {
        is(f(2), "=")
    } else if is(f(1), "!") || is(f(1), "<") {
        is(f(1), "!") && is(f(2), "=") || is(f(1), "<") && !is(f(2), "<")
    } else if is(f(1), ">") {
        !is(f(2), ">") && !(is(b(1), "<") && (is(b(2), "::") || generic_open))
    } else {
        false
    };
    before || after
}

fn arm_start(t: &[Tok<'_>], arrow: usize) -> usize {
    let mut from = arrow;
    while let Some(p) = from.checked_sub(1) {
        let opener = match t.get(p).map_or("", |x| x.text) {
            ")" => tok::opener(t, p, "(", ")"),
            "]" => tok::opener(t, p, "[", "]"),
            "}" => tok::opener(t, p, "{", "}"),
            "{" | "(" | "[" | "," | ";" => break,
            ">" if p
                .checked_sub(1)
                .and_then(|e| t.get(e))
                .is_some_and(|e| e.is("=")) =>
            {
                return block_end(t, from);
            }
            _ => Some(p),
        };
        let Some(at) = opener else { break };
        from = at;
    }
    from
}

fn block_end(t: &[Tok<'_>], at: usize) -> usize {
    let mut k = at;
    while let Some(open) = (k..t.len()).find(|&n| t.get(n).is_some_and(|x| x.is("{")))
        && let Some(close) = tok::closer(t, open, "{", "}")
    {
        k = close.saturating_add(1);
        if !t.get(k).is_some_and(|x| x.is("else")) {
            break;
        }
    }
    k
}

fn let_pattern_end(t: &[Tok<'_>], at: usize) -> usize {
    let mut depth = 0usize;
    for (k, x) in t.iter().enumerate().skip(at.saturating_add(1)) {
        match x.text {
            "(" | "[" | "{" => depth = depth.saturating_add(1),
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            "=" if t
                .get(k.saturating_sub(1))
                .is_some_and(|p| p.is(".") && p.touches(x)) => {}
            "=" | ":" | ";" if depth == 0 => return k,
            _ => {}
        }
    }
    t.len()
}

fn pattern_spans(t: &[Tok<'_>]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (k, x) in t.iter().enumerate() {
        if x.is("=") && t.get(k.saturating_add(1)).is_some_and(|g| g.is(">")) {
            let from = arm_start(t, k);
            let end = (from..k)
                .find(|&g| t.get(g).is_some_and(|y| y.is("if")))
                .unwrap_or(k);
            out.push((from, end));
        }
        if x.is("let") {
            out.push((k.saturating_add(1), let_pattern_end(t, k)));
        }
        if x.is("matches")
            && t.get(k.saturating_add(1)).is_some_and(|b| b.is("!"))
            && t.get(k.saturating_add(2)).is_some_and(|o| o.is("("))
        {
            let open = k.saturating_add(2);
            let args = call_args(t, open);
            let mut at = open.saturating_add(1);
            for (n, a) in args.iter().enumerate() {
                if n > 0 {
                    let end = (0..a.len())
                        .find(|&g| a.get(g).is_some_and(|y| y.is("if")))
                        .unwrap_or(a.len());
                    out.push((at, at.saturating_add(end)));
                }
                at = at.saturating_add(a.len()).saturating_add(1);
            }
        }
    }
    out
}

pub fn compare_hits(file: &str, contents: &str, table: &ConstTable) -> Vec<LayoutHit> {
    let code = lex::rust_code(&strip_test_items(contents));
    let raw = tokens(&code);
    let t = substituted(file, &raw, table);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut flag = |k: usize, what: &str| {
        if let Some(x) = t.get(k)
            && seen.insert(k)
        {
            out.push(LayoutHit::at(x, format!("{what} {}", x.text)));
        }
    };
    for k in 0..t.len() {
        if big_decimal(&t, k) && compared(&t, k) {
            flag(k, "comparison with");
        }
    }
    for (a, b) in pattern_spans(&t) {
        for k in a..b {
            if big_decimal(&t, k) {
                flag(k, "pattern");
            }
        }
    }
    out.sort();
    out
}

pub fn compare_problems(
    files: &[(String, String)],
    exempt_dirs: &[&str],
    own_path: &str,
    own: &AddressAllowlist,
) -> Vec<String> {
    let table = ConstTable::new(
        files
            .iter()
            .flat_map(|(rel, text)| literal_consts(rel, text)),
    );
    let mut used = BTreeSet::new();
    let mut out = Vec::new();
    for (rel, text) in files {
        for hit in compare_hits(rel, text, &table) {
            if let Some(d) = &hit.konst {
                if exempt_dirs.iter().any(|dir| d.file.starts_with(dir)) {
                    continue;
                }
                let key = (d.file.clone(), d.name.clone(), Some(d.value));
                if own.contains(&key) {
                    used.insert(key);
                    continue;
                }
            }
            out.push(format!(
                "{rel}:{}: decimal {}. Game layout values, protocol constants and limits belong \
                 in crates/game-data (layout, netproto, caps), pinned by a real-image test; use \
                 the named value here. A number we chose (a timeout, our own buffer) goes in a \
                 named const with a `compare` row in {own_path}",
                hit.line, hit.what
            ));
        }
    }
    for (file, name, value) in own.difference(&used) {
        let value = value.map_or("table".to_owned(), |v| v.to_string());
        out.push(format!(
            "{own_path}: `{file} {name} {value}` is compared or matched nowhere; remove `compare`"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whats(src: &str) -> Vec<String> {
        compare_hits("a.rs", src, &ConstTable::default())
            .into_iter()
            .map(|h| h.what)
            .collect()
    }

    #[test]
    fn comparisons_with_big_decimals_are_found() {
        let src = "fn f() { if x == 1234 {} if n > 4096 && m <= 10_000u32 {} \
                   while 2048 < y {} if a != 1000 {} if b >= 9999 {} }";
        assert_eq!(
            whats(src),
            [
                "comparison with 1000",
                "comparison with 10_000u32",
                "comparison with 1234",
                "comparison with 2048",
                "comparison with 4096",
                "comparison with 9999"
            ]
        );
    }

    #[test]
    fn a_comma_after_a_comparison_does_not_hide_it() {
        let src = "fn f() { verdict(n < 1024, 2); debug_assert!(n < 2048, c); \
                   let s = S { ok: x.len() < 3000, b: 1 }; match n { _ => n < 4096, } \
                   g(n < 5000, m > 2); h(LIMIT < 6000, 1); }";
        assert_eq!(
            whats(src),
            [1024, 2048, 3000, 4096, 5000, 6000].map(|n| format!("comparison with {n}"))
        );
    }

    #[test]
    fn negative_numbers_are_compared_too() {
        let src = "fn f() { if x == -1000 {} if x < -2000 {} if x >= -3000 {} if -4000 < x {} \
                   let a = b - 5000; let c = |x| -> i32 { -6000 }; match y { _ => -7000 } \
                   d -= 8000; if x > y - 9000 {} }";
        assert_eq!(
            whats(src),
            [1000, 2000, 3000, 4000].map(|n| format!("comparison with {n}"))
        );
    }

    #[test]
    fn struct_and_let_patterns_are_found() {
        let src = "fn f() { match x { S { kind: 1001 } => {} S { kind: 1002, .. } | S { kind: 5 } => {} \
                   a::S { kind: 1003 } if y => {} _ => {} } \
                   if let Some(1004) = x {} while let 1005 = x {} \
                   let Some(1006) = x else { return 2001; }; \
                   if a && let S { kind: 1007..=1008 } = x {} }";
        assert_eq!(
            whats(src),
            [1001, 1002, 1003, 1004, 1005, 1006, 1007, 1008].map(|n| format!("pattern {n}"))
        );
    }

    #[test]
    fn a_half_open_range_pattern_ends_at_its_assignment() {
        let src = "fn f() { if let 1001.. = n { g(2001); } if let 1002..=1003 = n { g(2002); } \
                   if let S { a: 1004.., .. } = n { g(2003); } }";
        assert_eq!(
            whats(src),
            [1001, 1002, 1003, 1004].map(|n| format!("pattern {n}"))
        );
    }

    #[test]
    fn the_end_of_a_half_open_range_pattern_is_found() {
        let src =
            "fn f() { matches!(n, 1..5000); match n { ..4096 => {} 2..=3000 => {} _ => {} } }";
        assert_eq!(
            whats(src),
            [3000, 4096, 5000].map(|n| format!("pattern {n}"))
        );
    }

    #[test]
    fn named_negative_numbers_are_found_too() {
        let src = "const L: i32 = -1000;\nconst M: i64 = -2000 as i64;\n\
                   fn f() { if x == L {} if x == -L {} match y { M => {} _ => {} } }";
        let table = ConstTable::new(literal_consts("a.rs", src));
        let hits: Vec<String> = compare_hits("a.rs", src, &table)
            .into_iter()
            .map(|h| h.what)
            .collect();
        assert_eq!(
            hits,
            [
                "comparison with 1000 (const L)",
                "comparison with 1000 (const L)",
                "pattern 2000 (const M)"
            ]
        );
    }

    #[test]
    fn a_block_in_a_guard_does_not_hide_the_pattern() {
        let src = "fn f() { match x { 1 => { g(2001); } 1001 if unsafe { g(5) } > 1 => {} \
                   S { kind: 1002 } if unsafe { g(2002) } > 1 => {} \
                   1003 if if a { b } else { c } && d => g(2003), \
                   1004 if match y { 5 => { true } _ => false } => {} _ => {} } }";
        assert_eq!(
            whats(src),
            [1001, 1002, 1003, 1004].map(|n| format!("pattern {n}"))
        );
    }

    #[test]
    fn an_arm_body_without_a_comma_is_not_part_of_the_next_pattern() {
        let src = "fn f() { match x { 1 => if a { g(2001); } else { g(2002); } 1001 => {} \
                   2 => unsafe { g(2003) } S { kind: 1002 } => {} _ => {} } }";
        assert_eq!(whats(src), [1001, 1002].map(|n| format!("pattern {n}")));
    }

    #[test]
    fn values_beside_a_pattern_are_not_part_of_it() {
        let src = "fn f() { match x { 1 => { g(2001); } 2 => S { a: 2002 }, 3 => {} _ => {} } \
                   let a: [u8; 2003] = g(2004); let b = 2005; let S { c, .. } = S { c: 2006 }; }";
        assert!(whats(src).is_empty(), "{:?}", whats(src));
    }

    #[test]
    fn small_hex_float_generic_and_arithmetic_numbers_are_not() {
        let src = "fn f() -> Line<1200> { let l = Line::<1200>::new(); let m: Map<1024, u8>; \
                   if x == 999 {} if y > 0x1000 {} if z < 1500.0 {} let a = b + 5000; \
                   let c = d << 1000; e >>= 2000; let g = h == i; s.0 > 1; }";
        assert!(whats(src).is_empty(), "{:?}", whats(src));
    }

    #[test]
    fn match_arms_and_matches_patterns_are_found_but_not_arm_bodies() {
        let src = "fn f() { match x { 1 => 2000, 1234 | 5 => {} 3000..=4000 => {} \
                   Some(7777) => {} _ if y > 8000 => {} _ => 0 } \
                   let k = matches!(v, 6000 | 1); let n = matches!(v, 2 if w == 9000); }";
        assert_eq!(
            whats(src),
            [
                "comparison with 8000",
                "comparison with 9000",
                "pattern 1234",
                "pattern 3000",
                "pattern 4000",
                "pattern 6000",
                "pattern 7777"
            ]
        );
    }

    #[test]
    fn named_consts_resolve_and_test_items_are_skipped() {
        let src = "const LIMIT: usize = 4096;\nfn f() { if n > LIMIT {} }\n\
                   #[cfg(test)]\nmod t { fn g() { assert!(x == 5000); } }\n";
        let table = ConstTable::new(literal_consts("a.rs", src));
        let hits = compare_hits("a.rs", src, &table);
        assert_eq!(hits.len(), 1);
        assert_eq!(
            hits.first()
                .and_then(|h| h.konst.as_ref())
                .map(|k| &*k.name),
            Some("LIMIT")
        );
    }

    #[test]
    fn allowlisted_and_exempt_consts_pass_and_stale_entries_fail() {
        let files = vec![
            (
                "crates/a/src/x.rs".to_owned(),
                "const T_MS: u64 = 5000;\nfn f() { if e > T_MS {} if n == 1234 {} }\n".to_owned(),
            ),
            (
                "crates/n/src/l.rs".to_owned(),
                "pub const CAP: usize = 2000;\nfn g() { if m > CAP {} }\n".to_owned(),
            ),
        ];
        let own: AddressAllowlist = [
            (
                "crates/a/src/x.rs".to_owned(),
                "T_MS".to_owned(),
                Some(5000),
            ),
            (
                "crates/a/src/x.rs".to_owned(),
                "GONE".to_owned(),
                Some(7000),
            ),
        ]
        .into();
        let p = compare_problems(&files, &["crates/n/"], "list", &own);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p.iter().any(|m| m.contains("x.rs:2") && m.contains("1234")));
        assert!(p.iter().any(|m| m.contains("GONE 7000")));
    }
}
