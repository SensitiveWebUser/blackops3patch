// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

enum Token {
    Open,
    Close,
    Str(String),
}

/// Values of every `"path"` key, in file order; a `"path"` that is itself a value is not a key.
pub fn library_paths(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut key: Option<String> = None;
    for t in Tokens(text.chars().peekable()) {
        match (key.take(), t) {
            (None, Token::Str(k)) => key = Some(k),
            (Some(k), Token::Str(v)) => {
                if k == "path" {
                    out.push(v);
                }
            }
            (_, Token::Open | Token::Close) => {}
        }
    }
    out
}

struct Tokens<'a>(std::iter::Peekable<std::str::Chars<'a>>);

impl Iterator for Tokens<'_> {
    type Item = Token;

    fn next(&mut self) -> Option<Token> {
        loop {
            match self.0.next()? {
                '{' => return Some(Token::Open),
                '}' => return Some(Token::Close),
                '"' => return Some(Token::Str(self.quoted())),
                '/' if self.0.peek() == Some(&'/') => {
                    self.0.by_ref().find(|&c| c == '\n');
                }
                c if c.is_whitespace() => {}
                c => return Some(Token::Str(self.bare(c))),
            }
        }
    }
}

impl Tokens<'_> {
    fn quoted(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.0.next() {
            match c {
                '"' => break,
                '\\' => match self.0.next() {
                    Some(e @ ('\\' | '"')) => s.push(e),
                    Some('n') => s.push('\n'),
                    Some('t') => s.push('\t'),
                    Some(e) => {
                        s.push('\\');
                        s.push(e);
                    }
                    None => s.push('\\'),
                },
                c => s.push(c),
            }
        }
        s
    }

    fn bare(&mut self, first: char) -> String {
        let mut s = String::from(first);
        while let Some(&c) = self.0.peek() {
            if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                break;
            }
            s.push(c);
            self.0.next();
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::library_paths;

    #[test]
    fn extracts_a_single_path() {
        let vdf = r#""libraryfolders"
{
    "0"
    {
        "path"		"C:\\Program Files (x86)\\Steam"
    }
}"#;
        assert_eq!(library_paths(vdf), vec![r"C:\Program Files (x86)\Steam"]);
    }

    #[test]
    fn extracts_multiple_paths_in_order() {
        let vdf = r#"
        "0" { "path" "C:\\Steam" }
        "1" { "path" "D:\\SteamLibrary" }
        "2" { "path" "E:\\Games\\Steam" }
        "#;
        assert_eq!(
            library_paths(vdf),
            vec![r"C:\Steam", r"D:\SteamLibrary", r"E:\Games\Steam"]
        );
    }

    #[test]
    fn linux_forward_slash_paths_survive_untouched() {
        let vdf = r#""path"    "/home/user/.local/share/Steam""#;
        assert_eq!(library_paths(vdf), vec!["/home/user/.local/share/Steam"]);
    }

    #[test]
    fn keys_that_merely_contain_path_are_not_matched() {
        let vdf = r#"
        "contentpath" "/wrong/one"
        "path_override" "/also/wrong"
        "path" "/right/one"
        "#;
        assert_eq!(library_paths(vdf), vec!["/right/one"]);
    }

    #[test]
    fn a_path_that_is_a_value_is_not_a_key_and_steals_no_library() {
        let vdf = r#"
        "label" "path"
        "0" { "path" "/one" "label" "path" }
        "1" { "path" "/two" }
        "#;
        assert_eq!(library_paths(vdf), vec!["/one", "/two"]);
    }

    #[test]
    fn escapes_and_comments_are_honoured() {
        let vdf = "// \"path\" \"/commented\"\n\"0\" { \"path\" \"/a \\\"q\\\" \\\\b\\x\" }";
        assert_eq!(library_paths(vdf), vec![r#"/a "q" \b\x"#]);
    }

    #[test]
    fn no_matches_and_empty_input_yield_nothing() {
        assert!(library_paths("").is_empty());
        assert!(library_paths(r#""apps" { "311210" "12345" }"#).is_empty());
    }

    #[test]
    fn a_truncated_file_yields_what_it_holds() {
        let none: &[&str] = &[];
        for (cut, paths) in [
            (r#""path""#, none),
            (r#""path" ""#, &[""]),
            (r#""path" "unterminated"#, &["unterminated"]),
            ("\"pa", none),
            ("\"\"\"\"\"", none),
        ] {
            assert_eq!(library_paths(cut), paths, "{cut}");
        }
    }

    #[test]
    fn binary_noise_yields_nothing() {
        let noise: String = (0u32..2000)
            .map(|i| if i % 7 == 0 { '"' } else { '\u{263A}' })
            .collect();
        assert!(library_paths(&noise).is_empty());
    }
}
