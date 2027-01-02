// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::arxan::{COLLECTIONS, find_all};

fn count(sections: &[(u32, &[u8])], needle: &[u8]) -> usize {
    let mut hits = Vec::new();
    for (_, data) in sections {
        find_all(data, needle, &mut hits);
    }
    hits.len()
}

#[test]
fn arxan_sites_in_the_image_match_the_expected_counts() {
    image_or_skip!(img);
    let sections = img.executable_sections();
    let found = COLLECTIONS.map(|c| count(&sections, c.pattern));
    let expected = COLLECTIONS.map(|c| c.expected);
    assert_eq!(
        found, expected,
        "sites per collection; was the dump taken with a patch installed?"
    );
}
