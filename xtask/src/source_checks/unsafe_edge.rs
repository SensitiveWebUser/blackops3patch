// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{is_ident, lex, skip_ws, strip_test_items};

const EDGE_PATHS: [&str; 2] = ["mem.rs", "hooks/"];

const EDGE_ABIS: [&str; 2] = ["\"system\"", "\"C\""];

fn word_at(c: &[char], i: usize, word: &str) -> bool {
    let n = word.chars().count();
    let before_ok = i
        .checked_sub(1)
        .is_none_or(|k| c.get(k).is_some_and(|x| !is_ident(*x)));
    let after_ok = c.get(i.saturating_add(n)).is_none_or(|x| !is_ident(*x));
    before_ok
        && after_ok
        && word
            .chars()
            .enumerate()
            .all(|(k, w)| c.get(i.saturating_add(k)) == Some(&w))
}

fn ident_end(c: &[char], mut i: usize) -> usize {
    while c.get(i).is_some_and(|x| is_ident(*x)) {
        i = i.saturating_add(1);
    }
    i
}

fn matching(c: &[char], open: usize) -> usize {
    let mut depth = 0usize;
    let mut j = open;
    while let Some(&ch) = c.get(j) {
        match ch {
            '(' | '[' | '{' => depth = depth.saturating_add(1),
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j;
                }
            }
            _ => {}
        }
        j = j.saturating_add(1);
    }
    c.len()
}

fn enclosing(c: &[char], i: usize) -> Option<(usize, usize)> {
    let mut depth = 0usize;
    for (k, &ch) in c.get(..i)?.iter().enumerate().rev() {
        match ch {
            '}' => depth = depth.saturating_add(1),
            '{' if depth == 0 => return Some((k, matching(c, k))),
            '{' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

fn windows_only(attr: &str) -> bool {
    let a: String = attr.chars().filter(|c| !c.is_whitespace()).collect();
    let Some(pred) = a.strip_prefix("cfg(").and_then(|p| p.strip_suffix(')')) else {
        return false;
    };
    pred == "windows"
        || pred
            .strip_prefix("all(")
            .and_then(|p| p.strip_suffix(')'))
            .is_some_and(|args| {
                let mut depth = 0usize;
                let mut parts = vec![String::new()];
                for ch in args.chars() {
                    match ch {
                        '(' => depth = depth.saturating_add(1),
                        ')' => depth = depth.saturating_sub(1),
                        ',' if depth == 0 => {
                            parts.push(String::new());
                            continue;
                        }
                        _ => {}
                    }
                    if let Some(p) = parts.last_mut() {
                        p.push(ch);
                    }
                }
                parts.iter().any(|p| p == "windows")
            })
}

type ModItem = (String, Option<(usize, usize)>);

fn attached_mod(c: &[char], after: usize) -> Option<ModItem> {
    let mut j = skip_ws(c, after);
    while c.get(j) == Some(&'#') {
        let open = skip_ws(c, j.saturating_add(1));
        (c.get(open) == Some(&'[')).then_some(())?;
        j = skip_ws(c, matching(c, open).saturating_add(1));
    }
    if word_at(c, j, "pub") {
        j = skip_ws(c, j.saturating_add(3));
        if c.get(j) == Some(&'(') {
            j = skip_ws(c, matching(c, j).saturating_add(1));
        }
    }
    word_at(c, j, "mod").then_some(())?;
    let name_at = skip_ws(c, j.saturating_add(3));
    let name_end = ident_end(c, name_at);
    let name: String = c.get(name_at..name_end)?.iter().collect();
    let k = skip_ws(c, name_end);
    match c.get(k) {
        Some('{') => Some((name, Some((k, matching(c, k))))),
        Some(';') => Some((name, None)),
        _ => None,
    }
}

fn windows_mods(c: &[char]) -> (bool, Vec<(usize, usize)>, Vec<String>) {
    let (mut whole, mut spans, mut names) = (false, Vec::new(), Vec::new());
    for (i, &ch) in c.iter().enumerate() {
        if ch != '#' {
            continue;
        }
        let mut j = skip_ws(c, i.saturating_add(1));
        let inner = c.get(j) == Some(&'!');
        if inner {
            j = skip_ws(c, j.saturating_add(1));
        }
        if c.get(j) != Some(&'[') {
            continue;
        }
        let close = matching(c, j);
        let attr: String = c
            .get(j.saturating_add(1)..close)
            .unwrap_or_default()
            .iter()
            .collect();
        if !windows_only(&attr) {
            continue;
        }
        if inner {
            match enclosing(c, i) {
                Some(s) => spans.push(s),
                None => whole = true,
            }
        } else if let Some((name, span)) = attached_mod(c, close.saturating_add(1)) {
            match span {
                Some(s) => spans.push(s),
                None => names.push(name),
            }
        }
    }
    (whole, spans, names)
}

fn extern_allowances(code: &[char], src: &[char]) -> (BTreeSet<usize>, Vec<(usize, usize)>) {
    let mut heads = BTreeSet::new();
    let mut bodies = Vec::new();
    for i in 0..code.len() {
        if !word_at(code, i, "extern") {
            continue;
        }
        let abi_at = skip_ws(src, i.saturating_add(6));
        let Some(abi) = EDGE_ABIS.iter().find(|a| {
            a.chars()
                .enumerate()
                .all(|(k, w)| src.get(abi_at.saturating_add(k)) == Some(&w))
        }) else {
            continue;
        };
        let back = code
            .get(..i)
            .unwrap_or_default()
            .iter()
            .rposition(|x| !x.is_whitespace());
        if let Some(e) = back
            && let Some(s) = e.checked_sub(5)
            && word_at(code, s, "unsafe")
        {
            heads.insert(s);
        }
        let f = skip_ws(code, abi_at.saturating_add(abi.chars().count()));
        let named = code
            .get(skip_ws(code, f.saturating_add(2)))
            .is_some_and(|x| is_ident(*x));
        if !word_at(code, f, "fn") || !named {
            continue;
        }
        let mut j = f.saturating_add(2);
        while let Some(&ch) = code.get(j) {
            match ch {
                '(' | '[' => j = matching(code, j),
                '{' => {
                    bodies.push((j, matching(code, j)));
                    break;
                }
                ';' => break,
                _ => {}
            }
            j = j.saturating_add(1);
        }
    }
    (heads, bodies)
}

pub fn unsafe_lines(contents: &str) -> Vec<usize> {
    let src: Vec<char> = strip_test_items(contents).chars().collect();
    let code: Vec<char> = lex::rust_code(&src.iter().collect::<String>())
        .chars()
        .collect();
    let (whole, mut spans, _) = windows_mods(&code);
    if whole {
        return Vec::new();
    }
    let (heads, bodies) = extern_allowances(&code, &src);
    spans.extend(bodies);
    let mut line = 1usize;
    let mut out = Vec::new();
    for (i, &ch) in code.iter().enumerate() {
        if ch == '\n' {
            line = line.saturating_add(1);
        }
        if word_at(&code, i, "unsafe")
            && !heads.contains(&i)
            && !spans.iter().any(|&(a, b)| a < i && i < b)
            && out.last() != Some(&line)
        {
            out.push(line);
        }
    }
    out
}

fn declarations(c: &[char], name: &str) -> usize {
    (0..c.len())
        .filter(|&i| {
            let at = skip_ws(c, i.saturating_add(3));
            let end = ident_end(c, at);
            word_at(c, i, "mod")
                && c.get(at..end)
                    .is_some_and(|n| n.iter().copied().eq(name.chars()))
                && c.get(skip_ws(c, end)) == Some(&';')
        })
        .count()
}

fn windows_mod_files(rel: &str, contents: &str) -> Vec<String> {
    let code: Vec<char> = lex::rust_code(&strip_test_items(contents))
        .chars()
        .collect();
    let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    let base = if matches!(stem, "mod" | "lib" | "main") {
        dir.to_owned()
    } else {
        format!("{dir}/{stem}")
    };
    windows_mods(&code)
        .2
        .into_iter()
        .filter(|n| declarations(&code, n) == 1)
        .flat_map(|n| [format!("{base}/{n}.rs"), format!("{base}/{n}/")])
        .collect()
}

pub fn unsafe_problems(
    files: &[(String, String)],
    root: &str,
    allow_path: &str,
    allow: &BTreeSet<String>,
) -> Vec<String> {
    let mut edge: Vec<String> = EDGE_PATHS.iter().map(|p| format!("{root}{p}")).collect();
    for (rel, text) in files {
        edge.extend(windows_mod_files(rel, text));
    }
    let mut needed = BTreeSet::new();
    let mut out = Vec::new();
    for (rel, text) in files {
        if !rel.starts_with(root) || edge.iter().any(|e| rel == e || rel.starts_with(e.as_str())) {
            continue;
        }
        let lines = unsafe_lines(text);
        if lines.is_empty() {
            continue;
        }
        if allow.contains(rel) {
            needed.insert(rel.clone());
            continue;
        }
        for line in lines {
            out.push(format!(
                "{rel}:{line}: `unsafe` outside the edge. Keep the core safe: move it into a \
                 `#[cfg(windows)] mod sys`, a detour or export body (`extern \"system\"`/`\"C\"` \
                 fn), mem.rs or hooks/"
            ));
        }
    }
    for rel in allow.difference(&needed) {
        out.push(format!(
            "{allow_path}: `{rel}` has no `unsafe` outside the edge any more; remove it"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "crates/p/src/";

    fn files(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter()
            .map(|(p, t)| (format!("{ROOT}{p}"), (*t).to_owned()))
            .collect()
    }

    fn problems(v: &[(&str, &str)], allow: &[&str]) -> Vec<String> {
        let allow = allow.iter().map(|p| format!("{ROOT}{p}")).collect();
        unsafe_problems(&files(v), ROOT, "list", &allow)
    }

    #[test]
    fn a_planted_unsafe_in_a_core_file_fails() {
        let src = "pub fn decide(p: *const u8) -> u8 {\n    unsafe { *p }\n}\n";
        let p = problems(&[("net/core.rs", src)], &[]);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(
            p.iter()
                .all(|m| m.starts_with("crates/p/src/net/core.rs:2:"))
        );
        assert_eq!(
            unsafe_lines("unsafe fn a() {}\nunsafe impl Send for X {}\n"),
            [1, 2]
        );
    }

    #[test]
    fn windows_modules_extern_bodies_and_edge_files_pass() {
        let inline = "pub fn safe() {}\n#[cfg(windows)]\n#[allow(x)]\npub(crate) mod sys {\n    \
                      pub unsafe fn f() { unsafe { g() } }\n}\n\
                      #[cfg(all(windows, feature = \"d\"))]\nmod d { unsafe fn h() {} }\n";
        let detour = "pub type F = unsafe extern \"system\" fn(i32) -> i32;\n\
                      #[unsafe(no_mangle)]\npub unsafe extern \"C\" fn export() { unsafe { x() } }\n\
                      extern \"system\" fn hk(a: [u8; 2]) -> i32 { unsafe { y(a) } }\n";
        let parent = "#[cfg(windows)]\nmod sys;\n#[cfg(windows)]\nmod live;\n";
        let child = "pub unsafe fn raw() {}\n";
        let p = problems(
            &[
                ("a.rs", inline),
                ("b.rs", &detour.replace("#[unsafe(no_mangle)]\n", "")),
                ("c/mod.rs", parent),
                ("c/sys.rs", child),
                ("c/live/deep.rs", child),
                ("d.rs", "#![cfg(windows)]\nunsafe fn z() {}\n"),
                ("mem.rs", child),
                ("hooks/mh.rs", child),
                (
                    "e.rs",
                    "// unsafe in a comment\nconst S: &str = \"unsafe\";\n",
                ),
                (
                    "f.rs",
                    "fn a() {}\n#[cfg(test)]\nmod tests { unsafe fn t() {} }\n",
                ),
            ],
            &[],
        );
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(problems(&[("b.rs", detour)], &[]).len(), 1);
    }

    #[test]
    fn non_windows_cfgs_and_other_abis_do_not_count() {
        let src = "#[cfg(any(windows, test))]\nmod a { unsafe fn f() {} }\n\
                   #[cfg(not(windows))]\nmod b { unsafe fn g() {} }\n\
                   #[cfg(windows)]\nimpl X { fn h() { unsafe { i() } } }\n\
                   extern \"Rust\" fn j() { unsafe { k() } }\n";
        assert_eq!(unsafe_lines(src), [2, 4, 6, 7]);
        let parent = "#[cfg(any(windows, test))]\nmod sys;\n";
        let p = problems(&[("c.rs", parent), ("c/sys.rs", "unsafe fn r() {}\n")], &[]);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn a_function_pointer_type_exempts_nothing_after_it() {
        for src in [
            "fn original() -> unsafe extern \"system\" fn(i32) -> i32 {\n unsafe { f() } }\n",
            "fn core(cb: extern \"C\" fn(i32)) {\n unsafe { f() } }\n",
            "struct S { f: unsafe extern \"system\" fn(i32) } fn core() {\n unsafe { f() } }\n",
            "impl T for extern \"C\" fn() { fn x() {\n unsafe { f() } } }\n",
        ] {
            assert_eq!(unsafe_lines(src), [2], "{src}");
        }
    }

    #[test]
    fn an_inner_windows_cfg_covers_only_its_own_module() {
        let src = "mod a { #![cfg(windows)] unsafe fn f() {} }\nunsafe fn g() {}\n";
        assert_eq!(unsafe_lines(src), [2]);
    }

    #[test]
    fn a_module_name_also_declared_off_windows_is_not_edge() {
        let parent = "#[cfg(windows)]\nmod sys;\n#[cfg(not(windows))]\nmod sys;\n";
        let p = problems(&[("c.rs", parent), ("c/sys.rs", "unsafe fn r() {}\n")], &[]);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn a_raw_c_string_hides_no_code() {
        assert_eq!(
            unsafe_lines("const A: &CStr = cr\"\\\";\nunsafe fn f() {}\n"),
            [2]
        );
    }

    #[test]
    fn allowlisted_files_pass_and_stale_entries_fail() {
        let bad = "fn f() { unsafe { g() } }\n";
        let p = problems(
            &[("old.rs", bad), ("clean.rs", "fn f() {}\n")],
            &["old.rs", "clean.rs", "gone.rs"],
        );
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(p.iter().any(|m| m.contains("`crates/p/src/clean.rs`")));
        assert!(p.iter().any(|m| m.contains("`crates/p/src/gone.rs`")));
    }
}
