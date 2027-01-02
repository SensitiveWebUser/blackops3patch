// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{Entry, Located, find_entry, parse_anchor};
use crate::source_checks::{label_parts, lex::lex};

/// The problem of each protection label in the Rust `files` that does not match the manifests.
pub fn label_problems(entries: &[Located], files: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (rel, text) in files {
        for (line, comment) in lex(text, false).comments {
            let Some((ids, text)) = label_parts(&comment) else {
                continue;
            };
            let text = text.trim_end_matches('.');
            let says = |s: &str| s.trim_end_matches('.') == text;
            let found = covered_ids(&ids).map(|all| {
                all.map(|id| find_entry(entries, &id))
                    .collect::<Option<Vec<_>>>()
            });
            let problem = match found {
                None => "this is not a range within one area, lowest id first",
                Some(None) => "no manifest entry has this id",
                Some(Some(found)) => match found.as_slice() {
                    [e] if ids.len() == 1 && !says(&e.title) && !says(&e.guards) => {
                        "the text is neither the title nor the guards of the manifest entry"
                    }
                    found if !found.iter().all(|e| names_file(e, rel)) => {
                        "the manifest entry does not list this file"
                    }
                    _ => continue,
                },
            };
            out.push(format!(
                "{rel}:{line}: label {}: {problem}",
                ids.join(" to ")
            ));
        }
    }
    out
}

/// Every id from the first to the last of a label. `None` for two areas or a reversed range.
fn covered_ids(ids: &[&str]) -> Option<impl Iterator<Item = String>> {
    let (area, first) = ids.first()?.split_once('-')?;
    let (last_area, last) = ids.last()?.split_once('-')?;
    let (from, to): (u32, u32) = (first.parse().ok()?, last.parse().ok()?);
    let width = first.len();
    let id = move |n| format!("{area}-{n:0width$}");
    (area == last_area && from <= to).then(|| (from..=to).map(id))
}

fn names_file(entry: &Entry, rel: &str) -> bool {
    entry
        .rust
        .iter()
        .any(|a| parse_anchor(a).is_some_and(|(path, _)| path == rel))
}
