// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub fn parse_anchor(a: &str) -> Option<(&str, &str)> {
    let (path, name) = a.split_once('#')?;
    let ok_path = path.ends_with(".rs")
        && !path.starts_with('/')
        && !path.split('/').any(|c| c == ".." || c.is_empty());
    let ok_name = name.bytes().next().is_some_and(|c| !c.is_ascii_digit())
        && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
    (ok_path && ok_name).then_some((path, name))
}

pub fn find_fn(text: &str, name: &str) -> Option<usize> {
    find_keyword_item(text, "fn ", name)
}

pub fn find_item(text: &str, name: &str) -> Option<usize> {
    ["fn ", "const ", "static ", "static mut "]
        .into_iter()
        .filter_map(|k| find_keyword_item(text, k, name))
        .min()
}

pub(super) fn find_keyword_item(text: &str, keyword: &str, name: &str) -> Option<usize> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let code = crate::source_checks::lex::rust_code(text);
    code.lines().position(|code| {
        code.match_indices(keyword).any(|(i, _)| {
            let before_ok = i == 0
                || code
                    .as_bytes()
                    .get(i.saturating_sub(1))
                    .is_some_and(|c| !ident(*c));
            let rest = code
                .get(i.saturating_add(keyword.len())..)
                .unwrap_or("")
                .trim_start();
            before_ok
                && rest
                    .strip_prefix(name)
                    .is_some_and(|r| !r.bytes().next().is_some_and(ident))
        })
    })
}

pub fn test_fn(text: &str, name: &str) -> Result<(), String> {
    let lines: Vec<&str> = text.lines().collect();
    let idx = find_fn(text, name).ok_or_else(|| format!("no `fn {name}`"))?;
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
    let is_test_attr = |a: &&str| {
        let a = a.trim();
        a == "#[test]"
            || a.starts_with("#[test_case")
            || a.starts_with("#[rstest")
            || (a.starts_with("#[") && a.ends_with("::test]"))
    };
    if attrs.iter().any(is_test_attr) || in_proptest_block(text, idx) {
        return Ok(());
    }
    Err(format!(
        "`fn {name}` has no #[test] attribute and is not in a proptest! block"
    ))
}

pub(super) fn in_proptest_block(text: &str, idx: usize) -> bool {
    let text = crate::source_checks::lex::rust_code(text);
    let line_off: usize = text.split_inclusive('\n').take(idx).map(str::len).sum();
    let b = text.as_bytes();
    text.match_indices("proptest!").any(|(off, _)| {
        let Some(open) = text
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
