// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::tok::{self, Tok, call_args};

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

/// Where each pattern of a match arm, a `let` and a `matches!` starts and ends. Guards are left out.
pub fn pattern_spans(t: &[Tok<'_>]) -> Vec<(usize, usize)> {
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
