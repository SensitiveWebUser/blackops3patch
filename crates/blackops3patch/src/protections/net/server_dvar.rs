// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::config_dvars;

pub use game_data::netproto::dvar_flags::{
    CHEAT as F_CHEAT, INIT as F_INIT, LATCH as F_LATCH, ROM as F_ROM, SYSTEMINFO as F_SYSTEMINFO,
};

pub const PROTECTED: u32 = F_LATCH | F_ROM | F_INIT | F_CHEAT;

pub use game_data::caps::CONFIGSTRING_BUFFER_LEN;

/// True when `ptr` is in the configstring buffer, where only a server-driven write keeps its name.
pub const fn in_cs_buffer(ptr: usize, base: usize) -> bool {
    base != 0 && ptr >= base && ptr < base.saturating_add(CONFIGSTRING_BUFFER_LEN)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    Replicated,
    SystemInfo,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Origin {
    pub name_ptr: usize,
    pub return_to: usize,
    pub cs_base: usize,
    pub info_return: usize,
}

impl Origin {
    /// `None` for a local write.
    pub const fn route(self) -> Option<Route> {
        if self.info_return != 0 && self.return_to == self.info_return {
            return Some(Route::SystemInfo);
        }
        if in_cs_buffer(self.name_ptr, self.cs_base) {
            return Some(Route::Replicated);
        }
        None
    }
}

pub fn saved_at_quit(table: &[u8; config_dvars::SIZE], hash: u32) -> bool {
    table
        .as_chunks::<{ config_dvars::STRIDE }>()
        .0
        .iter()
        .any(|row| row.first_chunk() == Some(&hash.to_le_bytes()))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Target {
    pub flags: Option<u32>,
    pub saved: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ServerDvarWrite {
    pub route: Route,
    pub target: Target,
}

input_class! {
    pub enum ServerDvarClass {
        Protected => "server-dvar-protected",
        Create => "server-dvar-create",
        Persisted => "server-dvar-persisted",
    }
}

pub struct ServerDvar;

impl Protection for ServerDvar {
    const ID: &'static str = "NET-047";
    type Input<'a> = ServerDvarWrite;
    type Class = ServerDvarClass;

    fn switch() -> &'static Switch {
        &registry::NET_047
    }

    // NET-047: A server changing protected or saved game settings.
    fn inspect(w: &ServerDvarWrite) -> Option<Evidence<ServerDvarClass>> {
        let class = match w.target.flags {
            _ if w.target.saved => ServerDvarClass::Persisted,
            None => ServerDvarClass::Create,
            Some(f) if w.route == Route::SystemInfo && f & F_SYSTEMINFO != 0 => return None,
            Some(f) if f & PROTECTED != 0 => ServerDvarClass::Protected,
            Some(_) => return None,
        };
        Some(Evidence::of(class))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const ROUTES: [Route; 2] = [Route::Replicated, Route::SystemInfo];
    const CS: usize = 0x10_0000;
    const RET: usize = 0x5000;

    fn class(route: Route, flags: Option<u32>, saved: bool) -> Option<ServerDvarClass> {
        ServerDvar::inspect(&ServerDvarWrite {
            route,
            target: Target { flags, saved },
        })
        .map(|e| e.class)
    }

    fn origin(name_ptr: usize, return_to: usize) -> Origin {
        Origin {
            name_ptr,
            return_to,
            cs_base: CS,
            info_return: RET,
        }
    }

    fn table(rows: &[(usize, u32)]) -> [u8; config_dvars::SIZE] {
        let mut t = [0xEE; config_dvars::SIZE];
        for &(row, hash) in rows {
            let at = row * config_dvars::STRIDE;
            t[at..at + 4].copy_from_slice(&hash.to_le_bytes());
        }
        t
    }

    #[test]
    fn a_remote_write_to_a_protected_dvar_is_flagged() {
        for r in ROUTES {
            for f in [F_LATCH, F_ROM, F_INIT, F_CHEAT] {
                assert_eq!(class(r, Some(f), false), Some(ServerDvarClass::Protected));
            }
        }
    }

    #[test]
    fn a_remote_write_that_would_create_a_dvar_is_flagged() {
        for r in ROUTES {
            assert_eq!(class(r, None, false), Some(ServerDvarClass::Create));
        }
    }

    #[test]
    fn a_remote_write_to_an_ordinary_dvar_is_allowed() {
        for r in ROUTES {
            assert_eq!(class(r, Some(0), false), None);
            assert_eq!(class(r, Some(0x2 | 0x8), false), None);
        }
    }

    #[test]
    fn a_system_info_dvar_is_expected_only_on_its_own_route() {
        for f in [
            F_SYSTEMINFO,
            F_SYSTEMINFO | F_ROM,
            F_SYSTEMINFO | F_ROM | F_INIT,
        ] {
            assert_eq!(class(Route::SystemInfo, Some(f), false), None);
        }
        assert_eq!(
            class(Route::Replicated, Some(F_SYSTEMINFO | F_ROM), false),
            Some(ServerDvarClass::Protected)
        );
    }

    #[test]
    fn a_remote_write_to_a_saved_dvar_is_flagged_whatever_its_flags() {
        for r in ROUTES {
            for f in [None, Some(0), Some(F_LATCH), Some(F_SYSTEMINFO)] {
                assert_eq!(class(r, f, true), Some(ServerDvarClass::Persisted));
            }
        }
    }

    #[test]
    fn the_route_comes_from_the_name_or_the_return_address() {
        assert_eq!(origin(CS, 1).route(), Some(Route::Replicated));
        assert_eq!(origin(1, RET).route(), Some(Route::SystemInfo));
        for ret in [0, RET - 1, RET + 1] {
            assert_eq!(origin(1, ret).route(), None);
        }
        let unresolved = Origin {
            cs_base: 0,
            info_return: 0,
            ..origin(0, 0)
        };
        assert_eq!(unresolved.route(), None);
    }

    #[test]
    fn the_saved_table_is_matched_by_row_hash_only() {
        let t = table(&[(0, 7), (config_dvars::COUNT - 1, 9)]);
        assert!(saved_at_quit(&t, 7) && saved_at_quit(&t, 9));
        assert!(!saved_at_quit(&t, 8));
        let mut off_row = [0; config_dvars::SIZE];
        off_row[8..12].copy_from_slice(&7u32.to_le_bytes());
        assert!(!saved_at_quit(&off_row, 7));
    }

    #[test]
    fn in_cs_buffer_bounds() {
        let base = 0x1000;
        assert!(!in_cs_buffer(base - 1, base));
        assert!(in_cs_buffer(base, base));
        assert!(in_cs_buffer(base + CONFIGSTRING_BUFFER_LEN - 1, base));
        assert!(!in_cs_buffer(base + CONFIGSTRING_BUFFER_LEN, base));
        assert!(!in_cs_buffer(0x1000, 0));
        assert!(!in_cs_buffer(0, 0));
    }

    proptest! {
        #[test]
        fn net_047_passes_only_an_unsaved_dvar_the_server_may_set(
            flags in prop::option::of((any::<u32>(), any::<bool>()).prop_map(|(f, ordinary)| {
                if ordinary { f & !PROTECTED } else { f }
            })),
            saved: bool,
            info: bool,
        ) {
            let has = |bit| flags.is_some_and(|f| f & bit != 0);
            let protected = [F_LATCH, F_ROM, F_INIT, F_CHEAT].into_iter().any(has);
            let want = if saved {
                Some(ServerDvarClass::Persisted)
            } else if flags.is_none() {
                Some(ServerDvarClass::Create)
            } else if protected && !(info && has(F_SYSTEMINFO)) {
                Some(ServerDvarClass::Protected)
            } else {
                None
            };
            prop_assert_eq!(class(ROUTES[usize::from(info)], flags, saved), want);
        }
        #[test]
        fn in_cs_buffer_iff_the_offset_is_inside_it(
            base in prop_oneof![Just(0), 1..usize::MAX - 2 * CONFIGSTRING_BUFFER_LEN],
            offset in prop_oneof![
                0..2usize,
                CONFIGSTRING_BUFFER_LEN - 2..CONFIGSTRING_BUFFER_LEN + 2,
                0..2 * CONFIGSTRING_BUFFER_LEN,
            ],
            before: bool,
        ) {
            let ptr = if before { base.wrapping_sub(offset) } else { base + offset };
            let inside = base != 0
                && offset < CONFIGSTRING_BUFFER_LEN
                && (!before || offset == 0);
            prop_assert_eq!(in_cs_buffer(ptr, base), inside);
        }
        #[test]
        fn only_the_exact_return_address_or_the_buffer_makes_a_route(
            name_ptr in prop_oneof![any::<usize>(), CS - 2..CS + CONFIGSTRING_BUFFER_LEN + 2],
            return_to in prop_oneof![any::<usize>(), RET - 2..RET + 2],
        ) {
            let want = if return_to == RET {
                Some(Route::SystemInfo)
            } else if (CS..CS + CONFIGSTRING_BUFFER_LEN).contains(&name_ptr) {
                Some(Route::Replicated)
            } else {
                None
            };
            prop_assert_eq!(origin(name_ptr, return_to).route(), want);
        }
        #[test]
        fn an_unsaved_system_info_dvar_never_fires_on_its_route(flags: u32) {
            prop_assert_eq!(class(Route::SystemInfo, Some(flags | F_SYSTEMINFO), false), None);
        }
        #[test]
        fn a_saved_row_is_found_wherever_it_is(row in 0..config_dvars::COUNT, hash: u32) {
            prop_assert!(saved_at_quit(&table(&[(row, hash)]), hash));
        }
    }
}
