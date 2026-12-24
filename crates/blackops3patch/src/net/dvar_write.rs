// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::protections::Decision;
use crate::protections::net::server_dvar::{Origin, ServerDvarWrite, Target};
use core::ffi::c_char;
use game_data::addr::{self, Rva};

pub type DvarSetFromStringByNameFn =
    unsafe extern "system" fn(*const c_char, *const c_char, u8) -> usize;

pub fn origin_of(name: *const c_char, return_to: usize, at: impl Fn(Rva) -> usize) -> Origin {
    Origin {
        name_ptr: name as usize,
        return_to,
        cs_base: at(addr::CONFIGSTRING_BUFFER),
        info_return: at(addr::CL_SYSTEM_INFO_SET_RETURN),
    }
}

pub fn dvar_write_filter(
    origin: Origin,
    lookup: impl FnOnce() -> Option<Target>,
    gate: impl FnOnce(&ServerDvarWrite) -> Decision,
    original: impl FnOnce() -> usize,
    blocked: impl FnOnce() -> usize,
) -> usize {
    let Some(route) = origin.route() else {
        return original();
    };
    let Some(target) = lookup() else {
        return original();
    };
    let write = ServerDvarWrite {
        route,
        flags: target.flags.as_option(),
        saved: target.saved,
    };
    if gate(&write) == Decision::Block {
        return blocked();
    }
    original()
}

pub static DVAR_SET_FROM_STRING_BY_NAME: Hook<DvarSetFromStringByNameFn> = Hook::new(
    "hkDvar_SetFromStringByName",
    game_data::addr::DVAR_SET_FROM_STRING_BY_NAME,
)
.protective();

#[cfg(windows)]
pub use sys::hk_dvar_set_from_string_by_name;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::mem::ProbedMemory;
    use crate::protections::net::server_dvar::{DvarFlags, ServerDvar, saved_at_quit};
    use crate::protections::{LiveTelemetry, check, registry};
    use crate::state::GAME;
    use game_data::MemoryExt;

    type HashFn = unsafe extern "system" fn(*const c_char) -> u32;
    type FindVarFn = unsafe extern "system" fn(u32) -> usize;

    fn is_saved(hash: u32) -> bool {
        GAME.get()
            .and_then(|g| {
                ProbedMemory
                    .read_array(g.addr(addr::CONFIG_DVAR_TABLE))
                    .ok()
            })
            .is_some_and(|table| saved_at_quit(&table, hash))
    }

    fn resolve(name: *const c_char) -> Option<Target> {
        // SAFETY: the game's name-hash function, a plain function the setter's worker also calls.
        let hash = unsafe { game_fn::<HashFn>(addr::DVAR_NAME_HASH) }?;
        // SAFETY: the game's dvar lookup; it takes only the reader lock the setter takes anyway.
        let find = unsafe { game_fn::<FindVarFn>(addr::DVAR_FIND_VAR) }?;
        // SAFETY: `name` is the setter's NUL-terminated name argument.
        let hash = unsafe { hash(name) };
        // SAFETY: the lookup takes any hash.
        let dvar = unsafe { find(hash) };
        let flags = if dvar == 0 {
            DvarFlags::Missing
        } else {
            DvarFlags::Known(
                ProbedMemory
                    .u32(dvar.wrapping_add(game_data::layout::dvar::FLAGS))
                    .ok()?,
            )
        };
        Some(Target {
            flags,
            saved: is_saved(hash),
        })
    }

    crate::hooks::caller_aware_detour! {
        // NET-047: A server changing protected or saved game settings.
        pub fn hk_dvar_set_from_string_by_name(
            _name: *const c_char, _value: *const c_char, _create: u8
        ) -> usize => dvar_set_from_string_by_name
    }

    unsafe extern "system" fn dvar_set_from_string_by_name(
        name: *const c_char,
        value: *const c_char,
        create: u8,
        return_to: usize,
    ) -> usize {
        let Some(original) = DVAR_SET_FROM_STRING_BY_NAME.original() else {
            return 0;
        };
        dvar_write_filter(
            origin_of(name, return_to, |rva| GAME.get().map_or(0, |g| g.addr(rva))),
            || resolve(name),
            |w| check::<ServerDvar>(&registry::NET_047, w, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(name, value, create) },
            || 0,
        )
    }

    #[cfg(test)]
    mod tests {
        crate::hooks::caller_aware_detour! {
            fn echo_caller(_a: usize, _b: usize, _c: u8) -> usize => echo_body
        }

        unsafe extern "system" fn echo_body(a: usize, b: usize, c: u8, ret: usize) -> usize {
            assert_eq!((a, b, c), (1, 2, 3));
            ret
        }

        #[unsafe(naked)]
        unsafe extern "system" fn call_thunk(
            _a: usize,
            _b: usize,
            _c: u8,
            _after: *mut usize,
        ) -> usize {
            core::arch::naked_asm!(
                "push rbx",
                "sub rsp, 0x20",
                "mov rbx, r9",
                "call {thunk}",
                "2:",
                "lea rcx, [rip + 2b]",
                "mov [rbx], rcx",
                "add rsp, 0x20",
                "pop rbx",
                "ret",
                thunk = sym echo_caller,
            )
        }

        #[test]
        fn the_detour_passes_its_arguments_and_its_callers_return_address() {
            let mut after = 0usize;
            // SAFETY: the stub keeps the ABI and writes only `after`.
            let seen = unsafe { call_thunk(1, 2, 3, &mut after) };
            assert_ne!(after, 0);
            assert_eq!(seen, after);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::server_dvar::{DvarFlags, F_ROM, F_SYSTEMINFO, Route, ServerDvar};
    use crate::protections::{CountOnly, Lock, Mode, Stage, Switch, check};

    const BASE: usize = 0x10000;
    const INFO_RETURN: usize = 0x500;
    const ORIGINAL: usize = 1;
    const BLOCKED: usize = 0;

    fn known(flags: u32) -> Option<Target> {
        Some(Target {
            flags: DvarFlags::Known(flags),
            saved: false,
        })
    }

    const MISSING: Option<Target> = Some(Target {
        flags: DvarFlags::Missing,
        saved: false,
    });
    const SAVED: Option<Target> = Some(Target {
        flags: DvarFlags::Known(0),
        saved: true,
    });

    fn run_from(name_ptr: usize, return_to: usize, lookup: Option<Target>, mode: Mode) -> usize {
        let sw = Switch::new("NET-047", Stage::Beta, Mode::Enforce, Lock::Free);
        let _ = sw.set(mode);
        dvar_write_filter(
            Origin {
                name_ptr,
                return_to,
                cs_base: BASE,
                info_return: INFO_RETURN,
            },
            || lookup,
            |i| check::<ServerDvar>(&sw, i, &CountOnly),
            || ORIGINAL,
            || BLOCKED,
        )
    }

    fn run(name_ptr: usize, lookup: Option<Target>, mode: Mode) -> usize {
        run_from(name_ptr, 0, lookup, mode)
    }

    fn run_info(lookup: Option<Target>, mode: Mode) -> usize {
        run_from(1, INFO_RETURN, lookup, mode)
    }

    #[test]
    fn a_local_write_always_passes_without_a_lookup() {
        for (name, ret) in [(BASE - 1, 0), (0, 0), (1, INFO_RETURN - 1)] {
            assert_eq!(run_from(name, ret, known(F_ROM), Mode::Enforce), ORIGINAL);
            assert_eq!(run_from(name, ret, SAVED, Mode::Enforce), ORIGINAL);
        }
        let origin = Origin {
            name_ptr: 1,
            return_to: 2,
            cs_base: BASE,
            info_return: INFO_RETURN,
        };
        let r = dvar_write_filter(
            origin,
            || panic!("looked up a local write"),
            |_| Decision::Block,
            || ORIGINAL,
            || BLOCKED,
        );
        assert_eq!(r, ORIGINAL);
    }

    #[test]
    fn the_origin_of_a_write_tells_both_server_routes_from_a_local_one() {
        let at = |rva| match rva {
            addr::CONFIGSTRING_BUFFER => BASE,
            addr::CL_SYSTEM_INFO_SET_RETURN => INFO_RETURN,
            _ => panic!("resolved another address"),
        };
        let route = |name: usize, ret| origin_of(name as *const c_char, ret, at).route();
        assert_eq!(route(BASE, 1), Some(Route::Replicated));
        assert_eq!(route(1, INFO_RETURN), Some(Route::SystemInfo));
        assert_eq!(route(1, BASE), None);
        assert_eq!(route(INFO_RETURN, 1), None);
    }

    #[test]
    fn an_unresolved_dvar_passes_through() {
        assert_eq!(run(BASE, None, Mode::Enforce), ORIGINAL);
        assert_eq!(run_info(None, Mode::Enforce), ORIGINAL);
    }

    #[test]
    fn enforce_refuses_a_remote_protected_write() {
        for bad in [known(F_ROM), MISSING, SAVED] {
            assert_eq!(run(BASE, bad, Mode::Enforce), BLOCKED);
            assert_eq!(run(BASE + 0x20, bad, Mode::Enforce), BLOCKED);
            assert_eq!(run_info(bad, Mode::Enforce), BLOCKED);
        }
    }

    #[test]
    fn enforce_allows_a_remote_ordinary_write() {
        assert_eq!(run(BASE, known(0), Mode::Enforce), ORIGINAL);
        assert_eq!(run_info(known(0), Mode::Enforce), ORIGINAL);
        assert_eq!(
            run_info(known(F_SYSTEMINFO | F_ROM), Mode::Enforce),
            ORIGINAL
        );
    }

    #[test]
    fn observe_and_off_never_block() {
        for m in [Mode::Off, Mode::Observe] {
            for bad in [known(F_ROM), MISSING, SAVED] {
                assert_eq!(run(BASE, bad, m), ORIGINAL);
                assert_eq!(run_info(bad, m), ORIGINAL);
            }
        }
    }
}
