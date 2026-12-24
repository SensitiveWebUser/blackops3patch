// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::addr::{self, Game, Rva};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reg {
    Rcx,
    Rdx,
    Rsi,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RedirectAction {
    Jump { rip: Rva, zero_rax: bool },
    EmptyStringInto(Reg),
    ScriptRuntimeError { instance: u64 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Redirect {
    pub faults: &'static [Rva],
    pub action: RedirectAction,
}

const fn jump(rip: Rva, zero_rax: bool) -> RedirectAction {
    RedirectAction::Jump { rip, zero_rax }
}

pub const REDIRECTS: &[Redirect] = &[
    Redirect {
        faults: &[addr::KILLCAM_ANIM_CRASH],
        action: jump(addr::KILLCAM_ANIM_CRASH_RESUME, true),
    },
    Redirect {
        faults: &[addr::ZBARRIER_ATTACH_WEAPON_CRASH],
        action: jump(addr::ZBARRIER_ATTACH_WEAPON_CRASH_RESUME, true),
    },
    Redirect {
        faults: &[addr::ASM_SET_ANIMATION_RATE_CRASH],
        action: jump(addr::ASM_SET_ANIMATION_RATE_CRASH_RESUME, false),
    },
    Redirect {
        faults: &[addr::ORPHANED_THREAD_CRASH],
        action: jump(addr::ORPHANED_THREAD_CRASH_RESUME, false),
    },
    Redirect {
        faults: &[addr::CHARACTER_INDEX_CRASH],
        action: jump(addr::CHARACTER_INDEX_CRASH_RESUME, false),
    },
    Redirect {
        faults: &[addr::LUA_CRASH_1],
        action: jump(addr::LUA_CRASH_1_RIP, false),
    },
    Redirect {
        faults: &[addr::LUA_CRASH_2],
        action: RedirectAction::EmptyStringInto(Reg::Rdx),
    },
    Redirect {
        faults: &[addr::LUA_CRASH_3],
        action: RedirectAction::EmptyStringInto(Reg::Rsi),
    },
    Redirect {
        faults: &[addr::LUA_CRASH_4],
        action: RedirectAction::EmptyStringInto(Reg::Rcx),
    },
    Redirect {
        faults: &[addr::REDIRECT_ROW_10_FAULT],
        action: jump(addr::REDIRECT_ROW_10_RESUME, false),
    },
    Redirect {
        faults: &[addr::CLIENTFIELD_GSC_CRASH_9],
        action: jump(addr::CLIENTFIELD_GSC_CRASH_9_RESUME, false),
    },
    Redirect {
        faults: &[addr::CLIENTFIELD_CRASH_A_1, addr::CLIENTFIELD_CRASH_A_2],
        action: jump(addr::CLIENTFIELD_CRASH_A_RESUME, false),
    },
    Redirect {
        faults: &[addr::CLIENTFIELD_CRASH_B],
        action: jump(addr::CLIENTFIELD_CRASH_B_RESUME, false),
    },
    Redirect {
        faults: &[
            addr::CLIENTFIELD_CSC_CRASH_1,
            addr::CLIENTFIELD_CSC_CRASH_2,
            addr::CLIENTFIELD_CSC_CRASH_3,
        ],
        action: RedirectAction::ScriptRuntimeError { instance: 1 },
    },
    Redirect {
        faults: &[
            addr::CLIENTFIELD_GSC_CRASH_1,
            addr::CLIENTFIELD_GSC_CRASH_2,
            addr::CLIENTFIELD_GSC_CRASH_3,
            addr::CLIENTFIELD_GSC_CRASH_4,
            addr::CLIENTFIELD_GSC_CRASH_5,
            addr::CLIENTFIELD_GSC_CRASH_6,
            addr::CLIENTFIELD_GSC_CRASH_7,
            addr::CLIENTFIELD_GSC_CRASH_8,
        ],
        action: RedirectAction::ScriptRuntimeError { instance: 0 },
    },
    Redirect {
        faults: &[addr::ZNS_CRASH],
        action: jump(addr::ZNS_CRASH_RESUME, false),
    },
    Redirect {
        faults: &[addr::CG_GET_ENTITY_IMPACT_TYPE_CRASH],
        action: jump(addr::CG_GET_ENTITY_IMPACT_TYPE_CRASH_RESUME, true),
    },
    Redirect {
        faults: &[addr::DOBJ_GET_BONE_INDEX_CRASH],
        action: jump(addr::DOBJ_GET_BONE_INDEX_CRASH_RESUME, true),
    },
];

// EXC-001 to EXC-018: Known crash sites the game can continue from.
/// Index of the first row with a fault at `fault_addr`; an index because `REDIRECTS` is a
/// `const` and two uses need not share an address.
pub fn redirect_index(game: &Game, fault_addr: usize) -> Option<usize> {
    REDIRECTS
        .iter()
        .position(|r| r.faults.iter().any(|&f| game.addr(f) == fault_addr))
}

pub const CLIENTFIELD_DOES_NOT_EXIST: &core::ffi::CStr = c"Clientfield does not exist";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::addr::{self, Game};
    use contracts::game_build::GameBuild::September2026;

    const B: usize = 0x7FF6_1000_0000;
    const SEP: Game = Game {
        base: B,
        build: Some(September2026),
    };

    fn row_of(game: &Game, fault: usize) -> Option<usize> {
        redirect_index(game, fault)
    }

    #[test]
    fn eighteen_rows_with_their_pinned_faults_and_actions() {
        use RedirectAction::*;
        use addr::*;
        let want: [(&[Rva], RedirectAction); 18] = [
            (&[KILLCAM_ANIM_CRASH], jump(KILLCAM_ANIM_CRASH_RESUME, true)),
            (
                &[ZBARRIER_ATTACH_WEAPON_CRASH],
                jump(ZBARRIER_ATTACH_WEAPON_CRASH_RESUME, true),
            ),
            (
                &[ASM_SET_ANIMATION_RATE_CRASH],
                jump(ASM_SET_ANIMATION_RATE_CRASH_RESUME, false),
            ),
            (
                &[ORPHANED_THREAD_CRASH],
                jump(ORPHANED_THREAD_CRASH_RESUME, false),
            ),
            (
                &[CHARACTER_INDEX_CRASH],
                jump(CHARACTER_INDEX_CRASH_RESUME, false),
            ),
            (&[LUA_CRASH_1], jump(LUA_CRASH_1_RIP, false)),
            (&[LUA_CRASH_2], EmptyStringInto(Reg::Rdx)),
            (&[LUA_CRASH_3], EmptyStringInto(Reg::Rsi)),
            (&[LUA_CRASH_4], EmptyStringInto(Reg::Rcx)),
            (
                &[REDIRECT_ROW_10_FAULT],
                jump(REDIRECT_ROW_10_RESUME, false),
            ),
            (
                &[CLIENTFIELD_GSC_CRASH_9],
                jump(CLIENTFIELD_GSC_CRASH_9_RESUME, false),
            ),
            (
                &[CLIENTFIELD_CRASH_A_1, CLIENTFIELD_CRASH_A_2],
                jump(CLIENTFIELD_CRASH_A_RESUME, false),
            ),
            (
                &[CLIENTFIELD_CRASH_B],
                jump(CLIENTFIELD_CRASH_B_RESUME, false),
            ),
            (
                &[
                    CLIENTFIELD_CSC_CRASH_1,
                    CLIENTFIELD_CSC_CRASH_2,
                    CLIENTFIELD_CSC_CRASH_3,
                ],
                ScriptRuntimeError { instance: 1 },
            ),
            (
                &[
                    CLIENTFIELD_GSC_CRASH_1,
                    CLIENTFIELD_GSC_CRASH_2,
                    CLIENTFIELD_GSC_CRASH_3,
                    CLIENTFIELD_GSC_CRASH_4,
                    CLIENTFIELD_GSC_CRASH_5,
                    CLIENTFIELD_GSC_CRASH_6,
                    CLIENTFIELD_GSC_CRASH_7,
                    CLIENTFIELD_GSC_CRASH_8,
                ],
                ScriptRuntimeError { instance: 0 },
            ),
            (&[ZNS_CRASH], jump(ZNS_CRASH_RESUME, false)),
            (
                &[CG_GET_ENTITY_IMPACT_TYPE_CRASH],
                jump(CG_GET_ENTITY_IMPACT_TYPE_CRASH_RESUME, true),
            ),
            (
                &[DOBJ_GET_BONE_INDEX_CRASH],
                jump(DOBJ_GET_BONE_INDEX_CRASH_RESUME, true),
            ),
        ];
        assert_eq!(REDIRECTS.len(), want.len());
        for (i, (row, (faults, action))) in REDIRECTS.iter().zip(want).enumerate() {
            assert_eq!(row.faults, faults, "row {}", i + 1);
            assert_eq!(row.action, action, "row {}", i + 1);
        }
    }

    #[test]
    fn no_fault_rva_in_two_rows() {
        let mut seen = std::collections::BTreeMap::new();
        for (i, row) in REDIRECTS.iter().enumerate() {
            for f in row.faults {
                if let Some(prev) = seen.insert(f.0, i) {
                    panic!("{:#X} is in rows {} and {}", f.0, prev + 1, i + 1);
                }
            }
        }
    }

    #[test]
    fn redirect_for_matches_live_addresses() {
        assert_eq!(row_of(&SEP, B + 0x22D284D), Some(0));
        assert_eq!(
            row_of(&SEP, B + 0x22D2F0D),
            None,
            "an address near a row's fault is not a live fault"
        );
        assert_eq!(row_of(&SEP, B + 0x133EEB), Some(11));
        assert_eq!(row_of(&SEP, B + 0xC18CF5), Some(13));
        assert_eq!(row_of(&SEP, B + 0x1A602C7), Some(14));
        assert_eq!(row_of(&SEP, B + 0x11D2580), Some(16));
        assert_eq!(row_of(&SEP, 0xFFEE_DDCC_4433_2212), None);
        assert_eq!(row_of(&SEP, B), None);
    }

    #[test]
    fn rip_targets_resolve_through_the_base() {
        let RedirectAction::Jump { rip, .. } = REDIRECTS[0].action else {
            panic!()
        };
        assert_eq!(SEP.addr(rip), B + 0x22D31DE);
    }

    #[test]
    fn sentinels_and_message() {
        assert_eq!(CLIENTFIELD_DOES_NOT_EXIST, c"Clientfield does not exist");
    }
}
