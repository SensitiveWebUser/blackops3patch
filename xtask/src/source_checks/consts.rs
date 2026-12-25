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

    fn resolve(
        &self,
        at: (&str, &[Tok<'_>], usize),
        name: &str,
        path: &[&str],
    ) -> Option<&LiteralConst> {
        let defs = self.by_name.get(name)?;
        let only = |hit: &dyn Fn(&str, &str) -> bool| {
            let mut it = defs.iter().filter(|(module, c)| hit(module, &c.file));
            let (_, c) = it.next()?;
            it.next().is_none().then_some(c)
        };
        let (file, t, k) = at;
        let Some(last) = path.last() else {
            return only(&|_, f| f == file);
        };
        if let Some(mods) = relative_target(file, t, k, path) {
            let (root, own) = module_path(file);
            let found = only(&|_, f| module_path(f) == (root, mods.clone()));
            let inline = || mods.starts_with(&own).then(|| only(&|_, f| f == file))?;
            if let Some(c) = found.or_else(inline) {
                return Some(c);
            }
        }
        only(&|module, _| module == *last)
    }
}

/// The source root of a file and its module path from there.
fn module_path(file: &str) -> (&str, Vec<&str>) {
    let (root, rest) = file.rsplit_once("/src/").unwrap_or(("", file));
    let mut mods: Vec<&str> = rest.trim_end_matches(".rs").split('/').collect();
    if mods
        .last()
        .is_some_and(|m| matches!(*m, "mod" | "lib" | "main"))
    {
        mods.pop();
    }
    (root, mods)
}

fn inline_mods<'a>(t: &[Tok<'a>], at: usize) -> Vec<&'a str> {
    let mut open = Vec::new();
    for (k, x) in t.iter().enumerate().take(at) {
        let back = |n: usize| k.checked_sub(n).and_then(|p| t.get(p));
        match x.text {
            "{" => open.push(back(1).filter(|_| back(2).is_some_and(|m| m.is("mod")))),
            "}" => {
                open.pop();
            }
            _ => {}
        }
    }
    open.into_iter().flatten().map(|m| m.text).collect()
}

/// The module a `self::`, `super::` or `crate::` path at `k` names, from the source root.
fn relative_target<'a>(
    file: &'a str,
    t: &[Tok<'a>],
    k: usize,
    path: &[&'a str],
) -> Option<Vec<&'a str>> {
    let mut mods = match *path.first()? {
        "crate" => Vec::new(),
        "self" | "super" => {
            let mut mods = module_path(file).1;
            mods.extend(inline_mods(t, k));
            mods
        }
        _ => return None,
    };
    for part in path {
        match *part {
            "crate" | "self" => {}
            "super" => {
                mods.pop()?;
            }
            m => mods.push(m),
        }
    }
    Some(mods)
}

/// Where `name` is imported and the path before it.
fn imported_from<'a>(t: &[Tok<'a>], name: &str) -> Option<(usize, Vec<&'a str>)> {
    for (k, _) in t.iter().enumerate().filter(|(_, x)| x.is("use")) {
        let mut path = Vec::new();
        let mut open = Vec::new();
        for (j, x) in t.iter().enumerate().skip(k.saturating_add(1)) {
            match x.text {
                ";" => break,
                "{" => open.push(path.len()),
                "," => path.truncate(open.last().copied().unwrap_or(0)),
                "}" => path.truncate(open.pop().unwrap_or(0)),
                _ if x.is(name) && !t.get(j.saturating_add(1)).is_some_and(|c| c.is("::")) => {
                    return (!path.is_empty()).then_some((k, path));
                }
                _ if x.is_ident() => path.push(x.text),
                _ => {}
            }
        }
    }
    None
}

fn path_before<'a>(t: &[Tok<'a>], k: usize) -> Vec<&'a str> {
    let mut path = Vec::new();
    let mut at = k;
    while let Some(m) = at.checked_sub(2)
        && t.get(m.saturating_add(1)).is_some_and(|c| c.is("::"))
        && let Some(x) = t.get(m).filter(|x| x.is_ident())
    {
        path.push(x.text);
        at = m;
    }
    path.reverse();
    path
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
        let found = if pathed {
            let path = path_before(t, k);
            (!path.is_empty())
                .then(|| table.resolve((file, t, k), x.text, &path))
                .flatten()
        } else {
            table.resolve((file, t, k), x.text, &[]).or_else(|| {
                let (at, path) = imported_from(t, x.text)?;
                table.resolve((file, t, at), x.text, &path)
            })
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

    #[test]
    fn relative_paths_resolve_to_the_file_they_name() {
        let consts = [
            ("crates/a/src/lib.rs", "0x1"),
            ("crates/a/src/net/mod.rs", "0x2"),
            ("crates/a/src/net/im.rs", "0x3"),
            ("crates/b/src/lib.rs", "0x4"),
            ("crates/b/src/net/im.rs", "0x5"),
        ]
        .map(|(file, v)| literal_consts(file, &format!("pub const CAP: u32 = {v};\n")));
        let table = ConstTable::new(consts.into_iter().flatten());
        let user = "crates/a/src/net/menu.rs";
        for (src, want) in [
            ("use super::CAP;\nf(CAP)", "f ( 0x2 )"),
            ("f(super::CAP)", "f ( 0x2 )"),
            ("f(super::super::CAP)", "f ( 0x1 )"),
            ("use crate::{CAP};\nf(CAP)", "f ( 0x1 )"),
            ("use crate::{net::{X, im::Y}, CAP};\nf(CAP)", "f ( 0x1 )"),
            ("f(crate::net::im::CAP)", "f ( 0x3 )"),
            ("mod t { use super::super::CAP; f(CAP) }", "f ( 0x2 ) }"),
            ("f(self::CAP)", "f ( self :: CAP )"),
        ] {
            let got = texts(user, src, &table);
            assert!(got.ends_with(want), "{src}: {got}");
        }
        for src in [
            "mod t { f(super::CAP) }",
            "mod t { use super::CAP; f(CAP) }",
            "f(self::CAP)",
        ] {
            let got = texts("crates/b/src/net/im.rs", src, &table);
            assert!(got.contains("f ( 0x5 )"), "{src}: {got}");
        }
    }
}
