// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{is_ident_byte, lex, whole_ident_at};

const SPDX_TEXT: &str = "SPDX-License-Identifier: AGPL-3.0-or-later";
const COPYRIGHT_TEXT: &str = "Copyright (C) 2026 The BlackOps3Patch Authors";

const HEADER_EXCLUDED_DIRS: [&str; 6] = ["target", "node_modules", "out", "dist", "gen", "assets"];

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
        None if rel == "build" => Some(("# ", "", true)),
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

pub fn comment_rule_applicable(rel: &str) -> bool {
    if rel.split('/').any(|c| HEADER_EXCLUDED_DIRS.contains(&c)) {
        return false;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    matches!(
        name.rsplit_once('.').map(|(_, e)| e),
        Some("rs" | "js" | "jsx" | "mjs" | "ts" | "tsx" | "mts" | "cts")
    )
}

const GAME_IMAGE_SIZE: u64 = contracts::game_build::FINGERPRINTS[0].size_of_image[0] as u64;

fn in_game_image(v: u64) -> bool {
    let base = contracts::game_build::IMAGE_BASE;
    v < GAME_IMAGE_SIZE || (base..base.saturating_add(GAME_IMAGE_SIZE)).contains(&v)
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
        let starts = b.get(i).is_some_and(u8::is_ascii_hexdigit)
            && (!before.is_some_and(|x| is_ident_byte(x) || x == b'.')
                || after_re_label(comment, i));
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
        let hex = run.len() >= 6 && has_digit && (has_letter || suffix_h);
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
    let ident_byte = is_ident_byte;
    let mut out = Vec::new();

    let address = (0..b.len()).any(|i| {
        byte(i) == Some(b'0')
            && matches!(byte(i + 1), Some(b'x' | b'X'))
            && !(i > 0 && byte(i - 1).is_some_and(ident_byte))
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
                && byte(i - 1).is_some_and(|x| ident_byte(x) || x == b'-')
                && !after(i, 3).is_some_and(ident_byte)
        })
        || comment.match_indices(".cpp").any(|(i, _)| {
            i > 0 && byte(i - 1).is_some_and(ident_byte) && !after(i, 4).is_some_and(ident_byte)
        })
        || OLD_TREE_MARKERS.iter().any(|m| comment.contains(m))
        || [".h", ".hpp"].iter().any(|ext| {
            comment.match_indices(ext).any(|(i, _)| {
                i > 0
                    && byte(i - 1).is_some_and(ident_byte)
                    && after(i, ext.len()) == Some(b':')
                    && after(i, ext.len() + 1).is_some_and(|x| x.is_ascii_digit())
            })
        });
    if doc_ref {
        out.push("a document or source reference");
    }

    let old_code = comment.match_indices("C++").any(|(i, _)| {
        !(i > 0 && byte(i - 1).is_some_and(ident_byte))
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

pub fn comment_violations(rel: &str, contents: &str) -> Vec<String> {
    let js = !rel.ends_with(".rs");
    lex::lex(contents, js)
        .comments
        .into_iter()
        .filter_map(|(line, text)| {
            let found = comment_problems(&text);
            (!found.is_empty()).then(|| {
                format!(
                    "{rel}:{line}: comment contains {}; say the reason in plain words, game \
                     addresses and document references do not belong in comments",
                    found.join(", ")
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RS_HEADER: &str = "// SPDX-License-Identifier: AGPL-3.0-or-later\n// Copyright (C) 2026 The BlackOps3Patch Authors\n";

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
            "target/debug/build/x/out.rs",
            "installer/ui/node_modules/dep/index.js",
            "out/blackops3patch.dll",
            "dist/app.js",
            "installer/ui/dist/assets/index.js",
            "installer/src-tauri/gen/schemas/x.rs",
            "installer/ui/src/gen/bindings.ts",
            "installer/ui/node_modules/@types/react/index.d.ts",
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

    fn comment_hits(rel: &str, src: &str) -> Vec<String> {
        comment_violations(rel, src)
    }

    #[test]
    fn a_game_address_in_a_comment_fails() {
        let hits = comment_hits("a.rs", "fn f() {}\n// the table is at 0x1D1C594\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits.iter().all(|h| h.starts_with("a.rs:2:")), "{hits:?}");
        assert_eq!(
            comment_hits("a.rs", "/// at 0x1d1c594.\nfn f() {}\n").len(),
            1
        );
        assert_eq!(comment_hits("a.rs", "//! 0X1_D1C_594\n").len(), 1);
        assert!(comment_hits("a.rs", "// mask 0x1D1C\n").is_empty());
    }

    #[test]
    fn only_hex_numbers_inside_the_game_image_count_as_addresses() {
        assert!(comment_hits("a.rs", "// hash 0x272868BE\n").is_empty());
        assert!(comment_hits("a.rs", "// status 0xC000001D\n").is_empty());
        assert_eq!(comment_hits("a.rs", "// at 0x1D1C594\n").len(), 1);
        assert_eq!(comment_hits("a.rs", "// at 0x2F44198\n").len(), 1);
        assert_eq!(comment_hits("a.rs", "// at 0x1D75BBFF\n").len(), 1);
        assert!(comment_hits("a.rs", "// at 0x1D75BC00\n").is_empty());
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
            "// at 1EE_A560\n",
            "// at 0x1EE'A560\n",
        ] {
            assert_eq!(comment_hits("a.rs", hit).len(), 1, "{hit}");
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
            assert!(comment_hits("a.rs", pass).is_empty(), "{pass}");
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
            assert_eq!(comment_hits("a.rs", c).len(), 1, "{c}");
        }
        assert!(comment_hits("a.rs", "// include windows.h first\n").is_empty());
        assert!(comment_hits("a.rs", "// the mdbook theme\n").is_empty());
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
            assert!(comment_hits("a.rs", c).is_empty(), "{c}");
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
        assert_eq!(comment_hits("a.rs", "// on February builds\n").len(), 1);
        assert_eq!(comment_hits("a.rs", "// September only\n").len(), 1);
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
            assert!(comment_hits("a.rs", src).is_empty(), "{src}");
        }
        for src in [
            "const A = \"// DEV-12\"\n",
            "const A = '// docs/x'\n",
            "const A = `/* 0x1D1C594 */`\n",
            "const A = 0x1D1C594\n",
        ] {
            assert!(comment_hits("a.js", src).is_empty(), "{src}");
        }
    }

    #[test]
    fn a_protection_id_in_a_comment_passes() {
        assert!(comment_hits("a.rs", "// STEAM-031 and NET-040 stay named\n").is_empty());
    }

    #[test]
    fn block_comments_are_read_and_report_their_own_line() {
        let src = "const A = 1\n/* first\n   second DEV-12 */\nconst B = 2\n";
        let hits = comment_hits("a.js", src);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].starts_with("a.js:3:"), "{hits:?}");
        let jsx = "<div>{/* spec \u{a7}9 */}</div>\n";
        assert_eq!(comment_hits("a.jsx", jsx).len(), 1);
        assert_eq!(comment_hits("a.tsx", jsx).len(), 1);
        let ts = "const n: Array<number> = [] // see docs/x\n";
        assert_eq!(comment_hits("a.ts", ts).len(), 1);
        let rs = "/* a /* b */ 0x1D1C594 */\nfn f() {}\n";
        assert_eq!(comment_hits("a.rs", rs).len(), 1);
    }

    #[test]
    fn a_line_with_several_problems_is_reported_once() {
        let hits = comment_hits("a.rs", "// DEV-12 at 0x1D1C594 in February\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }

    #[test]
    fn the_comment_rule_skips_the_excluded_directories() {
        for p in [
            "target/debug/x.rs",
            "installer/ui/node_modules/d/index.js",
            "installer/ui/dist/assets/index.js",
            "installer/src-tauri/gen/schemas/x.rs",
            "installer/ui/src/gen/bindings.ts",
            "installer/core/assets/x.rs",
            "out/x.js",
            "docs/BUILD.md",
            "installer/ui/src/app.css",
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
        ] {
            assert!(comment_rule_applicable(p), "{p}");
        }
    }

    #[test]
    fn an_escaped_quote_char_does_not_turn_a_comment_into_a_string() {
        let hits = comment_hits("a.rs", "let q = ['\\'','\"']; // see docs/x\n");
        assert_eq!(hits.len(), 1, "{hits:?}");
    }
}
