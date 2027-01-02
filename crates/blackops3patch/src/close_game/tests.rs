// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{PATIENCE_S, close_game};
use crate::front::{is_this_process, wide};
use crate::report::{UnknownBuildAnswer, ask_unknown_build};
use crate::test_child::TestChild;
use contracts::mods_answers::Answer;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DispatchMessageW, FindWindowW, GWLP_WNDPROC, GetDlgItem, GetForegroundWindow,
    GetMessageW, IDOK, IDYES, IsIconic, MSG, PM_REMOVE, PeekMessageW, PostMessageW,
    SetForegroundWindow, SetWindowLongPtrW, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_KEYDOWN,
    WS_OVERLAPPEDWINDOW, WS_VISIBLE,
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
const ALLOWED: i32 = 50;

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
    let w = crate::test_window::open_window("STATIC", 0, WS_OVERLAPPEDWINDOW | WS_VISIBLE);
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

/// From now on, sends the message to this process's box whenever one is open.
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

fn has_button(w: HWND, button: i32) -> bool {
    // SAFETY: a stale window only fails.
    !unsafe { GetDlgItem(w, button) }.is_null()
}

fn click_yes_then_ok() {
    std::thread::spawn(move || {
        loop {
            if let Some(w) = own_box() {
                let button = if has_button(w, IDYES) { IDYES } else { IDOK };
                // SAFETY: a window of this process; the message carries no pointers.
                unsafe { PostMessageW(w, WM_COMMAND, button as WPARAM, 0) };
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

/// Clicks Yes at a box that has it, and waits for the box after it. Types Y and O at that box for two
/// seconds, sets the flag, then answers with `key`.
fn type_letters_then(key: WPARAM) -> Arc<AtomicBool> {
    let typed = Arc::new(AtomicBool::new(false));
    let done = Arc::clone(&typed);
    std::thread::spawn(move || {
        let first = loop {
            if let Some(w) = own_box().filter(|w| has_button(*w, IDYES) || has_button(*w, IDOK)) {
                break w;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if has_button(first, IDYES) {
            while own_box().is_none_or(|w| w == first) {
                // SAFETY: a stale window only fails; the message carries no pointers.
                unsafe { PostMessageW(first, WM_COMMAND, IDYES as WPARAM, 0) };
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(2) {
            for letter in *b"yYoO" {
                if let Some(w) = own_box() {
                    // SAFETY: a window of this process; the message carries no pointers.
                    unsafe { PostMessageW(w, WM_CHAR, WPARAM::from(letter), 0) };
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        done.store(true, Ordering::SeqCst);
        answer_with(WM_KEYDOWN, key);
    });
    typed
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
            // SAFETY: `m` is a valid out-pointer.
            while unsafe { GetMessageW(&mut m, core::ptr::null_mut(), 0, 0) } > 0 {
                // SAFETY: `m` is the message GetMessageW just filled.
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
            let answer = crate::report::yes_then_ok("test", "confirm");
            assert_eq!(answer, Some(Answer::Deny));
            std::process::exit(REFUSED);
        }
        "confirmed-library" => {
            open_window();
            click_yes_then_ok();
            let answer = crate::report::yes_then_ok("test", "confirm");
            assert_eq!(answer, Some(Answer::Allow));
            std::process::exit(ALLOWED);
        }
        "library-letters" => {
            open_window();
            let typed = type_letters_then(ESC);
            let answer = crate::report::yes_then_ok("test", "confirm");
            assert!(typed.load(Ordering::SeqCst), "a letter closed both boxes");
            assert_eq!(answer, None);
            std::process::exit(REFUSED);
        }
        "link-letters" => {
            open_window();
            let typed = type_letters_then(ENTER);
            let ok = crate::report::ok_cancel("test");
            assert!(typed.load(Ordering::SeqCst), "a letter closed the box");
            assert!(!ok);
            std::process::exit(REFUSED);
        }
        "link-ok" => {
            answer_over_a_game(WM_COMMAND, IDOK as WPARAM);
            assert!(crate::report::ok_cancel("test"));
            std::process::exit(ALLOWED);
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

/// Skips the case when this session cannot create windows. On CI that fails instead.
fn expect(case: &str, want: i32) {
    let _one = one_at_a_time();
    let mut child = TestChild::start(CHILD, CASE, case);
    let code = child.until(|c| c.try_wait()).code();
    if code == Some(NO_WINDOWS) {
        assert!(std::env::var_os("CI").is_none(), "no window station");
        eprintln!("skipped: {case}: this session cannot create windows");
        return;
    }
    assert_eq!(code, Some(want), "{case}");
}

fn one_at_a_time() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    crate::state::locked(&ONE)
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
    let _one = one_at_a_time();
    let mut child = TestChild::start_in_own_folder(CHILD, CASE, "no-window");
    let code = child.until(|c| c.try_wait()).code();
    let log = child.read(contracts::files::TRACE_LOG);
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
fn a_library_loads_only_after_yes_and_then_ok() {
    expect("confirmed-library", ALLOWED);
}

#[test]
fn letter_keys_cannot_confirm_a_library_and_esc_is_no_answer() {
    expect("library-letters", REFUSED);
}

#[test]
fn a_link_question_ignores_letter_keys_and_enter_refuses() {
    expect("link-letters", REFUSED);
}

#[test]
fn ok_allows_a_link() {
    expect("link-ok", ALLOWED);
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
