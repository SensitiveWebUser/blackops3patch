// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{HashMap, VecDeque};

use game_data::layout::{join_party as jp, lobby_state as ls};

use super::packager::Packager;
use super::scripted::{Call, FnPackager};
use super::{
    agreement_response, content_relay, host_disconnect, migrate_start, migrate_test, peer_info,
    reliable_data,
};
use crate::protections::Decision;
use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;
use crate::protections::net::{heartbeat_nominees, join_party, lobby_state};

const GOLDEN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/packager_walks.txt");

fn packager(
    ints: &[(usize, i32)],
    elements: &[bool],
) -> FnPackager<Vec<u8>, impl FnMut(Call<'_>, &mut [u8]) -> bool + use<>> {
    let ints: HashMap<usize, i32> = ints.iter().copied().collect();
    let mut elements: VecDeque<bool> = elements.iter().copied().collect();
    let out = vec![0u8; game_data::layout::LOBBY_STATE_GAME_SIZE];
    FnPackager::new(out, move |c, out: &mut [u8]| {
        match c {
            Call::Int(_, o) | Call::Uint(_, o) => {
                if let Some(v) = ints.get(&o) {
                    out[o..o + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            Call::Bool(k, o) if k == c"valid" => out[o] = 1,
            Call::Element(e) => return elements.pop_front().unwrap_or(e),
            _ => {}
        }
        true
    })
}

struct Walk {
    name: String,
    verdict: String,
    log: Vec<String>,
}

fn walk(name: impl Into<String>, verdict: impl core::fmt::Debug, log: Vec<String>) -> Walk {
    Walk {
        name: name.into(),
        verdict: format!("{verdict:?}"),
        log,
    }
}

/// Writes the lobby body and the vote list once. Every later copy must be equal and becomes one line.
fn render(walks: &[Walk]) -> String {
    let mut out = Vec::new();
    let (mut body, mut votes) = (None, None);
    for w in walks {
        out.push(format!("# {} -> {}", w.name, w.verdict));
        let mut rest = &w.log[..];
        if w.name.starts_with("lobby state") {
            let (from, first) = *body.get_or_insert((&w.name, rest));
            if *from != w.name {
                rest = rest
                    .strip_prefix(first)
                    .unwrap_or_else(|| panic!("{} has another lobby body", w.name));
                out.push(format!("= {from} ({} lines)", first.len()));
            }
        }
        let find = |from: usize, line: &str| {
            let at = rest[from..].iter().position(|l| l.starts_with(line))?;
            Some(from + at)
        };
        if let Some(start) = find(0, "int \"votecount\"") {
            let end = find(start, "array \"clientlist\"").expect("a client list after the votes");
            let (from, first) = *votes.get_or_insert((&w.name, &rest[start..end]));
            if *from != w.name {
                assert!(rest[start..end] == *first, "{} has other votes", w.name);
                out.extend_from_slice(&rest[..start]);
                out.push(format!("= votes of {from} ({} lines)", first.len()));
                rest = &rest[end..];
            }
        }
        out.extend_from_slice(rest);
    }
    out.join("\n") + "\n"
}

type Parse = fn(&mut dyn Packager) -> String;

const FIXED: [(&str, usize, Parse); 7] = [
    ("peer info", 3, |p| {
        format!("{:?}", peer_info::package_parse(p))
    }),
    ("reliable data", 2, |p| {
        format!("{:?}", reliable_data::package_parse(p))
    }),
    ("content relay", 2, |p| {
        format!("{:?}", content_relay::package_parse(p))
    }),
    ("host disconnect", 2, |p| {
        format!("{:?}", host_disconnect::package_parse(p))
    }),
    ("agreement response", 2, |p| {
        format!("{:?}", agreement_response::package_parse(p))
    }),
    ("migrate test", 5, |p| {
        let parsed = migrate_test::package_parse(p);
        format!("{:?}", parsed.map(|m| (m.lobby_type, m.xuid)))
    }),
    ("migrate start", 2, |p| {
        format!("{:?}", migrate_start::package_parse(p))
    }),
];

fn walks() -> Vec<Walk> {
    let mut t = Vec::new();

    let mut p = packager(&[(jp::MEMBER_COUNT, 18)], &[]);
    let v = join_party::package_inspect(&mut p);
    t.push(walk("join party, 18 members", v, p.log));

    let mut p = packager(&[], &[]);
    let v = heartbeat_nominees::package_inspect(&mut p);
    t.push(walk("host heartbeat, 18 nominees", v, p.log));

    let ty2 = game_data::netproto::msg_type::LOBBY_STATE;
    let ty3 = game_data::netproto::msg_type::LOBBY_STATE_GAME;
    for mode in [0, 3] {
        let mut p = packager(&[(ls::CLIENT_COUNT, 18), (ls::LOBBY_MODE, mode)], &[]);
        let v = lobby_state::package_inspect(&mut p, ty2);
        t.push(walk(format!("lobby state, mode {mode}"), v, p.log));
    }
    for mode in [0, 1, 2, 3] {
        let ints = [
            (ls::CLIENT_COUNT, 18),
            (ls::LOBBY_MODE, mode),
            (ls::MAIN_MODE, 0),
            (ls::VOTE_COUNT, ls::MAX_VOTES as i32),
            (ls::SETTINGS_SIZE, ls::SETTINGS_MAX),
        ];
        let mut p = packager(&ints, &[]);
        let v = lobby_state::package_inspect(&mut p, ty3);
        let name = format!("lobby state game, mode {mode}, main mode 0");
        t.push(walk(name, v, p.log));
    }

    let e = [true, true, true, false, true, true, true, false, false];
    let mut p = packager(&[], &e);
    let v = super::info_response::info_response_safe(&mut p, |_| Decision::Continue);
    t.push(walk("info response, two lobbies", v, p.log));

    for (name, _, parse) in FIXED {
        let mut p = packager(&[], &[]);
        let v = parse(&mut p);
        t.push(walk(name, format_args!("{v}"), p.log));
    }
    t
}

#[test]
fn packager_walks_match_the_golden_log() {
    let got = render(&walks());
    if std::env::var_os("BLACKOPS3PATCH_BLESS").is_some() {
        std::fs::write(GOLDEN, &got).expect("write the golden log");
        panic!("The golden log was written: review it, unset BLACKOPS3PATCH_BLESS and run again");
    }
    let want = std::fs::read_to_string(GOLDEN).expect("read the golden log");
    if got != want {
        let first = got
            .lines()
            .zip(want.lines())
            .position(|(g, w)| g != w)
            .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
        panic!(
            "Packager walks changed at line {}: got {:?}, want {:?}; review, then run once \
             with BLACKOPS3PATCH_BLESS=1 to write them",
            first + 1,
            got.lines().nth(first),
            want.lines().nth(first)
        );
    }
}

#[test]
fn a_fixed_message_stops_at_its_first_failed_field() {
    for (name, fields, parse) in FIXED {
        for fail in 0..=fields {
            let mut p = ScriptedPackager::new(&vec![true; fail]);
            let parsed = parse(&mut p) != "None";
            assert_eq!(parsed, fail == fields, "{name}, field {fail}");
            assert_eq!(p.log.len(), (fail + 1).min(fields), "{name}, field {fail}");
        }
    }
}

#[test]
fn every_walk_is_clean_and_full() {
    let walks = walks();
    for w in &walks {
        let parsed = w
            .verdict
            .strip_prefix("Some(")
            .is_some_and(|v| v.starts_with(|c: char| c == '(' || c.is_ascii_digit()));
        let clean = w.verdict == "None" || w.verdict == "0" || parsed;
        assert!(clean, "{} -> {}", w.name, w.verdict);
    }
    let lines = walks.iter().flat_map(|w| &w.log);
    assert_eq!(lines.filter(|l| l.starts_with("mutable")).count(), 6 * 18);
    let info = walks
        .iter()
        .find(|w| w.name == "info response, two lobbies");
    assert_eq!(info.map(|w| w.verdict.as_str()), Some("0"));
}
