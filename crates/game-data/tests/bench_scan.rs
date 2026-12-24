// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]

use game_data::arxan::{COLLECTIONS, find_all};
use std::hint::black_box;
use std::time::Instant;

const CHUNK: usize = 64 * 1024;
const TOTAL: usize = 32 << 20;

fn find_all_scalar(hay: &[u8], pattern: &[u8], out: &mut Vec<usize>) {
    let Some((&first, _)) = pattern.split_first() else {
        return;
    };
    let Some(last_start) = hay.len().checked_sub(pattern.len()) else {
        return;
    };
    let mut at = 0;
    while at <= last_start {
        let Some(skip) = hay[at..=last_start].iter().position(|&b| b == first) else {
            return;
        };
        let pos = at + skip;
        if hay[pos..].starts_with(pattern) {
            out.push(pos);
        }
        at = pos + 1;
    }
}

fn haystack() -> Vec<u8> {
    let seed = match std::env::var_os("BLACKOPS3PATCH_BENCH_HAYSTACK") {
        Some(path) => std::fs::read(path).expect("BLACKOPS3PATCH_BENCH_HAYSTACK is readable"),
        None => {
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            (0..1 << 20)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x.to_le_bytes()[0]
                })
                .collect()
        }
    };
    assert!(!seed.is_empty());
    seed.iter().copied().cycle().take(TOTAL).collect()
}

fn time(hay: &[u8], f: impl Fn(&[u8], &mut Vec<usize>)) -> (f64, Vec<usize>) {
    let mut out = Vec::new();
    let mut best = f64::MAX;
    for _ in 0..5 {
        out.clear();
        let start = Instant::now();
        for (i, chunk) in hay.chunks(CHUNK).enumerate() {
            let before = out.len();
            f(black_box(chunk), &mut out);
            for o in &mut out[before..] {
                *o += i * CHUNK;
            }
        }
        best = best.min(start.elapsed().as_secs_f64());
    }
    (hay.len() as f64 / best / 1e9, out)
}

#[test]
#[ignore = "benchmark"]
fn bench_find_all() {
    if std::env::var_os("BLACKOPS3PATCH_BENCH_HAYSTACK").is_none() {
        println!(
            "BLACKOPS3PATCH_BENCH_HAYSTACK is not set: random bytes, the speed ratios below do not \
             predict real code"
        );
    }
    let hay = haystack();
    for c in &COLLECTIONS {
        for (what, pattern) in [("pattern", c.pattern), ("patch", c.patch)] {
            let (old, want) = time(&hay, |h, o| find_all_scalar(h, pattern, o));
            let (new, got) = time(&hay, |h, o| find_all(h, pattern, o));
            assert_eq!(got, want, "{pattern:02X?}");
            println!(
                "{what:<7} {pattern:02X?}: scalar {old:5.2} GB/s, find_all {new:5.2} GB/s ({:.1}x), {} hits",
                new / old,
                got.len()
            );
        }
    }
}
