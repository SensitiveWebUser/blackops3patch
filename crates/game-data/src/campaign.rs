// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct GscPatch {
    pub version: u8,
    pub checksum: u32,
    pub min_size: u32,
    pub offset: u32,
    pub original: &'static [u8],
    pub replacement: &'static [u8],
}

pub const GSC_PATCHES: &[GscPatch] = &[
    GscPatch {
        version: 0x1B,
        checksum: 0xC5BA_252D,
        min_size: 0xD5,
        offset: 0xB4,
        original: &[0xD9, 0xCA, 0xB7, 0x6E, 0xE2, 0x05, 0x28],
        replacement: &[0x6B, 0xF1, 0x90, 0x3A, 0x5D, 0x08, 0x42],
    },
    GscPatch {
        version: 0x1C,
        checksum: 0x6BA4_A2E4,
        min_size: 0xFA,
        offset: 0xC4,
        original: &[0xD9, 0xCA, 0xB7, 0x6E, 0xA2, 0x03, 0x05, 0x34, 0x0D, 0x12],
        replacement: &[0x6B, 0xF1, 0x90, 0x3A, 0xBB, 0x09, 0x08, 0x51, 0x53, 0x0E],
    },
];

pub fn patch_for_version(version: u8) -> Option<&'static GscPatch> {
    GSC_PATCHES.iter().find(|p| p.version == version)
}

pub const DAMAGE_OVERRIDE_FUNCTION: u32 = 0x56F9_AB2E;
pub const INFECTION_ZOMBIES_NAMESPACE: u32 = 0xB0A8_7E94;

const _: () = {
    let mut rest = GSC_PATCHES;
    while let Some((p, tail)) = rest.split_first() {
        assert!(p.original.len() == p.replacement.len());
        assert!(
            matches!((p.offset as usize).checked_add(p.original.len()), Some(end) if end <= p.min_size as usize)
        );
        rest = tail;
    }
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_patches_with_their_pinned_bytes() {
        assert_eq!(GSC_PATCHES.len(), 2);
        let a = &GSC_PATCHES[0];
        assert_eq!(
            (a.version, a.checksum, a.min_size, a.offset),
            (0x1B, 0xC5BA252D, 0xD5, 0xB4)
        );
        assert_eq!(a.original, &[0xD9, 0xCA, 0xB7, 0x6E, 0xE2, 0x05, 0x28]);
        assert_eq!(a.replacement, &[0x6B, 0xF1, 0x90, 0x3A, 0x5D, 0x08, 0x42]);
        let b = &GSC_PATCHES[1];
        assert_eq!(
            (b.version, b.checksum, b.min_size, b.offset),
            (0x1C, 0x6BA4A2E4, 0xFA, 0xC4)
        );
        assert_eq!(
            b.original,
            &[0xD9, 0xCA, 0xB7, 0x6E, 0xA2, 0x03, 0x05, 0x34, 0x0D, 0x12]
        );
        assert_eq!(
            b.replacement,
            &[0x6B, 0xF1, 0x90, 0x3A, 0xBB, 0x09, 0x08, 0x51, 0x53, 0x0E]
        );
    }

    #[test]
    fn lookup_by_script_version() {
        assert_eq!(
            patch_for_version(0x1B).map(|p| p.checksum),
            Some(0xC5BA252D)
        );
        assert_eq!(
            patch_for_version(0x1C).map(|p| p.checksum),
            Some(0x6BA4A2E4)
        );
        assert!(patch_for_version(0x1A).is_none());
        assert_eq!(DAMAGE_OVERRIDE_FUNCTION, 0x56F9AB2E);
        assert_eq!(INFECTION_ZOMBIES_NAMESPACE, 0xB0A87E94);
    }
}
