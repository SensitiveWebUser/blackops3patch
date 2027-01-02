// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};

use super::runtime_code;
use super::tok::{self, Tok};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct LiteralConst {
    pub file: String,
    pub name: String,
    pub literal: String,
    pub value: u128,
    pub negative: bool,
}

impl LiteralConst {
    /// Whether `other` is this const again: the same file and the same value.
    fn same(&self, other: &Self) -> bool {
        (&self.file, self.value, self.negative) == (&other.file, other.value, other.negative)
    }
}

pub fn literal_consts(file: &str, contents: &str) -> Vec<LiteralConst> {
    literal_consts_in(file, &tok::tokens(&runtime_code(contents)))
}

pub(super) fn literal_consts_in(file: &str, t: &[Tok<'_>]) -> Vec<LiteralConst> {
    let mut out = Vec::new();
    for (name, a, b) in tok::const_items(t) {
        let def = a.checked_sub(1).and_then(|eq| {
            (0..eq)
                .rev()
                .find(|&k| t.get(k).is_some_and(|x| x.is(&name)))
        });
        let is_const = def
            .and_then(|k| k.checked_sub(1))
            .and_then(|k| t.get(k))
            .is_some_and(|c| c.is("const"));
        if is_const {
            out.extend(literal_const(file, name, t.get(a..b).unwrap_or(&[])));
        }
    }
    out
}

/// The const `name` when its value is one number or a sum made only of unnamed numbers.
pub(super) fn literal_const(file: &str, name: String, init: &[Tok<'_>]) -> Option<LiteralConst> {
    let (negative, lone) = match init {
        [minus, rest @ ..] if minus.is("-") => (true, rest),
        _ => (false, init),
    };
    let (literal, value) = match lone {
        [n] => (n.text.to_owned(), tok::int_literal(n.text)?.0),
        [n, x, _] if x.is("as") => (n.text.to_owned(), tok::int_literal(n.text)?.0),
        _ if init.iter().any(|x| x.konst.is_some()) => return None,
        _ => {
            let value = tok::const_value(init)?;
            let hex = init.iter().any(Tok::is_hex);
            let literal = if hex {
                format!("{value:#x}")
            } else {
                value.to_string()
            };
            (literal, value)
        }
    };
    Some(LiteralConst {
        file: file.to_owned(),
        name,
        literal,
        value,
        negative,
    })
}

#[derive(Default)]
pub struct ConstTable {
    by_name: BTreeMap<String, Vec<LiteralConst>>,
}

impl ConstTable {
    pub fn from_files(files: &[(String, String)]) -> Self {
        Self::new(
            files
                .iter()
                .flat_map(|(rel, text)| literal_consts(rel, text)),
        )
    }

    pub fn new(consts: impl IntoIterator<Item = LiteralConst>) -> Self {
        let mut by_name: BTreeMap<String, Vec<LiteralConst>> = BTreeMap::new();
        for c in consts {
            by_name.entry(c.name.clone()).or_default().push(c);
        }
        Self { by_name }
    }

    /// One line for each const that a file defines again with another value.
    pub fn clashes(&self) -> Vec<String> {
        let mut out = BTreeSet::new();
        for c in self.by_name.values().flatten() {
            let defs = self.by_name.get(&c.name).into_iter().flatten();
            if defs.into_iter().any(|d| d.file == c.file && !d.same(c)) {
                out.insert(format!(
                    "{}: const {} has more than one value in this file, so its uses cannot be \
                     checked. Give each its own name",
                    c.file, c.name
                ));
            }
        }
        out.into_iter().collect()
    }

    fn resolve(
        &self,
        at: (&str, &[Tok<'_>], usize),
        name: &str,
        path: &[&str],
    ) -> Option<&LiteralConst> {
        let defs = self.by_name.get(name)?;
        let only = |hit: &dyn Fn(&str) -> bool| {
            let mut it = defs.iter().filter(|c| hit(&c.file));
            let c = it.next()?;
            it.all(|d| d.same(c)).then_some(c)
        };
        let (file, t, k) = at;
        let Some(last) = path.last() else {
            return only(&|f| f == file);
        };
        if path.len() == 1 && (*last == "Self" || defines_type(t, last)) {
            return only(&|f| f == file);
        }
        if let Some(mods) = relative_target(file, t, k, path) {
            let (root, own) = module_path(file);
            let found = only(&|f| module_path(f) == (root, mods.clone()));
            let inline = || mods.starts_with(&own).then(|| only(&|f| f == file))?;
            if let Some(c) = found.or_else(inline) {
                return Some(c);
            }
        }
        only(&|f| module_path(f).1.last() == Some(last))
    }
}

/// The source root of a file and its module path from there.
pub fn module_path(file: &str) -> (&str, Vec<&str>) {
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

/// Whether the code of `t` defines the type `name`.
fn defines_type(t: &[Tok<'_>], name: &str) -> bool {
    t.windows(2).any(|w| {
        matches!(w, [k, n] if n.is(name)
            && ["struct", "enum", "union", "trait", "type"].contains(&k.text))
    })
}

/// Where `name` is imported and the path before it. `*` gives the imports of a whole module.
fn imports<'a>(t: &[Tok<'a>], name: &str) -> Vec<(usize, Vec<&'a str>)> {
    let mut out = Vec::new();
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
                    if !path.is_empty() {
                        out.push((k, path.clone()));
                    }
                }
                _ if x.is_ident() => path.push(x.text),
                _ => {}
            }
        }
    }
    out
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
    let globs = imports(t, "*");
    let mut out: Vec<Tok<'a>> = Vec::with_capacity(t.len());
    for (k, x) in t.iter().enumerate() {
        let prev = k.checked_sub(1).and_then(|p| t.get(p));
        let definition = prev.is_some_and(|p| p.is("const"));
        if !x.is_const_name() || definition || tok::in_use_item(t, k) {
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
                let named = imports(t, x.text);
                let mut all = named.iter().chain(&globs);
                all.find_map(|(at, path)| table.resolve((file, t, *at), x.text, path))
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

    #[test]
    fn a_const_made_only_of_numbers_is_a_literal_const() {
        let src = "const A: usize = 4 * 1024;\nconst B: u32 = 1 << 12;\nconst C: u32 = (0x10 << 4) as u32;\n\
                   const D: usize = A * 2;\nconst E: usize = size_of::<u32>() * 2;\nconst F: i32 = -4 + 8;\n";
        let found: Vec<(String, String)> = literal_consts("a.rs", src)
            .into_iter()
            .map(|c| (c.name, c.literal))
            .collect();
        assert_eq!(
            found,
            [("A", "4096"), ("B", "4096"), ("C", "0x100")]
                .map(|(n, l)| (n.to_owned(), l.to_owned()))
        );
    }

    #[test]
    fn a_const_of_a_type_or_a_whole_module_import_resolves() {
        let of = |file: &str, src: &str| ConstTable::new(literal_consts(file, src));
        let own = "struct S;\nimpl S { const CAP: u32 = 0x400; fn f() { g(Self::CAP, S::CAP, Other::CAP) } }\n";
        let got = texts("a.rs", own, &of("a.rs", own));
        assert!(got.contains("g ( 0x400 , 0x400 , Other :: CAP )"), "{got}");
        let table = of("c/src/net/mod.rs", "const CAP: u32 = 7;\n");
        for (src, want) in [
            ("use super::*;\nf(CAP)", "f ( 7 )"),
            ("use crate::{x::*, net::*};\nf(CAP)", "f ( 7 )"),
            ("use super::super::*;\nf(CAP)", "f ( CAP )"),
        ] {
            let got = texts("c/src/net/menu.rs", src, &table);
            assert!(got.ends_with(want), "{src}: {got}");
        }
    }

    #[test]
    fn a_const_defined_twice_resolves_when_its_value_is_the_same() {
        let twice = |a: &str, b: &str| {
            let src = format!(
                "fn f() {{ const CAP: u32 = {a}; }}\nfn g() {{ const CAP: u32 = {b}; h(CAP) }}\n"
            );
            let table = ConstTable::new(literal_consts("a.rs", &src));
            (
                texts("a.rs", &src, &table).contains("h ( 8 )"),
                table.clashes(),
            )
        };
        assert_eq!(twice("8", "8"), (true, Vec::new()));
        let (resolved, clashes) = twice("8", "9");
        assert!(!resolved);
        assert_eq!(clashes.len(), 1, "{clashes:?}");
        assert!(clashes[0].starts_with("a.rs: const CAP has more than one value"));
        let apart = ["a.rs", "b.rs"]
            .map(|f| literal_consts(f, &format!("const CAP: u32 = {};\n", f.len())));
        assert!(
            ConstTable::new(apart.into_iter().flatten())
                .clashes()
                .is_empty()
        );
    }

    fn texts(file: &str, src: &str, table: &ConstTable) -> String {
        let code = runtime_code(src);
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
