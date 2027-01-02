// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::fmt;

use contracts::conf::{Conf, Eol, PASSWORD_MAX, PLAYERNAME_MAX, until_nul};
use contracts::protect::{Mode, Overrides};
use logging::Level;
use netauth_engine::prs::Configure;

use crate::settings::{NAME_CAP, Settings, SettingsEffects, set_network_password, set_player_name};

#[derive(Default)]
struct Effects {
    password: RefCell<Vec<u8>>,
    lines: RefCell<Vec<String>>,
}

impl SettingsEffects for Effects {
    fn set_trace(&self, _: bool) {}
    fn arxan_active(&self) -> bool {
        true
    }
    fn write_name_to_game(&self, name: &[u8]) {
        assert!(!name.is_empty() && name.len() < NAME_CAP, "{name:?}");
    }
    fn now_ms(&self) -> u64 {
        0
    }
    fn log(&self, _: Level, line: fmt::Arguments<'_>) {
        self.lines.borrow_mut().push(line.to_string());
    }
    fn apply_protections(&self, _: &Overrides) {}
    fn configure_prs(&self, pass: &[u8], _: u64) -> Configure {
        *self.password.borrow_mut() = pass.to_vec();
        Configure::Unchanged
    }
    fn set_dedicated_allowed(&self, _: bool) {}
}

fn conf(text: &[u8]) -> Conf {
    let mut c = Conf::default();
    c.load_into(text);
    c
}

#[test]
fn cfg_001_005_over_long_values_are_cut_and_never_logged() {
    let long = [
        &b"networkpassword="[..],
        &[b'p'; 5_000],
        b"\nplayername=",
        &[b'n'; 5_000],
    ]
    .concat();
    let c = conf(&long);
    assert_eq!(c.playername, [b'n'; PLAYERNAME_MAX]);
    let cut = [&b"networkpassword="[..], &[b'p'; PASSWORD_MAX]].concat();
    assert!(c.to_bytes(Eol::Lf).split(|b| *b == b'\n').any(|l| l == cut));
    let (s, fx) = (Settings::new(), Effects::default());
    let secret = [&b"hunter2"[..], &[b'x'; 5_000]].concat();
    set_network_password(&s, &secret, &fx);
    assert_eq!(fx.password.borrow().len(), PASSWORD_MAX);
    set_network_password(&s, b"  \t ", &fx);
    assert!(fx.password.borrow().is_empty(), "only blanks clears it");
    assert!(!fx.lines.borrow().iter().any(|l| l.contains("hunter")));
}

#[test]
fn cfg_002_only_a_clear_off_turns_friends_only_off() {
    for typo in ["", "o", "flase", "- 0", "0x0", "2", "\u{7f}"] {
        let c = conf(format!("isfriendsonly={typo}\n").as_bytes());
        assert!(c.isfriendsonly, "{typo:?}");
    }
    assert!(!conf(b"isfriendsonly=0\n").isfriendsonly);
}

#[test]
fn cfg_004_hostile_names_never_reach_the_game() {
    let fx = Effects::default();
    let after = |name: &[u8]| {
        let s = Settings::new();
        set_player_name(&s, b"Ann", &fx);
        set_player_name(&s, name, &fx);
        until_nul(&s.name.load()).to_vec()
    };
    assert_eq!(after(b"Bob"), b"Bob");
    assert_eq!(
        after(&[b'x'; 4_096]),
        b"Ann",
        "too long keeps the last name"
    );
    assert_eq!(after(b"Bob\0\xFF\xFF"), b"Bob");
    assert!(!after(b"\0").is_empty());
}

#[test]
fn cfg_008_before_the_build_is_known_only_harmless_settings_are_read() {
    let c = crate::lifecycle::early_conf(Some(
        b"playername=x\nnetworkpassword=secret\nisfriendsonly=0\ndebuglog=1\nprotection.NET-034=off\n",
    ));
    assert_eq!(c.debuglog, Some(true));
    assert!(!c.allow_incoming_voice);
    assert!(!format!("{c:?}").contains("secret"));
    let none = crate::lifecycle::early_conf(None);
    assert_eq!((none.debuglog, none.allow_incoming_voice), (None, false));
}

#[test]
fn a_conf_line_never_weakens_a_locked_protection() {
    use crate::protections::registry::REGISTRY;
    use crate::protections::{CountOnly, Lock, Stage, Switch, apply_overrides};
    let mut text = String::from("protection.beta=off\n");
    for sw in REGISTRY {
        text.push_str(&format!("protection.{}=off\n", sw.id()));
    }
    let o = conf(text.as_bytes()).protections;
    for sw in REGISTRY {
        let copy = Switch::new(sw.id(), sw.stage(), sw.default_mode(), sw.lock());
        apply_overrides(&[&copy], &o, &CountOnly);
        let locked = sw.lock() == Lock::Enforce;
        assert_eq!(locked, sw.stage() == Stage::Stable, "{}", sw.id());
        let want = if locked { Mode::Enforce } else { Mode::Off };
        assert_eq!(copy.mode(), want, "{}", sw.id());
    }
}

#[test]
fn cfg_017_only_a_provably_local_folder_gets_the_network_rule() {
    use crate::image_load_policy::{Location, classify};
    const FIXED: u32 = 3;
    const REMOTE: u32 = 4;
    let at = |path: &str| classify(path, &|d| if d == b'Z' { REMOTE } else { FIXED });
    assert_eq!(at("C:\\Games\\BO3"), Location::Local);
    assert_eq!(at("\\\\?\\C:\\Games"), Location::Local);
    for path in [
        "\\\\server\\share",
        "//server/share",
        "\\\\?\\UNC\\server\\share",
        "\\\\.\\unc\\server",
        "\\\\a\\C:\\Games",
        "\\\\?x\\C:\\Games",
        "Z:\\Games",
        "\\\\?\\Z:\\Games",
        "Games",
        "",
        "\\\\?\\Volume{x}\\Games",
    ] {
        assert_ne!(at(path), Location::Local, "{path:?}");
    }
}

#[test]
fn exc_021_020_a_hostile_crash_entry_stays_small_and_on_its_own_lines() {
    use crate::exceptions::crash::{CrashHeader, LineOut, render_panic_entry, render_script_fatal};
    struct Out(Vec<u8>);
    impl LineOut for Out {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend_from_slice(bytes);
        }
    }
    let header = CrashHeader {
        version: "test",
        time: 0,
    };
    let entry = |message: &[u8]| {
        let mut out = Out(Vec::new());
        render_script_fatal(&mut out, &header, 0, 0, message);
        out.0
    };
    let lines = |b: &[u8]| b.iter().filter(|&&c| c == b'\n').count();
    let normal = entry(b"undefined is not an array");
    let hostile = entry(&b"a\r\n=== fake entry ===\x1b[2J\0".repeat(1_000));
    assert_eq!(lines(&hostile), lines(&normal), "a message adds no line");
    assert!(hostile.len() < 4_096, "{} bytes", hostile.len());
    assert!(!hostile.contains(&0x1B) && !hostile.contains(&0));

    let panic = |message: &str| {
        let mut out = Out(Vec::new());
        render_panic_entry(&mut out, &header, "f.rs", 1, format_args!("{message}"));
        out.0
    };
    let hostile = panic(&"a\r\nCrash log v2 0 (x)\x1b[2J\0".repeat(1_000));
    assert_eq!(
        lines(&hostile),
        lines(&panic("boom")),
        "a panic adds no line"
    );
    assert!(hostile.len() <= 512, "{} bytes", hostile.len());
    assert!(!hostile.contains(&0x1B) && !hostile.contains(&0));
}

#[test]
fn exc_022_a_fatal_crash_always_stops_the_game() {
    use crate::exceptions::{Claim, DumpOwner, claim_dump};
    let owner = DumpOwner::new(0);
    assert_eq!(claim_dump(&owner, 1, true, || true), Claim::Write);
    assert_eq!(claim_dump(&owner, 2, false, || true), Claim::Skip);
    let mut waits = 0;
    let second = claim_dump(&owner, 2, true, || {
        waits += 1;
        waits < 50
    });
    assert_eq!(
        (second, waits),
        (Claim::SuspendProcess, 50),
        "never forever"
    );
}

#[test]
fn exc_033_votes_and_voice_are_off_at_every_start() {
    use crate::lifecycle::writes::planned;
    let value =
        |voice, name: &core::ffi::CStr| planned(voice).find(|w| w.name == name).map(|w| w.value);
    for voice in [false, true] {
        assert_eq!(value(voice, c"g_allowvote"), Some(c"0"), "voice={voice}");
    }
    assert_eq!(value(false, c"maxvoicepacketsperframe"), Some(c"0"));
    assert_eq!(value(true, c"maxvoicepacketsperframe"), None);
}
