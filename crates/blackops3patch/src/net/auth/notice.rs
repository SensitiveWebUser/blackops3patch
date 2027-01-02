// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU64, Ordering};

use netauth::handshake::RejectReason;
use netauth::limits::NOTICE_PERIOD_MS;

use netauth_engine::driver::FailKind;

pub const WRONG_PASSWORD: &str = "Could not join: lobby password does not match.";
pub const NEEDS_PASSWORD: &str = "Could not join: this lobby needs a password.";
pub const HAS_NO_PASSWORD: &str = "Could not join: this lobby has no password; clear yours.";
pub const BUSY: &str = "Could not join: too many attempts. Wait a moment and try again.";
pub const FAILED: &str = "Could not join: authentication with the host failed.";

pub fn failure_text(why: FailKind, local_has_password: bool) -> &'static str {
    match (why, local_has_password) {
        (FailKind::Rejected(RejectReason::ConfirmPassword), true) => WRONG_PASSWORD,
        (FailKind::Rejected(RejectReason::ConfirmPassword), false) => NEEDS_PASSWORD,
        (FailKind::Rejected(RejectReason::ConfirmNoPassword), true) => HAS_NO_PASSWORD,
        (FailKind::Rejected(RejectReason::Busy) | FailKind::TooManyAttempts, _) => BUSY,
        (FailKind::Rejected(RejectReason::ConfirmNoPassword | RejectReason::Version), _)
        | (FailKind::NoAnswer | FailKind::BadAccept | FailKind::LocalBusy, _) => FAILED,
    }
}

pub struct NoticeGate {
    next_ms: AtomicU64,
}

impl NoticeGate {
    pub const fn new() -> Self {
        Self {
            next_ms: AtomicU64::new(0),
        }
    }

    pub fn reset(&self) {
        self.next_ms.store(0, Ordering::Relaxed);
    }

    /// Claiming it starts the next period; of two racing threads only one exchange wins.
    pub fn claim(&self, now_ms: u64) -> bool {
        let next = self.next_ms.load(Ordering::Relaxed);
        now_ms >= next
            && self
                .next_ms
                .compare_exchange(
                    next,
                    now_ms.saturating_add(NOTICE_PERIOD_MS),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                )
                .is_ok()
    }
}

impl Default for NoticeGate {
    fn default() -> Self {
        Self::new()
    }
}

pub fn notify(
    gate: &NoticeGate,
    why: FailKind,
    join_target: bool,
    local_has_password: bool,
    now_ms: u64,
    show: impl FnOnce(&'static str) + Send + 'static,
) -> bool {
    if !join_target || !gate.claim(now_ms) {
        return false;
    }
    let text = failure_text(why, local_has_password);
    std::thread::Builder::new()
        .name(String::from("blackops3patch-auth-notice"))
        .spawn(move || show(text))
        .is_ok()
}

static GATE: NoticeGate = NoticeGate::new();

pub fn on_password_changed() {
    GATE.reset();
}

pub fn on_failed(why: FailKind, join_target: bool, now_ms: u64) {
    let has_password = netauth_engine::prs::PRS.has_password();
    let started = notify(&GATE, why, join_target, has_password, now_ms, show_box);
    if join_target && !started {
        logging::debug!("auth: join failure notice suppressed");
    }
}

#[cfg(windows)]
fn show_box(text: &'static str) {
    crate::report::show_warning_box(text);
}

#[cfg(not(windows))]
fn show_box(_text: &'static str) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn texts_follow_the_reason_and_the_local_password() {
        use FailKind::*;
        use RejectReason::*;
        let cases = [
            (Rejected(ConfirmPassword), true, WRONG_PASSWORD),
            (Rejected(ConfirmPassword), false, NEEDS_PASSWORD),
            (Rejected(ConfirmNoPassword), true, HAS_NO_PASSWORD),
            (Rejected(ConfirmNoPassword), false, FAILED),
            (Rejected(Busy), true, BUSY),
            (Rejected(Busy), false, BUSY),
            (Rejected(Version), true, FAILED),
            (NoAnswer, true, FAILED),
            (NoAnswer, false, FAILED),
            (BadAccept, false, FAILED),
            (LocalBusy, true, FAILED),
            (TooManyAttempts, true, BUSY),
            (TooManyAttempts, false, BUSY),
        ];
        for (why, pw, text) in cases {
            assert_eq!(failure_text(why, pw), text, "{why:?} {pw}");
        }
    }

    #[test]
    fn failure_text_has_no_peer_software_wording() {
        let all = [
            WRONG_PASSWORD,
            NEEDS_PASSWORD,
            HAS_NO_PASSWORD,
            BUSY,
            FAILED,
        ];
        for t in all {
            let l = t.to_ascii_lowercase();
            for word in [
                "patch",
                "blackops3patch",
                "t7patch",
                "version",
                "install",
                "mod",
                "software",
                "update",
                "unmodified",
            ] {
                assert!(!l.contains(word), "{t:?} mentions {word:?}");
            }
            assert!(t.starts_with("Could not join: ") && t.ends_with('.'));
            assert!(t.is_ascii() && t.len() < 100);
        }
    }

    #[test]
    fn the_documents_and_the_installer_quote_the_texts() {
        let readme = include_str!("../../../../../README.md");
        let protocol = include_str!("../../../../../docs/PEER-AUTH.md");
        for t in [
            WRONG_PASSWORD,
            NEEDS_PASSWORD,
            HAS_NO_PASSWORD,
            BUSY,
            FAILED,
        ] {
            assert!(readme.contains(&format!("\"{t}\"")), "README.md: {t}");
            assert!(protocol.contains(&format!("| {t} |")), "PEER-AUTH.md: {t}");
        }
        let quoted = "lobby password does not match";
        assert!(WRONG_PASSWORD.contains(quoted));
        let ui = include_str!("../../../../../installer/ui/src/i18n/en.ts");
        assert!(ui.contains(&format!("\"{quoted}\"")));
        let blocked = "Online play is blocked this session";
        assert!(readme.contains(&format!("\"{blocked}.\"")));
        for t in [
            crate::report::PEER_AUTH_UNAVAILABLE_TEXT,
            crate::report::PEER_AUTH_WORKER_TEXT,
        ] {
            assert!(t.starts_with(blocked));
        }
    }

    #[test]
    fn gate_lets_one_notice_through_per_period() {
        let g = NoticeGate::new();
        assert!(g.claim(5));
        assert!(!g.claim(5));
        assert!(!g.claim(5 + NOTICE_PERIOD_MS - 1));
        assert!(g.claim(5 + NOTICE_PERIOD_MS));
        assert!(!g.claim(6 + NOTICE_PERIOD_MS));
        g.reset();
        assert!(g.claim(6 + NOTICE_PERIOD_MS));
    }

    #[test]
    fn notice_global_limit_and_join_target_only() {
        let g = NoticeGate::new();
        let (tx, rx) = mpsc::channel::<(&'static str, std::thread::ThreadId)>();
        let me = std::thread::current().id();
        let show =
            |tx: mpsc::Sender<_>| move |t| tx.send((t, std::thread::current().id())).unwrap();

        assert!(!notify(
            &g,
            FailKind::NoAnswer,
            false,
            false,
            1000,
            show(tx.clone())
        ));
        assert!(notify(
            &g,
            FailKind::Rejected(RejectReason::ConfirmPassword),
            true,
            true,
            1000,
            show(tx.clone())
        ));
        assert!(!notify(
            &g,
            FailKind::NoAnswer,
            true,
            true,
            1000 + 59_999,
            show(tx.clone())
        ));
        assert!(notify(
            &g,
            FailKind::NoAnswer,
            true,
            true,
            1000 + 60_000,
            show(tx)
        ));

        let mut got: Vec<_> = rx.iter().take(2).collect();
        got.sort_by_key(|(t, _)| *t);
        assert_eq!(
            got.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
            [FAILED, WRONG_PASSWORD]
        );
        assert!(got.iter().all(|(_, id)| *id != me));
    }
}
