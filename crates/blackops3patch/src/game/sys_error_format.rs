// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char};

use crate::hooks::Hook;
use crate::protections::{CountWhileLogging, Evidence, input_class};

pub type SysErrorFn = unsafe extern "system" fn(*const c_char);

pub const LITERAL_TEXT_FORMAT: &CStr = c"%s";

input_class! {
    pub enum SysErrorFormatClass {
        ErrorTextAsFormat => "error-text-as-format",
    }
}

pub static SYS_ERROR: Hook<SysErrorFn> =
    Hook::new("hkSys_Error", game_data::addr::SYS_ERROR).protective();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ArgRegs {
    pub rcx: usize,
    pub rdx: usize,
}

/// `global == 0` never matches, so a null format is never re-issued.
pub fn is_global_error_message(fmt: usize, global: usize) -> bool {
    global != 0 && fmt == global
}

pub fn reissue_as_literal(regs: ArgRegs, literal_fmt: usize) -> ArgRegs {
    ArgRegs {
        rcx: literal_fmt,
        rdx: regs.rcx,
    }
}

pub type Globals = [Option<usize>; 2];

pub fn sys_error_route(
    regs: ArgRegs,
    globals: Globals,
    literal_fmt: usize,
    sanitize: impl FnOnce(Option<Evidence<SysErrorFormatClass>>) -> bool,
) -> ArgRegs {
    let hit = globals
        .iter()
        .flatten()
        .any(|&g| is_global_error_message(regs.rcx, g));
    let evidence = hit.then_some(Evidence {
        class: SysErrorFormatClass::ErrorTextAsFormat,
        value: None,
    });
    if sanitize(evidence) && hit {
        reissue_as_literal(regs, literal_fmt)
    } else {
        regs
    }
}

pub const RESOLVER_TELEMETRY: CountWhileLogging = CountWhileLogging;

#[cfg(windows)]
pub use sys::hk_sys_error;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_ptr;
    use crate::protections::{registry, sanitized};

    /// # Safety
    /// `saved` points at the two writable home slots of `rcx` and `rdx`.
    unsafe extern "system" fn sys_error_resolve(saved: *mut usize) -> usize {
        let Some(original) = SYS_ERROR.original() else {
            return 0;
        };
        // SAFETY: from this function's contract.
        let (rcx, rdx) = unsafe { (saved.read(), saved.add(1).read()) };
        let global = |rva| game_ptr(rva).map(|p| p.as_ptr() as usize);
        let out = sys_error_route(
            ArgRegs { rcx, rdx },
            [
                global(game_data::addr::COM_ERROR_MESSAGE),
                global(game_data::addr::SYS_ERROR_REQUESTED_MESSAGE),
            ],
            LITERAL_TEXT_FORMAT.as_ptr() as usize,
            |ev| sanitized(&registry::STEAM_030, ev, &RESOLVER_TELEMETRY),
        );
        // SAFETY: from this function's contract.
        unsafe {
            saved.write(out.rcx);
            saved.add(1).write(out.rdx);
        }
        original as usize
    }

    // STEAM-030: Server error text used as a format string.
    /// Variadic args can't be forwarded from Rust, so this thunk spills the argument registers,
    /// lets the resolver rewrite them, reloads and *jumps* to the trampoline with the caller's
    /// stack. `sub rsp, 0x68` realigns to 16; no unwind data (`panic = "abort"`).
    #[unsafe(naked)]
    pub unsafe extern "system" fn hk_sys_error(_fmt: *const c_char) {
        core::arch::naked_asm!(
            "mov [rsp + 0x08], rcx",
            "mov [rsp + 0x10], rdx",
            "mov [rsp + 0x18], r8",
            "mov [rsp + 0x20], r9",
            "sub rsp, 0x68",
            "movups [rsp + 0x20], xmm0",
            "movups [rsp + 0x30], xmm1",
            "movups [rsp + 0x40], xmm2",
            "movups [rsp + 0x50], xmm3",
            "lea rcx, [rsp + 0x70]",
            "call {resolve}",
            "movups xmm0, [rsp + 0x20]",
            "movups xmm1, [rsp + 0x30]",
            "movups xmm2, [rsp + 0x40]",
            "movups xmm3, [rsp + 0x50]",
            "add rsp, 0x68",
            "mov rcx, [rsp + 0x08]",
            "mov rdx, [rsp + 0x10]",
            "mov r8, [rsp + 0x18]",
            "mov r9, [rsp + 0x20]",
            "test rax, rax",
            "jz 2f",
            "jmp rax",
            "2:",
            "ret",
            resolve = sym sys_error_resolve,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::{
        CountOnly, InputClass, Lock, Mode, Stage, Switch, registry, sanitized,
    };
    use proptest::prelude::*;

    const GLOBAL: usize = 0x7FF6_1000;
    const REQUESTED: usize = 0x7FF6_3000;
    const BOTH: Globals = [Some(GLOBAL), Some(REQUESTED)];
    const LITERAL: usize = 0x7FF6_2000;
    const OTHER_ARG: usize = 0x55;

    fn route(fmt: usize, globals: Globals, mode: Mode) -> ArgRegs {
        let sw = Switch::new("STEAM-030", Stage::Beta, Mode::Enforce, Lock::Free);
        let _ = sw.set(mode);
        sys_error_route(
            ArgRegs {
                rcx: fmt,
                rdx: OTHER_ARG,
            },
            globals,
            LITERAL,
            |ev| sanitized(&sw, ev, &CountOnly),
        )
    }

    #[test]
    fn is_global_error_message_table() {
        for (fmt, global, want) in [
            (GLOBAL, GLOBAL, true),
            (GLOBAL + 1, GLOBAL, false),
            (GLOBAL - 1, GLOBAL, false),
            (LITERAL, GLOBAL, false),
            (0, GLOBAL, false),
            (0, 0, false),
            (GLOBAL, 0, false),
        ] {
            assert_eq!(is_global_error_message(fmt, global), want, "{fmt:#x}");
        }
    }

    #[test]
    fn reissue_moves_the_text_to_the_first_argument() {
        let out = reissue_as_literal(
            ArgRegs {
                rcx: GLOBAL,
                rdx: OTHER_ARG,
            },
            LITERAL,
        );
        assert_eq!(
            out,
            ArgRegs {
                rcx: LITERAL,
                rdx: GLOBAL
            }
        );
    }

    #[test]
    fn the_global_as_format_is_reissued_under_enforce() {
        assert_eq!(
            route(GLOBAL, BOTH, Mode::Enforce),
            ArgRegs {
                rcx: LITERAL,
                rdx: GLOBAL
            }
        );
    }

    #[test]
    fn any_other_format_is_forwarded_unchanged() {
        let same = ArgRegs {
            rcx: LITERAL + 0x40,
            rdx: OTHER_ARG,
        };
        assert_eq!(route(same.rcx, BOTH, Mode::Enforce), same);
    }

    #[test]
    fn the_off_thread_re_raise_is_reissued_too() {
        let want = ArgRegs {
            rcx: LITERAL,
            rdx: REQUESTED,
        };
        assert_eq!(route(REQUESTED, BOTH, Mode::Enforce), want);
        assert_eq!(
            route(REQUESTED, [None, Some(REQUESTED)], Mode::Enforce),
            want
        );
        for fmt in [REQUESTED - 1, REQUESTED + 1] {
            assert_eq!(route(fmt, BOTH, Mode::Enforce).rcx, fmt);
        }
        assert_eq!(
            route(REQUESTED, [Some(GLOBAL), None], Mode::Enforce).rcx,
            REQUESTED
        );
    }

    #[test]
    fn an_unresolved_global_forwards_unchanged() {
        let same = ArgRegs {
            rcx: GLOBAL,
            rdx: OTHER_ARG,
        };
        assert_eq!(route(GLOBAL, [None, None], Mode::Enforce), same);
    }

    #[test]
    fn off_and_observe_forward_unchanged() {
        let same = ArgRegs {
            rcx: GLOBAL,
            rdx: OTHER_ARG,
        };
        assert_eq!(route(GLOBAL, BOTH, Mode::Off), same);
        assert_eq!(route(GLOBAL, BOTH, Mode::Observe), same);
    }

    #[test]
    fn evidence_is_given_only_for_the_global() {
        let mut seen = None;
        let _ = sys_error_route(
            ArgRegs {
                rcx: LITERAL,
                rdx: 0,
            },
            BOTH,
            LITERAL,
            |ev| {
                seen = Some(ev.is_some());
                true
            },
        );
        assert_eq!(seen, Some(false));
        let _ = sys_error_route(
            ArgRegs {
                rcx: GLOBAL,
                rdx: 0,
            },
            BOTH,
            LITERAL,
            |ev| {
                seen = Some(ev.is_some());
                true
            },
        );
        assert_eq!(seen, Some(true));
    }

    #[test]
    fn literal_format_is_one_string_conversion() {
        assert_eq!(LITERAL_TEXT_FORMAT.to_bytes(), b"%s");
    }

    #[test]
    fn sys_error_format_reports_activity() {
        use crate::protections::activity::STEAM_030;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = STEAM_030.take();
        for fmt in [LITERAL, GLOBAL] {
            let _ = sys_error_route(
                ArgRegs {
                    rcx: fmt,
                    rdx: OTHER_ARG,
                },
                BOTH,
                LITERAL,
                |ev| sanitized(&registry::STEAM_030, ev, &t),
            );
        }
        assert_eq!(counts(&STEAM_030), (2, 1, 1, 0));
    }

    #[test]
    fn class_name_is_error_text_as_format() {
        assert_eq!(
            SysErrorFormatClass::ErrorTextAsFormat.name(),
            "error-text-as-format"
        );
    }

    #[test]
    fn steam_030_switch_matches_id() {
        assert_eq!(registry::STEAM_030.id(), "STEAM-030");
    }

    #[test]
    fn the_registered_switch_reissues_the_global() {
        let out = sys_error_route(
            ArgRegs {
                rcx: GLOBAL,
                rdx: OTHER_ARG,
            },
            BOTH,
            LITERAL,
            |ev| sanitized(&registry::STEAM_030, ev, &CountOnly),
        );
        assert_eq!(
            out,
            ArgRegs {
                rcx: LITERAL,
                rdx: GLOBAL
            }
        );
    }

    proptest! {
        #[test]
        fn steam_030_route_never_panics(
            rcx in any::<usize>(),
            rdx in any::<usize>(),
            globals in any::<Globals>(),
            literal in any::<usize>(),
            apply in any::<bool>(),
        ) {
            let regs = ArgRegs { rcx, rdx };
            let out = sys_error_route(regs, globals, literal, |_| apply);
            let hit = apply && globals.iter().flatten().any(|&g| g != 0 && g == rcx);
            if hit {
                prop_assert_eq!(out, reissue_as_literal(regs, literal));
            } else {
                prop_assert_eq!(out, regs);
            }
        }
    }
}
