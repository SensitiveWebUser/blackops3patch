// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::is_ident;

pub struct Lexed {
    pub code: String,
    pub comments: Vec<(usize, String)>,
}

/// The code of `contents` with comments and literals blanked, and its comments. `js` reads it as
/// JavaScript or TypeScript, not Rust.
pub fn lex(contents: &str, js: bool) -> Lexed {
    scan(contents, js, false)
}

fn scan(contents: &str, js: bool, keep_literals: bool) -> Lexed {
    let c: Vec<char> = contents.chars().collect();
    let at = |i: usize| c.get(i).copied();
    let text = |a: usize, b: usize| -> String {
        c.get(a..b.min(c.len()))
            .map(|s| s.iter().collect())
            .unwrap_or_default()
    };
    let mut code = String::with_capacity(contents.len());
    let mut comments = Vec::new();
    let mut line = 1usize;
    let mut i = 0usize;
    let mut token_end = 0usize;
    let copy = |code: &mut String, line: &mut usize, a: usize, b: usize, keep: bool| {
        for &x in c.get(a..b.min(c.len())).unwrap_or(&[]) {
            if x == '\n' {
                *line += 1;
            }
            code.push(if keep || x == '\n' { x } else { ' ' });
        }
    };
    while let Some(ch) = at(i) {
        let next = at(i + 1);
        let prev_is_ident = i > 0 && at(i - 1).is_some_and(is_ident);
        let end = if ch == '/' && next == Some('/') {
            let mut j = i;
            while at(j).is_some_and(|x| x != '\n') {
                j += 1;
            }
            comments.push((line, text(i, j)));
            j
        } else if ch == '/' && next == Some('*') {
            let (mut j, mut depth) = (i + 2, 1usize);
            while depth > 0 && j < c.len() {
                if !js && at(j) == Some('/') && at(j + 1) == Some('*') {
                    depth += 1;
                    j += 2;
                } else if at(j) == Some('*') && at(j + 1) == Some('/') {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            let j = j.min(c.len());
            for (k, seg) in text(i, j).split('\n').enumerate() {
                comments.push((line + k, seg.to_owned()));
            }
            j
        } else if ch == '"' || (js && (ch == '\'' || ch == '`')) {
            let multiline = ch == '`' || !js;
            let mut j = i + 1;
            while let Some(x) = at(j) {
                if x == '\\' {
                    j += 2;
                } else if x == ch || (!multiline && x == '\n') {
                    break;
                } else {
                    j += 1;
                }
            }
            (j + 1).min(c.len())
        } else if let Some(end) = (!js && !prev_is_ident && matches!(ch, 'r' | 'b' | 'c'))
            .then(|| raw_string_end(&c, i))
            .flatten()
        {
            end
        } else if let Some(end) = (!js && ch == '\'')
            .then(|| char_literal_end(&c, i))
            .flatten()
        {
            end.min(c.len())
        } else if let Some(end) = (js && ch == '/' && regex_may_follow(&c, token_end))
            .then(|| regex_end(&c, i))
            .flatten()
        {
            end
        } else {
            if ch == '\n' {
                line += 1;
            }
            code.push(ch);
            i += 1;
            if !ch.is_whitespace() {
                token_end = i;
            }
            continue;
        };
        let comment = ch == '/' && matches!(next, Some('/' | '*'));
        if !comment {
            token_end = end;
        }
        copy(&mut code, &mut line, i, end, keep_literals && !comment);
        i = end;
    }
    Lexed { code, comments }
}

pub fn rust_code(contents: &str) -> String {
    lex(contents, false).code
}

/// Rust source with its comments blanked to spaces, and its strings and newlines kept.
pub fn without_comments(contents: &str) -> String {
    scan(contents, false, true).code
}

fn char_literal_end(c: &[char], start: usize) -> Option<usize> {
    let at = |i: usize| c.get(i).copied();
    if at(start + 1) == Some('\\') {
        let mut j = start + 3;
        while at(j).is_some_and(|x| x != '\'' && x != '\n') {
            j += 1;
        }
        (at(j) == Some('\'')).then_some(j + 1)
    } else if at(start + 1).is_some_and(|x| x != '\n') && at(start + 2) == Some('\'') {
        Some(start + 3)
    } else {
        None
    }
}

/// Whether a JS `/` after the token ending at `end` opens a regex. Never after `)` or `}`.
fn regex_may_follow(c: &[char], end: usize) -> bool {
    let before = c.get(..end).unwrap_or(&[]);
    match before {
        [.., '+', '+'] => false,
        [value @ .., '!']
            if value
                .last()
                .is_some_and(|&x| is_ident(x) || "$)]".contains(x)) =>
        {
            ends_with_keyword(value)
        }
        [] | [.., '=', '>'] => true,
        [.., last] if "(,=:[!&|?{;+".contains(*last) => true,
        _ => ends_with_keyword(before),
    }
}

fn ends_with_keyword(c: &[char]) -> bool {
    let at = c
        .iter()
        .rposition(|&x| !is_ident(x))
        .map_or(0, |p| p.saturating_add(1));
    let (before, word) = c.split_at(at);
    let word: String = word.iter().collect();
    !matches!(before, [.., '.' | '#' | '$'])
        && matches!(
            word.as_str(),
            "return"
                | "typeof"
                | "case"
                | "in"
                | "of"
                | "delete"
                | "void"
                | "else"
                | "await"
                | "yield"
                | "throw"
        )
}

fn regex_end(c: &[char], start: usize) -> Option<usize> {
    let mut class = false;
    let mut j = start + 1;
    loop {
        match c.get(j)? {
            '\n' => return None,
            '\\' if c.get(j + 1) != Some(&'\n') => j += 1,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => return Some(j + 1),
            _ => {}
        }
        j += 1;
    }
}

fn raw_string_end(c: &[char], start: usize) -> Option<usize> {
    let at = |i: usize| c.get(i).copied();
    let mut j = start;
    if matches!(at(j), Some('b' | 'c')) {
        j += 1;
    }
    if at(j) != Some('r') {
        return None;
    }
    j += 1;
    let mut hashes = 0usize;
    while at(j) == Some('#') {
        hashes += 1;
        j += 1;
    }
    if at(j) != Some('"') {
        return None;
    }
    j += 1;
    loop {
        match at(j) {
            None => return Some(c.len()),
            Some('"') if (1..=hashes).all(|k| at(j + k) == Some('#')) => {
                return Some(j + 1 + hashes);
            }
            Some(_) => j += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_keeps_lines_and_blanks_literals_and_comments() {
        let src = "let a = \"x // y\"; // c\nlet b = 'z'; /* d\ne */ f('\\'');\n";
        let l = lex(src, false);
        assert_eq!(l.code.lines().count(), src.lines().count());
        assert_eq!(
            l.code,
            "let a =         ;     \nlet b =    ;     \n     f(    );\n"
        );
        assert_eq!(
            l.comments,
            [
                (1, "// c".to_owned()),
                (2, "/* d".to_owned()),
                (3, "e */".to_owned())
            ]
        );
    }

    #[test]
    fn without_comments_keeps_strings_and_lines() {
        assert_eq!(
            without_comments(
                "a(\"x // y /* z\"); // c\nb('\"'); /* d /* e */\nf */ g(r#\"//\"#);\n"
            ),
            "a(\"x // y /* z\");     \nb('\"');             \n     g(r#\"//\"#);\n"
        );
    }

    #[test]
    fn escaped_quote_char_literals_close_on_their_own_quote() {
        for lit in ["'\\''", "'\\\\'", "'\\n'", "'\\x41'", "'\\u{41}'"] {
            let src = format!("[{lit},'\"'] // after\nlet s = \"//\";\n");
            let l = lex(&src, false);
            assert_eq!(l.comments, [(1, "// after".to_owned())], "{lit}");
            assert!(!l.code.contains('"') && !l.code.contains("//"), "{lit}");
        }
    }

    #[test]
    fn lifetimes_labels_and_raw_strings() {
        let src = "fn f<'a>(x: &'a str) { 'outer: loop {} let r = r#\"a \" // b\"#; }\n";
        let l = lex(src, false);
        assert!(l.comments.is_empty());
        assert!(
            l.code.contains("<'a>") && l.code.contains("'outer:"),
            "{}",
            l.code
        );
        assert!(!l.code.contains("//"));
        let br = lex("let b = br\"{\";", false);
        assert!(!br.code.contains('{'));
    }

    #[test]
    fn js_quotes_are_strings_and_block_comments_do_not_nest() {
        let l = lex("a('// x'); b(`/* y */`); /* c /* d */ e\n", true);
        assert_eq!(l.comments, [(1, "/* c /* d */".to_owned())]);
        assert!(l.code.contains(" e\n"));
    }

    #[test]
    fn js_regex_literals_are_not_string_quotes_or_division() {
        for code in [
            "f(/['\"`]/g)",
            "const r = /`/",
            "xs.map((s) => /[/`]/.test(s))",
            "return /\\/`/",
            "a / b",
            "i++ / 2",
            "'x' / b",
            "x) / 2 + y[0] / 2",
            "<br /> {a} / {b}",
            "a = b /* c */ / d",
            "[/`/, /\"/]",
            "xs[0]! / 2",
            "a! / b",
            "f()! / 2",
            "o.of / 2",
            "o?.in / 2",
            "$in / 2",
            "if (!/`/.test(s)) {}",
            "if (s) !/`/.test(s)",
            "return !/`/.test(s)",
            "return!/`/.test(s)",
            "a != /`/",
            "yield /`/",
            "throw /`/",
        ] {
            let l = lex(&format!("{code} // after\n/* next */ e\n"), true);
            let found: Vec<&str> = l.comments.iter().map(|(_, c)| c.as_str()).collect();
            assert!(
                found.ends_with(&["// after", "/* next */"]),
                "{code}: {found:?}"
            );
            assert!(l.code.ends_with(" e\n"), "{code}: {:?}", l.code);
        }
    }
}
