// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

mod activity;
mod comment_shape;
mod comments;
mod compare;
mod consts;
mod expose;
mod hex;
mod layout;
pub mod lex;
mod patterns;
mod repo_hygiene;
mod risky_calls;
mod tok;
mod unsafe_edge;

use std::collections::BTreeSet;

use unsafe_edge::word_at;

pub use activity::{
    cfg_test_mod_files, unbumped_activity_records, uncalled_sites, unpinned_input_classes,
};
pub use comment_shape::label_parts;
pub use comments::{
    comment_rule_applicable, comment_violations, license_header_applicable,
    license_header_violation, manifest_prose_problems,
};
pub use compare::compare_problems;
pub use consts::{ConstTable, module_path};
pub use expose::{EXPOSE_ALLOWLIST, expose_problems};
pub use hex::{AddressAllowlist, address_image, address_problems, parse_allowlist};
pub use layout::layout_problems;
pub use repo_hygiene::{
    LAUNCH_OPTION_DOCS, VERSION_DOCS, game_file_ignore_problems, json_after, json_version,
    launch_option_problems, readme_problems, tracked_game_file_problems, version_doc_problems,
    workflow_files, workflow_problems, workspace_version,
};
pub use risky_calls::risky_call_problems;
pub use unsafe_edge::{unsafe_problems, windows_only_file, windows_only_fn};

/// The entries of a list file: one per line, `#` starts a comment.
pub fn parse_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Where `needle` stands in `text` as a whole identifier.
pub fn whole_ident_at<'a>(text: &'a str, needle: &'a str) -> impl Iterator<Item = usize> + 'a {
    let b = text.as_bytes();
    text.match_indices(needle)
        .map(|(i, _)| i)
        .filter(move |&i| {
            let before = i.checked_sub(1).and_then(|k| b.get(k)).copied();
            let after = b.get(i.saturating_add(needle.len())).copied();
            !before.is_some_and(is_ident_byte) && !after.is_some_and(is_ident_byte)
        })
}

fn cfg_test_items(contents: &str) -> Vec<(usize, &str)> {
    let lines: Vec<(usize, &str)> = contents
        .split_inclusive('\n')
        .scan(0usize, |off, l| {
            let at = *off;
            *off = off.saturating_add(l.len());
            Some((at, l))
        })
        .collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, (_, l))| l.trim() == "#[cfg(test)]")
        .filter_map(|(k, (at, _))| {
            let item = lines
                .get(k.saturating_add(1)..)?
                .iter()
                .map(|(_, l)| l.trim())
                .find(|l| !l.is_empty() && !l.starts_with("#["))?;
            Some((*at, item))
        })
        .collect()
}

/// The file and the folder that each `mod <name>;` in the file `rel` may name.
pub fn mod_files(rel: &str, names: Vec<String>) -> Vec<String> {
    let (dir, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    let stem = file.strip_suffix(".rs").unwrap_or(file);
    let base = if matches!(stem, "mod" | "lib" | "main") {
        dir.to_owned()
    } else {
        format!("{dir}/{stem}")
    };
    names
        .into_iter()
        .flat_map(|n| [format!("{base}/{n}.rs"), format!("{base}/{n}/")])
        .collect()
}

fn is_mod_item(line: &str) -> bool {
    let rest = match line.strip_prefix("pub") {
        Some(r) if r.starts_with('(') => r.split_once(')').map_or("", |(_, r)| r),
        Some(r) => r,
        None => line,
    };
    rest.trim_start().starts_with("mod ")
}

/// `contents` with every `#[cfg(test)]` item blanked to spaces. Newlines stay: line numbers match.
pub fn strip_test_items(contents: &str) -> String {
    blank_test_items(&lex::rust_code(contents), contents)
}

/// The code of `contents` with comments, literals and `#[cfg(test)]` items blanked to spaces.
fn runtime_code(contents: &str) -> String {
    let code = lex::rust_code(contents);
    blank_test_items(&code, &code)
}

/// `text` with the `#[cfg(test)]` items of `code`, its lexed form, blanked.
fn blank_test_items(code: &str, text: &str) -> String {
    let code: Vec<char> = code.chars().collect();
    let mut src: Vec<char> = text.chars().collect();
    let mut i = 0usize;
    while i < code.len() {
        let Some(after) = cfg_test_attr_end(&code, i) else {
            i = i.saturating_add(1);
            continue;
        };
        let end = item_end(&code, after);
        for ch in src.get_mut(i..end).into_iter().flatten() {
            if *ch != '\n' {
                *ch = ' ';
            }
        }
        i = end.max(i.saturating_add(1));
    }
    src.into_iter().collect()
}

fn skip_ws(c: &[char], mut i: usize) -> usize {
    while c.get(i).is_some_and(|x| x.is_whitespace()) {
        i = i.saturating_add(1);
    }
    i
}

fn cfg_test_attr_end(c: &[char], i: usize) -> Option<usize> {
    let mut j = i;
    for word in ["#", "[", "cfg", "(", "test", ")", "]"] {
        j = skip_ws(c, j);
        for w in word.chars() {
            (c.get(j) == Some(&w)).then_some(())?;
            j = j.saturating_add(1);
        }
    }
    let before_ok = i
        .checked_sub(1)
        .is_none_or(|k| c.get(k).is_some_and(|x| !is_ident(*x)));
    before_ok.then_some(j)
}

/// The end of the item at `start`, past any attributes: its `;` or closing brace, a `,` between
/// fields (not inside `<…>` or after `where`), or the brace that closes its parent.
fn item_end(c: &[char], start: usize) -> usize {
    let mut depth = 0usize;
    let mut angle = 0usize;
    let mut bounds = false;
    let mut last = ' ';
    let mut j = start;
    while let Some(&ch) = c.get(j) {
        let prev = j.checked_sub(1).and_then(|k| c.get(k)).copied();
        bounds |= depth == 0 && word_at(c, j, "where");
        match ch {
            '<' if prev.is_some_and(|p| is_ident(p) || p == ':') => angle = angle.saturating_add(1),
            '>' if angle > 0
                && (last == ','
                    || prev.is_some_and(|p| !p.is_whitespace() && p != '-' && p != '=')) =>
            {
                angle = angle.saturating_sub(1);
            }
            '(' | '[' | '{' => depth = depth.saturating_add(1),
            ')' | ']' | '}' if depth == 0 => return j,
            ')' | ']' => depth = depth.saturating_sub(1),
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return j.saturating_add(1);
                }
            }
            ';' if depth == 0 => return j.saturating_add(1),
            ',' if depth == 0 && angle == 0 && !bounds => return j.saturating_add(1),
            _ => {}
        }
        if !ch.is_whitespace() {
            last = ch;
        }
        j = j.saturating_add(1);
    }
    c.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_ignores_comments_and_blank_lines() {
        let text = "# header\n\nzeroize\n  crates/a.rs   # why\nwindows-sys\n";
        assert_eq!(
            parse_list(text),
            ["crates/a.rs", "windows-sys", "zeroize"]
                .map(str::to_owned)
                .into()
        );
    }

    #[test]
    fn whole_identifiers_only() {
        let t = "log(x); catalog(y); log_x(); (log)";
        assert_eq!(whole_ident_at(t, "log").collect::<Vec<_>>(), [0, 30]);
        assert_eq!(whole_ident_at("", "log").count(), 0);
    }

    #[test]
    fn cfg_test_items_skip_blank_and_attribute_lines() {
        let src =
            "fn a() {}\n#[cfg(test)]\n\n#[path = \"t.rs\"]\nmod t;\n#[cfg(test)]\nfn helper() {}\n";
        assert_eq!(
            cfg_test_items(src),
            [(10, "mod t;"), (48, "fn helper() {}")]
        );
    }

    #[test]
    fn only_the_test_items_are_stripped() {
        let src = "fn a() {}\n#[cfg(test)]\nmod t;\nfn b() {}\n#[cfg(test)]\n#[allow(x)]\nmod u {\n    \
                   fn c() { \"}\" }\n}\nfn d() {}\n";
        let out = strip_test_items(src);
        assert_eq!(out.lines().count(), src.lines().count());
        assert_eq!(
            out.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>(),
            ["fn a() {}", "fn b() {}", "fn d() {}"]
        );
        assert_eq!(runtime_code(src), lex::rust_code(&out));
        assert_eq!(strip_test_items("fn a() {}\n"), "fn a() {}\n");
    }

    #[test]
    fn test_only_fields_statements_and_consts_end_at_their_own_end() {
        let src = "struct S {\n    #[cfg(test)]\n    t: u8,\n    a: u8,\n}\n\
                   fn f() {\n    #[cfg(test)]\n    g(1, [2; 3]);\n    h();\n}\n\
                   S { a, #[cfg(test)] t }\n#[cfg(test)]\nconst T: [u8; 2] = [0; 2];\nconst A: u8 = 1;\n";
        let out = strip_test_items(src);
        for kept in ["a: u8,", "h();", "S { a,", "}", "const A: u8 = 1;"] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
        for gone in ["t: u8", "g(1", "const T", " t }"] {
            assert!(!out.contains(gone), "{gone}: {out}");
        }
    }

    #[test]
    fn a_comma_inside_generics_does_not_end_a_test_item() {
        let src = "#[cfg(test)]\nfn f<A, B>() { p.int(c\"x\", 0x4); }\n\
                   #[cfg(test)]\nstatic M: Map<u8, Vec<u8>> = x(0x4);\n\
                   struct S {\n    #[cfg(test)]\n    t: Map<u8, u8>,\n    a: u8,\n}\n\
                   #[cfg(test)]\nfn g() -> Box<dyn Fn(u8, u8) -> u8> { h(a < b, 0x4) }\nfn k() {}\n\
                   #[cfg(test)]\nfn w<T>(x: T)\nwhere\n    T: A,\n{\n    x(0x4);\n}\nfn l() {}\n\
                   struct R {\n    #[cfg(test)]\n    m: Map<\n        A,\n        B,\n    >,\n    b: u8,\n}\n";
        let out = strip_test_items(src);
        for gone in ["0x4", "Map<", "fn g", "fn w"] {
            assert!(!out.contains(gone), "{gone}: {out}");
        }
        for kept in ["struct S {", "a: u8,", "fn k() {}", "fn l() {}", "b: u8,"] {
            assert!(out.contains(kept), "{kept}: {out}");
        }
    }
}
