// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};

use crate::hooks::Hook;

pub type HksIoProcessOpenFn = unsafe extern "system" fn(
    *const c_char,
    *const c_char,
    *mut c_void,
    *mut c_void,
) -> *mut c_void;

pub static HKS_IO_PROCESS_OPEN_HOOK: Hook<HksIoProcessOpenFn> =
    Hook::new("hkHks_IoProcessOpen", game_data::addr::HKS_IO_PROCESS_OPEN);

#[cfg(windows)]
pub use sys::hk_hks_io_process_open;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::protections::steam::io_popen::io_popen;
    use crate::protections::{Decision, LiveTelemetry};

    // STEAM-036: Scripts starting programs through Lua's `io.popen`.
    pub unsafe extern "system" fn hk_hks_io_process_open(
        command: *const c_char,
        mode: *const c_char,
        allocator: *mut c_void,
        context: *mut c_void,
    ) -> *mut c_void {
        let Some(original) = HKS_IO_PROCESS_OPEN_HOOK.original() else {
            return core::ptr::null_mut();
        };
        if io_popen(&LiveTelemetry) == Decision::Block {
            return core::ptr::null_mut();
        }
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(command, mode, allocator, context) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::hooks::Slot;

        unsafe extern "system" fn echo(
            command: *const c_char,
            mode: *const c_char,
            allocator: *mut c_void,
            context: *mut c_void,
        ) -> *mut c_void {
            let args = [command as usize, mode as usize, context as usize];
            if args == [11, 12, 14] {
                allocator
            } else {
                core::ptr::null_mut()
            }
        }

        #[test]
        fn the_detour_forwards_the_call_and_its_result() {
            // SAFETY: the stand-in reads no pointer.
            let call = || unsafe {
                hk_hks_io_process_open(11 as *const _, 12 as *const _, 13 as *mut _, 14 as *mut _)
            };
            assert!(call().is_null(), "no original to run");
            // SAFETY: a function of the hook's own signature stands in for the trampoline.
            unsafe { HKS_IO_PROCESS_OPEN_HOOK.publish(echo as *mut c_void) };
            assert_eq!(call() as usize, 13);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Slot;

    #[test]
    fn the_hook_targets_the_launcher_and_is_not_protective() {
        assert_eq!(
            HKS_IO_PROCESS_OPEN_HOOK.target(),
            game_data::addr::HKS_IO_PROCESS_OPEN
        );
        assert!(!Slot::protective(&HKS_IO_PROCESS_OPEN_HOOK));
    }
}
