// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const LANES: usize = 32;

/// An empty needle matches nothing: an empty marker must never make a file "ours".
pub(crate) fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    let (Some(&first), Some(&last)) = (needle.first(), needle.last()) else {
        return false;
    };
    let last_at = needle.len() - 1;
    let Some(starts) = haystack.len().checked_sub(last_at) else {
        return false;
    };
    let (Some(heads), Some(tails)) = (haystack.get(..starts), haystack.get(last_at..)) else {
        return false;
    };
    let is_match = |at: usize| haystack.get(at..at + needle.len()) == Some(needle);

    let (head_chunks, head_rest) = heads.as_chunks::<LANES>();
    let (tail_chunks, tail_rest) = tails.as_chunks::<LANES>();
    for (chunk, (h, t)) in head_chunks.iter().zip(tail_chunks).enumerate() {
        let mut mask = 0u32;
        for (lane, (&hb, &tb)) in h.iter().zip(t).enumerate() {
            mask |= u32::from((hb == first) & (tb == last)) << lane;
        }
        while mask != 0 {
            let lane = mask.trailing_zeros() as usize;
            if is_match(chunk * LANES + lane) {
                return true;
            }
            mask &= mask - 1;
        }
    }
    let base = head_chunks.len() * LANES;
    head_rest
        .iter()
        .zip(tail_rest)
        .enumerate()
        .any(|(i, (&hb, &tb))| hb == first && tb == last && is_match(base + i))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn naive(h: &[u8], n: &[u8]) -> bool {
        !n.is_empty() && h.windows(n.len()).any(|w| w == n)
    }

    fn noise(len: usize, seed: u32, alphabet: u8) -> Vec<u8> {
        let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                b'a' + (x % u32::from(alphabet)) as u8
            })
            .collect()
    }

    #[test]
    fn edge_cases() {
        assert!(!contains(b"", b""));
        assert!(!contains(b"abc", b""));
        assert!(!contains(b"", b"a"));
        assert!(!contains(b"ab", b"abc"));
        assert!(contains(b"abc", b"abc"));
        assert!(contains(b"a", b"a"));
        assert!(contains(b"xxabc", b"abc"), "match ending on the last byte");
        assert!(contains(b"abcxx", b"abc"), "match at offset 0");
        assert!(!contains(&b"aXa".repeat(100), b"aYa"));
        assert!(contains(
            &[b"aXa".repeat(100), b"aYa".to_vec()].concat(),
            b"aYa"
        ));
    }

    #[test]
    fn a_match_at_every_offset_across_the_chunk_boundaries() {
        let needle = b"blackops3patch.dll";
        for len in [
            needle.len(),
            LANES - 1,
            LANES,
            LANES + 1,
            3 * LANES + 7,
            200,
        ] {
            for at in 0..=len.saturating_sub(needle.len()) {
                let mut h = vec![b'.'; len.max(needle.len())];
                h[at..at + needle.len()].copy_from_slice(needle);
                assert!(contains(&h, needle), "len {len}, at {at}");
                for flip in 0..needle.len() {
                    let mut g = h.clone();
                    g[at + flip] ^= 0x20;
                    assert_eq!(contains(&g, needle), naive(&g, needle), "{len}/{at}/{flip}");
                }
            }
        }
    }

    #[test]
    fn agrees_with_the_naive_scan() {
        for seed in 0..200u32 {
            let h = noise(1 + (seed as usize * 7) % 300, seed, 3);
            for n_len in 1..=6 {
                let n = noise(n_len, seed ^ 0x9e37, 3);
                assert_eq!(contains(&h, &n), naive(&h, &n), "seed {seed}, needle {n:?}");
            }
        }
    }

    #[test]
    #[ignore = "micro-benchmark; run explicitly in release"]
    fn bench_contains_on_a_proxy_sized_haystack() {
        use std::hint::black_box;
        use std::time::Instant;
        let staged = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/dsound.dll");
        let hay = std::fs::read(&staged)
            .ok()
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| noise(885_760, 7, 26));
        const ROUNDS: u32 = 200;
        for needle in [
            &contracts::files::PROXY_MARKER[..],
            b"a-marker-that-is-absent",
        ] {
            let t = Instant::now();
            let mut a = false;
            for _ in 0..ROUNDS {
                a = naive(black_box(&hay), black_box(needle));
            }
            let naive_t = t.elapsed() / ROUNDS;
            let t = Instant::now();
            let mut b = false;
            for _ in 0..ROUNDS {
                b = contains(black_box(&hay), black_box(needle));
            }
            let fast_t = t.elapsed() / ROUNDS;
            assert_eq!(a, b);
            println!(
                "{} bytes, needle {:?} (found: {b}): naive {naive_t:?}, filtered {fast_t:?}",
                hay.len(),
                String::from_utf8_lossy(needle),
            );
        }
    }
}
