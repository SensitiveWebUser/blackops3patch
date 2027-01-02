// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg(windows)]
#[test]
fn every_refused_version_text_buffer_is_counted() {
    use blackops3patch::game::misc_hooks::hk_system_info;
    use blackops3patch::protections::activity::STEAM_016;
    use core::ffi::c_char;
    use game_data::live::system_info::VERSION;

    logging::set_enabled(true);
    let mut out = [0x5A as c_char; 8];
    let out = out.as_mut_ptr();
    for (buf, len) in [(out, 0), (out, -1), (core::ptr::null_mut(), 8)] {
        // SAFETY: nothing is written to an empty or null buffer.
        assert_eq!(unsafe { hk_system_info(0, VERSION, buf, len) }, 0, "{len}");
        let seen = STEAM_016.take();
        assert_eq!((seen.checked(), seen.reasons[0]), (1, 1), "{len}");
    }
}
