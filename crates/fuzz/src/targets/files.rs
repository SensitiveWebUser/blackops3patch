// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;

use contracts::checklist::MODULE;
use contracts::mods_answers::{Answer, Answers, MAX_ENTRIES, NAME_CAP};
use contracts::start::{Start, TAG};
use installer_core::crash_log::{self, FIELD_MAX};
use installer_core::last_session::{self, LastSession};
use installer_core::vdf;
use logging::{LINE_MAX, Level, LineBuf, Timestamp};

use crate::input::Input;
use crate::run::Target;

const DIGITS: &[u8; 64] = b"00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

pub const MODS_ANSWERS: Target = Target {
    name: "mods-answers",
    seeds: || {
        let mut a = Answers::new();
        a.set([1; 32], Answer::Allow, b"one.dll");
        a.set([2; 32], Answer::Deny, b"");
        let named = [b"sha256=", &DIGITS[..], b" allow name=", &[b'n'; 250]].concat();
        vec![a.render(), named]
    },
    dict: &[
        b"sha256=", DIGITS, b" allow", b" deny", b" name=", b"\n", b"\r", b" ", b"\t",
    ],
    max_len: 1024,
    gate_runs: 15_000,
    run: mods_answers,
};

fn check_answers(a: &Answers) {
    assert!(a.entries().len() <= MAX_ENTRIES);
    let hashes: HashSet<_> = a.entries().iter().map(|e| e.sha256).collect();
    assert_eq!(hashes.len(), a.entries().len());
    for e in a.entries() {
        assert_eq!(a.lookup(&e.sha256), Some(e.answer));
        assert!(e.name.len() <= NAME_CAP && !e.name.iter().any(u8::is_ascii_control));
    }
    let again = Answers::parse(&a.render());
    assert_eq!(again.bad_lines(), 0);
    assert_eq!(again.entries(), a.entries());
}

fn mods_answers(b: &[u8]) {
    let mut a = Answers::parse(b);
    check_answers(&a);
    let mut i = Input::new(b);
    let (hash, answer) = (
        i.array(),
        [Answer::Allow, Answer::Deny][usize::from(i.flag())],
    );
    a.set(hash, answer, i.rest());
    assert_eq!(a.lookup(&hash), Some(answer));
    check_answers(&a);
    assert!(a.remove(&hash) && a.lookup(&hash).is_none());
}

pub const CRASH_LOG: Target = Target {
    name: "crash-log",
    seeds: || {
        let new = "blackops3patch 1.0.0\nCrash log v2 1700000000 x\nException: 0xC0000005 ACCESS\n\
                   Module: a.dll+0x10\nLikely culprit: none found\nScript error: Server\n\
                   Script message: m\nprotections fired: NET-001\n\npanic: a.rs:1: b\n";
        let long = format!("Crash log v2 1 x\nModule: {}\n", "m".repeat(FIELD_MAX + 1));
        [new, &long].map(|s| s.as_bytes().to_vec()).to_vec()
    },
    dict: &[
        b"Crash log v2 ",
        b"Exception: ",
        b"Module: ",
        b"Likely culprit: ",
        b"Script error: ",
        b"Script message: ",
        b"panic: ",
        b"protections fired: ",
        b"\n\n",
    ],
    max_len: 4096,
    gate_runs: 15_000,
    run: crash_log,
};

fn crash_log(b: &[u8]) {
    let text = String::from_utf8_lossy(b);
    let r = crash_log::parse(&text);
    assert!(r.entries.len() <= crash_log::MAX_ENTRIES);
    assert!(!r.more || r.entries.len() == crash_log::MAX_ENTRIES);
    for e in &r.entries {
        let fields = [
            &e.version,
            &e.code,
            &e.exception,
            &e.module,
            &e.culprit,
            &e.script,
            &e.script_message,
            &e.panic,
        ];
        for f in fields.into_iter().flatten() {
            assert!(f.chars().count() <= FIELD_MAX, "a field past its limit");
            assert!(!f.contains('\n'));
        }
    }
    let next = format!("{text}\nCrash log v2 1234567 x\nModule: next.dll\n");
    let r = crash_log::parse(&next);
    assert_eq!(r.entries[0].time_secs, Some(1_234_567));
    assert_eq!(r.entries[0].module.as_deref(), Some("next.dll"));
}

const OFF: &str = "protect: NET-034 off";
const NOT_ACTIVE: &str = "protect: STEAM-020 enforce NOT ACTIVE: hook hkX not installed";
const SOME_ACTIVE: &str = "protect: checklist v1: 1 of 20 NOT ACTIVE; online play refused";
const ALL_ACTIVE: &str = "protect: checklist v1: all 9 protections active (0 off by conf)";
const SUMMARY: &str = "protect: NET-042 last 5s: checked 4, passed 1, would block 3";

pub const LAST_SESSION: Target = Target {
    name: "last-session",
    seeds: || {
        let real = checklist();
        let cut = real[..3].concat();
        let all = line(2025, Level::Info, MODULE, ALL_ACTIVE);
        let start = event(TAG, Start::Active.text());
        let quoted = [ALL_ACTIVE, SOME_ACTIVE, NOT_ACTIVE, OFF, SUMMARY].map(str::to_owned);
        [real.concat(), cut, all, start]
            .into_iter()
            .chain(quoted)
            .map(String::into_bytes)
            .collect()
    },
    dict: &[
        b"2025-01-01 00:00:00.000 ",
        b"INFO  t1     ",
        b"WARN  t1     ",
        b"START       ",
        b"starting",
        b"protected",
        b"lifecycle::live ",
        b"protections  ",
        b"protect: ",
        b"checklist v1: ",
        b"all 9 protections active (0 off by conf)",
        b"1 of 20 NOT ACTIVE; online play refused",
        b"NET-034 off",
        b"STEAM-020 enforce NOT ACTIVE: ",
        b"STEAM-020 enforce active",
        b"NET-042 last 5s: checked 4, passed 1, ",
        b"would block 3",
        b"\r\n",
    ],
    max_len: 2048,
    gate_runs: 15_000,
    run: last_session,
};

fn line(year: u16, level: Level, module: &str, msg: &str) -> String {
    let at = Timestamp {
        year,
        ..Timestamp::default()
    };
    let mut out = LineBuf::<LINE_MAX>::with_reserve(2);
    logging::render_line(&mut out, at, level, 1, module, format_args!("{msg}"));
    out.as_str().to_owned()
}

fn event(tag: &str, msg: &str) -> String {
    let mut out = LineBuf::<LINE_MAX>::with_reserve(2);
    logging::render_event(&mut out, Timestamp::default(), tag, format_args!("{msg}"));
    format!("{}\r\n", out.as_str())
}

fn checklist() -> [String; 6] {
    [
        event(TAG, Start::Unfinished.text()),
        line(2026, Level::Info, MODULE, OFF),
        line(2026, Level::Warn, MODULE, NOT_ACTIVE),
        line(2026, Level::Warn, MODULE, SOME_ACTIVE),
        line(2026, Level::Info, "protections", SUMMARY),
        event(TAG, Start::Degraded.text()),
    ]
}

fn last_session(b: &[u8]) {
    if let LastSession::Checked {
        not_active_count,
        not_active,
        rows_missing,
        ..
    } = last_session::parse(b).0
    {
        let ids: HashSet<_> = not_active.iter().map(|r| &r.id).collect();
        assert_eq!(ids.len(), not_active.len(), "an id listed twice");
        assert_eq!(rows_missing, not_active_count as usize > not_active.len());
    }

    let real = checklist();
    let want = last_session::parse(real.concat().as_bytes());
    assert!(matches!(want.0, LastSession::Checked { counted: 20, .. }));

    let text = String::from_utf8_lossy(b);
    let quoted = [Level::Error, Level::Warn, Level::Info, Level::Debug]
        .map(|level| line(2025, level, "net::lobby", &text))
        .concat()
        + &event("NOTE", &text);
    let mixed = format!("{quoted}{}{quoted}", real.join(&quoted));
    assert_eq!(last_session::parse(mixed.as_bytes()), want, "quoted text");

    let later = [b, b"\n", real.concat().as_bytes()].concat();
    assert_eq!(last_session::parse(&later), want, "an older log");
}

pub const LIBRARY_PATHS: Target = Target {
    name: "library-paths",
    seeds: || {
        [
            r#""libraryfolders" { "0" { "path" "C:\\Steam" "label" "path" } }"#,
            "// \"path\" \"/commented\"\n\"0\" { path /a \"path\" \"/b \\\"q\\\"\" }",
            r#""path" "unterminated"#,
        ]
        .map(|s| s.as_bytes().to_vec())
        .to_vec()
    },
    dict: &[
        b"\"path\"",
        b"path ",
        b"\"",
        b"\\",
        b"\\\"",
        b"\\n",
        b"{",
        b"}",
        b"//",
        b"\n",
        b"\t",
    ],
    max_len: 1024,
    gate_runs: 15_000,
    run: library_paths,
};

fn library_paths(b: &[u8]) {
    let text = String::from_utf8_lossy(b);
    let found = vdf::library_paths(&text);
    assert!(found.iter().map(String::len).sum::<usize>() <= text.len());

    let paths: Vec<&str> = text.split('\n').collect();
    let file: String = paths
        .iter()
        .map(|p| p.replace('\\', r"\\").replace('"', "\\\""))
        .map(|p| format!("\"0\" {{ \"path\" \"{p}\" \"label\" \"path\" }}\n"))
        .collect();
    assert_eq!(vdf::library_paths(&file), paths);
}
