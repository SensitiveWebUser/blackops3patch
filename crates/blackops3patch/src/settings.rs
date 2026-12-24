// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

use contracts::conf::{Conf, DEFAULT_PLAYERNAME, PASSWORD_MAX, clean_value, trim_outer};
use contracts::password::{LastPassword, PasswordHash};
use contracts::protect::Overrides;
use logging::Level;

use netauth_engine::prs::Configure;

pub const NAME_CAP: usize = game_data::layout::player::NAME_CAPACITY;

pub struct NameBuffer([AtomicU8; NAME_CAP]);

impl NameBuffer {
    pub const fn new() -> Self {
        Self([const { AtomicU8::new(0) }; NAME_CAP])
    }

    pub fn store(&self, name: &[u8]) {
        let mut kept = c_prefix(name).iter().take(NAME_CAP - 1);
        for slot in &self.0 {
            slot.store(kept.next().copied().unwrap_or(0), Ordering::Relaxed);
        }
    }

    pub fn load(&self) -> [u8; NAME_CAP] {
        let mut out = [0u8; NAME_CAP];
        for (o, b) in out.iter_mut().zip(self.0.iter()) {
            *o = b.load(Ordering::Relaxed);
        }
        out
    }

    pub fn as_c_ptr(&'static self) -> *const core::ffi::c_char {
        self.0.as_ptr().cast()
    }

    pub fn is_empty(&self) -> bool {
        self.0
            .first()
            .is_none_or(|b| b.load(Ordering::Relaxed) == 0)
    }
}

impl Default for NameBuffer {
    fn default() -> Self {
        Self::new()
    }
}

fn c_prefix(s: &[u8]) -> &[u8] {
    let len = s.iter().position(|&b| b == 0).unwrap_or(s.len());
    s.get(..len).unwrap_or(s)
}

pub fn name_bytes(buf: &[u8; NAME_CAP]) -> &[u8] {
    c_prefix(buf)
}

pub struct Settings {
    pub name: NameBuffer,
    pub friends_only: AtomicBool,
    pub auto_install_mods: AtomicBool,
    pub password: LastPassword,
    pub privacy_mode: AtomicBool,
    prs_pending: Mutex<Option<Zeroizing<Vec<u8>>>>,
}

impl Settings {
    pub const fn new() -> Self {
        Self {
            name: NameBuffer::new(),
            friends_only: AtomicBool::new(false),
            auto_install_mods: AtomicBool::new(false),
            password: LastPassword::new(),
            privacy_mode: AtomicBool::new(false),
            prs_pending: Mutex::new(None),
        }
    }

    pub fn friends_gate(&self) -> bool {
        friends_gate(
            self.friends_only.load(Ordering::Relaxed),
            self.privacy_mode.load(Ordering::Relaxed),
        )
    }
}

/// `None` is a broadcast (rich presence, Demonware presence), never withheld: withholding it would
/// hide the status from friends and drop the join flag. Privacy mode gates the per-recipient paths.
pub fn hide_presence(privacy: bool, recipient_is_friend: Option<bool>) -> bool {
    privacy && recipient_is_friend == Some(false)
}

pub fn friends_gate(friends_only: bool, privacy: bool) -> bool {
    friends_only || hide_presence(privacy, Some(false))
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

pub trait SettingsEffects {
    fn set_trace(&self, on: bool);
    fn arxan_active(&self) -> bool;
    fn write_name_to_game(&self, name: &[u8]);
    fn now_ms(&self) -> u64;
    fn log(&self, level: Level, line: fmt::Arguments<'_>);
    fn apply_protections(&self, o: &Overrides);
    fn configure_prs(&self, pass: Option<&[u8]>, now_ms: u64) -> Configure;
    fn set_dedicated_allowed(&self, on: bool);
}

pub const MSG_NAME_NOT_WRITTEN: &str =
    "cfg: playername kept but not written to game memory - patch not installed";

// CFG-004: Over-long or empty player names.
pub fn set_player_name(s: &Settings, name: &[u8], fx: &impl SettingsEffects) {
    let name = match trim_outer(c_prefix(name)) {
        [] => DEFAULT_PLAYERNAME,
        n => n,
    };
    if name.len() > NAME_CAP - 1 {
        return;
    }
    s.name.store(name);
    write_name(s, fx);
}

pub fn write_name(s: &Settings, fx: &impl SettingsEffects) {
    if !fx.arxan_active() {
        fx.log(Level::Info, format_args!("{MSG_NAME_NOT_WRITTEN}"));
        return;
    }
    let raw = s.name.load();
    let name = match name_bytes(&raw) {
        [] => DEFAULT_PLAYERNAME,
        n => n,
    };
    fx.write_name_to_game(name);
}

fn set_flag(flag: &AtomicBool, label: &str, on: bool, fx: &impl SettingsEffects) {
    flag.store(on, Ordering::Relaxed);
    fx.log(Level::Info, format_args!("cfg: {label}={}", i32::from(on)));
}

// CFG-003: Friends-only and mod-install settings used before they are read.
pub fn set_friends_only(s: &Settings, on: bool, fx: &impl SettingsEffects) {
    set_flag(&s.friends_only, "friendsOnly", on, fx);
}

pub fn set_auto_install_mods(s: &Settings, on: bool, fx: &impl SettingsEffects) {
    set_flag(&s.auto_install_mods, "autoInstallMods", on, fx);
}

// CFG-005: Over-long, missing or empty passwords.
/// Cut at NUL and outer-trimmed. The hash only detects a change; nothing derived is logged or sent.
/// A busy auth state keeps the value for the watcher to retry; a newer value replaces it.
pub fn set_network_password(s: &Settings, pass: &[u8], fx: &impl SettingsEffects) -> Configure {
    let cleaned = clean_value(trim_outer(c_prefix(pass)), PASSWORD_MAX);
    let mut pending = s.prs_pending.lock().unwrap_or_else(PoisonError::into_inner);
    let now = fx.now_ms();
    let hash = PasswordHash::of(Some(cleaned));
    let changed = s.password.replace(hash) != hash;
    let set = !cleaned.is_empty();
    fx.log(
        Level::Info,
        format_args!("cfg: password {}", if set { "SET" } else { "cleared" }),
    );
    let r = fx.configure_prs(Some(cleaned), now);
    *pending = None;
    match r {
        Configure::Refused => {
            if changed && !cleaned.is_empty() {
                fx.log(Level::Warn, format_args!("{MSG_PASSWORD_NOT_TAKEN}"));
            }
        }
        Configure::Busy => {
            *pending = Some(Zeroizing::new(cleaned.to_vec()));
            fx.log(Level::Info, format_args!("{MSG_PASSWORD_PENDING}"));
        }
        Configure::Unchanged | Configure::Set { .. } | Configure::Cleared { .. } => {}
    }
    r
}

/// `None` when nothing was waiting. A refusal ends the wait, so unavailable is never retried.
pub fn retry_pending_password(s: &Settings, fx: &impl SettingsEffects) -> Option<Configure> {
    let mut pending = s.prs_pending.lock().unwrap_or_else(PoisonError::into_inner);
    let pw = pending.as_ref()?;
    let r = fx.configure_prs(Some(pw), fx.now_ms());
    match r {
        Configure::Busy => {}
        Configure::Refused => {
            if pending.take().is_some_and(|p| !p.is_empty()) {
                fx.log(Level::Warn, format_args!("{MSG_PASSWORD_NOT_TAKEN}"));
            }
        }
        Configure::Unchanged | Configure::Set { .. } | Configure::Cleared { .. } => {
            *pending = None;
            fx.log(Level::Info, format_args!("{MSG_PASSWORD_TAKEN_ON_RETRY}"));
        }
    }
    Some(r)
}

pub const MSG_PASSWORD_NOT_TAKEN: &str =
    "cfg: password not taken by peer authentication (unavailable)";
pub const MSG_PASSWORD_PENDING: &str =
    "cfg: password not yet taken by peer authentication (busy); retrying each second";
pub const MSG_PASSWORD_TAKEN_ON_RETRY: &str = "cfg: password taken by peer authentication on retry";

pub fn set_privacy_mode(s: &Settings, on: bool, fx: &impl SettingsEffects) {
    set_flag(&s.privacy_mode, "privacyMode", on, fx);
}

pub fn set_allow_dedicated(on: bool, fx: &impl SettingsEffects) {
    fx.set_dedicated_allowed(on);
    fx.log(
        Level::Info,
        format_args!("cfg: allowDedicatedServers={}", i32::from(on)),
    );
}

pub fn apply(conf: &Conf, s: &Settings, fx: &impl SettingsEffects) {
    fx.set_trace(conf.debuglog);
    fx.log(Level::Info, format_args!("cfg: applying the conf file"));
    set_player_name(s, &conf.playername, fx);
    set_friends_only(s, conf.isfriendsonly != 0, fx);
    set_auto_install_mods(s, conf.autoinstallmods != 0, fx);
    set_network_password(s, conf.networkpassword.expose_bytes(), fx);
    set_privacy_mode(s, conf.privacymode, fx);
    set_allow_dedicated(conf.allowdedicatedservers, fx);
    fx.apply_protections(&conf.protections);
}

#[cfg(test)]
mod tests {
    use netauth_engine::prs::PrsState;

    use super::*;
    use contracts::conf::SecretBytes;
    use core::cell::{Cell, RefCell};
    use netauth::cpace::Mode;

    #[derive(Debug, PartialEq, Eq, Clone)]
    enum Ev {
        Trace(bool),
        Log(String),
        Write(Vec<u8>),
        Protections(Overrides),
        Dedicated(bool),
    }

    struct Fx {
        arxan: bool,
        now: Cell<u64>,
        ev: RefCell<Vec<Ev>>,
        prs: PrsState,
    }

    impl Fx {
        fn new(arxan: bool) -> Self {
            Self {
                arxan,
                now: Cell::new(1000),
                ev: RefCell::new(Vec::new()),
                prs: PrsState::new(),
            }
        }
        fn take(&self) -> Vec<Ev> {
            self.ev.take()
        }
    }

    impl SettingsEffects for Fx {
        fn set_trace(&self, on: bool) {
            self.ev.borrow_mut().push(Ev::Trace(on));
        }
        fn arxan_active(&self) -> bool {
            self.arxan
        }
        fn write_name_to_game(&self, name: &[u8]) {
            self.ev.borrow_mut().push(Ev::Write(name.to_vec()));
        }
        fn now_ms(&self) -> u64 {
            self.now.get()
        }
        fn log(&self, _level: Level, line: fmt::Arguments<'_>) {
            self.ev.borrow_mut().push(Ev::Log(line.to_string()));
        }
        fn apply_protections(&self, o: &Overrides) {
            self.ev.borrow_mut().push(Ev::Protections(o.clone()));
        }
        fn configure_prs(&self, pass: Option<&[u8]>, now_ms: u64) -> Configure {
            self.prs.configure(pass, now_ms)
        }
        fn set_dedicated_allowed(&self, on: bool) {
            self.ev.borrow_mut().push(Ev::Dedicated(on));
        }
    }

    fn log(s: &str) -> Ev {
        Ev::Log(s.to_string())
    }

    fn stored(s: &Settings) -> Vec<u8> {
        name_bytes(&s.name.load()).to_vec()
    }

    #[test]
    fn player_name_rejects_long_names_and_an_empty_one_is_the_default() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_player_name(&s, b"Alice", &fx);
        assert_eq!(stored(&s), b"Alice");
        set_player_name(&s, b"0123456789ABCDEF", &fx);
        assert_eq!(stored(&s), b"Alice", "16 bytes is rejected, not truncated");
        set_player_name(&s, b"0123456789ABCDE", &fx);
        assert_eq!(stored(&s), b"0123456789ABCDE", "15 bytes is stored");
        set_player_name(&s, b"", &fx);
        assert_eq!(stored(&s), DEFAULT_PLAYERNAME, "\"\" is the default name");
        assert_eq!(
            fx.take(),
            vec![
                Ev::Write(b"Alice".to_vec()),
                Ev::Write(b"0123456789ABCDE".to_vec()),
                Ev::Write(DEFAULT_PLAYERNAME.to_vec()),
            ]
        );
    }

    #[test]
    fn the_name_is_trimmed_before_the_length_check() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_player_name(&s, b" \tAlice \r\n", &fx);
        assert_eq!(stored(&s), b"Alice");
        set_player_name(&s, b"  0123456789ABCDE  ", &fx);
        assert_eq!(stored(&s), b"0123456789ABCDE");
        set_player_name(&s, b"a b", &fx);
        assert_eq!(stored(&s), b"a b", "inner whitespace is kept");
        set_player_name(&s, b"   ", &fx);
        assert_eq!(
            stored(&s),
            DEFAULT_PLAYERNAME,
            "whitespace only is the default name"
        );
    }

    #[test]
    fn install_and_conf_write_the_same_name_to_the_game() {
        let s = Settings::new();
        let fx = Fx::new(true);
        write_name(&s, &fx);
        assert_eq!(fx.take(), vec![Ev::Write(DEFAULT_PLAYERNAME.to_vec())]);
        let mut conf = Conf::default();
        conf.load_into(b"playername=Alice\n");
        apply(&conf, &s, &fx);
        let conf_writes: Vec<Ev> = fx
            .take()
            .into_iter()
            .filter(|e| matches!(e, Ev::Write(_)))
            .collect();
        assert_eq!(conf_writes, vec![Ev::Write(b"Alice".to_vec())]);
        write_name(&s, &fx);
        assert_eq!(fx.take(), conf_writes, "install after a conf apply");
        let without = Fx::new(false);
        write_name(&s, &without);
        assert_eq!(without.take(), vec![log(MSG_NAME_NOT_WRITTEN)]);
    }

    #[test]
    fn password_trim_rules_unchanged() {
        let s = Settings::new();
        let fx = Fx::new(true);
        for (raw, want) in [
            (&b" \t pw \r\n"[..], &b"pw"[..]),
            (b"pw\0tail", b"pw"),
            (b" pw \0 tail", b"pw"),
            (b" a b ", b"a b"),
            (b"\xC2\xA0pw", b"\xC2\xA0pw"),
            (b"PW", b"PW"),
        ] {
            set_network_password(&s, raw, &fx);
            let got = fx.prs.current().unwrap();
            assert_eq!(got.prs(), want, "{:?}", String::from_utf8_lossy(want));
            assert_eq!(s.password.current(), PasswordHash::of(Some(want)));
        }
        let mut conf = Conf::default();
        conf.load_into(b"networkpassword=  a b \t\r\n");
        apply(&conf, &s, &fx);
        assert_eq!(fx.prs.current().unwrap().prs(), b"a b");
        set_network_password(&s, b" \t ", &fx);
        assert_eq!(fx.prs.current().unwrap().mode, Mode::NoPassword);
        assert!(!s.password.current().is_set());
        assert!(!s.password.replace(PasswordHash::NONE).is_set());
    }

    #[test]
    fn a_shorter_name_clears_the_old_tail() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_player_name(&s, b"LongerName12345", &fx);
        set_player_name(&s, b"Bo", &fx);
        let raw = s.name.load();
        assert_eq!(&raw[..3], b"Bo\0");
        assert!(raw[2..].iter().all(|&b| b == 0));
    }

    #[test]
    fn without_arxan_the_name_is_kept_but_not_written() {
        let s = Settings::new();
        let fx = Fx::new(false);
        set_player_name(&s, b"Bob", &fx);
        assert_eq!(stored(&s), b"Bob");
        assert_eq!(fx.take(), vec![log(MSG_NAME_NOT_WRITTEN)]);
    }

    #[test]
    fn a_name_is_cut_at_its_nul_before_the_length_check() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_player_name(&s, b"Ann\0this part is way past fifteen", &fx);
        assert_eq!(stored(&s), b"Ann");
    }

    #[test]
    fn the_initial_state_is_off_unset_and_empty() {
        let s = Settings::new();
        assert!(!s.friends_only.load(Ordering::Relaxed));
        assert!(!s.auto_install_mods.load(Ordering::Relaxed));
        assert!(!s.password.current().is_set());
        assert!(s.name.is_empty());
        let fx = Fx::new(false);
        apply(&Conf::default(), &s, &fx);
        assert!(
            s.friends_only.load(Ordering::Relaxed),
            "a fresh conf turns it on"
        );
        assert!(!s.auto_install_mods.load(Ordering::Relaxed));
    }

    #[test]
    fn flags_are_stored_and_logged() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_friends_only(&s, true, &fx);
        assert!(s.friends_only.load(Ordering::Relaxed));
        set_friends_only(&s, false, &fx);
        assert!(!s.friends_only.load(Ordering::Relaxed));
        set_auto_install_mods(&s, true, &fx);
        assert!(s.auto_install_mods.load(Ordering::Relaxed));
        assert_eq!(
            fx.take(),
            vec![
                log("cfg: friendsOnly=1"),
                log("cfg: friendsOnly=0"),
                log("cfg: autoInstallMods=1"),
            ]
        );
    }

    #[test]
    fn password_feeds_peer_auth_generations() {
        let s = Settings::new();
        let fx = Fx::new(true);
        assert_eq!(
            set_network_password(&s, b" hunter2 \0 tail", &fx),
            Configure::Set { pw_gen: 1 }
        );
        assert_eq!(fx.prs.current().map(|c| c.len), Some(7));
        assert_eq!(
            set_network_password(&s, b"hunter2", &fx),
            Configure::Unchanged
        );
        assert_eq!(
            set_network_password(&s, b"", &fx),
            Configure::Cleared { pw_gen: 2 }
        );
        assert_eq!(fx.prs.current().map(|c| c.mode), Some(Mode::NoPassword));
        let conf = Conf {
            networkpassword: SecretBytes::new(b"other".to_vec()),
            ..Conf::default()
        };
        apply(&conf, &s, &fx);
        assert_eq!(fx.prs.current().map(|c| c.pw_gen), Some(3));
        assert_eq!(fx.prs.by_gen(2).map(|c| c.mode), Some(Mode::NoPassword));
        assert!(
            !fx.take()
                .iter()
                .any(|e| matches!(e, Ev::Log(l) if l.contains("hunter2") || l.contains("other")))
        );
    }

    #[test]
    fn password_refused_when_peer_auth_is_unavailable() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_network_password(&s, b"a", &fx);
        fx.prs.mark_unavailable();
        fx.take();
        assert_eq!(set_network_password(&s, b"b", &fx), Configure::Refused);
        assert_eq!(
            fx.take(),
            vec![log("cfg: password SET"), log(MSG_PASSWORD_NOT_TAKEN)]
        );
        assert!(fx.prs.current().is_none());
        assert_eq!(s.password.current(), PasswordHash::of(Some(b"b")));
    }

    #[test]
    fn busy_password_is_retried_until_taken() {
        let s = Settings::new();
        let fx = Fx::new(true);
        assert_eq!(retry_pending_password(&s, &fx), None, "nothing waiting");
        let held = fx.prs.hold_for_test();
        assert_eq!(set_network_password(&s, b" pw ", &fx), Configure::Busy);
        assert_eq!(
            retry_pending_password(&s, &fx),
            Some(Configure::Busy),
            "still busy: kept"
        );
        drop(held);
        fx.now.set(5000);
        assert_eq!(
            retry_pending_password(&s, &fx),
            Some(Configure::Set { pw_gen: 1 })
        );
        assert_eq!(
            retry_pending_password(&s, &fx),
            None,
            "taken: no more retries"
        );
        assert_eq!(fx.prs.current().map(|c| c.len), Some(2), "trimmed");
        assert_eq!(
            fx.take(),
            vec![
                log("cfg: password SET"),
                log(MSG_PASSWORD_PENDING),
                log(MSG_PASSWORD_TAKEN_ON_RETRY),
            ]
        );
    }

    #[test]
    fn a_newer_password_replaces_the_pending_one() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let held = fx.prs.hold_for_test();
        assert_eq!(set_network_password(&s, b"a", &fx), Configure::Busy);
        drop(held);
        assert_eq!(
            set_network_password(&s, b"", &fx),
            Configure::Unchanged,
            "no password was ever taken, so clearing changes nothing"
        );
        assert_eq!(retry_pending_password(&s, &fx), None);
        assert_eq!(fx.prs.current().map(|c| c.mode), Some(Mode::NoPassword));
    }

    #[test]
    fn unavailable_refusal_is_not_retried_and_logs_once() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let held = fx.prs.hold_for_test();
        assert_eq!(set_network_password(&s, b"a", &fx), Configure::Busy);
        drop(held);
        fx.prs.mark_unavailable();
        fx.take();
        assert_eq!(retry_pending_password(&s, &fx), Some(Configure::Refused));
        for _ in 0..3 {
            assert_eq!(retry_pending_password(&s, &fx), None);
        }
        assert_eq!(fx.take(), vec![log(MSG_PASSWORD_NOT_TAKEN)]);
    }

    #[test]
    fn unavailable_warning_only_for_a_changed_non_empty_password() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_network_password(&s, b"a", &fx);
        fx.prs.mark_unavailable();
        fx.take();
        let warned = |fx: &Fx| {
            fx.take()
                .iter()
                .filter(|e| **e == log(MSG_PASSWORD_NOT_TAKEN))
                .count()
        };
        assert_eq!(set_network_password(&s, b" a ", &fx), Configure::Refused);
        assert_eq!(warned(&fx), 0, "same value");
        assert_eq!(set_network_password(&s, b"b", &fx), Configure::Refused);
        assert_eq!(warned(&fx), 1, "changed");
        assert_eq!(set_network_password(&s, b"", &fx), Configure::Refused);
        assert_eq!(set_network_password(&s, b" ", &fx), Configure::Refused);
        assert_eq!(warned(&fx), 0, "a clear");
        let mut long = [b'p'; PASSWORD_MAX + 9];
        assert_eq!(set_network_password(&s, &long, &fx), Configure::Refused);
        assert_eq!(warned(&fx), 1, "changed");
        long[PASSWORD_MAX + 4] = b'q';
        assert_eq!(set_network_password(&s, &long, &fx), Configure::Refused);
        assert_eq!(warned(&fx), 0, "an edit past the cap is not a change");
    }

    #[test]
    fn pending_password_is_cleaned() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let held = fx.prs.hold_for_test();
        let long = [b'p'; PASSWORD_MAX + 9];
        assert_eq!(set_network_password(&s, &long, &fx), Configure::Busy);
        assert_eq!(
            s.prs_pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .map(|p| p.len()),
            Some(PASSWORD_MAX)
        );
        drop(held);
    }

    #[test]
    fn password_logs_only_set_or_cleared_on_every_call() {
        let s = Settings::new();
        let fx = Fx::new(true);
        set_network_password(&s, b"hunter2", &fx);
        let h = s.password.current();
        assert_eq!(h, PasswordHash::of(Some(b"hunter2")));
        assert!(h.is_set());
        fx.now.set(2000);
        set_network_password(&s, b"hunter2", &fx);
        assert_eq!(s.password.current(), h, "the same value again");
        set_network_password(&s, b"", &fx);
        assert!(!s.password.current().is_set());
        set_network_password(&s, b"", &fx);
        set_network_password(&s, b"pad", &fx);
        let logs = fx.take();
        assert_eq!(
            logs,
            vec![
                log("cfg: password SET"),
                log("cfg: password SET"),
                log("cfg: password cleared"),
                log("cfg: password cleared"),
                log("cfg: password SET"),
            ]
        );
        for e in logs {
            if let Ev::Log(l) = e {
                assert!(!l.contains("hunter2") && !l.contains("pad"));
            }
        }
    }

    #[test]
    fn apply_runs_its_steps_in_order() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let conf = Conf {
            playername: b"A".to_vec(),
            isfriendsonly: 7,
            autoinstallmods: 0,
            networkpassword: SecretBytes::new(b"pw".to_vec()),
            debuglog: true,
            privacymode: false,
            allowdedicatedservers: true,
            ..Conf::default()
        };
        apply(&conf, &s, &fx);
        assert_eq!(
            fx.take(),
            vec![
                Ev::Trace(true),
                log("cfg: applying the conf file"),
                Ev::Write(b"A".to_vec()),
                log("cfg: friendsOnly=1"),
                log("cfg: autoInstallMods=0"),
                log("cfg: password SET"),
                log("cfg: privacyMode=0"),
                Ev::Dedicated(true),
                log("cfg: allowDedicatedServers=1"),
                Ev::Protections(Overrides::default()),
            ]
        );
        assert_eq!(s.password.current(), PasswordHash::of(Some(b"pw")));
    }

    #[test]
    fn hide_presence_table() {
        assert!(!hide_presence(false, Some(false)));
        assert!(!hide_presence(false, Some(true)));
        assert!(!hide_presence(false, None));
        assert!(hide_presence(true, Some(false)));
        assert!(!hide_presence(true, Some(true)));
        assert!(!hide_presence(true, None));
    }

    #[test]
    fn friends_gate_is_friends_only_or_privacy() {
        assert!(!friends_gate(false, false));
        assert!(friends_gate(true, false));
        assert!(friends_gate(false, true));
        assert!(friends_gate(true, true));
        let s = Settings::new();
        assert!(!s.friends_gate());
        s.privacy_mode.store(true, Ordering::Relaxed);
        assert!(s.friends_gate());
        s.privacy_mode.store(false, Ordering::Relaxed);
        s.friends_only.store(true, Ordering::Relaxed);
        assert!(s.friends_gate());
    }

    #[test]
    fn privacy_mode_follows_the_conf_and_logs() {
        let s = Settings::new();
        let fx = Fx::new(true);
        assert!(
            !s.privacy_mode.load(Ordering::Relaxed),
            "off before any conf"
        );
        let mut conf = Conf::default();
        conf.load_into(b"privacymode=1\n");
        apply(&conf, &s, &fx);
        assert!(s.privacy_mode.load(Ordering::Relaxed));
        assert!(fx.take().contains(&log("cfg: privacyMode=1")));
        conf.load_into(b"privacymode=0\n");
        apply(&conf, &s, &fx);
        assert!(!s.privacy_mode.load(Ordering::Relaxed));
        assert!(fx.take().contains(&log("cfg: privacyMode=0")));
    }

    #[test]
    fn allow_dedicated_follows_the_conf_and_logs() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let mut conf = Conf::default();
        apply(&conf, &s, &fx);
        assert!(fx.take().contains(&Ev::Dedicated(true)));
        conf.load_into(b"allowdedicatedservers=0\n");
        apply(&conf, &s, &fx);
        let ev = fx.take();
        assert!(ev.contains(&Ev::Dedicated(false)));
        assert!(ev.contains(&log("cfg: allowDedicatedServers=0")));
        conf.load_into(b"playername=A\n");
        apply(&conf, &s, &fx);
        assert!(fx.take().contains(&Ev::Dedicated(true)));
    }

    #[test]
    fn apply_hands_the_parsed_protection_lines_over_last() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let mut conf = Conf::default();
        conf.load_into(b"protection.NET-034=off\nnetworkpassword=pw\n");
        apply(&conf, &s, &fx);
        let ev = fx.take();
        let Some(Ev::Protections(o)) = ev.last() else {
            panic!("apply_protections must be the last event: {ev:?}");
        };
        assert_eq!(o.by_id.len(), 1);
        assert_eq!(
            ev.iter()
                .filter(|e| matches!(e, Ev::Protections(_)))
                .count(),
            1
        );
    }

    #[test]
    fn apply_with_an_empty_password_clears_it() {
        let s = Settings::new();
        let fx = Fx::new(false);
        set_network_password(&s, b"x", &fx);
        let conf = Conf {
            networkpassword: SecretBytes::new(Vec::new()),
            ..Conf::default()
        };
        apply(&conf, &s, &fx);
        assert!(!s.password.current().is_set());
    }

    #[test]
    fn a_conf_value_is_applied_trimmed() {
        let s = Settings::new();
        let fx = Fx::new(true);
        let mut conf = Conf::default();
        conf.load_into(b"playername=\t Bob \r\nnetworkpassword=  hunter2 \t\r\n");
        apply(&conf, &s, &fx);
        assert_eq!(stored(&s), b"Bob");
        conf.load_into(b"playername= \nnetworkpassword= \t \r\n");
        apply(&conf, &s, &fx);
        assert_eq!(stored(&s), b"Bob", "a blank name keeps the current one");
        assert!(!s.password.current().is_set(), "a blank password clears it");
    }

    #[test]
    fn name_buffer_store_cuts_at_nul_and_15_bytes_and_zero_fills() {
        let b = NameBuffer::new();
        b.store(b"0123456789abcdefXYZ");
        assert_eq!(&b.load(), b"0123456789abcde\0");
        b.store(b"ab\0cd");
        let mut want = [0u8; NAME_CAP];
        want[..2].copy_from_slice(b"ab");
        assert_eq!(b.load(), want);
        b.store(b"");
        assert!(b.is_empty());
        assert_eq!(b.load(), [0u8; NAME_CAP]);
    }
}
