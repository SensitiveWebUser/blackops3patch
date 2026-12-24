// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashSet;

use contracts::mods_answers::{Answer, Answers, MAX_ENTRIES, NAME_CAP};
use installer_core::crash_log::{self, FIELD_MAX};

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
        let old = "Crash log 0000000065000000\nModule: C:\\Users\\n\\a.dll\n\
                   [00000000]Exception at (0000000000000010) x\n\nException: 0x1\n";
        let script = "Script Exception Type: Client\n\t at: 1 Error Message: m\n";
        let long = old.replace("a.dll", &"a".repeat(FIELD_MAX - 4));
        [new, old, script, &long]
            .map(|s| s.as_bytes().to_vec())
            .to_vec()
    },
    dict: &[
        b"Crash log v2 ",
        b"Crash log 0000000065000000\n",
        b"Exception: ",
        b"Module: ",
        b"Likely culprit: ",
        b"Script error: ",
        b"Script message: ",
        b"panic: ",
        b"protections fired: ",
        b"Script Exception Type: ",
        b"Error Message: ",
        b"\t at: ",
        b"]Exception at (0000000000000010)",
        b"\n\n",
        b"\\",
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
            &e.fired,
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
