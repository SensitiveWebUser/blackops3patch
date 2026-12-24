// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const REQUIRE_NAME_BUF: usize = crate::protections::steam::require_path::REQUIRE_PATH_BUF;

pub struct RequireCandidates<'a> {
    template: &'a [u8],
    name: &'a [u8],
    at: usize,
}

pub fn require_candidates<'a>(template: &'a [u8], name: &'a [u8]) -> RequireCandidates<'a> {
    require_candidates_at(template, name, 0)
}

pub fn require_candidates_at<'a>(
    template: &'a [u8],
    name: &'a [u8],
    index: usize,
) -> RequireCandidates<'a> {
    RequireCandidates {
        template,
        name,
        at: index,
    }
}

fn is_template_separator(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\r' | b' ' | b';')
}

impl Iterator for RequireCandidates<'_> {
    type Item = Vec<u8>;

    fn next(&mut self) -> Option<Vec<u8>> {
        let t = self.template;
        let rest = t.get(self.at..).filter(|r| !r.is_empty())?;
        let skipped = rest
            .iter()
            .take_while(|&&b| is_template_separator(b))
            .count();
        let piece = rest.get(skipped..).unwrap_or(&[]);
        let stop = piece
            .iter()
            .position(|&b| matches!(b, b'?' | b';'))
            .unwrap_or(piece.len());
        let (head, tail) = piece.split_at(stop);
        let mut out = head.to_vec();
        let consumed = match tail.first() {
            Some(b';') => stop,
            Some(_) => {
                let after = tail.get(1..).unwrap_or(&[]);
                let more = after.iter().position(|&b| b == b';').unwrap_or(after.len());
                out.extend_from_slice(self.name);
                out.extend_from_slice(after.get(..more).unwrap_or(&[]));
                stop.saturating_add(1).saturating_add(more)
            }
            None => {
                out.extend_from_slice(self.name);
                stop
            }
        };
        self.at = self
            .at
            .saturating_add(skipped)
            .saturating_add(consumed)
            .max(self.at.saturating_add(1));
        Some(out)
    }
}

pub fn rewrite_cpath(files: &[Vec<u8>]) -> Option<Vec<u8>> {
    if files.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let bad = f.is_empty()
            || f.len() >= REQUIRE_NAME_BUF
            || f.iter().any(|&b| matches!(b, b';' | b'?' | 0))
            || f.first().is_some_and(|&b| is_template_separator(b));
        if bad {
            return None;
        }
        if i != 0 {
            out.push(b';');
        }
        out.extend_from_slice(f);
    }
    Some(out)
}
