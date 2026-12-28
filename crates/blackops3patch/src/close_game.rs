// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use windows_sys::Win32::System::Threading::{GetCurrentProcess, Sleep, TerminateProcess};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

const ASK_EVERY_S: u32 = 10;
pub const PATIENCE_S: u32 = 120;

/// Asks the way the window's X does, so the game saves and does not offer safe mode at its next
/// start. A dialog is never closed, since that answers it with Cancel, and a game that stays open is
/// ended, but never while it shows one.
pub fn close_game(patience_s: u32) {
    let mut second = 0;
    while second < patience_s {
        let now = crate::front::windows();
        if second.is_multiple_of(ASK_EVERY_S) {
            for w in now.game() {
                // SAFETY: the message carries no pointers; a stale window only fails.
                unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
            }
        }
        crate::front::uncover(&now);
        // SAFETY: no preconditions.
        unsafe { Sleep(1_000) };
        second = if now.has_dialog() { 1 } else { second + 1 };
    }
    logging::event(
        crate::journal::NOTE,
        format_args!(
            "the game stayed open for {patience_s} s after it was asked to close, ending it"
        ),
    );
    end_now();
}

/// Runs no exit handler and no DLL detach, so nothing can block it.
pub fn end_now() -> ! {
    loop {
        // SAFETY: our own process pseudo-handle.
        unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    }
}

#[cfg(test)]
mod tests;
