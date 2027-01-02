// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::source_checks::{is_ident, lex, strip_test_items, whole_ident_at};

pub fn parse_anchor(a: &str) -> Option<(&str, &str)> {
    let (path, name) = a.split_once('#')?;
    let ok_path = path.ends_with(".rs")
        && !path.starts_with('/')
        && !path.split('/').any(|c| c == ".." || c.is_empty());
    let ok_name = name.bytes().next().is_some_and(|c| !c.is_ascii_digit())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    (ok_path && ok_name).then_some((path, name))
}

pub struct Source {
    pub text: String,
    pub code: String,
    pub runtime: String,
}

impl Source {
    /// `code` is `text` without comments and literals, and `runtime` is `code` without its tests.
    pub fn new(text: String) -> Self {
        let code = lex::rust_code(&text);
        let runtime = strip_test_items(&code);
        Self {
            text,
            code,
            runtime,
        }
    }
}

pub fn find_fn(code: &str, name: &str) -> Option<usize> {
    find_keyword_item(code, "fn", name)
}

pub fn has_item(code: &str, name: &str) -> bool {
    ["fn", "const", "static", "static mut"]
        .into_iter()
        .any(|k| find_keyword_item(code, k, name).is_some())
}

fn find_keyword_item(code: &str, keyword: &str, name: &str) -> Option<usize> {
    code.lines().position(|line| {
        whole_ident_at(line, name).any(|at| {
            line.get(..at)
                .and_then(|before| before.trim_end().strip_suffix(keyword))
                .is_some_and(|before| !before.ends_with(is_ident))
        })
    })
}

pub fn test_fn(src: &Source, name: &str) -> Result<(), String> {
    let lines: Vec<&str> = src.text.lines().collect();
    let idx = find_fn(&src.code, name).ok_or_else(|| format!("no `fn {name}`"))?;
    let mut attrs: Vec<&str> = Vec::new();
    if let Some(l) = lines.get(idx) {
        attrs.extend(
            l.trim()
                .split("fn ")
                .next()
                .unwrap_or("")
                .split_inclusive(']'),
        );
    }
    for l in lines.get(..idx).unwrap_or(&[]).iter().rev() {
        let t = l.trim();
        if t.starts_with("#[") || t.starts_with("///") || t.starts_with("//") || t.is_empty() {
            if t.starts_with("#[") {
                attrs.push(t);
            }
            continue;
        }
        break;
    }
    if attrs.iter().any(|a| a.trim_start().starts_with("#[ignore")) {
        return Err(format!("`fn {name}` is #[ignore]d, so it never runs"));
    }
    if attrs.iter().any(|a| a.trim() == "#[test]") || in_proptest_block(&src.code, idx) {
        return Ok(());
    }
    Err(format!(
        "`fn {name}` has no #[test] attribute and is not in a proptest! block"
    ))
}

pub(super) fn in_proptest_block(code: &str, idx: usize) -> bool {
    let line_off: usize = code.split_inclusive('\n').take(idx).map(str::len).sum();
    let b = code.as_bytes();
    code.match_indices("proptest!").any(|(off, _)| {
        let Some(open) = code
            .get(off..)
            .and_then(|t| t.find('{'))
            .map(|p| p.saturating_add(off))
        else {
            return false;
        };
        let mut depth = 0usize;
        for (k, &c) in b.iter().enumerate().skip(open) {
            match c {
                b'{' => depth = depth.saturating_add(1),
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return open < line_off && line_off < k;
                    }
                }
                _ => {}
            }
        }
        false
    })
}
