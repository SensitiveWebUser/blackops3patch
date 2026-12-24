// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char};

use crate::hooks::Hook;
use crate::protections::{Telemetry, activity};

pub use game_data::netproto::msg_type::LAST as MESSAGE_TYPE_DEMO_STATE;

pub const INVALID: &CStr = c"invalid";

pub fn msg_type_name_is_invalid(index: i32) -> bool {
    !(-1..=MESSAGE_TYPE_DEMO_STATE).contains(&index)
}

pub fn report_print(t: &impl Telemetry) {
    activity::NET_009.acted(0, t);
}

pub fn report_msg_type_name(index: i32, t: &impl Telemetry) {
    activity::NET_010.count(activity::verdict(!msg_type_name_is_invalid(index), 0), t);
}

pub type PrintMessageFn = unsafe extern "system" fn();
pub type PrintDebugMessageFn = unsafe extern "system" fn() -> i32;
pub type GetMsgTypeNameFn = unsafe extern "system" fn(i32) -> *const c_char;

pub static GET_MSG_TYPE_NAME: Hook<GetMsgTypeNameFn> = Hook::new(
    "hkLobbyTypes_GetMsgTypeName",
    game_data::addr::LOBBY_TYPES_GET_MSG_TYPE_NAME,
)
.protective();
pub static PRINT_MESSAGE: Hook<PrintMessageFn> = Hook::new(
    "hkLobbyMsgRW_PrintMessage",
    game_data::addr::LOBBY_MSG_RW_PRINT_MESSAGE,
)
.protective();
pub static PRINT_DEBUG_MESSAGE: Hook<PrintDebugMessageFn> = Hook::new(
    "hkLobbyMsgRW_PrintDebugMessage",
    game_data::addr::LOBBY_MSG_RW_PRINT_DEBUG_MESSAGE,
)
.protective();

// NET-009: Lobby debug printers that walk peer messages.
pub unsafe extern "system" fn hk_print_message() {
    #[cfg(windows)]
    report_print(&crate::protections::LiveTelemetry);
}

// NET-009: Lobby debug printers that walk peer messages.
pub unsafe extern "system" fn hk_print_debug_message() -> i32 {
    #[cfg(windows)]
    report_print(&crate::protections::LiveTelemetry);
    0
}

// NET-010: Message type past the end of the name table.
pub unsafe extern "system" fn hk_get_msg_type_name(index: i32) -> *const c_char {
    #[cfg(windows)]
    report_msg_type_name(index, &crate::protections::LiveTelemetry);
    if msg_type_name_is_invalid(index) {
        return INVALID.as_ptr();
    }
    match GET_MSG_TYPE_NAME.original() {
        // SAFETY: trampoline call with the game's own argument, which is in the range it names.
        Some(original) => unsafe { original(index) },
        None => INVALID.as_ptr(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_msg_type_name_bounds() {
        assert!(msg_type_name_is_invalid(-2));
        assert!(msg_type_name_is_invalid(i32::MIN));
        assert!(!msg_type_name_is_invalid(-1));
        assert!(!msg_type_name_is_invalid(0));
        assert!(!msg_type_name_is_invalid(0x20));
        assert!(msg_type_name_is_invalid(0x21));
        assert!(msg_type_name_is_invalid(0x26));
        assert!(msg_type_name_is_invalid(0x7FFF_FFFF));
    }

    #[test]
    fn print_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = (activity::NET_009.take(), activity::NET_010.take());
        report_print(&t);
        assert_eq!(counts(&activity::NET_009), (1, 0, 1, 0));
        report_msg_type_name(3, &t);
        report_msg_type_name(0x21, &t);
        assert_eq!(counts(&activity::NET_010), (2, 1, 1, 0));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn neutralisers_do_nothing() {
        // SAFETY: neither touches any argument or game state.
        unsafe {
            hk_print_message();
            assert_eq!(hk_print_debug_message(), 0);
        }
        // SAFETY: out-of-range indices never reach the (unset) trampoline.
        let p = unsafe { hk_get_msg_type_name(0x21) };
        // SAFETY: points at the static literal.
        assert_eq!(unsafe { CStr::from_ptr(p) }, c"invalid");
    }
}
