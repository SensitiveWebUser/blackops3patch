// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::hash::Hasher;

use siphasher::sip::SipHasher24;

use crate::keys::ClassKey;

/// SipHash-2-4 of the concatenated `parts`. Unframed: every part but the last must be fixed-length
/// for its class, or two field lists could share a tag.
pub fn mac(key: &ClassKey, parts: &[&[u8]]) -> u64 {
    let mut h = SipHasher24::new_with_key(key.bytes());
    for p in parts {
        h.write(p);
    }
    h.finish()
}

pub fn tag_eq(a: u64, b: u64) -> bool {
    let d = core::hint::black_box(a ^ b);
    ((d | d.wrapping_neg()) >> 63) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: [u8; 16] = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x0f,
    ];

    const VECTORS: [(usize, u64); 4] = [
        (0, 0x726f_db47_dd0e_0e31),
        (8, 0x93f5_f579_9a93_2462),
        (15, 0xa129_ca61_49be_45e5),
        (63, 0x958a_324c_eb06_4572),
    ];

    fn message(n: usize) -> Vec<u8> {
        (0..n).map(|i| i as u8).collect()
    }

    #[test]
    fn siphash_published_vectors() {
        let key = ClassKey::from_bytes(KEY);
        for (n, want) in VECTORS {
            let m = message(n);
            assert_eq!(mac(&key, &[&m]), want, "n = {n}, one part");
            for cut in 0..=n {
                let (a, b) = m.split_at(cut);
                assert_eq!(mac(&key, &[a, b]), want, "n = {n}, split at {cut}");
            }
        }
    }

    #[test]
    fn tag_eq_is_exact() {
        for x in [0u64, 1, 0x726f_db47_dd0e_0e31, u64::MAX] {
            assert!(tag_eq(x, x));
            for bit in 0..64 {
                assert!(!tag_eq(x, x ^ (1 << bit)), "x = {x:#x}, bit {bit}");
            }
        }
    }
}
