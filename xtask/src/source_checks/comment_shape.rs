// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

fn doc(t: &str) -> bool {
    t.starts_with("///") || t.starts_with("//!")
}

fn inner(t: &str) -> &str {
    t.trim_start_matches(['/', '*', '!'])
        .trim()
        .trim_end_matches("*/")
        .trim()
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
