// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::addr::{self, Rva};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BytePatch {
    pub name: &'static str,
    pub protect_at: Rva,
    pub protect_len: usize,
    pub write_at: Rva,
    pub bytes: &'static [u8],
}

// EXC-035 to EXC-038: Length and sign fixes in the game's own code.
pub const MEMORY_PATCHES: &[BytePatch] = &[
    BytePatch {
        name: "sl-com-error-1",
        protect_at: addr::SL_FIX_COM_ERROR_1,
        protect_len: 5,
        write_at: addr::SL_FIX_COM_ERROR_1,
        bytes: &[0x90; 5],
    },
    BytePatch {
        name: "sl-com-error-2",
        protect_at: addr::SL_FIX_COM_ERROR_2,
        protect_len: 5,
        write_at: addr::SL_FIX_COM_ERROR_2,
        bytes: &[0x90; 5],
    },
    BytePatch {
        name: "readglob-movzx",
        protect_at: addr::READGLOB_MOVZX_PROTECT,
        protect_len: 4,
        write_at: addr::READGLOB_MOVZX_PATCH,
        bytes: &[0xB7],
    },
    BytePatch {
        name: "cmd-tokenize",
        protect_at: addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        protect_len: 1,
        write_at: addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        bytes: &[0x2F],
    },
    BytePatch {
        name: "process-priority-1",
        protect_at: addr::PROCESS_PRIORITY_PATCH_1,
        protect_len: 4,
        write_at: addr::PROCESS_PRIORITY_PATCH_1,
        bytes: &[0x00, 0x80, 0x00, 0x00],
    },
    BytePatch {
        name: "process-priority-2",
        protect_at: addr::PROCESS_PRIORITY_PATCH_2,
        protect_len: 4,
        write_at: addr::PROCESS_PRIORITY_PATCH_2,
        bytes: &[0x00, 0x80, 0x00, 0x00],
    },
    BytePatch {
        name: "movzx-1",
        protect_at: addr::MOVZX_PATCH_1,
        protect_len: 1,
        write_at: addr::MOVZX_PATCH_1,
        bytes: &[0xB6],
    },
    BytePatch {
        name: "movzx-2",
        protect_at: addr::MOVZX_PATCH_2,
        protect_len: 1,
        write_at: addr::MOVZX_PATCH_2,
        bytes: &[0xB6],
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
