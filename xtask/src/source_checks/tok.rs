// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::is_ident;

#[derive(Clone, Copy, Debug)]
pub struct Tok<'a> {
    pub text: &'a str,
    pub line: usize,
    pub konst: Option<&'a super::consts::LiteralConst>,
}

impl Tok<'_> {
    pub fn is(&self, s: &str) -> bool {
        self.text == s
    }
    pub fn is_number(&self) -> bool {
        self.text.starts_with(|c: char| c.is_ascii_digit())
    }
    pub fn is_hex(&self) -> bool {
        self.text.starts_with("0x") || self.text.starts_with("0X")
    }
    pub fn is_ident(&self) -> bool {
        self.text
            .starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
    }
    pub fn touches(&self, next: &Tok<'_>) -> bool {
        self.text.as_bytes().as_ptr_range().end == next.text.as_ptr()
    }
    pub fn is_const_name(&self) -> bool {
        self.is_ident()
            && self.text.chars().any(|c| c.is_ascii_uppercase())
            && !self.text.chars().any(|c| c.is_ascii_lowercase())
    }
}

pub fn tokens(code: &str) -> Vec<Tok<'_>> {
    let mut out = Vec::new();
    let mut line = 1usize;
    let mut i = 0usize;
    let b = code.as_bytes();
    while let Some(&c) = b.get(i) {
        let start = i;
        if c == b'\n' {
            line = line.saturating_add(1);
            i = i.saturating_add(1);
            continue;
        }
        if c.is_ascii_whitespace() {
            i = i.saturating_add(1);
            continue;
        }
        if is_ident(char::from(c)) {
            while b.get(i).is_some_and(|&x| is_ident(char::from(x))) {
                i = i.saturating_add(1);
            }
        } else if c == b':' && b.get(i.saturating_add(1)) == Some(&b':') {
            i = i.saturating_add(2);
        } else {
            i = i.saturating_add(1);
            while !code.is_char_boundary(i) {
                i = i.saturating_add(1);
            }
        }
        if let Some(text) = code.get(start..i) {
            out.push(Tok {
                text,
                line,
                konst: None,
            });
        }
    }
    out
}

/// Whether the token at `k` is part of a `use` item.
pub fn in_use_item(t: &[Tok<'_>], k: usize) -> bool {
    t.get(..k)
        .unwrap_or(&[])
        .iter()
        .rev()
        .take_while(|x| !x.is(";"))
        .any(|x| x.is("use"))
}

pub fn call_args<'t, 'a>(t: &'t [Tok<'a>], open: usize) -> Vec<&'t [Tok<'a>]> {
    let mut args = Vec::new();
    let mut depth = 0usize;
    let mut from = open.saturating_add(1);
    for (k, tok) in t.iter().enumerate().skip(from) {
        match tok.text {
            "(" | "[" | "{" => depth = depth.saturating_add(1),
            ")" | "]" | "}" if depth == 0 => {
                if let Some(a) = t.get(from..k).filter(|a| !a.is_empty()) {
                    args.push(a);
                }
                return args;
            }
            ")" | "]" | "}" => depth = depth.saturating_sub(1),
            "," if depth == 0 => {
                args.push(t.get(from..k).unwrap_or(&[]));
                from = k.saturating_add(1);
            }
            _ => {}
        }
    }
    args
}

pub fn opener(t: &[Tok<'_>], at: usize, open: &str, close: &str) -> Option<usize> {
    let mut depth = 0usize;
    for k in (0..at).rev() {
        let x = t.get(k)?;
        if x.is(close) {
            depth = depth.saturating_add(1);
        } else if x.is(open) {
            if depth == 0 {
                return Some(k);
            }
            depth = depth.saturating_sub(1);
        }
    }
    None
}

pub fn closer(t: &[Tok<'_>], at: usize, open: &str, close: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (k, x) in t.iter().enumerate().skip(at.saturating_add(1)) {
        if x.is(open) {
            depth = depth.saturating_add(1);
        } else if x.is(close) {
            if depth == 0 {
                return Some(k);
            }
            depth = depth.saturating_sub(1);
        }
    }
    None
}

/// Where the `::<..>` in front of the bracket at `open` starts, or `open` without one.
pub fn turbofish_start(t: &[Tok<'_>], open: usize) -> usize {
    let close = open.saturating_sub(1);
    if !t.get(close).is_some_and(|g| g.is(">")) {
        return open;
    }
    opener(t, close, "<", ">")
        .and_then(|lt| lt.checked_sub(1))
        .filter(|&c| t.get(c).is_some_and(|c| c.is("::")))
        .unwrap_or(open)
}

pub const KEYWORDS: [&str; 8] = ["if", "while", "match", "return", "in", "as", "for", "let"];

const INT_SUFFIXES: [&str; 12] = [
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize",
];

pub fn is_int_type(word: &str) -> bool {
    INT_SUFFIXES.contains(&word)
}

pub fn is_cast_type(word: &str) -> bool {
    word == "_" || is_int_type(word)
}

pub fn int_literal(text: &str) -> Option<(u128, u32)> {
    let lower = text.to_ascii_lowercase();
    let (radix, body) = match lower.get(..2) {
        Some("0x") => (16, lower.get(2..)?),
        Some("0o") => (8, lower.get(2..)?),
        Some("0b") => (2, lower.get(2..)?),
        _ => (10, lower.as_str()),
    };
    let body: String = body.chars().filter(|c| *c != '_').collect();
    let digits_end = body
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(body.len());
    let (digits, suffix) = body.split_at(digits_end);
    if digits.is_empty() || !(suffix.is_empty() || is_int_type(suffix)) {
        return None;
    }
    u128::from_str_radix(digits, radix).ok().map(|v| (v, radix))
}

pub fn not_an_int(t: &[Tok<'_>], k: usize) -> bool {
    let prev = k.checked_sub(1).and_then(|p| t.get(p));
    let next = t.get(k.saturating_add(1));
    let after = t.get(k.saturating_add(2));
    let range_end = k
        .checked_sub(2)
        .and_then(|p| t.get(p))
        .is_some_and(|p| p.is("."));
    prev.is_some_and(|p| p.is(".") && !range_end)
        || (next.is_some_and(|n| n.is(".")) && after.is_some_and(Tok::is_number))
        || t.get(k).is_some_and(|x| int_literal(x.text).is_none())
}

pub fn const_value(expr: &[Tok<'_>]) -> Option<u128> {
    let (v, end) = number_expr(expr, 0)?;
    (end == expr.len()).then_some(v)
}

/// The value of the numbers and operators that start at `at`, and the index after them.
fn number_expr(t: &[Tok<'_>], at: usize) -> Option<(u128, usize)> {
    let mut p = Parser { t, at };
    let v = p.binary(0)?;
    Some((v, p.at))
}

pub struct Operand<'t, 'a> {
    pub from: usize,
    pub to: usize,
    pub value: u128,
    pub sum: &'t [Tok<'a>],
}

impl Operand<'_, '_> {
    /// Whether it is the start or the end of a range that `.contains(` is called on.
    pub fn bounds_contains(&self, t: &[Tok<'_>]) -> bool {
        let is = |n: Option<usize>, s: &str| n.and_then(|n| t.get(n)).is_some_and(|x| x.is(s));
        let back = |n: usize| self.from.checked_sub(n);
        let next = |n: usize| self.to.checked_add(n);
        let ends = is(back(1), ".") || is(back(1), "=") && is(back(2), ".");
        let starts = is(next(1), ".") && is(next(2), ".");
        (starts || ends)
            && opener(t, self.from, "(", ")")
                .and_then(|open| closer(t, open, "(", ")"))
                .is_some_and(|close| {
                    is(close.checked_add(1), ".") && is(close.checked_add(2), "contains")
                })
    }
}

/// The operand that the number at `k` starts: the number, or a sum made only of unnamed numbers.
/// `from` to `to` also hold its minus signs, its integer casts and the brackets around it alone.
pub fn operand<'t, 'a>(t: &'t [Tok<'a>], k: usize) -> Option<Operand<'t, 'a>> {
    let is = |n: usize, s: &str| t.get(n).is_some_and(|x| x.is(s));
    let before = |n: usize, s: &str| n.checked_sub(1).is_some_and(|p| is(p, s));
    let lone = t.get(k).filter(|x| x.is_number() && !not_an_int(t, k))?;
    let (mut value, mut end) = (int_literal(lone.text)?.0, k.saturating_add(1));
    let sign = (0..k).rev().take_while(|&m| is(m, "-")).last().unwrap_or(k);
    let continues = sign.checked_sub(1).is_some_and(|p| {
        let logical = ["&", "|"].iter().any(|op| is(p, op) && before(p, op));
        t.get(p).is_some_and(|x| {
            x.is_ident() && !KEYWORDS.contains(&x.text)
                || x.is_number()
                || [")", "]", "+", "*", "/", "%", "&", "^", "|"].contains(&x.text) && !logical
        })
    });
    if !continues
        && let Some((v, e)) = number_expr(t, k)
        && t.get(k..e)
            .is_some_and(|s| s.iter().all(|x| x.konst.is_none()))
    {
        (value, end) = (v, e);
    }
    let (mut from, mut to) = (k, end.saturating_sub(1));
    loop {
        while before(from, "-") {
            from = from.saturating_sub(1);
        }
        while is(to.saturating_add(1), "as")
            && t.get(to.saturating_add(2))
                .is_some_and(|ty| is_cast_type(ty.text))
        {
            to = to.saturating_add(2);
        }
        let alone = before(from, "(") && is(to.saturating_add(1), ")");
        if !alone || is_call(t, from.saturating_sub(1)) {
            let sum = t.get(k..end)?;
            return Some(Operand {
                from,
                to,
                value,
                sum,
            });
        }
        (from, to) = (from.saturating_sub(1), to.saturating_add(1));
    }
}

/// Whether the bracket at `open` holds the arguments of a call or a macro.
fn is_call(t: &[Tok<'_>], open: usize) -> bool {
    let callee = open.checked_sub(1).and_then(|p| t.get(p));
    callee.is_some_and(|c| {
        c.is_ident() && !KEYWORDS.contains(&c.text) || [")", "]", "!"].contains(&c.text)
    }) || turbofish_start(t, open) != open
}

struct Parser<'t, 'a> {
    t: &'t [Tok<'a>],
    at: usize,
}

const LEVELS: [&[&str]; 6] = [
    &["|"],
    &["^"],
    &["&"],
    &["<<", ">>"],
    &["+", "-"],
    &["*", "/", "%"],
];

impl Parser<'_, '_> {
    fn peek(&self, n: usize) -> Option<&str> {
        self.t.get(self.at.saturating_add(n)).map(|x| x.text)
    }

    fn op(&self, level: usize) -> Option<(&'static str, usize)> {
        let one = self.peek(0)?;
        let two = self.peek(1);
        for &op in *LEVELS.get(level)? {
            let hit = match op {
                "<<" => one == "<" && two == Some("<"),
                ">>" => one == ">" && two == Some(">"),
                "|" | "&" => one == op && two != Some(op),
                _ => one == op,
            };
            if hit {
                return Some((op, op.len()));
            }
        }
        None
    }

    fn binary(&mut self, level: usize) -> Option<u128> {
        if level >= LEVELS.len() {
            return self.unary();
        }
        let mut lhs = self.binary(level.saturating_add(1))?;
        while let Some((op, n)) = self.op(level) {
            self.at = self.at.saturating_add(n);
            let rhs = self.binary(level.saturating_add(1))?;
            lhs = match op {
                "|" => lhs | rhs,
                "^" => lhs ^ rhs,
                "&" => lhs & rhs,
                "<<" => lhs.checked_shl(u32::try_from(rhs).ok()?)?,
                ">>" => lhs.checked_shr(u32::try_from(rhs).ok()?)?,
                "+" => lhs.checked_add(rhs)?,
                "-" => lhs.checked_sub(rhs)?,
                "*" => lhs.checked_mul(rhs)?,
                "/" => lhs.checked_div(rhs)?,
                _ => lhs.checked_rem(rhs)?,
            };
        }
        Some(lhs)
    }

    fn unary(&mut self) -> Option<u128> {
        let tok = self.t.get(self.at)?;
        let v = if tok.is("(") {
            self.at = self.at.saturating_add(1);
            let v = self.binary(0)?;
            self.t.get(self.at).filter(|c| c.is(")"))?;
            v
        } else {
            int_literal(tok.text)?.0
        };
        self.at = self.at.saturating_add(1);
        while self.peek(0) == Some("as") && self.peek(1).is_some_and(is_cast_type) {
            self.at = self.at.saturating_add(2);
        }
        Some(v)
    }
}

pub fn const_items(t: &[Tok<'_>]) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    for (k, tok) in t.iter().enumerate() {
        if !(tok.is("const") || tok.is("static")) {
            continue;
        }
        let mut n = k.saturating_add(1);
        if t.get(n).is_some_and(|m| m.is("mut")) {
            n = n.saturating_add(1);
        }
        let Some(name) = t.get(n).filter(|x| x.is_ident()) else {
            continue;
        };
        if !t.get(n.saturating_add(1)).is_some_and(|c| c.is(":")) {
            continue;
        }
        let mut depth = 0usize;
        let mut eq = None;
        let mut end = None;
        for (j, x) in t.iter().enumerate().skip(n) {
            match x.text {
                "{" | ";" | "fn" if depth == 0 && eq.is_none() => break,
                "(" | "[" | "{" => depth = depth.saturating_add(1),
                ")" | "]" | "}" if depth == 0 => break,
                ")" | "]" | "}" => depth = depth.saturating_sub(1),
                "=" if depth == 0 && eq.is_none() => eq = Some(j),
                ";" if depth == 0 => {
                    end = Some(j);
                    break;
                }
                _ => {}
            }
        }
        if let (Some(eq), Some(end)) = (eq, end) {
            out.push((name.text.to_owned(), eq.saturating_add(1), end));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(src: &str) -> Option<u128> {
        const_value(&tokens(src))
    }

    #[test]
    fn literals_in_every_radix_and_suffix() {
        assert_eq!(int_literal("0x1EEA_560u32"), Some((0x1EEA560, 16)));
        assert_eq!(int_literal("32417120"), Some((32_417_120, 10)));
        assert_eq!(int_literal("0o173525140"), Some((0o173525140, 8)));
        assert_eq!(int_literal("0b1_0000"), Some((16, 2)));
        assert_eq!(int_literal("1_000usize"), Some((1000, 10)));
        for not_int in ["1e9", "2f32", "0x", "12abc", "0b2"] {
            assert_eq!(int_literal(not_int), None, "{not_int}");
        }
    }

    #[test]
    fn literal_expressions_evaluate_with_precedence() {
        assert_eq!(val("(0x14 << 24) | 0xEEA560"), Some(0x14EE_A560));
        assert_eq!(val("0x1EE << 16 | 0xA560"), Some(0x1EE_A560));
        assert_eq!(val("1 + 2 * 3"), Some(7));
        assert_eq!(val("0x88 / 8"), Some(17));
        assert_eq!(val("(1u64 << 32) as usize"), Some(1 << 32));
        assert_eq!(val("1 << 200"), None);
        assert_eq!(val("a + 1"), None);
        assert_eq!(val("1 ||"), None);
    }

    #[test]
    fn const_items_give_their_initializer() {
        let t = tokens(
            "pub const A: u32 = 0x10;\nfn f() { static mut B: [u8; 2] = [1, 2]; }\n\
             const fn g<const N: usize>() -> [u8; N] { [0; N] }\nconst C: u8 = 3;\n",
        );
        let items = const_items(&t);
        let names: Vec<&str> = items.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(names, ["A", "B", "C"]);
        let (_, a, b) = items.first().cloned().unwrap_or_default();
        assert_eq!(const_value(t.get(a..b).unwrap_or(&[])), Some(0x10));
    }

    #[test]
    fn floats_and_tuple_fields_are_not_ints() {
        let t = tokens("let a = 1.5; let b = x.0; let c = 7; let d = 0..8;");
        let is = |s: &str| t.iter().position(|x| x.is(s)).unwrap_or(usize::MAX);
        assert!(not_an_int(&t, is("1")));
        assert!(not_an_int(&t, is("0")));
        assert!(!not_an_int(&t, is("7")));
        assert!(!not_an_int(&t, is("8")));
    }
}
