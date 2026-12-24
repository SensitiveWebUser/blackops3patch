// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::arxan::{
    COLLECTIONS, Collection, EXTERNAL_THRESHOLDS, external_bypass_present, find_all,
};

use super::{Image, loaded, skip};

fn count(sections: &[(u32, &[u8])], needle: &[u8]) -> usize {
    let mut hits = Vec::new();
    for (_, data) in sections {
        find_all(data, needle, &mut hits);
    }
    hits.len()
}

fn patched(c: &Collection) -> Vec<u8> {
    let mut v = c.patch.to_vec();
    v.extend_from_slice(c.pattern.get(c.patch.len()..).unwrap_or_default());
    v
}

struct Counts {
    patterns: [usize; 3],
    patches: [usize; 3],
    sites: [usize; 3],
}

fn counts(sections: &[(u32, &[u8])]) -> Counts {
    let n = |b: &[u8]| count(sections, b);
    let patterns = COLLECTIONS.map(|c| n(c.pattern));
    let patches = COLLECTIONS.map(|c| n(c.patch));
    let forms = COLLECTIONS.map(|c| n(&patched(&c)));
    let first_in_second = n(&patched(&COLLECTIONS[1]));
    let sites = [
        patterns[0] + forms[0] - first_in_second,
        patterns[1] + forms[1],
        patterns[2] + forms[2],
    ];
    Counts {
        patterns,
        patches,
        sites,
    }
}

fn problems(c: &Counts, expected: [usize; 3], thresholds: [usize; 3]) -> Vec<String> {
    let mut bad = Vec::new();
    for (i, (&sites, want)) in c.sites.iter().zip(expected).enumerate() {
        if sites != want {
            bad.push(format!("collection {i}: {sites} sites, expected {want}"));
        }
    }
    let unpatched = c.patterns == expected;
    let patched = c.patterns == [0; 3] && c.patches == thresholds;
    if !unpatched && !patched {
        bad.push(format!(
            "neither the shipped code (patterns {:?}) nor a complete bypass (patches {:?}, \
             thresholds {thresholds:?})",
            c.patterns, c.patches
        ));
    }
    bad
}

#[test]
fn arxan_sites_in_the_image_match_the_expected_counts_and_thresholds() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    const {
        assert!(COLLECTIONS[1].patch.len() >= COLLECTIONS[0].patch.len());
    };
    assert_eq!(
        COLLECTIONS[0].patch,
        &COLLECTIONS[1].patch[..COLLECTIONS[0].patch.len()],
        "the site arithmetic assumes patch 1 prefixes patch 2"
    );
    let sections = img.executable_sections();
    let c = counts(&sections);
    let expected = COLLECTIONS.map(|c| c.expected);
    let bad = problems(&c, expected, EXTERNAL_THRESHOLDS);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    if c.patterns == [0; 3] {
        assert!(external_bypass_present(c.patches));
    }

    for i in 0..3 {
        let mut e = expected;
        e[i] += 1;
        assert!(!problems(&c, e, EXTERNAL_THRESHOLDS).is_empty());
        if c.patterns == [0; 3] {
            let mut t = EXTERNAL_THRESHOLDS;
            t[i] += 1;
            assert!(!problems(&c, expected, t).is_empty());
            assert!(!external_bypass_present(
                c.patches.map(|n| n.saturating_sub(1))
            ));
        }
    }
}
