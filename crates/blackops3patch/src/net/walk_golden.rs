// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{HashMap, VecDeque};

use super::scripted::{Call, FnPackager};
use crate::protections::Decision;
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

fn section(text: &mut String, name: &str, verdict: impl core::fmt::Debug, log: &[String]) {
    text.push_str(&format!("# {name} -> {verdict:?}\n"));
    for l in log {
        text.push_str(l);
        text.push('\n');
    }
}

fn walks() -> String {
    let mut t = String::new();

    let mut p = packager(&[(0x18, 18)], &[]);
    let v = join_party::package_inspect(&mut p);
    section(&mut t, "join party, 18 members", v, &p.log);

    let mut p = packager(&[], &[]);
    let v = heartbeat_nominees::package_inspect(&mut p);
    section(&mut t, "host heartbeat, 18 nominees", v, &p.log);

    let ty2 = crate::protections::net::lobby_inspect::MESSAGE_TYPE_LOBBY_STATE;
    let ty3 = crate::protections::net::lobby_inspect::MESSAGE_TYPE_LOBBY_STATE_GAME;
    for mode in [0, 3] {
        let mut p = packager(&[(0x60, 18), (0x14, mode)], &[]);
        let v = lobby_state::package_inspect(&mut p, ty2);
        section(&mut t, &format!("lobby state, mode {mode}"), v, &p.log);
    }
    for mode in [0, 1, 2, 3] {
        let ints = [
            (0x60, 18),
            (0x14, mode),
            (0x8, 0),
            (0x5454, 216),
            (0x72D8, 0xC000),
        ];
        let mut p = packager(&ints, &[]);
        let v = lobby_state::package_inspect(&mut p, ty3);
        section(
            &mut t,
            &format!("lobby state game, mode {mode}, main mode 0"),
            v,
            &p.log,
        );
    }

    let e = [true, true, true, false, true, true, true, false, false];
    let mut p = packager(&[], &e);
    let v = super::info_response::info_response_safe(&mut p, |_| Decision::Continue);
    section(&mut t, "info response, two lobbies", v, &p.log);

    let mut p = packager(&[], &[]);
    let v = super::peer_info::package_parse(&mut p);
    section(&mut t, "peer info", v, &p.log);
    let mut p = packager(&[], &[]);
    let v = super::reliable_data::package_parse(&mut p);
    section(&mut t, "reliable data", v, &p.log);
    let mut p = packager(&[], &[]);
    let v = super::content_relay::package_parse(&mut p);
    section(&mut t, "content relay", v, &p.log);
    let mut p = packager(&[], &[]);
    let v = super::host_disconnect::package_parse(&mut p);
    section(&mut t, "host disconnect", v, &p.log);
    let mut p = packager(&[], &[]);
    let v = super::agreement_response::package_parse(&mut p);
    section(&mut t, "agreement response", v, &p.log);
    let mut p = packager(&[], &[]);
    let v = super::migrate_test::package_parse(&mut p);
    section(
        &mut t,
        "migrate test",
        v.map(|m| (m.lobby_type, m.xuid)),
        &p.log,
    );
    let mut p = packager(&[], &[]);
    let v = super::migrate_start::package_parse(&mut p);
    section(&mut t, "migrate start", v, &p.log);
    t
}

#[test]
fn packager_walks_match_the_golden_log() {
    let got = walks();
    if std::env::var_os("BLACKOPS3PATCH_BLESS").is_some() {
        std::fs::write(GOLDEN, &got).expect("write the golden log");
        return;
    }
    let want = std::fs::read_to_string(GOLDEN).expect("read the golden log");
    if got != want {
        let first = got
            .lines()
            .zip(want.lines())
            .position(|(g, w)| g != w)
            .unwrap_or_else(|| got.lines().count().min(want.lines().count()));
        panic!(
            "Packager walks changed at line {}: got {:?}, want {:?}; review, then rerun with \
             BLACKOPS3PATCH_BLESS=1",
            first + 1,
            got.lines().nth(first),
            want.lines().nth(first)
        );
    }
}

#[test]
fn every_walk_is_clean_and_full() {
    let t = walks();
    for head in t.lines().filter(|l| l.starts_with("# ")) {
        let (_, verdict) = head.split_once(" -> ").expect("a verdict");
        let parsed = verdict
            .strip_prefix("Some(")
            .is_some_and(|v| v.starts_with(|c: char| c == '(' || c.is_ascii_digit()));
        assert!(verdict == "None" || verdict == "0" || parsed, "{head}");
    }
    let count = |needle: &str| t.lines().filter(|l| l.starts_with(needle)).count();
    assert_eq!(count("mutable"), 6 * 18);
    assert!(t.contains("# info response, two lobbies -> 0"));
}
