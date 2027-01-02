// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

pub const CAPTION: &str = "BlackOps3Patch";

pub const TEXT_MAX: usize = 1023;

pub const FATAL_SCRIPT_TEXT: &str = "Unfortunately, a fatal script error has occurred in Black Ops III. The error has been recorded in steamapps/common/Call of Duty Black Ops III/blackops3patch/crash.log.";
pub const FATAL_SCRIPT_UNRECORDED_TEXT: &str = "Unfortunately, a fatal script error has occurred in Black Ops III. The error could not be recorded: crash.log in the blackops3patch folder in the game folder could not be written.\n\nThe game's own message was: ";
pub const FATAL_SCRIPT_CAPTION: &str = "Fatal Script Error";

const UNSUPPORTED_HEAD: &str = "BlackOps3Patch does not know this version of Black Ops III, so you are NOT protected. The game was probably updated.\n\nCheck for a new version of BlackOps3Patch. This version supports: ";
const UNSUPPORTED_CHOICE: &str = "Do you want to play without protection?\n\nCancel, or closing this box: close the game (recommended, can take 2 minutes).\nOK: play unprotected. Do not play online.";
const SUPPORTED_HEAD: &str = "BlackOps3Patch is NOT protecting this game: it could not start.\n\nClose the game and try again. If this comes back, open the BlackOps3Patch installer and choose Repair. Until then, do not play online.\n\nReason: ";
const IDS_HEAD: &str = "Please include these values in any report:\n";

pub const HOOKING_FAILURE_TEXT: &str = "BlackOps3Patch is NOT protecting this game: it could not start, so nothing was changed in the game.\n\nClose the game, restart the PC and try again. If this comes back, open the BlackOps3Patch installer and choose Repair, and check whether antivirus or another game tool is blocking it. Until then, do not play online.";

// EXC-029: Game builds the patch does not know.
pub fn install_failure_text(
    supported_build: bool,
    reason: &str,
    ids: Option<pe::HeaderIds>,
) -> String {
    let (ts, size, entry) = ids.map_or((0, 0, 0), |h| {
        (h.time_date_stamp, h.size_of_image, h.entry_point)
    });
    let lines = contracts::game_build::build_report_lines(ts, size, entry);
    let mut text = if supported_build {
        format!("{SUPPORTED_HEAD}{reason}\n\n{IDS_HEAD}{lines}")
    } else {
        let versions = contracts::game_build::supported_versions();
        format!("{UNSUPPORTED_HEAD}{versions}.\n\n{UNSUPPORTED_CHOICE}\n\n{IDS_HEAD}{lines}")
    };
    text.truncate(text.floor_char_boundary(TEXT_MAX));
    text
}

/// `message` is the game's or a mod's own text. It is shown only when `crash.log` does not have it.
pub fn fatal_script_text(recorded: bool, message: &[u8]) -> String {
    if recorded {
        return FATAL_SCRIPT_TEXT.to_owned();
    }
    let shown = String::from_utf8_lossy(message).replace(char::is_control, " ");
    let mut text = format!("{FATAL_SCRIPT_UNRECORDED_TEXT}{shown}");
    text.truncate(text.floor_char_boundary(TEXT_MAX));
    text
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownBuildAnswer {
    CloseGame,
    PlayUnprotected,
    NotShown,
}

/// Takes the button of an OK/Cancel box, where X and Esc answer Cancel.
pub fn unknown_build_answer(button: i32) -> UnknownBuildAnswer {
    const OK: i32 = 1;
    const CANCEL: i32 = 2;
    match button {
        OK => UnknownBuildAnswer::PlayUnprotected,
        CANCEL => UnknownBuildAnswer::CloseGame,
        _ => UnknownBuildAnswer::NotShown,
    }
}

pub fn closes_game(supported_build: bool, answer: UnknownBuildAnswer) -> bool {
    !supported_build && answer == UnknownBuildAnswer::CloseGame
}

impl fmt::Display for UnknownBuildAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::CloseGame => "install: unknown game version, the player closed the game",
            Self::PlayUnprotected => "install: unknown game version, the player plays unprotected",
            Self::NotShown => "install: unknown game version, the box could not be shown",
        })
    }
}

pub struct FailureLogLine {
    pub supported_build: bool,
    pub ids: Option<pe::HeaderIds>,
}

impl fmt::Display for FailureLogLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.ids {
            Some(h) => write!(
                f,
                "arxan: patches NOT applied ({}). TimeDateStamp={:08X} SizeOfImage={:08X} EntryPoint={:08X}",
                if self.supported_build {
                    "supported build"
                } else {
                    "UNSUPPORTED BUILD"
                },
                h.time_date_stamp,
                h.size_of_image,
                h.entry_point
            ),
            None => f.write_str("arxan: patches NOT applied - no readable PE header"),
        }
    }
}

pub const STEAM_SWAPS_NAME: &str = "Steam interface replacements";
pub const EXCEPTION_HOOK_NAME: &str = "exception handler";
pub const IAT_HOOK_NAME: &str = "IsProcessorFeaturePresent fast-fail hook";

pub const WATCHER_NAME: &str = "settings watcher (settings you change need a game restart)";

pub const CONF_UNREADABLE_TEXT: &str = "BlackOps3Patch cannot read its settings file, so online play is off until it can. That includes games with other PCs on your local network. Campaign, offline and split-screen play still work, with the default settings.\n\nClose the program that is using the file, or restart the game. BlackOps3Patch keeps trying: as soon as it can read the file, it uses your settings and online play works again. If you use Hear voice chat or No DLLs from network locations, restart the game after that.\n\nThe file is blackops3patch.conf, in the blackops3patch folder in the game folder. If this comes back, check that your account may read it.";

pub const CONF_UNREADABLE_BLOCKED_TEXT: &str = "BlackOps3Patch cannot read its settings file, so it is using the default settings.\n\nClose the program that is using the file, or restart the game. BlackOps3Patch keeps trying, and uses your settings as soon as it can read the file. If you use Hear voice chat or No DLLs from network locations, restart the game after that.\n\nThe file is blackops3patch.conf, in the blackops3patch folder in the game folder. If this comes back, check that your account may read it.";

/// `online_waits` is false when online play is blocked for another reason as well.
pub fn conf_unreadable_text(online_waits: bool) -> &'static str {
    if online_waits {
        CONF_UNREADABLE_TEXT
    } else {
        CONF_UNREADABLE_BLOCKED_TEXT
    }
}

pub const DEGRADED_HEAD: &str = "BlackOps3Patch is running, but some of its protections could not be installed, so the game is less protected than usual:\n\n";
const DEGRADED_TAIL: &str = "\n\nThe game keeps running. If this happens every time, please report it and include blackops3patch.log from the blackops3patch folder in the game folder.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthDown {
    Hooks(crate::hooks::MissingHooks),
    Filters(usize),
    Steam,
    Worker,
    Settings,
}

impl From<crate::hooks::MissingHooks> for AuthDown {
    fn from(m: crate::hooks::MissingHooks) -> Self {
        AuthDown::Hooks(m)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DegradedSummary {
    names: Vec<&'static str>,
    peer_auth: Option<AuthDown>,
}

impl DegradedSummary {
    pub fn protective_names(&self) -> &[&'static str] {
        &self.names
    }

    pub fn with_peer_auth_unavailable(
        base: Option<DegradedSummary>,
        missing: impl Into<AuthDown>,
    ) -> DegradedSummary {
        let mut s = base.unwrap_or_default();
        s.peer_auth = Some(missing.into());
        s
    }

    pub fn with_patches_missing(
        base: Option<DegradedSummary>,
        patches: Vec<&'static str>,
    ) -> Option<DegradedSummary> {
        if patches.is_empty() {
            return base;
        }
        let mut s = base.unwrap_or_default();
        s.names.extend(patches);
        Some(s)
    }

    #[cfg(test)]
    pub fn peer_auth_unavailable(&self) -> Option<AuthDown> {
        self.peer_auth
    }
}

pub const PEER_AUTH_UNAVAILABLE_TEXT: &str = "Online play is blocked this session, including games with other PCs on your local network. A protection that keeps other players' traffic from harming your game could not be installed, so BlackOps3Patch refuses traffic from other players instead of leaving you unprotected. Campaign, offline and split-screen play still work, and the network password is not used. If the protection that failed is the network receive filter itself, some network traffic may still reach the game. Restarting the game may help.";

pub const PEER_AUTH_WORKER_TEXT: &str = "Online play is blocked this session, including games with other PCs on your local network. The handshake worker that sets up secure connections with other players failed to start, so BlackOps3Patch refuses traffic from other players instead of leaving you unprotected. Campaign, offline and split-screen play still work, and the network password is not used. Restarting the game may help.";

pub const PEER_AUTH_SETTINGS_TEXT: &str = "Online play is blocked this session, including games with other PCs on your local network. BlackOps3Patch could not read its settings file and cannot try again, so it refuses traffic from other players instead of playing without your settings. Campaign, offline and split-screen play still work, with the default settings. Close the program that is using blackops3patch.conf, then restart the game.";

fn peer_auth_text(why: AuthDown) -> &'static str {
    match why {
        AuthDown::Worker => PEER_AUTH_WORKER_TEXT,
        AuthDown::Settings => PEER_AUTH_SETTINGS_TEXT,
        AuthDown::Hooks(_) | AuthDown::Filters(_) | AuthDown::Steam => PEER_AUTH_UNAVAILABLE_TEXT,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeerAuthUnavailableLine(pub AuthDown);

impl fmt::Display for PeerAuthUnavailableLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "install: peer authentication unavailable ({})",
            AuthDownReason(self.0)
        )
    }
}

pub struct AuthDownReason(pub AuthDown);

impl fmt::Display for AuthDownReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            AuthDown::Hooks(m) => write!(
                f,
                "{} of {} auth hooks not running",
                m.count(),
                crate::hooks::AUTH_SET.len()
            ),
            AuthDown::Filters(n) => write!(
                f,
                "{n} of {} remote-input protections not running",
                crate::hooks::ONLINE_FILTERS
            ),
            AuthDown::Steam => f.write_str("steam interface replacements not installed"),
            AuthDown::Worker => f.write_str("handshake worker not started"),
            AuthDown::Settings => f.write_str("settings file not read"),
        }
    }
}

impl fmt::Display for DegradedSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "install: running without protections: {}",
            self.names.join(", ")
        )
    }
}

/// `None` for a complete install. Cosmetic hooks never count, nor the IAT hook when `exc` is false.
pub fn degraded_summary(
    h: &crate::hooks::Report,
    steam: bool,
    iat: bool,
    exc: bool,
) -> Option<DegradedSummary> {
    let mut names: Vec<&'static str> = h.not_live().collect();
    if !steam {
        names.push(STEAM_SWAPS_NAME);
    }
    if !exc {
        names.push(EXCEPTION_HOOK_NAME);
    } else if !iat {
        names.push(IAT_HOOK_NAME);
    }
    (!names.is_empty()).then_some(DegradedSummary {
        names,
        peer_auth: None,
    })
}

pub fn degraded_text(s: &DegradedSummary) -> String {
    let mut sections = Vec::new();
    if let Some(why) = s.peer_auth {
        sections.push(peer_auth_text(why).to_owned());
    }
    if !s.names.is_empty() {
        sections.push(format!("{DEGRADED_HEAD}{}", s.names.join(", ")));
    }
    format!("{}{DEGRADED_TAIL}", sections.join("\n\n"))
}

enum Notice {
    Empty,
    Pending(DegradedSummary),
    Done,
}

static NOTICE: std::sync::Mutex<Notice> = std::sync::Mutex::new(Notice::Empty);

/// Stores the summary to show later, replacing one not shown yet. Ignored once one was taken.
pub fn queue_degraded_notice(s: DegradedSummary) {
    let mut n = crate::state::locked(&NOTICE);
    if !matches!(*n, Notice::Done) {
        *n = Notice::Pending(s);
    }
}

pub fn take_degraded_notice() -> Option<DegradedSummary> {
    match core::mem::replace(&mut *crate::state::locked(&NOTICE), Notice::Done) {
        Notice::Pending(s) => Some(s),
        Notice::Empty | Notice::Done => None,
    }
}

#[cfg(windows)]
pub fn show_degraded_notice() {
    if let Some(s) = take_degraded_notice() {
        spawn_warning_box(degraded_text(&s));
    }
}

#[cfg(windows)]
pub fn show_degraded_notice_here() {
    if let Some(s) = take_degraded_notice() {
        show_warning_box(&degraded_text(&s));
    }
}

#[cfg(windows)]
pub fn show_conf_unreadable(online_waits: bool) {
    spawn_warning_box(conf_unreadable_text(online_waits).to_owned());
}

#[cfg(windows)]
pub(crate) fn spawn_warning_box(text: String) {
    let spawned = std::thread::Builder::new()
        .name(String::from("blackops3patch-notice"))
        .spawn(move || show_warning_box(&text));
    if let Err(e) = spawned {
        logging::warn!("install: a warning box was not shown ({e})");
    }
}

#[cfg(windows)]
pub fn show_warning_box(text: &str) {
    show_box(text, sys::DEGRADED_FLAGS);
}

#[cfg(windows)]
fn show_box(text: &str, flags: u32) -> i32 {
    crate::front::message_box(text, CAPTION, flags)
}

#[cfg(windows)]
fn yes_or_no(button: i32) -> Option<contracts::mods_answers::Answer> {
    use contracts::mods_answers::Answer;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDNO, IDYES};
    match button {
        IDYES => Some(Answer::Allow),
        IDNO => Some(Answer::Deny),
        _ => None,
    }
}

/// The answer to a Yes or No box. `None` if it was not shown.
#[cfg(windows)]
pub fn yes_no(text: &str) -> Option<contracts::mods_answers::Answer> {
    yes_or_no(show_box(text, sys::YES_NO_FLAGS))
}

/// A Yes or No box. A Yes counts only once confirmed in an OK or Cancel box.
#[cfg(windows)]
pub fn yes_then_ok(text: &str, confirm: &str) -> Option<contracts::mods_answers::Answer> {
    use windows_sys::Win32::UI::WindowsAndMessaging::IDOK;
    let ask = |text, flags| crate::front::plain_box(text, CAPTION, flags);
    crate::front::show_in_front(|| {
        let first = yes_or_no(ask(text, sys::YES_NO_FLAGS));
        crate::lua::consent::confirmed(first, || ask(confirm, sys::OK_CANCEL_FLAGS) == IDOK)
    })
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_DEFBUTTON2, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND,
        MB_TOPMOST, MB_YESNO,
    };

    pub const INSTALL_FAILURE_FLAGS: u32 = MB_OK | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND;
    pub const UNKNOWN_BUILD_FLAGS: u32 =
        MB_OKCANCEL | MB_DEFBUTTON2 | MB_ICONERROR | MB_TOPMOST | MB_SETFOREGROUND;
    pub const DEGRADED_FLAGS: u32 = MB_OK | MB_ICONWARNING | MB_TOPMOST;
    pub const YES_NO_FLAGS: u32 =
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
    pub const OK_CANCEL_FLAGS: u32 =
        MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
}

#[cfg(windows)]
pub fn report_install_failure(supported_build: bool, reason: &str) {
    let ids =
        game_data::build_detect::report_ids(&crate::mem::ProbedMemory, crate::paths::exe_base());
    logging::event(
        crate::journal::NOTE,
        format_args!(
            "{}",
            FailureLogLine {
                supported_build,
                ids
            }
        ),
    );
    let text = install_failure_text(supported_build, reason, ids);
    let answer = if supported_build {
        unknown_build_answer(show_box(&text, sys::INSTALL_FAILURE_FLAGS))
    } else {
        let answer = ask_unknown_build(&text);
        logging::event(crate::journal::NOTE, format_args!("{answer}"));
        answer
    };
    if closes_game(supported_build, answer) {
        crate::close_game::close_game(crate::close_game::PATIENCE_S);
    }
}

#[cfg(windows)]
pub fn ask_unknown_build(text: &str) -> UnknownBuildAnswer {
    unknown_build_answer(show_box(text, sys::UNKNOWN_BUILD_FLAGS))
}

#[cfg(windows)]
pub fn show_hooking_failure() {
    show_box(HOOKING_FAILURE_TEXT, sys::INSTALL_FAILURE_FLAGS);
}

#[cfg(windows)]
pub fn show_fatal_script_error(recorded: bool, message: &[u8]) {
    crate::front::message_box(
        &fatal_script_text(recorded, message),
        FATAL_SCRIPT_CAPTION,
        sys::INSTALL_FAILURE_FLAGS,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(ts: u32, size: u32, entry: u32) -> Option<pe::HeaderIds> {
        Some(pe::HeaderIds {
            time_date_stamp: ts,
            size_of_image: size,
            entry_point: entry,
        })
    }

    #[test]
    fn unsupported_text_is_byte_exact() {
        let t = install_failure_text(false, "ignored", ids(0x1234_5678, 0x1D74_AC00, 0x02BD_334C));
        assert_eq!(
            t,
            "BlackOps3Patch does not know this version of Black Ops III, so you are NOT protected. The game was probably updated.\n\nCheck for a new version of BlackOps3Patch. This version supports: September 2026 (exe from Steam build 24784313).\n\nDo you want to play without protection?\n\nCancel, or closing this box: close the game (recommended, can take 2 minutes).\nOK: play unprotected. Do not play online.\n\nPlease include these values in any report:\n  TimeDateStamp: 0x12345678\n  SizeOfImage:   0x1D74AC00\n  EntryPoint:    0x02BD334C"
        );
    }

    #[test]
    fn unknown_build_text_is_never_cut() {
        let t = install_failure_text(false, "", ids(u32::MAX, u32::MAX, u32::MAX));
        assert!(t.len() < TEXT_MAX, "{}", t.len());
        assert!(t.is_ascii() && t.ends_with("EntryPoint:    0xFFFFFFFF"));
    }

    #[test]
    fn only_cancel_closes_the_game_and_only_ok_plays_unprotected() {
        use UnknownBuildAnswer::*;
        assert_eq!(unknown_build_answer(1), PlayUnprotected);
        assert_eq!(unknown_build_answer(2), CloseGame);
        for other in [-1, 0, 3, 6, 7] {
            assert_eq!(unknown_build_answer(other), NotShown, "{other}");
        }
    }

    #[test]
    fn only_an_unknown_build_the_player_closed_closes_the_game() {
        use UnknownBuildAnswer::*;
        for answer in [CloseGame, PlayUnprotected, NotShown] {
            assert!(!closes_game(true, answer), "{answer:?}");
            assert_eq!(closes_game(false, answer), answer == CloseGame);
        }
    }

    #[test]
    fn supported_text_is_byte_exact() {
        let t = install_failure_text(
            true,
            "Arxan checksum pattern count mismatch: expected 259, found 0",
            ids(0x6A7B_6355, 0x1D75_BC00, 0x02BD_334C),
        );
        assert_eq!(
            t,
            "BlackOps3Patch is NOT protecting this game: it could not start.\n\nClose the game and try again. If this comes back, open the BlackOps3Patch installer and choose Repair. Until then, do not play online.\n\nReason: Arxan checksum pattern count mismatch: expected 259, found 0\n\nPlease include these values in any report:\n  TimeDateStamp: 0x6A7B6355\n  SizeOfImage:   0x1D75BC00\n  EntryPoint:    0x02BD334C"
        );
    }

    #[test]
    fn unreadable_header_prints_zeros() {
        let t = install_failure_text(false, "", None);
        assert!(t.ends_with(
            "  TimeDateStamp: 0x00000000\n  SizeOfImage:   0x00000000\n  EntryPoint:    0x00000000"
        ));
    }

    #[test]
    fn a_long_reason_is_truncated_to_1023_bytes() {
        let reason = "r".repeat(2000);
        let t = install_failure_text(true, &reason, ids(1, 2, 3));
        assert_eq!(t.len(), 1023);
        assert!(t.starts_with(SUPPORTED_HEAD));
        assert!(t.ends_with('r'));
    }

    #[test]
    fn truncation_never_splits_a_character() {
        let reason = "\u{e9}".repeat(1000);
        let t = install_failure_text(true, &reason, None);
        assert!(t.len() <= 1023);
        assert!(t.len() >= 1022);
    }

    #[test]
    fn failure_log_lines_match_their_pinned_text() {
        let l = FailureLogLine {
            supported_build: false,
            ids: ids(0x6A7B_6355, 0x1D75_BC00, 0x02BD_334C),
        };
        assert_eq!(
            l.to_string(),
            "arxan: patches NOT applied (UNSUPPORTED BUILD). TimeDateStamp=6A7B6355 SizeOfImage=1D75BC00 EntryPoint=02BD334C"
        );
        let l = FailureLogLine {
            supported_build: true,
            ids: ids(1, 2, 3),
        };
        assert!(
            l.to_string()
                .starts_with("arxan: patches NOT applied (supported build).")
        );
        let l = FailureLogLine {
            supported_build: true,
            ids: None,
        };
        assert_eq!(
            l.to_string(),
            "arxan: patches NOT applied - no readable PE header"
        );
    }

    fn hooks_report(protective: &[(&'static str, bool)]) -> crate::hooks::Report {
        crate::hooks::Report::with_protective(45, 0, protective)
    }

    fn all_hooks_missing() -> crate::hooks::Report {
        let names: Vec<(&'static str, bool)> = crate::hooks::table::all()
            .iter()
            .map(|e| (e.name(), false))
            .collect();
        hooks_report(&names)
    }

    #[test]
    fn a_healthy_install_is_not_degraded() {
        let h = hooks_report(&[("hkA", true), ("hkB", true)]);
        assert_eq!(degraded_summary(&h, true, true, true), None);
    }

    #[test]
    fn missing_steam_swaps_are_named() {
        let h = hooks_report(&[("hkA", true)]);
        let d = degraded_summary(&h, false, true, true).unwrap();
        assert_eq!(d.protective_names(), [STEAM_SWAPS_NAME]);
    }

    #[test]
    fn a_missing_exception_hook_is_named_once() {
        let h = hooks_report(&[("hkA", false)]);
        let d = degraded_summary(&h, true, false, false).unwrap();
        assert_eq!(d.protective_names(), ["hkA", EXCEPTION_HOOK_NAME]);
        let d = degraded_summary(&hooks_report(&[]), true, false, true).unwrap();
        assert_eq!(d.protective_names(), [IAT_HOOK_NAME]);
    }

    #[test]
    fn degraded_text_names_every_missing_protection() {
        let h = hooks_report(&[("hkA", false), ("hkB", false)]);
        let d = degraded_summary(&h, true, true, true).unwrap();
        let t = degraded_text(&d);
        assert!(t.starts_with(DEGRADED_HEAD), "{t}");
        assert!(t.contains("hkA, hkB"), "{t}");
        let d = degraded_summary(&all_hooks_missing(), true, true, true).unwrap();
        let t = degraded_text(&d);
        assert!(t.len() > TEXT_MAX, "{}", t.len());
        assert!(t.contains("hkP2PSendInstant"));
        assert!(t.ends_with(DEGRADED_TAIL));
    }

    #[test]
    fn degraded_log_line_lists_the_names() {
        let h = hooks_report(&[("hkA", false)]);
        let d = degraded_summary(&h, false, true, true).unwrap();
        assert_eq!(
            d.to_string(),
            format!("install: running without protections: hkA, {STEAM_SWAPS_NAME}")
        );
    }

    #[test]
    fn a_queued_notice_is_taken_once() {
        let d = degraded_summary(&hooks_report(&[("hkA", false)]), true, true, true).unwrap();
        queue_degraded_notice(d.clone());
        assert_eq!(take_degraded_notice(), Some(d.clone()));
        assert_eq!(take_degraded_notice(), None);
        queue_degraded_notice(d);
        assert_eq!(take_degraded_notice(), None);
    }

    #[test]
    fn peer_auth_paragraph_leads_the_box() {
        let base = degraded_summary(&all_hooks_missing(), false, false, false);
        let all = (1u16 << crate::hooks::AUTH_SET.len()) - 1;
        let s = DegradedSummary::with_peer_auth_unavailable(base, crate::hooks::MissingHooks(all));
        let text = degraded_text(&s);
        assert!(text.starts_with(PEER_AUTH_UNAVAILABLE_TEXT));
        let plain =
            degraded_summary(&hooks_report(&[("hkX", false)]), true, true, true).expect("degraded");
        assert!(!degraded_text(&plain).contains("Online play is blocked"));
        assert_eq!(
            PeerAuthUnavailableLine(crate::hooks::MissingHooks(0b101).into()).to_string(),
            format!(
                "install: peer authentication unavailable (2 of {} auth hooks not running)",
                crate::hooks::AUTH_SET.len()
            )
        );
    }

    #[test]
    fn notice_says_online_play_is_blocked_this_session() {
        let t = PEER_AUTH_UNAVAILABLE_TEXT;
        assert!(t.starts_with("Online play is blocked this session"));
        for why in [
            AuthDown::Hooks(crate::hooks::MissingHooks(1)),
            AuthDown::Filters(3),
            AuthDown::Steam,
        ] {
            let s = DegradedSummary::with_peer_auth_unavailable(None, why);
            assert!(degraded_text(&s).starts_with(t), "{why:?}");
        }
        for t in [
            PEER_AUTH_UNAVAILABLE_TEXT,
            PEER_AUTH_WORKER_TEXT,
            PEER_AUTH_SETTINGS_TEXT,
        ] {
            assert!(t.is_ascii());
        }
        let w = degraded_text(&DegradedSummary::with_peer_auth_unavailable(
            None,
            AuthDown::Worker,
        ));
        assert!(w.starts_with(PEER_AUTH_WORKER_TEXT));
        assert!(!w.starts_with(PEER_AUTH_UNAVAILABLE_TEXT));
    }

    #[test]
    fn the_settings_box_promises_online_play_only_when_it_waits_for_the_file() {
        let waits = conf_unreadable_text(true);
        assert!(waits.contains("online play is off until it can"));
        let blocked = conf_unreadable_text(false);
        assert!(!blocked.to_lowercase().contains("online"));
        for t in [waits, blocked] {
            assert!(t.starts_with("BlackOps3Patch cannot read its settings file"));
            assert!(t.contains("Close the program") && t.contains("restart the game"));
            assert!(t.contains(contracts::files::CONF_FILE));
            assert!(t.contains("Hear voice chat or No DLLs from network locations, restart"));
            assert!(t.is_ascii() && t.len() <= TEXT_MAX);
        }
    }

    #[test]
    fn peer_auth_log_lines_name_the_cause() {
        assert_eq!(
            PeerAuthUnavailableLine(AuthDown::Filters(3)).to_string(),
            format!(
                "install: peer authentication unavailable (3 of {} remote-input protections not running)",
                crate::hooks::ONLINE_FILTERS
            )
        );
        assert_eq!(
            PeerAuthUnavailableLine(AuthDown::Steam).to_string(),
            "install: peer authentication unavailable (steam interface replacements not installed)"
        );
    }

    #[test]
    fn auth_only_notice_has_no_empty_list() {
        let s = DegradedSummary::with_peer_auth_unavailable(None, crate::hooks::MissingHooks(1));
        assert_eq!(
            degraded_text(&s),
            format!("{PEER_AUTH_UNAVAILABLE_TEXT}{DEGRADED_TAIL}")
        );
        assert!(!degraded_text(&s).contains(DEGRADED_HEAD));
    }

    #[test]
    fn a_script_error_that_was_not_recorded_is_shown_with_its_message() {
        assert_eq!(fatal_script_text(true, b"boom"), FATAL_SCRIPT_TEXT);
        let text = fatal_script_text(false, b"bad\r\nopcode \xFF\x1B[0m");
        assert_eq!(
            text,
            format!("{FATAL_SCRIPT_UNRECORDED_TEXT}bad  opcode \u{FFFD} [0m")
        );
        assert!(!text.contains("has been recorded"));
        let long = fatal_script_text(false, &[0xE9; 2000]);
        assert!(long.len() <= TEXT_MAX && long.starts_with(FATAL_SCRIPT_UNRECORDED_TEXT));
    }

    #[test]
    fn boxes_name_the_patch_folder_and_the_crash_log() {
        use contracts::files::{CRASH_LOG, DATA_DIR, TRACE_LOG};
        let unrecorded = format!("{CRASH_LOG} in the {DATA_DIR} folder");
        assert!(FATAL_SCRIPT_UNRECORDED_TEXT.contains(&unrecorded));
        assert!(
            FATAL_SCRIPT_TEXT.contains(&format!(
                "/Call of Duty Black Ops III/{DATA_DIR}/{CRASH_LOG}"
            )),
            "{FATAL_SCRIPT_TEXT}"
        );
        assert!(
            DEGRADED_TAIL.contains(&format!("{TRACE_LOG} from the {DATA_DIR} folder")),
            "{DEGRADED_TAIL}"
        );
    }
}
