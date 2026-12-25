// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::Memory;
use crate::addr::{self, Rva};

pub const AROUND_MAX: usize = 16;

/// The game code on each side of a write, held as a hash.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Around {
    pub before: usize,
    pub after: usize,
    pub hash: u64,
}

impl Around {
    const fn both(hash: u64) -> Self {
        Self {
            before: AROUND_MAX,
            after: AROUND_MAX,
            hash,
        }
    }

    /// Whether the code around a `len`-byte write at `at` is the code the patch was made for.
    pub fn matches(&self, mem: &impl Memory, at: usize, len: usize) -> bool {
        let (mut before, mut after) = ([0u8; AROUND_MAX], [0u8; AROUND_MAX]);
        let (Some(b), Some(a)) = (before.get_mut(..self.before), after.get_mut(..self.after))
        else {
            return false;
        };
        let (Some(start), Some(end)) = (at.checked_sub(self.before), at.checked_add(len)) else {
            return false;
        };
        mem.read(start, b).is_ok()
            && mem.read(end, a).is_ok()
            && code_hash(b.iter().chain(a.iter())) == self.hash
    }
}

/// FNV-1a.
pub fn code_hash<'a>(bytes: impl Iterator<Item = &'a u8>) -> u64 {
    bytes.fold(0xCBF2_9CE4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01B3)
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BytePatch {
    pub name: &'static str,
    pub protect_at: Rva,
    pub protect_len: usize,
    pub write_at: Rva,
    pub bytes: &'static [u8],
    pub around: Around,
}

// EXC-035 to EXC-038: Length and sign fixes in the game's own code.
pub const MEMORY_PATCHES: &[BytePatch] = &[
    BytePatch {
        name: "sl-com-error-1",
        protect_at: addr::SL_FIX_COM_ERROR_1,
        protect_len: 5,
        write_at: addr::SL_FIX_COM_ERROR_1,
        bytes: &[0x90; 5],
        around: Around::both(0x5866_198F_3698_E44A),
    },
    BytePatch {
        name: "sl-com-error-2",
        protect_at: addr::SL_FIX_COM_ERROR_2,
        protect_len: 5,
        write_at: addr::SL_FIX_COM_ERROR_2,
        bytes: &[0x90; 5],
        around: Around::both(0x2626_C2BE_205E_2A6C),
    },
    BytePatch {
        name: "readglob-movzx",
        protect_at: addr::READGLOB_MOVZX_PROTECT,
        protect_len: 4,
        write_at: addr::READGLOB_MOVZX_PATCH,
        bytes: &[0xB7],
        around: Around::both(0x0374_D23F_72E8_A451),
    },
    BytePatch {
        name: "cmd-tokenize",
        protect_at: addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        protect_len: 1,
        write_at: addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        bytes: &[0x2F],
        around: Around::both(0x03D7_8158_9346_5665),
    },
    BytePatch {
        name: "process-priority-1",
        protect_at: addr::PROCESS_PRIORITY_PATCH_1,
        protect_len: 4,
        write_at: addr::PROCESS_PRIORITY_PATCH_1,
        bytes: &[0x00, 0x80, 0x00, 0x00],
        around: Around {
            before: AROUND_MAX,
            after: 1,
            hash: 0x9571_CEFB_EA41_6CC9,
        },
    },
    BytePatch {
        name: "process-priority-2",
        protect_at: addr::PROCESS_PRIORITY_PATCH_2,
        protect_len: 4,
        write_at: addr::PROCESS_PRIORITY_PATCH_2,
        bytes: &[0x00, 0x80, 0x00, 0x00],
        around: Around {
            before: 1,
            after: AROUND_MAX,
            hash: 0x6180_E832_57E2_FFCF,
        },
    },
    BytePatch {
        name: "movzx-1",
        protect_at: addr::MOVZX_PATCH_1,
        protect_len: 1,
        write_at: addr::MOVZX_PATCH_1,
        bytes: &[0xB6],
        around: Around::both(0x7BD0_2270_ED54_C992),
    },
    BytePatch {
        name: "movzx-2",
        protect_at: addr::MOVZX_PATCH_2,
        protect_len: 1,
        write_at: addr::MOVZX_PATCH_2,
        bytes: &[0xB6],
        around: Around::both(0xDC77_71CF_00B9_CA6E),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_patches_in_source_order() {
        use addr::*;
        let want: [(Rva, usize, Rva, &[u8]); 8] = [
            (SL_FIX_COM_ERROR_1, 5, SL_FIX_COM_ERROR_1, &[0x90; 5]),
            (SL_FIX_COM_ERROR_2, 5, SL_FIX_COM_ERROR_2, &[0x90; 5]),
            (READGLOB_MOVZX_PROTECT, 4, READGLOB_MOVZX_PATCH, &[0xB7]),
            (
                CMD_TOKENIZE_STRING_INTERNAL_PATCH,
                1,
                CMD_TOKENIZE_STRING_INTERNAL_PATCH,
                &[0x2F],
            ),
            (
                PROCESS_PRIORITY_PATCH_1,
                4,
                PROCESS_PRIORITY_PATCH_1,
                &[0x00, 0x80, 0x00, 0x00],
            ),
            (
                PROCESS_PRIORITY_PATCH_2,
                4,
                PROCESS_PRIORITY_PATCH_2,
                &[0x00, 0x80, 0x00, 0x00],
            ),
            (MOVZX_PATCH_1, 1, MOVZX_PATCH_1, &[0xB6]),
            (MOVZX_PATCH_2, 1, MOVZX_PATCH_2, &[0xB6]),
        ];
        assert_eq!(MEMORY_PATCHES.len(), want.len());
        let names: Vec<&str> = MEMORY_PATCHES.iter().map(|p| p.name).collect();
        assert_eq!(
            names,
            [
                "sl-com-error-1",
                "sl-com-error-2",
                "readglob-movzx",
                "cmd-tokenize",
                "process-priority-1",
                "process-priority-2",
                "movzx-1",
                "movzx-2",
            ]
        );
        for (p, (protect, len, write, bytes)) in MEMORY_PATCHES.iter().zip(want) {
            assert_eq!(
                (p.protect_at, p.protect_len, p.write_at, p.bytes),
                (protect, len, write, bytes),
                "{}",
                p.name
            );
        }
    }

    #[test]
    fn every_write_is_inside_its_protected_range() {
        for p in MEMORY_PATCHES {
            let start = p.protect_at.0 as usize;
            let end = start + p.protect_len;
            let w = p.write_at.0 as usize;
            assert!(
                w >= start && w + p.bytes.len() <= end,
                "{:#X}",
                p.write_at.0
            );
        }
    }

    #[test]
    fn code_hash_is_fnv_1a() {
        assert_eq!(code_hash([].iter()), 0xCBF2_9CE4_8422_2325);
        assert_eq!(code_hash(b"a".iter()), 0xAF63_DC4C_8601_EC8C);
        assert_eq!(code_hash(b"foobar".iter()), 0x8594_4171_F739_67E8);
    }

    #[test]
    fn no_checked_code_is_written_by_another_patch_or_hook() {
        const JUMP: usize = 5;
        for p in MEMORY_PATCHES {
            let at = p.write_at.0 as usize;
            assert!(p.around.before > 0 && p.around.before <= AROUND_MAX);
            assert!(p.around.after > 0 && p.around.after <= AROUND_MAX);
            let start = at - p.around.before;
            let end = at + p.bytes.len() + p.around.after;
            let others = MEMORY_PATCHES
                .iter()
                .filter(|o| o.write_at != p.write_at)
                .map(|o| (o.write_at.0 as usize, o.bytes.len()));
            let hooks = addr::ALL
                .iter()
                .filter(|e| e.kind == addr::Kind::Hook)
                .map(|e| (e.rva.0 as usize, JUMP));
            for (w, len) in others.chain(hooks) {
                assert!(w >= end || w + len <= start, "{}: {w:#X}", p.name);
            }
        }
    }

    fn names_a_fastfile_signature_routine(name: &str) -> bool {
        const TOKENS: &[&str] = &["DB", "DBX", "FASTFILE", "XFILE", "AUTHLOAD", "SIGNATURE"];
        let mut tokens = name.split('_').map(str::to_ascii_uppercase);
        let words: Vec<String> = tokens.by_ref().collect();
        let has = |w: &str| words.iter().any(|t| t == w);
        TOKENS.iter().any(|t| has(t)) || (has("AUTH") && has("LOAD"))
    }

    #[test]
    fn the_fastfile_matcher_flags_the_routines_it_is_for() {
        for bad in [
            "DB_AUTH_LOAD_VALIDATE_SIGNATURE",
            "DBX_AUTHLOAD_VALIDATE_SIGNATURE_TRY",
            "DB_FASTFILE_VERIFY",
            "XFILE_CHECK",
            "VALIDATE_SIGNATURE",
            "auth_load_check",
        ] {
            assert!(names_a_fastfile_signature_routine(bad), "{bad}");
        }
        for ok in [
            "SYS_VERIFY_PACKET_CHECKSUM",
            "LIVE_IS_USER_SIGNED_IN_TO_DEMONWARE",
            "UI_MODEL_ALLOCATE_NODE",
            "ARXAN_READY_SIGNAL",
        ] {
            assert!(!names_a_fastfile_signature_routine(ok), "{ok}");
        }
    }

    const HOOKABLE_FASTFILE: &[&str] = &["FASTFILE_CHUNK_UNPACK"];

    #[test]
    fn no_patch_targets_fastfile_signature_routine() {
        for name in HOOKABLE_FASTFILE {
            assert!(addr::ALL.iter().any(|e| e.name == *name), "{name} is stale");
        }
        for e in addr::ALL {
            assert!(
                !names_a_fastfile_signature_routine(e.name) || HOOKABLE_FASTFILE.contains(&e.name),
                "{} names a fastfile signature routine",
                e.name
            );
        }
        for p in MEMORY_PATCHES {
            for rva in [p.protect_at, p.write_at] {
                assert!(
                    addr::ALL.iter().any(|e| e.rva == rva),
                    "patch site {:#X} is not named in addr::ALL",
                    rva.0
                );
            }
            let (start, end) = (p.protect_at.0, p.protect_at.0 + p.protect_len as u32);
            for e in addr::ALL.iter().filter(|e| (start..end).contains(&e.rva.0)) {
                assert!(!names_a_fastfile_signature_routine(e.name), "{}", e.name);
            }
        }
    }
}
