// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg(windows)]
pub(crate) struct LiveEffects;

#[cfg(windows)]
impl crate::settings::SettingsEffects for LiveEffects {
    fn set_trace(&self, on: bool) {
        logging::set_enabled(on);
    }
    fn arxan_active(&self) -> bool {
        crate::state::ARXAN.active()
    }
    fn write_name_to_game(&self, name: &[u8]) {
        crate::lifecycle::live::game_writes::name_to_game(name);
    }
    fn now_ms(&self) -> u64 {
        crate::net::live::now_ms()
    }
    fn log(&self, level: logging::Level, line: core::fmt::Arguments<'_>) {
        logging::log!(level, "{line}");
    }
    fn apply_protections(&self, o: &contracts::protect::Overrides) {
        crate::protections::apply_overrides(
            crate::protections::registry::REGISTRY,
            o,
            &crate::protections::LiveTelemetry,
        );
    }
    fn configure_prs(&self, pass: Option<&[u8]>, now_ms: u64) -> netauth_engine::prs::Configure {
        netauth_engine::prs::PRS.configure(pass, now_ms)
    }
    fn set_dedicated_allowed(&self, on: bool) {
        crate::net::auth::dedicated::set_enabled(on);
    }
}

#[cfg(windows)]
mod sys {
    use crate::state::LIFECYCLE;
    use core::ffi::c_void;
    use windows_sys::Win32::Foundation::{HINSTANCE, TRUE};
    use windows_sys::core::BOOL;

    /// # Safety
    /// Callable from any thread except from inside `DllMain`.
    #[unsafe(no_mangle)]
    pub unsafe extern "C" fn blackops3patch_activate() {
        crate::panic::install_hook();
        #[cfg(not(feature = "devdump"))]
        crate::lifecycle::run_patching(&LIFECYCLE, &crate::lifecycle::live::Live);
        #[cfg(feature = "devdump")]
        crate::devdump::live::activate(&LIFECYCLE, &crate::lifecycle::live::Live);
    }

    #[allow(non_snake_case)]
    #[unsafe(no_mangle)]
    pub unsafe extern "system" fn DllMain(
        module: HINSTANCE,
        reason: u32,
        _reserved: *mut c_void,
    ) -> BOOL {
        if reason == windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH {
            // SAFETY: `module` is this DLL's handle from the loader. The result is ignored.
            unsafe { windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls(module) };
        }
        TRUE
    }
}
