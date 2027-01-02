// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use zeroize::Zeroize as _;

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

const H0: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const BLOCK: usize = 64;

#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
fn compress(state: &mut [u32; 8], w: &mut [u32; 64], block: &[u8; BLOCK]) {
    for (wi, chunk) in w.iter_mut().zip(block.as_chunks::<4>().0) {
        *wi = u32::from_be_bytes(*chunk);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }
    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (k, wi) in K.iter().zip(w.iter()) {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ (!e & g);
        let t1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(*k)
            .wrapping_add(*wi);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let t2 = s0.wrapping_add(maj);
        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(t1);
        d = c;
        c = b;
        b = a;
        a = t1.wrapping_add(t2);
    }
    for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *s = s.wrapping_add(v);
    }
}

pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; BLOCK],
    schedule: [u32; 64],
    buffered: usize,
    total: u64,
}

impl Default for Sha256 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sha256 {
    pub const fn new() -> Self {
        Self {
            state: H0,
            buf: [0; BLOCK],
            schedule: [0; 64],
            buffered: 0,
            total: 0,
        }
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        if self.buffered != 0 {
            let want = BLOCK.saturating_sub(self.buffered);
            let (head, rest) = data.split_at(want.min(data.len()));
            if let Some(dst) = self
                .buf
                .get_mut(self.buffered..self.buffered.saturating_add(head.len()))
            {
                dst.copy_from_slice(head);
            }
            self.buffered = self.buffered.saturating_add(head.len());
            data = rest;
            if self.buffered < BLOCK {
                return;
            }
            compress(&mut self.state, &mut self.schedule, &self.buf);
            self.buffered = 0;
        }
        let (blocks, rest) = data.as_chunks::<BLOCK>();
        for block in blocks {
            compress(&mut self.state, &mut self.schedule, block);
        }
        if let Some(dst) = self.buf.get_mut(..rest.len()) {
            dst.copy_from_slice(rest);
        }
        self.buffered = rest.len();
    }

    /// The digest. Wipes the input and starts over.
    pub fn finish(&mut self) -> [u8; 32] {
        const LEN_AT: usize = BLOCK - 8;
        let bits = self.total.wrapping_mul(8);
        if let Some((end, rest)) = self
            .buf
            .get_mut(self.buffered..)
            .and_then(<[u8]>::split_first_mut)
        {
            *end = 0x80;
            rest.fill(0);
        }
        if self.buffered >= LEN_AT {
            compress(&mut self.state, &mut self.schedule, &self.buf);
            self.buf.fill(0);
        }
        if let Some(len) = self.buf.last_chunk_mut::<8>() {
            *len = bits.to_be_bytes();
        }
        compress(&mut self.state, &mut self.schedule, &self.buf);
        let mut out = [0u8; 32];
        for (o, s) in out.as_chunks_mut::<4>().0.iter_mut().zip(self.state) {
            o.copy_from_slice(&s.to_be_bytes());
        }
        self.buf.zeroize();
        self.schedule.zeroize();
        self.state = H0;
        self.buffered = 0;
        self.total = 0;
        out
    }
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(d: [u8; 32]) -> String {
        crate::mods_answers::hex(&d)
    }

    #[test]
    fn known_vectors() {
        assert_eq!(
            hex(sha256(b"")),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            hex(sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hex(sha256(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn padding_boundaries() {
        for (n, want) in [
            (
                55,
                "9f4390f8d30c2dd92ec9f095b65e2b9ae9b0a925a5258e241c9f1e910f734318",
            ),
            (
                56,
                "b35439a4ac6f0948b6d6f9e3c6af0f5f590ce20f1bde7090ef7970686ec6738a",
            ),
            (
                64,
                "ffe054fe7ae0cb6dc65c3af9b61d5209f439851db43d0ba5997337df154668eb",
            ),
            (
                1000,
                "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3",
            ),
        ] {
            assert_eq!(hex(sha256(&vec![b'a'; n])), want, "length {n}");
        }
    }

    #[test]
    fn finish_wipes_the_input_and_starts_over() {
        for n in [1, 55, 56, 63, 64, 65, 130] {
            let data = vec![b'p'; n];
            let mut h = Sha256::new();
            h.update(&data);
            let first = h.finish();
            assert_eq!(h.buf, [0; BLOCK], "length {n}");
            assert_eq!(h.schedule, [0; 64], "length {n}");
            h.update(&data);
            assert_eq!(h.finish(), first, "length {n}");
        }
    }

    #[test]
    fn streamed_equals_one_shot_for_every_split() {
        let data: Vec<u8> = (0..300u32).map(|i| (i * 7 + 3) as u8).collect();
        let want = sha256(&data);
        for split in [0, 1, 55, 56, 63, 64, 65, 127, 128, 129, 299, 300] {
            let (a, b) = data.split_at(split);
            let mut h = Sha256::new();
            h.update(a);
            h.update(&[]);
            h.update(b);
            assert_eq!(h.finish(), want, "split {split}");
        }
        for piece in [1, 3, 17, 64, 100] {
            let mut h = Sha256::new();
            for c in data.chunks(piece) {
                h.update(c);
            }
            assert_eq!(h.finish(), want, "pieces of {piece}");
        }
    }
}
