// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetClassNameW, GetForegroundWindow, GetWindow, GetWindowThreadProcessId,
    HWND_TOPMOST, IsWindowVisible, MessageBoxW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetForegroundWindow, SetWindowPos,
};
use windows_sys::core::BOOL;

const EVERY: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Windows {
    game: [usize; 8],
    dialogs: [usize; 8],
}

impl Windows {
    pub fn has_dialog(&self) -> bool {
        self.dialogs.iter().any(|w| *w != 0)
    }

    pub fn game(&self) -> impl Iterator<Item = HWND> {
        self.game.iter().filter(|w| **w != 0).map(|w| *w as HWND)
    }
}

fn add(list: &mut [usize], w: HWND) {
    if let Some(free) = list.iter_mut().find(|slot| **slot == 0) {
        *free = w as usize;
    }
}

fn is_dialog(w: HWND) -> bool {
    let mut class = [0u16; 8];
    // SAFETY: `class` is writable for the length given; a stale window only fails.
    let n = unsafe { GetClassNameW(w, class.as_mut_ptr(), class.len() as i32) };
    class
        .iter()
        .take(n as usize)
        .copied()
        .eq("#32770".encode_utf16())
}

unsafe extern "system" fn visit(w: HWND, found: LPARAM) -> BOOL {
    // SAFETY: a stale window only fails.
    if !is_this_process(w) || unsafe { IsWindowVisible(w) } == 0 {
        return TRUE;
    }
    // SAFETY: `windows` passes a live `Windows` that nothing else uses during the call.
    let found = unsafe { &mut *(found as *mut Windows) };
    if is_dialog(w) {
        add(&mut found.dialogs, w);
    // SAFETY: a stale window only fails.
    } else if unsafe { GetWindow(w, GW_OWNER) }.is_null() {
        add(&mut found.game, w);
    }
    TRUE
}

/// This process's visible windows.
pub fn windows() -> Windows {
    let mut found = Windows::default();
    // SAFETY: the callback matches WNDENUMPROC, and `found` outlives the call.
    unsafe { EnumWindows(Some(visit), &raw mut found as LPARAM) };
    found
}

pub(crate) fn is_this_process(w: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: a null or stale window only fails; `pid` is a valid out-pointer.
    unsafe { GetWindowThreadProcessId(w, &mut pid) };
    // SAFETY: no preconditions.
    pid == unsafe { GetCurrentProcessId() }
}

fn raise(dialogs: &[usize]) {
    for &w in dialogs.iter().filter(|w| **w != 0) {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        // SAFETY: a stale window only fails.
        unsafe { SetWindowPos(w as HWND, HWND_TOPMOST, 0, 0, 0, 0, flags) };
        // SAFETY: a stale window only fails.
        unsafe { SetForegroundWindow(w as HWND) };
    }
}

/// Raises the dialogs if one of this process's other windows has the keyboard. Returns that window.
pub fn uncover(now: &Windows) -> Option<HWND> {
    // SAFETY: no preconditions.
    let front = unsafe { GetForegroundWindow() };
    if !now.has_dialog() || !is_this_process(front) || is_dialog(front) {
        return None;
    }
    raise(&now.dialogs);
    Some(front)
}

fn keep_in_front(done: &AtomicBool) {
    let mut game = None;
    let mut first = true;
    while !done.load(Ordering::Acquire) {
        let now = windows();
        game = uncover(&now).or(game).or_else(|| now.game().next());
        if first && now.has_dialog() {
            raise(&now.dialogs);
            first = false;
        }
        std::thread::park_timeout(EVERY);
    }
    // SAFETY: no preconditions.
    let front = unsafe { GetForegroundWindow() };
    if let Some(w) = game
        && (front.is_null() || is_this_process(front))
        && !windows().has_dialog()
    {
        // SAFETY: a stale window only fails.
        unsafe { SetForegroundWindow(w) };
    }
}

/// Keeps the box that `show` opens in front of a full-screen game that starts after it, then gives
/// the game the keyboard back. Never waits for its helper thread.
pub fn show_in_front<T>(show: impl FnOnce() -> T) -> T {
    let done = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&done);
    let keeper = std::thread::Builder::new().spawn(move || keep_in_front(&seen));
    let answer = show();
    done.store(true, Ordering::Release);
    if let Ok(k) = keeper {
        k.thread().unpark();
    }
    answer
}

/// A message box shown with [`show_in_front`]. Returns the button, or 0 if it was not shown.
pub fn message_box(text: &str, caption: &str, flags: u32) -> i32 {
    show_in_front(|| plain_box(text, caption, flags))
}

/// A message box for use inside [`show_in_front`]. Returns the button, or 0 if it was not shown.
pub fn plain_box(text: &str, caption: &str, flags: u32) -> i32 {
    let (text, caption) = (wide(text), wide(caption));
    // SAFETY: both strings are NUL-terminated and outlive the call; a null owner is allowed.
    unsafe {
        MessageBoxW(
            core::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            flags,
        )
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(core::iter::once(0)).collect()
}
