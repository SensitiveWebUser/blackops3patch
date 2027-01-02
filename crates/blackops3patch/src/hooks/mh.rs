// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct MhStatus(pub i32);

impl MhStatus {
    pub const OK: Self = Self(0);
    pub const ALREADY_INITIALIZED: Self = Self(1);
    pub const ENABLED: Self = Self(5);
}

#[cfg(windows)]
mod sys {
    use core::ffi::c_void;

    extern crate minhook as _;

    unsafe extern "system" {
        pub fn MH_Initialize() -> i32;
        pub fn MH_CreateHook(
            target: *mut c_void,
            detour: *mut c_void,
            original: *mut *mut c_void,
        ) -> i32;
        pub fn MH_EnableHook(target: *mut c_void) -> i32;
    }
}

#[cfg(windows)]
pub fn initialize() -> Result<(), MhStatus> {
    // SAFETY: MH_Initialize has no preconditions and is idempotent (ALREADY_INITIALIZED).
    let s = MhStatus(unsafe { sys::MH_Initialize() });
    if s == MhStatus::OK || s == MhStatus::ALREADY_INITIALIZED {
        Ok(())
    } else {
        Err(s)
    }
}

#[cfg(windows)]
pub struct MinHook;

#[cfg(windows)]
impl super::Engine for MinHook {
    unsafe fn create(
        &mut self,
        target: usize,
        detour: *mut core::ffi::c_void,
    ) -> Result<*mut core::ffi::c_void, MhStatus> {
        let mut original = core::ptr::null_mut();
        // SAFETY: per `Engine::create`'s contract; MinHook writes `original` only on success.
        let s = MhStatus(unsafe { sys::MH_CreateHook(target as *mut _, detour, &mut original) });
        if s == MhStatus::OK {
            Ok(original)
        } else {
            Err(s)
        }
    }

    fn enable_all(&mut self) -> Result<(), MhStatus> {
        // SAFETY: null enables every created hook, each valid per `Engine::create`'s contract.
        let s = MhStatus(unsafe { sys::MH_EnableHook(core::ptr::null_mut()) });
        if s == MhStatus::OK { Ok(()) } else { Err(s) }
    }

    fn enable(&mut self, target: usize) -> Result<(), MhStatus> {
        // SAFETY: enables only created hooks, each valid per `Engine::create`'s contract.
        let s = MhStatus(unsafe { sys::MH_EnableHook(target as *mut _) });
        if s == MhStatus::OK || s == MhStatus::ENABLED {
            Ok(())
        } else {
            Err(s)
        }
    }
}

#[cfg(windows)]
#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::{Engine, Hook, entry, install};
    use crate::test_child::TestChild;
    use core::ffi::c_void;
    use game_data::{Game, Rva};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_DECOMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualFree,
    };

    type Target = unsafe extern "system" fn() -> u32;

    const CASE: &str = "BO3P_MINHOOK_CASE";
    const PAGE: usize = 0x1000;
    const CHECKED: i32 = 41;

    struct FirstTargetGone(*mut c_void);

    impl Engine for FirstTargetGone {
        unsafe fn create(
            &mut self,
            target: usize,
            detour: *mut c_void,
        ) -> Result<*mut c_void, MhStatus> {
            // SAFETY: the caller keeps `Engine::create`'s contract, which is the same here.
            unsafe { MinHook.create(target, detour) }
        }
        fn enable_all(&mut self) -> Result<(), MhStatus> {
            // SAFETY: a page of this test's own allocation, which nothing uses again.
            assert_ne!(unsafe { VirtualFree(self.0, PAGE, MEM_DECOMMIT) }, 0);
            MinHook.enable_all()
        }
        fn enable(&mut self, target: usize) -> Result<(), MhStatus> {
            MinHook.enable(target)
        }
    }

    unsafe extern "system" fn detour() -> u32 {
        2
    }

    #[test]
    fn child() {
        if std::env::var(CASE).is_err() {
            return;
        }
        static GONE: Hook<Target> = Hook::new("hkGone", Rva(0));
        static LAST: Hook<Target> = Hook::new("hkLast", Rva(0x1000));
        const RETURN_1: [u8; 5] = [0x31, 0xC0, 0xFF, 0xC0, 0xC3];
        let kind = MEM_RESERVE | MEM_COMMIT;
        // SAFETY: fresh memory of this test's own.
        let base =
            unsafe { VirtualAlloc(core::ptr::null(), 2 * PAGE, kind, PAGE_EXECUTE_READWRITE) };
        assert!(!base.is_null());
        for page in 0..2 {
            // SAFETY: inside the two pages allocated above.
            unsafe {
                let at = base.cast::<u8>().add(page * PAGE);
                core::ptr::copy_nonoverlapping(RETURN_1.as_ptr(), at, RETURN_1.len());
            }
        }
        let game = Game {
            base: base as usize,
            build: None,
        };
        assert_eq!(initialize(), Ok(()));
        let entries = [
            entry(&GONE, detour as Target),
            entry(&LAST, detour as Target),
        ];
        // SAFETY: both targets are the functions written above, of the hooks' signature.
        let report = unsafe { install(&mut FirstTargetGone(base), &game, &entries) };
        assert_eq!((report.created, report.failed), (2, 0));
        assert!(matches!(report.enable, Some(Err(_))));
        let last = game.addr(Rva(0x1000));
        // SAFETY: the function written there has this signature.
        let call = unsafe { core::mem::transmute::<usize, Target>(last) };
        // SAFETY: it takes no arguments and is still mapped.
        assert_eq!(unsafe { call() }, 2, "the hook after the failed one runs");
        // SAFETY: the trampoline of that function.
        assert_eq!(unsafe { LAST.original().unwrap()() }, 1);
        assert_eq!(MinHook.enable(last), Ok(()), "enabled already");
        std::process::exit(CHECKED);
    }

    #[test]
    fn one_hook_that_will_not_enable_leaves_the_later_ones_on() {
        let status = TestChild::start("hooks::mh::tests::child", CASE, "first-target-gone")
            .until(|run| run.try_wait());
        assert_eq!(status.code(), Some(CHECKED));
    }
}
