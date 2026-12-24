// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % (n.max(1) as u64)) as usize
    }

    pub fn byte(&mut self) -> u8 {
        self.next() as u8
    }
}

const EDGES: [u32; 14] = [
    0,
    1,
    2,
    0x7F,
    0x80,
    0xFF,
    0x100,
    0x7FFF,
    0x8000,
    0xFFFF,
    0x1_0000,
    0x7FFF_FFFF,
    0x8000_0000,
    0xFFFF_FFFF,
];

pub fn random(rng: &mut Rng, max: usize) -> Vec<u8> {
    let cap = [16, 64, max][rng.below(3)].min(max);
    let n = rng.below(cap + 1);
    (0..n).map(|_| rng.byte()).collect()
}

pub fn mutate(rng: &mut Rng, b: &mut Vec<u8>, other: &[u8], dict: &[&[u8]], max: usize) {
    for _ in 0..1usize << rng.below(4) {
        edit(rng, b, other, dict);
        b.truncate(max);
    }
}

fn overwrite(b: &mut [u8], at: usize, with: &[u8]) {
    for (d, s) in b.iter_mut().skip(at).zip(with) {
        *d = *s;
    }
}

fn range(rng: &mut Rng, len: usize) -> std::ops::Range<usize> {
    let at = rng.below(len);
    let longest = if rng.below(4) == 0 { len } else { 16 };
    at..at + rng.below((len - at).min(longest) + 1)
}

fn edit(rng: &mut Rng, b: &mut Vec<u8>, other: &[u8], dict: &[&[u8]]) {
    if b.is_empty() {
        b.extend(random(rng, 32));
        return;
    }
    let at = rng.below(b.len());
    match rng.below(11) {
        0 => b[at] ^= 1 << rng.below(8),
        1 => b[at] = rng.byte(),
        2 => b[at] = b[at].wrapping_add([1, 255, 16, 240][rng.below(4)]),
        3 => {
            let v = EDGES[rng.below(EDGES.len())].to_le_bytes();
            overwrite(b, at, &v[..[1, 2, 4][rng.below(3)]]);
        }
        4 => {
            let r = range(rng, b.len());
            b.drain(r);
        }
        5 => {
            let r = range(rng, b.len());
            let copy = b[r].to_vec();
            b.splice(at..at, copy);
        }
        6 => {
            let r = range(rng, b.len());
            let copy = b[r].to_vec();
            overwrite(b, at, &copy);
        }
        7 => {
            let v = rng.byte();
            let n = rng.below(16) + 1;
            b.splice(at..at, std::iter::repeat_n(v, n));
        }
        8 if !dict.is_empty() => {
            let word = dict[rng.below(dict.len())];
            if rng.below(2) == 0 {
                overwrite(b, at, word);
            } else {
                b.splice(at..at, word.iter().copied());
            }
        }
        9 if !other.is_empty() => {
            let r = range(rng, other.len());
            b.splice(at..at, other[r].iter().copied());
        }
        10 if !other.is_empty() => {
            b.truncate(at);
            b.extend_from_slice(&other[rng.below(other.len())..]);
        }
        _ => b.truncate(at),
    }
}
