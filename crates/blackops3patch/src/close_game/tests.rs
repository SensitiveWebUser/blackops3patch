// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{PATIENCE_S, close_game};
use crate::front::{is_this_process, wide};
use crate::report::{UnknownBuildAnswer, ask_unknown_build};
use contracts::mods_answers::Answer;
use core::sync::atomic::{AtomicBool, Ordering};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW, GWLP_WNDPROC,
    GetForegroundWindow, GetMessageW, IDOK, IsIconic, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    SetForegroundWindow, SetWindowLongPtrW, WM_CLOSE, WM_COMMAND, WM_KEYDOWN, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};

const CASE: &str = "BO3P_CLOSE_CASE";
const CHILD: &str = "close_game::tests::child";
const ENTER: WPARAM = 0x0D;
const ESC: WPARAM = 0x1B;
const QUIT_BY_ITSELF: i32 = 41;
const NO_WINDOWS: i32 = 42;
const ANSWER_CLOSE: i32 = 43;
const ANSWER_PLAY: i32 = 44;
const ANSWER_NOT_SHOWN: i32 = 45;
const COVERED: i32 = 46;
const CAME_BACK: i32 = 47;
const REFUSED: i32 = 48;
const NEVER_COVERED: i32 = 49;

unsafe extern "system" fn game_window(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        std::process::exit(QUIT_BY_ITSELF);
    }
    // SAFETY: forwards the message this procedure was called with.
    unsafe { DefWindowProcW(w, msg, wp, lp) }
}

unsafe extern "system" fn busy_window(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if msg == WM_CLOSE && !ASKED.swap(true, Ordering::Relaxed) {
        return 0;
    }
    // SAFETY: forwards the message this procedure was called with.
    unsafe { game_window(w, msg, wp, lp) }
}

fn open_window() -> HWND {
    let class = wide("STATIC");
    // SAFETY: a system class with a NUL-terminated name; every other pointer may be null.
    let w = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            0,
            0,
            64,
            64,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null(),
        )
    };
    if w.is_null() {
        std::process::exit(NO_WINDOWS);
    }
    w
}

fn own_box() -> Option<HWND> {
    let (class, caption) = (wide("#32770"), wide(crate::report::CAPTION));
    // SAFETY: both names are NUL-terminated and outlive the call.
    let w = unsafe { FindWindowW(class.as_ptr(), caption.as_ptr()) };
    is_this_process(w).then_some(w)
}

/// Repeats the input until the box is gone, since one sent while it opens is lost.
fn answer_with(msg: u32, wp: WPARAM) {
    std::thread::spawn(move || {
        loop {
            if let Some(w) = own_box() {
                // SAFETY: a window of this process; the message carries no pointers.
                unsafe { PostMessageW(w, msg, wp, 0) };
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

fn answer_over_a_game(msg: u32, wp: WPARAM) {
    open_window();
    answer_with(msg, wp);
}

fn in_front() -> HWND {
    // SAFETY: no preconditions.
    unsafe { GetForegroundWindow() }
}

/// Opens a window that takes the keyboard once the box is up, and calls `then` if the box has it
/// back a second later and the window was not minimised.
fn game_over_the_box(then: fn()) -> std::sync::mpsc::Receiver<usize> {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        while own_box().is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(500));
        let game = open_window();
        // SAFETY: our own window.
        unsafe { SetForegroundWindow(game) };
        if in_front() != game {
            std::process::exit(NEVER_COVERED);
        }
        tell.send(game as usize).unwrap();
        let shown = Instant::now();
        let mut checked = false;
        // SAFETY: an all-zero MSG is valid.
        let mut m: MSG = unsafe { core::mem::zeroed() };
        loop {
            // SAFETY: `m` is a valid out-pointer.
            while unsafe { PeekMessageW(&mut m, core::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
                // SAFETY: the message comes from PeekMessageW.
                unsafe { DispatchMessageW(&m) };
            }
            if !checked && shown.elapsed() > Duration::from_secs(1) {
                checked = true;
                // SAFETY: our own window.
                if own_box() != Some(in_front()) || unsafe { IsIconic(game) } != 0 {
                    std::process::exit(COVERED);
                }
                then();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
    told
}

#[test]
fn child() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    match case.as_str() {
        "window" | "busy-window" => {
            let w = open_window();
            let procedure = if case == "window" {
                game_window as *const () as isize
            } else {
                busy_window as *const () as isize
            };
            // SAFETY: our own window, and a procedure that lives as long as the process.
            unsafe { SetWindowLongPtrW(w, GWLP_WNDPROC, procedure) };
            std::thread::spawn(|| close_game(PATIENCE_S));
            // SAFETY: an all-zero MSG is valid.
            let mut m: MSG = unsafe { core::mem::zeroed() };
            // SAFETY: `m` is a valid out-pointer and the message comes from GetMessageW.
            while unsafe { GetMessageW(&mut m, core::ptr::null_mut(), 0, 0) } > 0 {
                // SAFETY: as above.
                unsafe { DispatchMessageW(&m) };
            }
        }
        "covered" => {
            let game = game_over_the_box(|| answer_with(WM_COMMAND, IDOK as WPARAM));
            assert_eq!(
                ask_unknown_build("test"),
                UnknownBuildAnswer::PlayUnprotected
            );
            let game = game.recv().unwrap();
            while in_front() as usize != game {
                std::thread::sleep(Duration::from_millis(20));
            }
            std::process::exit(CAME_BACK);
        }
        "mod-question" => {
            let _game = game_over_the_box(|| answer_with(WM_KEYDOWN, ENTER));
            let answer = crate::lua::consent::live::sys::yes_no("test");
            assert_eq!(answer, Some(Answer::Deny));
            std::process::exit(REFUSED);
        }
        "no-window" => {
            assert!(crate::paths::create_data_dir());
            logging::install(crate::log_target());
            close_game(2)
        }
        "dialog" => {
            std::thread::spawn(|| {
                while own_box().is_none() {
                    std::thread::sleep(Duration::from_millis(50));
                }
                std::thread::spawn(|| close_game(2));
                std::thread::sleep(Duration::from_secs(5));
                answer_with(WM_COMMAND, IDOK as WPARAM);
            });
        }
        "x" => answer_over_a_game(WM_CLOSE, 0),
        "ok" => answer_over_a_game(WM_COMMAND, IDOK as WPARAM),
        "enter" => answer_over_a_game(WM_KEYDOWN, ENTER),
        "esc" => answer_over_a_game(WM_KEYDOWN, ESC),
        other => panic!("unknown case {other}"),
    }
    std::process::exit(match ask_unknown_build("test") {
        UnknownBuildAnswer::CloseGame => ANSWER_CLOSE,
        UnknownBuildAnswer::PlayUnprotected => ANSWER_PLAY,
        UnknownBuildAnswer::NotShown => ANSWER_NOT_SHOWN,
    });
}

/// Passes unchecked when this session cannot create windows.
fn expect(case: &str, want: i32) {
    if let Some(code) = run_exe(&std::env::current_exe().unwrap(), case) {
        assert_eq!(code, want, "{case}");
    }
}

/// One at a time: a window of another case could hold the keyboard. `None` when this session cannot
/// create windows.
fn run_exe(exe: &std::path::Path, case: &str) -> Option<i32> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut child = Command::new(exe)
        .args(["--exact", CHILD, "--nocapture"])
        .env(CASE, case)
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            if status.code() == Some(NO_WINDOWS) {
                assert!(std::env::var_os("CI").is_none(), "no window station");
                eprintln!("skipped: {case}: this session cannot create windows");
                return None;
            }
            return status.code();
        }
        if begun.elapsed() > Duration::from_secs(60) {
            let _ = child.kill();
            panic!("{case}: still running");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_game_with_a_window_quits_by_itself() {
    expect("window", QUIT_BY_ITSELF);
}

#[test]
fn a_game_that_misses_the_first_request_is_asked_again() {
    expect("busy-window", QUIT_BY_ITSELF);
}

#[test]
fn a_game_that_does_not_quit_is_ended_without_an_error_and_logged() {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.with_file_name(format!("close-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let own = dir.join("child.exe");
    std::fs::copy(&exe, &own).unwrap();
    let code = run_exe(&own, "no-window");
    let log = contracts::files::data_dir(&dir).join(contracts::files::TRACE_LOG);
    let log = std::fs::read_to_string(log).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(code, Some(0));
    assert!(log.contains("the game stayed open for 2 s"), "{log}");
}

#[test]
fn a_box_comes_back_over_a_game_that_starts_after_it_and_then_the_game_gets_the_keyboard() {
    expect("covered", CAME_BACK);
}

#[test]
fn a_question_about_a_mod_comes_back_over_the_game_and_enter_refuses() {
    expect("mod-question", REFUSED);
}

#[test]
fn a_question_on_screen_is_left_to_the_player_for_as_long_as_it_takes() {
    expect("dialog", ANSWER_PLAY);
}

#[test]
fn every_way_out_but_ok_closes_the_game() {
    for (case, want) in [
        ("x", ANSWER_CLOSE),
        ("esc", ANSWER_CLOSE),
        ("enter", ANSWER_CLOSE),
        ("ok", ANSWER_PLAY),
    ] {
        expect(case, want);
    }
}
