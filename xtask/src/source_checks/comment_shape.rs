// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::comments::header_text;
use super::{is_ident, is_ident_byte, lex};

const NOTE_LINES_MAX: usize = 3;

pub(super) const PLACE: &str = "note is not directly above a method";
const LONG: &str = "note is longer than three lines";
const REASON: &str = "note gives a reason";

struct Note {
    line: usize,
    text: Vec<String>,
    trailing: bool,
}

/// The comments of a Rust or JavaScript file. Whole-line `//` comments on adjacent lines are one
/// note; a SAFETY note, a label and a directive each stand alone. The licence header is left out.
fn notes(lexed: &lex::Lexed) -> Vec<Note> {
    let code: Vec<&str> = lexed.code.lines().collect();
    let has_code = |l: usize| {
        l.checked_sub(1)
            .and_then(|k| code.get(k))
            .is_some_and(|c| !c.trim().is_empty())
    };
    let mut out: Vec<Note> = Vec::new();
    let mut in_block = false;
    for (line, text) in &lexed.comments {
        if header_text(*line, inner(text)) {
            continue;
        }
        let starts = !in_block && (text.starts_with("//") || text.starts_with("/*"));
        let line_comment = starts && text.starts_with("//");
        let trailing = has_code(*line);
        let joins = match out.last() {
            Some(_) if !starts => true,
            Some(n) => {
                line_comment
                    && !trailing
                    && !n.trailing
                    && n.line.saturating_add(n.text.len()) == *line
                    && n.text
                        .first()
                        .is_some_and(|f| f.starts_with("//") && doc(f) == doc(text))
                    && !alone(text)
                    && !n
                        .text
                        .last()
                        .is_some_and(|t| alone(t) && !safety(t) && !label(t))
            }
            None => false,
        };
        in_block = !line_comment && !text.ends_with("*/");
        match out.last_mut() {
            Some(n) if joins => n.text.push(text.clone()),
            _ => out.push(Note {
                line: *line,
                text: vec![text.clone()],
                trailing,
            }),
        }
    }
    out
}

fn doc(t: &str) -> bool {
    t.starts_with("///") || t.starts_with("//!")
}

fn inner(t: &str) -> &str {
    t.trim_start_matches(['/', '*', '!'])
        .trim()
        .trim_end_matches("*/")
        .trim()
}

fn safety(t: &str) -> bool {
    inner(t).starts_with("SAFETY:")
}

/// The ids and the text of a protection label: `// NET-034: text` or `// EXC-001 to EXC-018: text`.
pub fn label_parts(t: &str) -> Option<(Vec<&str>, &str)> {
    if doc(t) || !t.starts_with("//") {
        return None;
    }
    let (ids, text) = inner(t).split_once(':')?;
    let ids: Vec<&str> = ids.split(" to ").collect();
    let id = |i: &&str| {
        i.split_once('-').is_some_and(|(area, n)| {
            area.len() >= 2
                && area.bytes().all(|c| c.is_ascii_uppercase())
                && n.len() >= 3
                && n.bytes().all(|c| c.is_ascii_digit())
        })
    };
    (ids.len() <= 2 && ids.iter().all(id)).then(|| (ids, text.trim()))
}

fn label(t: &str) -> bool {
    label_parts(t).is_some()
}

fn directive(t: &str) -> bool {
    let i = inner(t);
    i.starts_with("@ts-") || i.starts_with("<reference")
}

fn alone(t: &str) -> bool {
    safety(t) || label(t) || directive(t)
}

/// The code after line `line`, without the attributes in front of the item.
fn next_item(code: &str, line: usize) -> String {
    let rest: String = code.lines().skip(line).collect::<Vec<_>>().join("\n");
    let mut t = rest.trim_start();
    while let Some(a) = t.strip_prefix("#[") {
        let mut depth = 1usize;
        let end = a.find(|c| {
            match c {
                '[' => depth += 1,
                ']' => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        t = end.and_then(|e| a.get(e + 1..)).unwrap_or("").trim_start();
    }
    t.to_owned()
}

fn word(t: &str) -> (&str, &str) {
    let end = t.find(|c| !is_ident(c) && c != '$').unwrap_or(t.len());
    let (w, rest) = t.split_at(end);
    (w, rest.trim_start())
}

fn rust_method(item: &str) -> bool {
    let mut t = item;
    loop {
        let (w, rest) = word(t);
        t = match w {
            "fn" => return true,
            "macro_rules" => return rest.starts_with('!'),
            "pub" if rest.starts_with('(') => {
                rest.split_once(')').map_or("", |(_, r)| r).trim_start()
            }
            "pub" | "default" | "const" | "async" | "unsafe" | "safe" | "extern" => rest,
            _ => return false,
        };
    }
}

fn js_method(item: &str) -> bool {
    let mut t = item;
    loop {
        let (w, rest) = word(t);
        t = match w {
            "function" => return true,
            "export" | "default" | "async" | "readonly" | "declare" => rest,
            "const" | "let" => {
                let Some((_, v)) = rest.split_once('=') else {
                    return false;
                };
                let v = v.trim_start();
                let (callee, args) = word(v);
                return js_function(v)
                    || !callee.is_empty() && args.strip_prefix('(').is_some_and(js_function);
            }
            "type" | "interface" | "enum" | "class" | "return" | "if" | "for" | "while"
            | "switch" | "" => return false,
            _ => {
                let r = rest.strip_prefix('?').unwrap_or(rest);
                let r = r.strip_prefix(':').unwrap_or(r).trim_start();
                return has_params(r);
            }
        };
    }
}

/// Whether the value `t` is a function.
fn js_function(t: &str) -> bool {
    let t = t.trim_start();
    let (w, rest) = word(t);
    let generics = t.starts_with('<').then(|| after_group(t, '<', '>'));
    matches!(w, "async" | "function")
        || !w.is_empty() && rest.starts_with("=>")
        || has_params(generics.flatten().unwrap_or(t))
}

/// Whether `t` opens with a parameter list: one with an arrow, a body or a return type after it.
fn has_params(t: &str) -> bool {
    t.starts_with('(')
        && after_group(t, '(', ')')
            .is_some_and(|r| r.starts_with("=>") || r.starts_with(['{', ':']))
}

/// What comes after the group that opens `t`. The `>` of an arrow closes nothing.
fn after_group(t: &str, open: char, close: char) -> Option<&str> {
    let mut depth = 0usize;
    let mut last = ' ';
    let end = t.find(|c| {
        if c == open {
            depth += 1;
        } else if c == close && last != '=' {
            depth = depth.saturating_sub(1);
        }
        last = c;
        depth == 0
    })?;
    t.get(end + 1..).map(str::trim_start)
}

fn prose_lines(note: &[String]) -> usize {
    note.iter()
        .take_while(|l| !l.contains("# Safety"))
        .filter(|l| !inner(l).is_empty())
        .count()
}

const POINTS_ELSEWHERE: [&str; 6] = [
    "as above", "as below", "as for ", "as in ", "as `", "same as ",
];

const NAMES_NOTHING: [&str; 8] = [
    "forwarded",
    "forwarded from the caller",
    "forwarded from this function's contract",
    "from this function's contract",
    "the caller's guarantee",
    "the caller's contract",
    "the caller meets both contracts",
    "the caller meets the contract",
];

fn empty_safety(t: &str) -> bool {
    let s = inner(t)
        .strip_prefix("SAFETY:")
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let s = s.trim_end_matches('.');
    POINTS_ELSEWHERE.iter().any(|p| s.starts_with(p)) || NAMES_NOTHING.contains(&s) || s.is_empty()
}

fn reason(note: &[String]) -> bool {
    let text = note
        .iter()
        .map(|l| inner(l))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    let b = text.as_bytes();
    ["because", "rather than"].iter().any(|w| {
        text.match_indices(w).any(|(i, _)| {
            !i.checked_sub(1)
                .and_then(|k| b.get(k))
                .copied()
                .is_some_and(is_ident_byte)
                && !b.get(i + w.len()).copied().is_some_and(is_ident_byte)
        })
    })
}

/// The problems of a note above a method, other than its place.
pub(super) fn text_problems(note: &[String]) -> Vec<&'static str> {
    let long = (prose_lines(note) > NOTE_LINES_MAX).then_some(LONG);
    let reason = reason(note).then_some(REASON);
    long.into_iter().chain(reason).collect()
}

/// The line and the problem of each note in a Rust or JavaScript file that breaks the rules.
pub fn shape_problems(rel: &str, contents: &str) -> Vec<(usize, &'static str)> {
    let rust = rel.ends_with(".rs");
    let lexed = lex::lex(contents, !rust);
    let mut out = Vec::new();
    for n in notes(&lexed) {
        let first = n.text.first().map_or("", String::as_str);
        if directive(first) || rust && label(first) && n.text.len() == 1 {
            continue;
        }
        if rust && safety(first) {
            if n.text.len() > 1 {
                out.push((n.line, "SAFETY note is longer than one line"));
            }
            if empty_safety(first) {
                out.push((n.line, "SAFETY note names no condition"));
            }
            continue;
        }
        let item = next_item(
            &lexed.code,
            n.line.saturating_add(n.text.len()).saturating_sub(1),
        );
        let method = if rust {
            rust_method(&item)
        } else {
            js_method(&item)
        };
        if n.trailing || first.starts_with("//!") || !method {
            out.push((n.line, PLACE));
        }
        out.extend(text_problems(&n.text).into_iter().map(|m| (n.line, m)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(rel: &str, src: &str) -> Vec<&'static str> {
        shape_problems(rel, src)
            .into_iter()
            .map(|(_, m)| m)
            .collect()
    }
    const EMPTY: &str = "SAFETY note names no condition";
    const WRAPPED: &str = "SAFETY note is longer than one line";

    #[test]
    fn a_note_sits_directly_above_a_method() {
        for ok in [
            "/// Returns x.\nfn f() {}\n",
            "/// Returns x.\n#[inline]\n#[cfg(any(a, b))]\npub(crate) const unsafe extern \"C\" fn f() {}\n",
            "/// Returns x.\nmacro_rules! m { () => {} }\n",
            "fn g() {\n    /// Returns x.\n    fn f() {}\n}\n",
            "trait T {\n    /// Returns x.\n    fn f();\n}\n",
            "// Returns x.\nasync fn f() {}\n",
        ] {
            assert!(found("a.rs", ok).is_empty(), "{ok}");
        }
        for bad in [
            "//! About this file.\nfn f() {}\n",
            "/// A row.\nstruct R;\n",
            "struct R {\n    /// The size.\n    size: u8,\n}\n",
            "struct R {\n    /// Runs later.\n    run: fn(u8),\n}\n",
            "enum E {\n    /// Gone.\n    A,\n}\n",
            "/// The cap.\nconst CAP: u8 = 1;\n",
            "/// The hook.\nstatic H: fn() = f;\n",
            "fn f() {\n    // First the lock.\n    lock();\n}\n",
            "fn f() {\n    lock(); // once\n}\n",
            "fn f() { /* nothing */ }\n",
            "fn f() {}\n// The end.\n",
        ] {
            assert_eq!(found("a.rs", bad), [PLACE], "{bad}");
        }
    }

    #[test]
    fn a_script_note_sits_directly_above_a_function() {
        for ok in [
            "/** Returns x. */\nexport function f() {}\n",
            "/** Returns x. */\nexport default async function f() {}\n",
            "// Returns x.\nconst f = (a: A = {}) =>\n  a;\n",
            "// Returns x.\nexport const f = async () => {};\n",
            "// Returns x.\nexport const allowed = ({\n  a,\n}: P) => a;\n",
            "// Returns x.\nconst f = useCallback(() => {}, []);\n",
            "// Returns x.\nconst f = useCallback(async (a) => a, []);\n",
            "// Returns x.\nconst f = (b: { g: (...c: D[]) => void }, { a = false } = {}) => a;\n",
            "// Returns x.\nconst f = (a: A): B => a;\n",
            "// Returns x.\nconst f = a => a;\n",
            "// Returns x.\nconst f = <T,>(x: T) => x;\n",
            "// Returns x.\nconst f = <T extends () => void>(x: T) => x;\n",
            "interface I {\n  /** Returns x. */\n  f(a: A): B;\n}\n",
            "interface I {\n  /** Returns x. */\n  f: (a: A) => B;\n}\n",
            "interface I {\n  /** Returns x. */\n  f?(a: A): B;\n}\n",
        ] {
            assert!(found("a.tsx", ok).is_empty(), "{ok}");
        }
        for bad in [
            "/** A row. */\nexport type R = { a: A };\n",
            "/** A row. */\ninterface R {}\n",
            "interface R {\n  /** The size. */\n  size: number;\n}\n",
            "// The cap.\nexport const CAP = 3;\n",
            "// The cap.\nexport const CAP = Number('3');\n",
            "// The size.\nconst n = (a + b) * 2;\n",
            "// The size.\nconst o = {\n  n,\n};\n",
            "const o = {\n  // The size.\n  n: (a + b) * 2,\n};\n",
            "// First the lock.\nconst held = lock();\n",
            "// The box.\nconst x = <div />;\n",
            "// The box.\nconst x = <p>(a)</p>;\n",
            "function f() {\n  // SAFETY: taken first.\n  lock();\n}\n",
            "function f() {\n  // First the lock.\n  lock();\n}\n",
            "const a = 1; // once\n",
            "const x = <div>{/* the list */}</div>;\n",
        ] {
            assert_eq!(found("a.tsx", bad), [PLACE], "{bad}");
        }
    }

    #[test]
    fn a_note_has_at_most_three_lines_before_its_safety_section() {
        let note = |n: usize| "/// a\n".repeat(n) + "fn f() {}\n";
        assert!(found("a.rs", &note(3)).is_empty());
        assert_eq!(found("a.rs", &note(4)), [LONG]);
        let safety = "/// a\n/// b\n/// c\n///\n/// # Safety\n/// d\n/// e\nunsafe fn f() {}\n";
        assert!(found("a.rs", safety).is_empty());
        let block = "/**\n * a\n * b\n * c\n * d\n */\nfunction f() {}\n";
        assert_eq!(found("a.ts", block), [LONG]);
        assert!(found("a.ts", &block.replace(" * d\n", "")).is_empty());
    }

    #[test]
    fn a_note_that_gives_a_reason_fails() {
        for bad in ["Kept because it is slow.", "`None` rather than a guess."] {
            assert_eq!(
                found("a.rs", &format!("/// {bad}\nfn f() {{}}\n")),
                [REASON],
                "{bad}"
            );
        }
        assert!(found("a.rs", "/// Returns `becauses`.\nfn f() {}\n").is_empty());
        assert!(
            found(
                "a.rs",
                "fn f() {\n    // SAFETY: fine because `p` is live.\n    g();\n}\n"
            )
            .is_empty()
        );
    }

    fn unsafe_block(condition: &str) -> String {
        format!("fn f() {{\n    // SAFETY: {condition}\n    unsafe {{ g() }}\n}}\n")
    }

    #[test]
    fn a_safety_note_names_its_condition_on_one_line() {
        for bad in [
            "as above.",
            "as above; one field the original sets.",
            "As for `load`.",
            "as in `protect_rw`.",
            "as `unprotect`; the result is ignored.",
            "forwarded.",
            "forwarded from this function's contract.",
            "the caller's guarantee.",
            "the caller meets both contracts.",
            "",
        ] {
            assert_eq!(found("a.rs", &unsafe_block(bad)), [EMPTY], "{bad}");
        }
        for ok in [
            "`p` is non-null and live.",
            "forwarded; VirtualProtect validates the range and fails instead of faulting.",
            "non-null and valid for `n` bytes by the caller's contract.",
            "the game's own arguments.",
            "as many bytes as `buf` holds.",
        ] {
            assert!(found("a.rs", &unsafe_block(ok)).is_empty(), "{ok}");
        }
        let two =
            "fn f() {\n    // SAFETY: `p` is live\n    // and aligned.\n    unsafe { g() }\n}\n";
        assert_eq!(found("a.rs", two), [WRAPPED]);
        let label = "// SAFETY: `p` is live.\n// NET-034: Too many members.\nfn f() {}\n";
        assert!(found("a.rs", label).is_empty());
    }

    #[test]
    fn headers_labels_and_directives_are_not_notes() {
        let header = "// SPDX-License-Identifier: AGPL-3.0-or-later\n// Copyright (C) 2026 The BlackOps3Patch Authors\n";
        for (rel, src) in [
            ("a.rs", "\nuse a::b;\n"),
            (
                "a.rs",
                "\nconst A: u8 = 1;\nfn f() {\n    // NET-034: Too many members.\n    g();\n}\n",
            ),
            (
                "a.ts",
                "\n/// <reference types=\"vite/client\" />\nimport a from 'a';\n",
            ),
            ("a.ts", "\n// @ts-expect-error\nf(1);\n"),
        ] {
            assert!(found(rel, &format!("{header}{src}")).is_empty(), "{src}");
        }
        assert!(found("a.rs", "const A: &str = \"// not a note\";\n").is_empty());
        for rel in ["a.rs", "a.ts"] {
            let note = format!("{header}// About this file.\nuse a::b;\n");
            assert_eq!(shape_problems(rel, &note), [(3, PLACE)], "{rel}");
            let again = format!("{header}\n{header}use a::b;\n");
            assert_eq!(shape_problems(rel, &again), [(4, PLACE)], "{rel}");
            let other = format!("{header}\n// Copyright (C) 2026 Someone\nuse a::b;\n");
            assert_eq!(shape_problems(rel, &other), [(4, PLACE)], "{rel}");
        }
    }

    #[test]
    fn only_a_rust_label_with_its_own_text_is_a_label() {
        let parts = label_parts("// EXC-001 to EXC-018: Known crash sites.");
        assert_eq!(
            parts,
            Some((vec!["EXC-001", "EXC-018"], "Known crash sites."))
        );
        for other in [
            "// SHA-512 of the file",
            "/// SHA-256: the hash",
            "// NET-34: short",
            "// NET-034 no colon",
            "// net-034: lower case",
            "// SAFETY: `p` is live.",
        ] {
            assert_eq!(label_parts(other), None, "{other}");
        }
        let src = |c: &str| format!("fn f() {{\n    {c}\n    g();\n}}\n");
        assert!(found("a.rs", &src("// NET-034: Too many members.")).is_empty());
        assert_eq!(found("a.rs", &src("// NET-034 Too many members.")), [PLACE]);
        let wrapped = src("// NET-034: Too many\n    // members.");
        assert_eq!(found("a.rs", &wrapped), [PLACE]);
        let js = "function f() {\n  // NET-034: Too many members.\n  g();\n}\n";
        assert_eq!(found("a.ts", js), [PLACE]);
    }
}
