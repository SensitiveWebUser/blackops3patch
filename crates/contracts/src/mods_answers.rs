// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::Write as _;

pub const HASH_CAP: u64 = 64 * 1024 * 1024;

pub const MAX_ENTRIES: usize = 4096;

pub const NAME_CAP: usize = 255;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Allow,
    Deny,
}

impl Answer {
    pub fn as_str(self) -> &'static str {
        match self {
            Answer::Allow => "allow",
            Answer::Deny => "deny",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub sha256: [u8; 32],
    pub answer: Answer,
    pub name: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answers {
    entries: Vec<Entry>,
    bad_lines: u32,
}

const HEADER: &str = "# BlackOps3Patch: your answers to \"allow this mod to load a native library?\" (STEAM-027).\r\n# One line per library, keyed by its SHA-256. Delete a line, or clear it in the installer, to be asked again.\r\n";

impl Answers {
    pub const fn new() -> Self {
        Answers {
            entries: Vec::new(),
            bad_lines: 0,
        }
    }

    pub fn parse(bytes: &[u8]) -> Answers {
        let mut a = Answers::default();
        for line in crate::conf::lines(bytes) {
            match parse_line(line) {
                Line::Skip => {}
                Line::Bad => a.bad_lines = a.bad_lines.saturating_add(1),
                Line::Answer(e) => {
                    if !a.upsert(e) {
                        a.bad_lines = a.bad_lines.saturating_add(1);
                    }
                }
            }
        }
        a
    }

    pub fn render(&self) -> Vec<u8> {
        let mut out = HEADER.as_bytes().to_vec();
        for e in &self.entries {
            out.extend_from_slice(b"sha256=");
            out.extend_from_slice(hex(&e.sha256).as_bytes());
            out.push(b' ');
            out.extend_from_slice(e.answer.as_str().as_bytes());
            out.extend_from_slice(b" name=");
            out.extend_from_slice(&e.name);
            out.extend_from_slice(b"\r\n");
        }
        out
    }

    pub fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer> {
        self.entries
            .iter()
            .find(|e| &e.sha256 == sha256)
            .map(|e| e.answer)
    }

    pub fn set(&mut self, sha256: [u8; 32], answer: Answer, name: &[u8]) {
        let e = Entry {
            sha256,
            answer,
            name: clean_name(name),
        };
        if self.entries.len() >= MAX_ENTRIES && self.lookup(&sha256).is_none() {
            self.entries.remove(0);
        }
        self.upsert(e);
    }

    fn upsert(&mut self, e: Entry) -> bool {
        if let Some(old) = self.entries.iter_mut().find(|o| o.sha256 == e.sha256) {
            *old = e;
        } else if self.entries.len() < MAX_ENTRIES {
            self.entries.push(e);
        } else {
            return false;
        }
        true
    }

    pub fn remove(&mut self, sha256: &[u8; 32]) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| &e.sha256 != sha256);
        self.entries.len() != before
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn bad_lines(&self) -> u32 {
        self.bad_lines
    }
}

enum Line {
    Skip,
    Bad,
    Answer(Entry),
}

fn is_blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

fn trim(mut s: &[u8]) -> &[u8] {
    while let [first, rest @ ..] = s
        && is_blank(*first)
    {
        s = rest;
    }
    while let [rest @ .., last] = s
        && (is_blank(*last) || *last == b'\r')
    {
        s = rest;
    }
    s
}

fn parse_line(line: &[u8]) -> Line {
    let line = trim(line);
    if line.is_empty() || line.starts_with(b"#") {
        return Line::Skip;
    }
    let Some(rest) = line.strip_prefix(b"sha256=") else {
        return Line::Bad;
    };
    let (Some(digits), Some(rest)) = (rest.get(..64), rest.get(64..)) else {
        return Line::Bad;
    };
    let Some(sha256) = parse_hex(digits) else {
        return Line::Bad;
    };
    if !rest.first().is_some_and(|&b| is_blank(b)) {
        return Line::Bad;
    }
    let rest = trim(rest);
    let word_len = rest.iter().take_while(|&&b| !is_blank(b)).count();
    let (word, rest) = rest.split_at(word_len);
    let answer = if word.eq_ignore_ascii_case(b"allow") {
        Answer::Allow
    } else if word.eq_ignore_ascii_case(b"deny") {
        Answer::Deny
    } else {
        return Line::Bad;
    };
    let rest = trim(rest);
    let name = if rest.is_empty() {
        &[][..]
    } else if let Some(name) = rest.strip_prefix(b"name=") {
        name
    } else {
        return Line::Bad;
    };
    Line::Answer(Entry {
        sha256,
        answer,
        name: clean_name(name),
    })
}

fn clean_name(name: &[u8]) -> Vec<u8> {
    let name = trim(name);
    trim(name.get(..NAME_CAP).unwrap_or(name))
        .iter()
        .map(|&b| if b < 0x20 || b == 0x7F { b'?' } else { b })
        .collect()
}

pub fn hex(sha256: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in sha256 {
        let _ = write!(s, "{b:02x}");
    }
    s
}

pub fn parse_hex(s: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    if s.len() != 64 {
        return None;
    }
    for (o, pair) in out.iter_mut().zip(s.as_chunks::<2>().0) {
        let hi = hex_digit(pair[0])?;
        let lo = hex_digit(pair[1])?;
        *o = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_digit(b: u8) -> Option<u8> {
    char::from(b)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

mod io;
pub use io::{READ_CAP, hash_capped, read_file, write_file};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256::sha256;

    pub(super) const A: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    pub(super) const B: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    pub(super) fn h(s: &str) -> [u8; 32] {
        parse_hex(s.as_bytes()).unwrap()
    }

    #[test]
    fn hex_round_trips_and_accepts_either_case() {
        assert_eq!(hex(&sha256(b"abc")), A);
        assert_eq!(h(A), sha256(b"abc"));
        assert_eq!(parse_hex(A.to_uppercase().as_bytes()), Some(sha256(b"abc")));
        assert_eq!(parse_hex(&A.as_bytes()[..63]), None);
        assert_eq!(parse_hex(format!("{A}0").as_bytes()), None);
        assert_eq!(parse_hex(A.replace('b', "g").as_bytes()), None);
        assert_eq!(parse_hex(b""), None);
    }

    #[test]
    fn parse_reads_both_answers_with_names_and_skips_comments_and_blanks() {
        let file = format!(
            "# comment\r\n\r\nsha256={A} allow name=T7Overcharged.dll\r\n   \r\nsha256={B} deny name=a b.dll\r\n"
        );
        let a = Answers::parse(file.as_bytes());
        assert_eq!(a.bad_lines(), 0);
        assert_eq!(a.lookup(&h(A)), Some(Answer::Allow));
        assert_eq!(a.lookup(&h(B)), Some(Answer::Deny));
        assert_eq!(a.entries()[0].name, b"T7Overcharged.dll");
        assert_eq!(a.entries()[1].name, b"a b.dll");
        assert_eq!(a.lookup(&[0; 32]), None);
    }

    #[test]
    fn lf_and_crlf_read_the_same() {
        let lf = format!("sha256={A} allow name=x.dll\nsha256={B} deny name=y.dll\n");
        let crlf = lf.replace('\n', "\r\n");
        assert_eq!(
            Answers::parse(lf.as_bytes()),
            Answers::parse(crlf.as_bytes())
        );
        let a = Answers::parse(format!("sha256={A} allow name=x.dll\r").as_bytes());
        assert_eq!(a.entries()[0].name, b"x.dll");
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_answer() {
        let a = Answers::parse(format!("\u{feff}sha256={A} deny\r\nsha256={B} allow").as_bytes());
        assert_eq!(a.lookup(&h(A)), Some(Answer::Deny));
        assert_eq!(a.lookup(&h(B)), Some(Answer::Allow));
        assert_eq!(a.bad_lines(), 0);
    }

    #[test]
    fn bad_lines_are_counted_and_skipped() {
        let lines = [
            format!("sha256={A} maybe name=x.dll"),
            format!("sha256={} allow name=x.dll", &A[..60]),
            format!("sha={A} allow name=x.dll"),
            format!("sha256={A}allow name=x.dll"),
            format!("sha256={A} allow nom=x.dll"),
            "allow".to_string(),
            format!("sha256={A} allow name=x.dll extra-is-part-of-the-name"),
        ];
        let file = lines.join("\n");
        let a = Answers::parse(file.as_bytes());
        assert_eq!(a.bad_lines(), 6);
        assert_eq!(a.entries().len(), 1);
        assert_eq!(a.entries()[0].name, b"x.dll extra-is-part-of-the-name");
    }

    #[test]
    fn the_name_is_optional_and_the_answer_word_ignores_case() {
        let a = Answers::parse(format!("sha256={A} DENY\nsha256={B}\tAllow\tname=\n").as_bytes());
        assert_eq!(a.bad_lines(), 0);
        assert_eq!(a.lookup(&h(A)), Some(Answer::Deny));
        assert_eq!(a.lookup(&h(B)), Some(Answer::Allow));
        assert!(a.entries().iter().all(|e| e.name.is_empty()));
    }

    #[test]
    fn the_last_line_for_a_hash_wins() {
        let file = format!(
            "sha256={A} allow name=old.dll\nsha256={B} allow name=b.dll\nsha256={} deny name=new.dll\n",
            A.to_uppercase()
        );
        let a = Answers::parse(file.as_bytes());
        assert_eq!(a.entries().len(), 2);
        assert_eq!(a.lookup(&h(A)), Some(Answer::Deny));
        assert_eq!(a.entries()[0].name, b"new.dll");
    }

    #[test]
    fn render_round_trips() {
        let mut a = Answers::default();
        a.set(h(A), Answer::Allow, b"T7Overcharged.dll");
        a.set(h(B), Answer::Deny, b"a b.dll");
        let bytes = a.render();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.starts_with('#'));
        assert!(text.contains(&format!("sha256={A} allow name=T7Overcharged.dll\r\n")));
        assert!(text.contains(&format!("sha256={B} deny name=a b.dll\r\n")));
        assert!(text.ends_with("\r\n"));
        assert!(!text.replace("\r\n", "").contains('\n'));
        let back = Answers::parse(&bytes);
        assert_eq!(back, a);
        assert_eq!(back.render(), bytes);
        assert_eq!(Answers::default().render(), HEADER.as_bytes());
        assert_eq!(Answers::parse(HEADER.as_bytes()), Answers::default());
    }

    #[test]
    fn set_keeps_a_name_on_one_line_and_bounded() {
        let mut a = Answers::default();
        a.set(h(A), Answer::Deny, b"a\r\nsha256=x\x00\x1a\x7f.dll");
        assert_eq!(a.entries()[0].name, b"a??sha256=x???.dll");
        let long = vec![b'n'; 1000];
        a.set(h(B), Answer::Allow, &long);
        assert_eq!(a.entries()[1].name.len(), NAME_CAP);
        let back = Answers::parse(&a.render());
        assert_eq!(back, a);
        assert_eq!(back.bad_lines(), 0);
    }

    #[test]
    fn a_name_with_outer_blanks_reads_back_as_it_was_set() {
        let cut_at_a_blank = [&[b'n'; NAME_CAP - 1][..], b" n"].concat();
        for name in [&b" a b.dll\t "[..], b" ", &cut_at_a_blank] {
            let mut a = Answers::new();
            a.set(h(A), Answer::Allow, name);
            assert_eq!(Answers::parse(&a.render()), a);
        }
    }

    #[test]
    fn set_replaces_and_remove_forgets() {
        let mut a = Answers::default();
        a.set(h(A), Answer::Allow, b"x.dll");
        a.set(h(A), Answer::Deny, b"y.dll");
        assert_eq!(a.entries().len(), 1);
        assert_eq!(a.lookup(&h(A)), Some(Answer::Deny));
        a.set(h(B), Answer::Allow, b"z.dll");
        assert!(a.remove(&h(A)));
        assert!(!a.remove(&h(A)));
        assert_eq!(a.lookup(&h(A)), None);
        assert_eq!(a.lookup(&h(B)), Some(Answer::Allow));
    }

    #[test]
    fn entries_past_the_cap_are_counted_as_bad() {
        let mut file = String::new();
        for i in 0..MAX_ENTRIES + 3 {
            let mut d = [0u8; 32];
            d[..8].copy_from_slice(&(i as u64).to_le_bytes());
            file.push_str(&format!("sha256={} allow name=x\n", hex(&d)));
        }
        let a = Answers::parse(file.as_bytes());
        assert_eq!(a.entries().len(), MAX_ENTRIES);
        assert_eq!(a.bad_lines(), 3);
        let mut again = file.clone();
        again.push_str(&format!("sha256={} deny name=x\n", hex(&[0; 32])));
        assert_eq!(
            Answers::parse(again.as_bytes()).lookup(&[0; 32]),
            Some(Answer::Deny)
        );
    }

    #[test]
    fn set_at_the_cap_drops_only_the_oldest_answer() {
        let d = |i: usize| {
            let mut d = [0u8; 32];
            d[..8].copy_from_slice(&(i as u64).to_le_bytes());
            d
        };
        let mut a = Answers::default();
        for i in 0..MAX_ENTRIES {
            a.set(d(i), Answer::Allow, b"x.dll");
        }
        a.set(d(5), Answer::Deny, b"y.dll");
        assert_eq!(a.entries().len(), MAX_ENTRIES);
        assert_eq!(a.lookup(&d(0)), Some(Answer::Allow));
        assert_eq!(a.lookup(&d(5)), Some(Answer::Deny));
        a.set(d(MAX_ENTRIES), Answer::Deny, b"new.dll");
        assert_eq!(a.entries().len(), MAX_ENTRIES);
        assert_eq!(a.lookup(&d(0)), None);
        assert_eq!(a.lookup(&d(1)), Some(Answer::Allow));
        assert_eq!(a.lookup(&d(MAX_ENTRIES)), Some(Answer::Deny));
        assert_eq!(a.entries().last().unwrap().name, b"new.dll");
        assert_eq!(a.entries()[0].sha256, d(1));
        assert_eq!(a.bad_lines(), 0);
    }

    #[test]
    fn parse_never_panics_on_any_bytes() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(5_000).collect();
        for n in [0, 1, 7, 64, 71, 72, 73, 200, 5_000] {
            let _ = Answers::parse(&bytes[..n]);
        }
        let _ = Answers::parse(format!("sha256={A} allow name=\u{e9}\u{ff}").as_bytes());
    }
}
