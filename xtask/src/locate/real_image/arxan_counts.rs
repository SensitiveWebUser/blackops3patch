// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::arxan::{COLLECTIONS, find_all};

use super::{Image, loaded, skip};

fn count(sections: &[(u32, &[u8])], needle: &[u8]) -> usize {
    let mut hits = Vec::new();
    for (_, data) in sections {
        find_all(data, needle, &mut hits);
    }
    hits.len()
}

fn problems(found: [usize; 3], expected: [usize; 3]) -> Vec<String> {
    let pairs = found.iter().zip(expected).enumerate();
    pairs
        .filter(|(_, (n, want))| *n != want)
        .map(|(i, (n, want))| {
            format!("collection {i}: {n} sites, expected {want}; was the dump taken with a patch installed?")
        })
        .collect()
}

#[test]
fn arxan_sites_in_the_image_match_the_expected_counts() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let sections = img.executable_sections();
    let found = COLLECTIONS.map(|c| count(&sections, c.pattern));
    let expected = COLLECTIONS.map(|c| c.expected);
    let bad = problems(found, expected);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    for i in 0..3 {
        let mut e = expected;
        e[i] += 1;
        assert_eq!(problems(found, e).len(), 1);
    }
}
