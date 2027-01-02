// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::comment_shape::{PLACE, shape_problems, text_problems};
use super::{is_ident_byte, lex, whole_ident_at};

const SPDX_TEXT: &str = "SPDX-License-Identifier: AGPL-3.0-or-later";
const COPYRIGHT_TEXT: &str = "Copyright (C) 2026 The BlackOps3Patch Authors";

/// Whether the comment `text` on line `line` is a line of the licence header.
pub(super) fn header_text(line: usize, text: &str) -> bool {
    line <= 3 && [SPDX_TEXT, COPYRIGHT_TEXT].contains(&text)
}

const HEADER_EXCLUDED_DIRS: [&str; 4] = ["out", "dist", "gen", "assets"];

fn header_comment_style(rel: &str) -> Option<(&'static str, &'static str, bool)> {
    if rel.split('/').any(|c| HEADER_EXCLUDED_DIRS.contains(&c)) {
        return None;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    if name == "Dockerfile" || name.starts_with("Dockerfile.") {
        return Some(("# ", "", false));
    }
    match name.rsplit_once('.').map(|(_, e)| e) {
        Some("rs" | "js" | "jsx" | "mjs" | "ts" | "tsx" | "mts" | "cts") => {
            Some(("// ", "", false))
        }
        Some("css") => Some(("/* ", " */", false)),
        Some("html") => Some(("<!-- ", " -->", false)),
        Some("yml" | "yaml" | "toml") => Some(("# ", "", false)),
        Some("sh") => Some(("# ", "", true)),
        None if rel == "build" || rel.starts_with(".githooks/") => Some(("# ", "", true)),
        _ => None,
    }
}

pub fn license_header_applicable(rel: &str) -> bool {
    header_comment_style(rel).is_some()
}

pub fn license_header_violation(rel: &str, contents: &str) -> Option<String> {
    let (open, close, script) = header_comment_style(rel)?;
    let mut lines = contents.lines();
    let mut first = lines.next();
    let has_shebang = first.is_some_and(|l| l.starts_with("#!"));
    if has_shebang {
        first = lines.next();
    }
    let ok = (has_shebang || !script)
        && first == Some(format!("{open}{SPDX_TEXT}{close}").as_str())
        && lines.next() == Some(format!("{open}{COPYRIGHT_TEXT}{close}").as_str());
    (!ok).then(|| {
        format!(
            "{rel}: missing the licence header; the first two lines (after any shebang) must be \
             `{open}{SPDX_TEXT}{close}` and `{open}{COPYRIGHT_TEXT}{close}`"
        )
    })
}

/// True for every file that needs a licence header, except the protection manifests.
pub fn comment_rule_applicable(rel: &str) -> bool {
    license_header_applicable(rel) && !rel.starts_with("protections/")
}

/// Whether no quoted string is open at the end of `text`.
fn quotes_closed(text: &str) -> bool {
    let mut open = None;
    let mut escaped = false;
    for c in text.chars() {
        match open {
            _ if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => open = None,
            None if matches!(c, '"' | '\'') => open = Some(c),
            _ => {}
        }
    }
    open.is_none()
}

/// Each line of a whole-line `#` comment, and of a trailing one: its `#` follows a space and is
/// outside a string, or no quote comes after it.
fn hash_comments(contents: &str) -> impl Iterator<Item = (usize, &str)> {
    contents.lines().zip(1..).filter_map(|(text, line)| {
        let (at, _) = text.match_indices('#').find(|(at, _)| {
            let (before, after) = text.split_at(*at);
            before.trim().is_empty()
                || before.ends_with([' ', '\t'])
                    && (!after.contains(['"', '\'', '`']) || quotes_closed(before))
        })?;
        Some((line, text.split_at(at).1))
    })
}

/// Each line of the comments between `open` and `close`.
fn block_comments(contents: &str, open: &str, close: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut line = 1usize;
    let mut rest = contents;
    while let Some((before, after)) = rest.split_once(open) {
        line += before.matches('\n').count();
        let (comment, next) = after.split_once(close).unwrap_or((after, ""));
        out.extend((line..).zip(comment.split('\n').map(str::to_owned)));
        line += comment.matches('\n').count();
        rest = next;
    }
    out
}

fn comments(rel: &str, contents: &str) -> Vec<(usize, String)> {
    match header_comment_style(rel) {
        Some(("# ", ..)) => hash_comments(contents)
            .map(|(line, text)| (line, text.to_owned()))
            .collect(),
        Some(("/* ", ..)) => block_comments(contents, "/*", "*/"),
        Some(("<!-- ", ..)) => block_comments(contents, "<!--", "-->"),
        _ => lex::lex(contents, !rel.ends_with(".rs")).comments,
    }
}

fn in_game_image(v: u64) -> bool {
    let image = super::hex::address_image();
    v < image.rva_end || (image.base..image.base.saturating_add(image.rva_end)).contains(&v)
}

fn round_number(digits: &str) -> bool {
    digits
        .get(1..)
        .is_some_and(|rest| rest.bytes().all(|d| d == b'0'))
}

const RE_LABELS: [&str; 12] = [
    "sub_", "loc_", "FUN_", "DAT_", "LAB_", "PTR_", "off_", "unk_", "byte_", "word_", "dword_",
    "qword_",
];

fn after_re_label(comment: &str, i: usize) -> bool {
    let head = comment.get(..i).unwrap_or("");
    RE_LABELS.iter().any(|p| {
        head.strip_suffix(p).is_some_and(|rest| {
            !rest
                .bytes()
                .last()
                .is_some_and(|x| is_ident_byte(x) || x == b'.')
        })
    })
}

fn bare_address(comment: &str) -> bool {
    let b = comment.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        let before = i.checked_sub(1).and_then(|k| b.get(k)).copied();
        let labelled = after_re_label(comment, i);
        let starts = b.get(i).is_some_and(u8::is_ascii_hexdigit)
            && (labelled || !before.is_some_and(|x| is_ident_byte(x) || x == b'.'));
        if !starts {
            i += 1;
            continue;
        }
        let mut j = i;
        while b.get(j).is_some_and(u8::is_ascii_hexdigit)
            || (matches!(b.get(j), Some(b'_' | b'\''))
                && b.get(j + 1).is_some_and(u8::is_ascii_hexdigit))
        {
            j += 1;
        }
        let grouped: String = comment
            .get(i..j)
            .unwrap_or("")
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        let run = grouped.as_str();
        let suffix_h = matches!(b.get(j), Some(b'h' | b'H'));
        let end = if suffix_h { j + 1 } else { j };
        let bounded = !b.get(end).copied().is_some_and(is_ident_byte);
        let has_digit = run.bytes().any(|x| x.is_ascii_digit());
        let has_letter = run.bytes().any(|x| x.is_ascii_alphabetic());
        let hex = run.len() >= 6 && (labelled || has_digit && (has_letter || suffix_h));
        let decimal = !has_letter && !suffix_h && run.len() >= 7 && !round_number(run);
        let value = if hex {
            u64::from_str_radix(run, 16).ok()
        } else if decimal {
            run.parse::<u64>().ok()
        } else {
            None
        };
        if bounded && value.is_some_and(in_game_image) {
            return true;
        }
        i = end.max(i + 1);
    }
    false
}

const OLD_TREE_MARKERS: [&str; 5] = [
    "../patch/",
    "LeaveJustInCase",
    "T7Patch-src",
    "structs.h",
    "injector/",
];

const PROJECT_NAME: &str = "a name of the replaced patch";

fn has_research_label(text: &str) -> bool {
    let b = text.as_bytes();
    ["FIT-", "WEB-", "CLI-"].iter().any(|prefix| {
        text.match_indices(prefix).any(|(i, _)| {
            if i > 0 && b.get(i - 1).copied().is_some_and(is_ident_byte) {
                return false;
            }
            let mut j = i + prefix.len();
            while b.get(j).is_some_and(u8::is_ascii_uppercase) {
                j += 1;
            }
            if b.get(j) == Some(&b'-') {
                j += 1;
            }
            b.get(j).is_some_and(u8::is_ascii_digit)
        })
    })
}

fn has_whole_word(text: &str, word: &str, ignore_case: bool) -> bool {
    if ignore_case {
        let (hay, needle) = (text.to_ascii_lowercase(), word.to_ascii_lowercase());
        whole_ident_at(&hay, &needle).next().is_some()
    } else {
        whole_ident_at(text, word).next().is_some()
    }
}

fn comment_problems(comment: &str) -> Vec<&'static str> {
    let b = comment.as_bytes();
    let byte = |i: usize| b.get(i).copied();
    let mut out = Vec::new();

    let address = (0..b.len()).any(|i| {
        byte(i) == Some(b'0')
            && matches!(byte(i + 1), Some(b'x' | b'X'))
            && !(i > 0 && byte(i - 1).is_some_and(is_ident_byte))
            && b.get(i + 2..).is_some_and(|rest| {
                let digits: Vec<u8> = rest
                    .iter()
                    .take_while(|x| x.is_ascii_hexdigit() || matches!(**x, b'_' | b'\''))
                    .filter(|x| x.is_ascii_hexdigit())
                    .copied()
                    .collect();
                digits.len() >= 5
                    && std::str::from_utf8(&digits)
                        .ok()
                        .and_then(|d| u64::from_str_radix(d, 16).ok())
                        .is_some_and(in_game_image)
            })
    }) || bare_address(comment);
    if address {
        out.push("a game address");
    }

    let after = |idx: usize, len: usize| byte(idx + len);
    let doc_ref = comment
        .match_indices("DEV-")
        .any(|(i, _)| after(i, 4).is_some_and(|x| x.is_ascii_digit()))
        || comment.contains('\u{a7}')
        || comment.contains("docs/")
        || comment.match_indices(".md").any(|(i, _)| {
            i > 0
                && byte(i - 1).is_some_and(|x| is_ident_byte(x) || x == b'-')
                && !after(i, 3).is_some_and(is_ident_byte)
        })
        || comment.match_indices(".cpp").any(|(i, _)| {
            i > 0
                && byte(i - 1).is_some_and(is_ident_byte)
                && !after(i, 4).is_some_and(is_ident_byte)
        })
        || OLD_TREE_MARKERS.iter().any(|m| comment.contains(m))
        || [".h", ".hpp"].iter().any(|ext| {
            comment.match_indices(ext).any(|(i, _)| {
                i > 0
                    && byte(i - 1).is_some_and(is_ident_byte)
                    && after(i, ext.len()) == Some(b':')
                    && after(i, ext.len() + 1).is_some_and(|x| x.is_ascii_digit())
            })
        });
    if doc_ref {
        out.push("a document or source reference");
    }

    let old_code = comment.match_indices("C++").any(|(i, _)| {
        !(i > 0 && byte(i - 1).is_some_and(is_ident_byte))
            && (after(i, 3) == Some(b':') || comment[..i].to_ascii_lowercase().ends_with("the "))
    });
    if old_code {
        out.push("a note about the old code");
    }

    if has_research_label(comment) {
        out.push("a research label");
    }

    if comment.contains("February") || comment.contains("September") {
        out.push("a build-history word");
    }

    if has_whole_word(comment, "T7Patch", false) || has_whole_word(comment, "upstream", true) {
        out.push(PROJECT_NAME);
    }
    out
}

pub fn manifest_prose_problems(text: &str) -> Vec<&'static str> {
    let mut found = comment_problems(text);
    found.retain(|c| *c != PROJECT_NAME);
    found
}

const NOT_ALLOWED: &str = "comment is not the licence header, a tool directive or a version pin";

fn shellcheck(comment: &str) -> bool {
    comment
        .strip_prefix("shellcheck ")
        .is_some_and(|args| args.split_whitespace().all(|a| a.contains('=')))
}

/// Whether `line` is `uses: <action>@<40 hex digits> # v<number>`.
fn pinned_action(line: &str) -> bool {
    let code = line.trim_start().trim_start_matches("- ");
    code.strip_prefix("uses:")
        .and_then(|rest| rest.split_once('@'))
        .and_then(|(_, rest)| rest.split_once(" # v"))
        .is_some_and(|(hash, version)| {
            hash.len() == 40
                && hash.bytes().all(|c| c.is_ascii_hexdigit())
                && version.starts_with(|c: char| c.is_ascii_digit())
                && !version.trim_end().contains(' ')
        })
}

fn shell_function(line: &str) -> bool {
    line.trim_start()
        .split_once("()")
        .is_some_and(|(name, body)| {
            !name.is_empty()
                && name.bytes().all(|c| is_ident_byte(c) || c == b'-')
                && body.trim_start().starts_with('{')
        })
}

/// The line and the problem of each comment in a `#`, CSS or HTML file that is not allowed there.
fn bare_problems(rel: &str, contents: &str) -> Vec<(usize, &'static str)> {
    let lines: Vec<&str> = contents.lines().collect();
    let at = |line: usize| line.checked_sub(1).and_then(|k| lines.get(k)).copied();
    let style = header_comment_style(rel);
    let hash = style.is_some_and(|(open, ..)| open == "# ");
    let script = style.is_some_and(|(.., script)| script);
    let body = |text: &str| text.trim_start_matches('#').trim().to_owned();
    let mut groups: Vec<(usize, bool, Vec<String>)> = Vec::new();
    for (line, text) in comments(rel, contents) {
        let (text, code) = (body(&text), at(line).unwrap_or(""));
        let tool = line == 1 && code.starts_with("#!") || shellcheck(&text) || pinned_action(code);
        if header_text(line, &text) || hash && tool {
            continue;
        }
        let whole = !hash || code.trim_start().starts_with('#');
        match groups.last_mut() {
            Some((first, true, note)) if whole && first.saturating_add(note.len()) == line => {
                note.push(text);
            }
            _ => groups.push((line, whole, vec![text])),
        }
    }
    let mut out = Vec::new();
    for (line, whole, note) in groups {
        let next = lines
            .iter()
            .skip(line.saturating_add(note.len()).saturating_sub(1))
            .find(|l| !(l.trim_start().starts_with('#') && shellcheck(&body(l.trim_start()))));
        if !script {
            out.push((line, NOT_ALLOWED));
        } else if whole && next.is_some_and(|l| shell_function(l)) {
            out.extend(text_problems(&note).into_iter().map(|m| (line, m)));
        } else {
            out.push((line, PLACE));
        }
    }
    out
}

/// One line for each comment in `contents` that breaks the comment rules.
pub fn comment_violations(rel: &str, contents: &str) -> Vec<String> {
    let words = comments(rel, contents)
        .into_iter()
        .filter_map(|(line, text)| {
            let found = comment_problems(&text);
            (!found.is_empty()).then(|| (line, format!("comment contains {}", found.join(", "))))
        });
    let lexed = header_comment_style(rel).is_some_and(|(open, ..)| open == "// ");
    let shape = if lexed {
        shape_problems(rel, contents)
    } else {
        bare_problems(rel, contents)
    };
    let mut found: Vec<(usize, String)> = words
        .chain(shape.into_iter().map(|(line, m)| (line, m.to_owned())))
        .collect();
    found.sort_by_key(|(line, _)| *line);
    found
        .into_iter()
        .map(|(line, problem)| {
            format!(
                "{rel}:{line}: {problem}; a note says what a method does, returns or expects, \
                 never why (AGENTS.md, Comments)"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RS_HEADER: &str = "// SPDX-License-Identifier: AGPL-3.0-or-later\n// Copyright (C) 2026 The BlackOps3Patch Authors\n";

    fn word_violations(rel: &str, contents: &str) -> Vec<String> {
        let mut hits = comment_violations(rel, contents);
        hits.retain(|h| h.contains(": comment contains "));
        hits
    }

    #[test]
    fn a_file_with_the_header_passes() {
        let rs = format!("{RS_HEADER}//! docs\nfn main() {{}}\n");
        assert!(license_header_violation("crates/pe/src/lib.rs", &rs).is_none());
        let css = "/* SPDX-License-Identifier: AGPL-3.0-or-later */\n/* Copyright (C) 2026 The BlackOps3Patch Authors */\nbody {}\n";
        assert!(license_header_violation("installer/ui/src/app.css", css).is_none());
        for p in [
            "installer/ui/src/App.jsx",
            "installer/ui/src/App.tsx",
            "a.ts",
        ] {
            assert!(
                license_header_violation(p, &format!("{RS_HEADER}x\n")).is_none(),
                "{p}"
            );
            assert!(license_header_violation(p, "x\n").is_some(), "{p}");
        }
    }

    #[test]
    fn a_file_without_the_header_fails() {
        let msg = license_header_violation("crates/pe/src/lib.rs", "//! docs\nfn main() {}\n")
            .expect("missing header must fail");
        assert!(msg.contains("crates/pe/src/lib.rs"), "{msg}");
        let one = "// SPDX-License-Identifier: AGPL-3.0-or-later\nfn f() {}\n";
        assert!(license_header_violation("a.rs", one).is_some());
        let swapped = "// Copyright (C) 2026 The BlackOps3Patch Authors\n// SPDX-License-Identifier: AGPL-3.0-or-later\n";
        assert!(license_header_violation("a.rs", swapped).is_some());
        let late = format!("fn f() {{}}\n{RS_HEADER}");
        assert!(license_header_violation("a.rs", &late).is_some());
        let wrong =
            "// SPDX-License-Identifier: MIT\n// Copyright (C) 2026 The BlackOps3Patch Authors\n";
        assert!(license_header_violation("a.rs", wrong).is_some());
        assert!(license_header_violation("a.css", &format!("{RS_HEADER}body {{}}\n")).is_some());
    }

    #[test]
    fn a_shebang_file_passes_when_the_header_follows_the_shebang() {
        let ok = "#!/usr/bin/env bash\n# SPDX-License-Identifier: AGPL-3.0-or-later\n# Copyright (C) 2026 The BlackOps3Patch Authors\nset -e\n";
        assert!(license_header_violation("build", ok).is_none());
        let before = "# SPDX-License-Identifier: AGPL-3.0-or-later\n# Copyright (C) 2026 The BlackOps3Patch Authors\n#!/usr/bin/env bash\n";
        assert!(license_header_violation("build", before).is_some());
        assert!(license_header_violation("build", "#!/usr/bin/env bash\nset -e\n").is_some());
    }

    #[test]
    fn excluded_paths_and_other_file_kinds_are_skipped() {
        for p in [
            "out/blackops3patch.dll",
            "dist/app.js",
            "installer/ui/dist/assets/index.js",
            "installer/src-tauri/gen/schemas/x.rs",
            "installer/ui/src/gen/bindings.ts",
            "installer/core/assets/t7.rs",
            "crates/game-data/tests/data/baseline.json",
            "Cargo.lock",
            "docs/BUILD.md",
            "installer/ui/package.json",
            "installer/src-tauri/tauri.conf.json",
            "installer/ui/bun.lock",
            "THIRD-PARTY-NOTICES.txt",
            "LICENSE",
            "NOTICE",
        ] {
            assert!(!license_header_applicable(p), "{p}");
        }
        for p in [
            "crates/pe/src/lib.rs",
            "installer/ui/vite.config.ts",
            "installer/ui/src/app.css",
            "installer/ui/src/App.jsx",
            "installer/ui/src/App.tsx",
            "installer/ui/src/lib/ipc.ts",
            "installer/ui/src/vite-env.d.ts",
            "a.mts",
            "a.cts",
            "build",
            ".githooks/pre-commit",
            ".github/workflows/ci.yml",
            "Cargo.toml",
            ".cargo/config.toml",
            "protections/net.toml",
            "docker/Dockerfile",
            "installer/ui/index.html",
            "scripts/tool.sh",
        ] {
            assert!(license_header_applicable(p), "{p}");
        }
    }

    #[test]
    fn yaml_toml_dockerfile_html_and_shell_headers() {
        let hash = "# SPDX-License-Identifier: AGPL-3.0-or-later\n# Copyright (C) 2026 The BlackOps3Patch Authors\n";
        for p in [
            "a/ci.yml",
            "Cargo.toml",
            "docker/Dockerfile",
            "x/Dockerfile.base",
        ] {
            assert!(
                license_header_violation(p, &format!("{hash}key: 1\n")).is_none(),
                "{p}"
            );
            assert!(license_header_violation(p, "key: 1\n").is_some(), "{p}");
            assert!(
                license_header_violation(p, &format!("{RS_HEADER}key: 1\n")).is_some(),
                "{p}"
            );
        }
        let html = "<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->\n<!-- Copyright (C) 2026 The BlackOps3Patch Authors -->\n<!doctype html>\n";
        assert!(license_header_violation("index.html", html).is_none());
        assert!(license_header_violation("index.html", "<!doctype html>\n").is_some());
        assert!(
            license_header_violation("index.html", &format!("{hash}<!doctype html>\n")).is_some()
        );
        assert!(license_header_violation("run.sh", &format!("{hash}set -e\n")).is_some());
        let sh = format!("#!/bin/sh\n{hash}set -e\n");
        assert!(license_header_violation("run.sh", &sh).is_none());
    }

    #[test]
    fn a_game_address_in_a_comment_fails() {
        let hits = comment_violations("a.rs", "\n/// at 0x1D1C594.\nfn f() {}\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(
            hits[0].starts_with("a.rs:2: comment contains a game address;"),
            "{hits:?}"
        );
        assert_eq!(comment_problems("/// at 0x1d1c594.").len(), 1);
        assert_eq!(comment_problems("//! 0X1_D1C_594\n").len(), 1);
        assert!(comment_problems("// mask 0x1D1C\n").is_empty());
    }

    #[test]
    fn only_hex_numbers_inside_the_game_image_count_as_addresses() {
        assert!(comment_problems("// hash 0x272868BE\n").is_empty());
        assert!(comment_problems("// status 0xC000001D\n").is_empty());
        assert_eq!(comment_problems("// at 0x1D1C594\n").len(), 1);
        assert_eq!(comment_problems("// at 0x2F44198\n").len(), 1);
        assert_eq!(comment_problems("// at 0x1D75BFFF\n").len(), 1);
        assert!(comment_problems("// at 0x1D75C000\n").is_empty());
    }

    #[test]
    fn an_address_without_0x_in_a_comment_fails() {
        for hit in [
            "// rva 1EEA560\n",
            "// at 1eea560 in the table\n",
            "// see 140123456h\n",
            "// call 1EEA560h\n",
            "// decimal 32417120\n",
            "// absolute 5368778752\n",
            "// at 0x140123456\n",
            "// sub_1EEA560 in IDA\n",
            "// loc_1EEA560:\n",
            "// FUN_141eea560\n",
            "// DAT_1EEA560 holds it\n",
            "// sub_123456\n",
            "// sub_5000000\n",
            "// sub_ABCDEF\n",
            "// at 1EE_A560\n",
            "// at 0x1EE'A560\n",
        ] {
            assert_eq!(comment_problems(hit).len(), 1, "{hit}");
        }
        for pass in [
            "// one 1000000 times\n",
            "// the 2026 build, 3.14159265\n",
            "// a facade, decade or deface\n",
            "// hash 3fa85f6457174562b3fc2c963f66afa6\n",
            "// 1EEA5 is five digits, 123456 six\n",
            "// 494256128 is SizeOfImage\n",
            "// FF00FF00FF00FF00FF\n",
            "// id_1EEA560 and 1EEA560x\n",
            "// my_sub_1EEA560 or sub_12\n",
            "// a_bead_cafe_face\n",
        ] {
            assert!(comment_problems(pass).is_empty(), "{pass}");
        }
    }

    #[test]
    fn a_doc_reference_in_a_comment_fails() {
        for c in [
            "// DEV-12",
            "// spec \u{a7}3",
            "// see docs/BUILD",
            "// see README.md.",
            "/// Hooks.cpp:565",
            "// Hooks.cpp",
            "// dllmain.h:12",
            "// see ../patch/Hooks",
            "// the SessionClient layout (structs.h)",
            "// as LeaveJustInCase did",
            "// C++: Sys_Checksum",
            "// the C++ read it directly",
            "// The C++ used SEH here",
            "// kept as T7Patch had it",
            "// (T7Patch)",
            "// upstream writes it once",
            "// as Upstream did",
            "// FIT-CORE-04: the window check",
            "// see CLI-04",
            "// WEB-2 found it",
            "// (FIT-04)",
        ] {
            assert_eq!(comment_problems(c).len(), 1, "{c}");
        }
        assert!(comment_problems("// include windows.h first\n").is_empty());
        assert!(comment_problems("// the mdbook theme\n").is_empty());
        for c in [
            "// the VC++ runtime is linked statically",
            "// VC++: the redistributable",
            "// C++ name mangling",
            "// t7patch.conf is the old name",
            "// T7Patches",
            "// upstreaming is out of scope",
            "// NET-042, STEAM-031, EXC-015 and CFG-011 stay named",
            "// CLIENT-4 and FITS-2 are not labels",
            "// FIT-CORE alone",
        ] {
            assert!(comment_problems(c).is_empty(), "{c}");
        }
    }

    #[test]
    fn manifest_prose_may_name_the_replaced_patch() {
        assert!(manifest_prose_problems("kept as in T7Patch; upstream wrote it once").is_empty());
        assert_eq!(
            manifest_prose_problems("the C++ read it (DEV-071) at 0x1D1C594 since February"),
            [
                "a game address",
                "a document or source reference",
                "a note about the old code",
                "a build-history word",
            ]
        );
        assert_eq!(
            manifest_prose_problems("see FIT-CORE-04"),
            ["a research label"]
        );
    }

    #[test]
    fn a_build_history_word_in_a_comment_fails() {
        assert_eq!(comment_problems("// on February builds\n").len(), 1);
        assert_eq!(comment_problems("// September only\n").len(), 1);
    }

    #[test]
    fn strings_and_code_never_trigger_the_comment_rule() {
        for src in [
            "const A: &str = \"0x1D1C594\";\n",
            "const A: u32 = 0x1D1C594;\n",
            "let s = \"// DEV-12 \u{a7}3 docs/x February\";\n",
            "let s = r#\"// DEV-12 \"quoted\" 0x1D1C594\"#;\n",
            "let s = b\"// spec.md\";\n",
            "let c = '/'; let d = '\\''; // fine\n",
            "fn f<'a>(x: &'a str) -> u32 { 0x1D1C594 } // ok\n",
        ] {
            assert!(word_violations("a.rs", src).is_empty(), "{src}");
        }
        for src in [
            "const A = \"// DEV-12\"\n",
            "const A = '// docs/x'\n",
            "const A = `/* 0x1D1C594 */`\n",
            "const A = 0x1D1C594\n",
        ] {
            assert!(word_violations("a.js", src).is_empty(), "{src}");
        }
    }

    #[test]
    fn block_comments_are_read_and_report_their_own_line() {
        let src = "const A = 1\n/* first\n   second DEV-12 */\nconst B = 2\n";
        let hits = word_violations("a.js", src);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].starts_with("a.js:3:"), "{hits:?}");
        let jsx = "<div>{/* spec \u{a7}9 */}</div>\n";
        assert_eq!(word_violations("a.jsx", jsx).len(), 1);
        assert_eq!(word_violations("a.tsx", jsx).len(), 1);
        let ts = "const n: Array<number> = [] // see docs/x\n";
        assert_eq!(word_violations("a.ts", ts).len(), 1);
        let rs = "/* a /* b */ 0x1D1C594 */\nfn f() {}\n";
        assert_eq!(word_violations("a.rs", rs).len(), 1);
    }

    #[test]
    fn hash_comments_are_read_in_every_file_kind_that_has_them() {
        for rel in [
            "Cargo.toml",
            "a.yml",
            "a.yaml",
            "a.sh",
            "build",
            ".githooks/pre-commit",
            "docker/Dockerfile",
        ] {
            for bad in [
                "a\n# see docs/x\n",
                "a\n  #see docs/x\n",
                "a\nk = \"v # w\" # see docs/x\n",
                "a\nk\t# see docs/x\n",
                "a\n# don't use docs/x\n",
                "a\nk = 1 # don't use docs/x\n",
                "a\nk = \"v \\\" # w\" # see `docs/x`\n",
                "a\nk = 'v\\' # don't use docs/x\n",
                "a\nname: Don't stop # see docs/x\n",
            ] {
                let hits = word_violations(rel, bad);
                assert_eq!(hits.len(), 1, "{rel} {bad}");
                assert!(hits[0].starts_with(&format!("{rel}:2:")), "{hits:?}");
            }
            for good in [
                "k = \"a # docs/x\"\n",
                "k = \"a \\\" # docs/x\"\n",
                "k = 'a # docs/x'\n",
                "echo ${x#docs/x} $#docs/x\n",
                "k = \"docs/x\" # a note\n",
            ] {
                assert!(word_violations(rel, good).is_empty(), "{rel} {good}");
            }
        }
    }

    #[test]
    fn css_and_html_comments_are_read() {
        let css = "a { b: url(docs/x); } /* one */\n/* two\n docs/x */\nc {}\n/* docs/y */\n";
        let html =
            "<a href=\"docs/x\"></a><!-- one -->\n<!-- two\n docs/x -->\n<p>\n<!-- docs/y -->\n";
        for (rel, src) in [("a.css", css), ("a.html", html)] {
            let hits = word_violations(rel, src);
            assert_eq!(hits.len(), 2, "{hits:?}");
            assert!(hits[0].starts_with(&format!("{rel}:3:")), "{hits:?}");
            assert!(hits[1].starts_with(&format!("{rel}:5:")), "{hits:?}");
        }
    }

    #[test]
    fn a_line_with_several_problems_is_reported_once() {
        let hits = word_violations("a.rs", "/// DEV-12 at 0x1D1C594 in February\nfn f() {}\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }

    #[test]
    fn the_comment_rule_skips_the_excluded_directories() {
        for p in [
            "installer/ui/dist/assets/index.js",
            "installer/src-tauri/gen/schemas/x.rs",
            "installer/ui/src/gen/bindings.ts",
            "installer/core/assets/x.rs",
            "out/x.js",
            "docs/BUILD.md",
            "protections/net.toml",
        ] {
            assert!(!comment_rule_applicable(p), "{p}");
        }
        for p in [
            "xtask/src/main.rs",
            "installer/ui/src/App.jsx",
            "installer/ui/vite.config.ts",
            "installer/ui/src/App.tsx",
            "installer/ui/src/vite-env.d.ts",
            "a/b.mjs",
            "a/b.mts",
            "a/b.cts",
            "a/b.js",
            "installer/ui/src/app.css",
            "installer/ui/index.html",
            "Cargo.toml",
            ".github/workflows/ci.yml",
            "a/b.yaml",
            "docker/msvc-env.sh",
            "docker/Dockerfile",
            "build",
            ".githooks/pre-commit",
        ] {
            assert!(comment_rule_applicable(p), "{p}");
        }
    }

    #[test]
    fn an_escaped_quote_char_does_not_turn_a_comment_into_a_string() {
        let hits = word_violations("a.rs", "let q = ['\\'','\"']; // see docs/x\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }

    const HASH_HEADER: &str = "# SPDX-License-Identifier: AGPL-3.0-or-later\n# Copyright (C) 2026 The BlackOps3Patch Authors\n";

    fn bare(rel: &str, contents: &str) -> Vec<(usize, &'static str)> {
        bare_problems(rel, contents)
    }

    #[test]
    fn only_the_header_passes_in_hash_css_and_html_files() {
        let css = "/* SPDX-License-Identifier: AGPL-3.0-or-later */\n/* Copyright (C) 2026 The BlackOps3Patch Authors */\n";
        let html = "<!-- SPDX-License-Identifier: AGPL-3.0-or-later -->\n<!-- Copyright (C) 2026 The BlackOps3Patch Authors -->\n";
        let shebang = format!("#!/bin/sh\n{HASH_HEADER}");
        for (rel, header, note, problem) in [
            ("a.yml", HASH_HEADER, "# a note", NOT_ALLOWED),
            ("Cargo.toml", HASH_HEADER, "# a note", NOT_ALLOWED),
            ("docker/Dockerfile", HASH_HEADER, "# a note", NOT_ALLOWED),
            ("protections/net.toml", HASH_HEADER, "# a note", NOT_ALLOWED),
            ("a.sh", shebang.as_str(), "# a note", PLACE),
            ("a.css", css, "/* a note */", NOT_ALLOWED),
            ("a.html", html, "<!-- a note -->", NOT_ALLOWED),
        ] {
            assert!(bare(rel, &format!("{header}\nx\n")).is_empty(), "{rel}");
            let line = header.lines().count() + 2;
            let src = format!("{header}\n{note}\nx\n");
            assert_eq!(bare(rel, &src), [(line, problem)], "{rel}");
            let again = format!("{header}\n\n{header}x\n");
            assert!(!bare(rel, &again).is_empty(), "{rel}");
        }
        assert!(bare("a.css", &format!("{css}a {{ --bg: #f6f6f6; }}\n")).is_empty());
        assert_eq!(bare("a.toml", "a = 1 # one\n"), [(1, NOT_ALLOWED)]);
        assert_eq!(bare("a.css", "a {}\n/* one\n two */\n"), [(2, NOT_ALLOWED)]);
    }

    #[test]
    fn a_tool_directive_or_a_version_pin_passes() {
        let hash = "0123456789abcdef0123456789abcdef01234567";
        for ok in [
            "# shellcheck disable=SC2086",
            "# shellcheck source=/dev/null",
            &format!("      - uses: a/b@{hash} # v4.1.0"),
            &format!("        uses: a/b/c@{hash} # v4"),
        ] {
            assert!(bare("a.yml", &format!("\n{ok}\n")).is_empty(), "{ok}");
        }
        for bad in [
            "# shellcheck disable=SC2086 as it splits",
            "# shellcheck is run here",
            "- uses: a/b@v4 # v4.1.0",
            &format!("- uses: a/b@{hash} # the newest"),
            &format!("- uses: a/b@{hash} # v4 is the newest"),
            &format!("- run: a/b@{hash} # v4"),
        ] {
            let found = bare("a.yml", &format!("\n{bad}\n"));
            assert_eq!(found, [(2, NOT_ALLOWED)], "{bad}");
        }
    }

    #[test]
    fn a_shell_note_sits_directly_above_a_function() {
        for ok in [
            "\n# Prints x.\nname() {\n",
            "\n# Prints x.\n# Returns 1 without x.\nname() { x; }\n",
            "\n# Prints x.\n# shellcheck disable=SC2086\nname() {\n",
        ] {
            assert!(bare("build", ok).is_empty(), "{ok}");
        }
        for (bad, problem) in [
            ("\n# Prints x.\necho x\n", PLACE),
            ("\n# Prints x.\n\nname() {\n", PLACE),
            ("\nx # Prints x.\nname() {\n", PLACE),
            ("\n# Kept because of x.\nname() {\n", "note gives a reason"),
            (
                "\n# a\n# b\n# c\n# d\nname() {\n",
                "note is longer than three lines",
            ),
        ] {
            assert_eq!(bare("build", bad), [(2, problem)], "{bad}");
        }
        assert_eq!(bare("a.yml", "\n# Prints x.\nname() {\n").len(), 1);
    }

    #[test]
    fn each_problem_is_one_line_that_ends_with_the_rule() {
        let hits = comment_violations("a.rs", "// Kept because of docs/x.\nconst A: u8 = 1;\n");
        let problems = [
            "comment contains a document or source reference",
            "note is not directly above a method",
            "note gives a reason",
        ];
        assert_eq!(hits.len(), problems.len(), "{hits:?}");
        for (hit, problem) in hits.iter().zip(problems) {
            assert_eq!(
                *hit,
                format!(
                    "a.rs:1: {problem}; a note says what a method does, returns or expects, never \
                     why (AGENTS.md, Comments)"
                )
            );
        }
        let css = comment_violations("a.css", "a {}\n/* one */\n");
        assert_eq!(css.len(), 1, "{css:?}");
        assert!(css[0].starts_with("a.css:2: comment is not the licence header"));
    }
}
