// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeMap;
use std::path::Path;

use super::tok::{self, Tok};
use super::{lex, strip_test_items};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LiteralConst {
    pub file: String,
    pub name: String,
    pub literal: String,
    pub value: u128,
    pub negative: bool,
}

fn module_of(file: &str) -> String {
    let p = Path::new(file);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if matches!(stem, "mod" | "lib" | "main") {
        p.parent()
            .and_then(|d| d.file_name())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_owned()
    } else {
        stem.to_owned()
    }
}

pub fn literal_consts(file: &str, contents: &str) -> Vec<LiteralConst> {
    let code = lex::rust_code(&strip_test_items(contents));
    let t = tok::tokens(&code);
    let mut out = Vec::new();
    for (name, a, b) in tok::const_items(&t) {
        let def = a.checked_sub(1).and_then(|eq| {
            (0..eq)
                .rev()
                .find(|&k| t.get(k).is_some_and(|x| x.is(&name)))
        });
        let is_const = def
            .and_then(|k| k.checked_sub(1))
            .and_then(|k| t.get(k))
            .is_some_and(|c| c.is("const"));
        let init = t.get(a..b).unwrap_or(&[]);
        let (negative, init) = match init {
            [minus, rest @ ..] if minus.is("-") => (true, rest),
            _ => (false, init),
        };
        let lit = match init {
            [n] => Some(n),
            [n, x, _] if x.is("as") => Some(n),
            _ => None,
        };
        if let (true, Some(n)) = (is_const, lit)
            && let Some((value, _)) = tok::int_literal(n.text)
        {
            out.push(LiteralConst {
                file: file.to_owned(),
                name,
                literal: n.text.to_owned(),
                value,
                negative,
            });
        }
    }
    out
}

#[derive(Default)]
pub struct ConstTable {
    by_name: BTreeMap<String, Vec<(String, LiteralConst)>>,
}

impl ConstTable {
    pub fn new(consts: impl IntoIterator<Item = LiteralConst>) -> Self {
        let mut by_name: BTreeMap<String, Vec<(String, LiteralConst)>> = BTreeMap::new();
        for c in consts {
            by_name
                .entry(c.name.clone())
                .or_default()
                .push((module_of(&c.file), c));
        }
        Self { by_name }
    }

    fn resolve(&self, file: &str, name: &str, module: Option<&str>) -> Option<&LiteralConst> {
        let defs = self.by_name.get(name)?;
        let mut it = defs.iter().filter(|(dm, c)| match module {
            None => c.file == file,
            Some(m) => dm == m,
        });
        let (_, c) = it.next()?;
        it.next().is_none().then_some(c)
    }
}

fn imported_from<'a>(t: &[Tok<'a>], name: &str) -> Option<&'a str> {
    let mut k = 0usize;
    while let Some(x) = t.get(k) {
        if x.is("use") {
            let end = (k..t.len())
                .find(|&j| t.get(j).is_some_and(|e| e.is(";")))
                .unwrap_or(t.len());
            for j in k..end {
                if t.get(j).is_some_and(|n| n.is(name)) {
                    let seg = (k..j).rev().find_map(|p| {
                        let before = t.get(p)?;
                        (before.is_ident()
                            && t.get(p.saturating_add(1)).is_some_and(|c| c.is("::"))
                            && t.get(p.saturating_add(2))
                                .is_some_and(|o| o.is("{") || o.is(name)))
                        .then_some(before.text)
                    });
                    if seg.is_some() {
                        return seg;
                    }
                }
            }
            k = end;
        }
        k = k.saturating_add(1);
    }
    None
}

pub fn substituted<'a>(file: &str, t: &[Tok<'a>], table: &'a ConstTable) -> Vec<Tok<'a>> {
    let mut out: Vec<Tok<'a>> = Vec::with_capacity(t.len());
    for (k, x) in t.iter().enumerate() {
        let prev = k.checked_sub(1).and_then(|p| t.get(p));
        let definition = prev.is_some_and(|p| p.is("const"));
        let in_use = (0..k)
            .rev()
            .take_while(|&p| t.get(p).is_some_and(|y| !y.is(";")))
            .any(|p| t.get(p).is_some_and(|y| y.is("use")));
        if !x.is_const_name() || definition || in_use {
            out.push(*x);
            continue;
        }
        let pathed = prev.is_some_and(|p| p.is("::"));
        let module = pathed
            .then(|| k.checked_sub(2).and_then(|p| t.get(p)))
            .flatten()
            .map(|m| m.text);
        let found = match module {
            Some("Self") => None,
            Some(m) => table.resolve(file, x.text, Some(m)),
            None => table
                .resolve(file, x.text, None)
                .or_else(|| table.resolve(file, x.text, Some(imported_from(t, x.text)?))),
        };
        let Some(c) = found else {
            out.push(*x);
            continue;
        };
        if pathed {
            while out.last().is_some_and(|l| l.is("::"))
                && out
                    .get(out.len().saturating_sub(2))
                    .is_some_and(Tok::is_ident)
            {
                out.truncate(out.len().saturating_sub(2));
            }
        }
        if c.negative {
            out.push(Tok {
                text: "-",
                line: x.line,
                konst: None,
            });
        }
        out.push(Tok {
            text: &c.literal,
            line: x.line,
            konst: Some(c),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_consts_are_found_in_items_and_functions() {
        let src = "pub const NAME_OFFSET: usize = 8;\nconst A: u32 = 0x400 as u32;\n\
                   fn f() { const MSG_LEN: usize = 0x48; }\nconst B: usize = A + 1;\n\
                   static S: u32 = 4;\nconst fn g() -> u32 { 1 }\n#[cfg(test)]\nconst T: u8 = 9;\n";
        let names: Vec<(String, u128)> = literal_consts("a.rs", src)
            .into_iter()
            .map(|c| (c.name, c.value))
            .collect();
        assert_eq!(
            names,
            [
                ("NAME_OFFSET".to_owned(), 8),
                ("A".to_owned(), 0x400),
                ("MSG_LEN".to_owned(), 0x48)
            ]
        );
    }

    fn texts(file: &str, src: &str, table: &ConstTable) -> String {
        let code = lex::rust_code(src);
        let t = tok::tokens(&code);
        substituted(file, &t, table)
            .iter()
            .map(|x| x.text)
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn uses_resolve_by_file_path_or_import() {
        let table = ConstTable::new(
            literal_consts("net/instant.rs", "pub const CAP: u32 = 0x400;\n")
                .into_iter()
                .chain(literal_consts("net/menu.rs", "const CAP: u32 = 7;\n")),
        );
        assert_eq!(texts("net/menu.rs", "f(CAP)", &table), "f ( 7 )");
        assert_eq!(
            texts("net/other.rs", "f(instant::CAP)", &table),
            "f ( 0x400 )"
        );
        assert_eq!(
            texts(
                "net/other.rs",
                "use super::instant::{X, CAP};\nf(CAP)",
                &table
            ),
            "use super :: instant :: { X , CAP } ; f ( 0x400 )"
        );
        assert_eq!(texts("net/other.rs", "f(CAP)", &table), "f ( CAP )");
        assert_eq!(
            texts("net/other.rs", "f(caps::CAP, Self::CAP)", &table),
            "f ( caps :: CAP , Self :: CAP )"
        );
    }
}
