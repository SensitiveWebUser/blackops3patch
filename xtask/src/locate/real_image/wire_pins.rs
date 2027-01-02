// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use game_data::addr::{self, Rva};
use game_data::anchors::{
    BUNDLE_FLUSH, FRIENDS_REFRESH, LINE_READER, NET_WORKER, RECORD_RECEIVER, SV_CONNECTIONLESS,
};
use game_data::caps::{FRAG_RECORD_CAP, OOB_LINE_CAP};
use game_data::netproto::{client_command, connectionless, fragment, menu_response};
use game_data::steam::{self, FRIEND_FLAG_IMMEDIATE, lobby_type};

use super::matcher::{
    Expect, Insn, Shows, call_setup, call_target, calls_to, imm, next_call, ptr_width, rip, row,
    sets,
};
use super::net_pins::game_strings;
use super::{Image, Loaded, controls_miss, function_insns, insns, rows_hold};

fn calls(list: &[Insn], img: &Image, target: Rva) -> Vec<usize> {
    calls_to(list, target, img.image_base())
}

fn wire(func: (&'static str, Rva), mnemonic: &'static str, v: u64) -> Expect {
    row(func, imm(mnemonic, v), "a wire value")
}

fn writer_width(l: &Loaded, img: &Image, rva: u32) -> Option<usize> {
    let list = function_insns(l, img, rva).ok()?;
    list.iter().find_map(|i| {
        let ops = i.text.split_once(char::is_whitespace)?.1.trim();
        let (dst, _) = ops.split_once(',')?;
        let index = dst.split_once("PTR [r8+")?.1.strip_suffix(']')?;
        if i.mnemonic() != "mov" || index.starts_with("0x") {
            return None;
        }
        usize::try_from(ptr_width(dst)?).ok()
    })
}

fn written(l: &Loaded, img: &Image, list: &[Insn], from: usize) -> Vec<usize> {
    let base = img.image_base();
    list.iter()
        .skip(from + 1)
        .filter_map(|i| call_target(i, base))
        .map_while(|t| writer_width(l, img, t))
        .collect()
}

fn position(list: &[Insn], mnemonic: &'static str, v: u64) -> usize {
    let s = imm(mnemonic, v);
    list.iter()
        .position(|i| super::matcher::shows(i, &s, 0))
        .unwrap_or_else(|| panic!("no `{mnemonic} ..,{v:#x}`"))
}

fn byte_imm(list: &[Insn], mnemonic: &str, v: u8) -> bool {
    let unsigned = format!(",{v:#x}");
    let signed = format!(",-{:#x}", v.wrapping_neg());
    list.iter().any(|i| {
        i.mnemonic() == mnemonic
            && (i.text.ends_with(&unsigned) || v >= 0x80 && i.text.ends_with(&signed))
    })
}

#[test]
fn fragment_layout_agrees_with_the_writers_and_the_receiver() {
    image_or_skip!(l, img);
    let marker = u64::from(fragment::MARKER);
    let record_kind = u64::from(fragment::ENTRY_KIND_RECORD);
    let record_cap = FRAG_RECORD_CAP as u64;

    let worker = insns(l, &img, NET_WORKER);
    assert!(!calls(&worker, &img, BUNDLE_FLUSH.1).is_empty());
    assert!(!calls(&worker, &img, RECORD_RECEIVER.1).is_empty());
    let flush = insns(l, &img, BUNDLE_FLUSH);
    assert!(!calls(&flush, &img, addr::NET_BUNDLE_SEND).is_empty());

    let rows = [
        wire(BUNDLE_FLUSH, "mov", marker),
        wire(BUNDLE_FLUSH, "or", record_kind),
        wire(RECORD_RECEIVER, "mov", record_cap),
    ];
    rows_hold(l, &img, &rows, "fragment");
    assert!(byte_imm(&worker, "cmp", fragment::MARKER));
    assert!(byte_imm(&worker, "and", fragment::ENTRY_KIND_MASK));
    assert!(
        !byte_imm(&worker, "cmp", fragment::MARKER + 1),
        "control matched"
    );
    assert!(
        !byte_imm(&worker, "and", fragment::ENTRY_KIND_MASK + 1),
        "control matched"
    );
    let controls = [
        wire(BUNDLE_FLUSH, "mov", marker + 1),
        wire(BUNDLE_FLUSH, "or", record_kind + 1),
        wire(RECORD_RECEIVER, "mov", record_cap + 1),
    ];
    controls_miss(l, &img, &controls);

    let base = img.image_base();
    let send = insns(l, &img, f!(NET_FRAGMENT_SEND));
    let mut sender = send
        .iter()
        .filter_map(|i| call_target(i, base))
        .filter_map(|t| function_insns(l, &img, t).ok())
        .filter(|c| c.iter().any(|i| i.text.ends_with(&format!(",{marker:#x}"))));
    let sender = sender.next().expect("a callee writes the marker");
    let at = position(&sender, "mov", marker);
    let header = written(l, &img, &sender, at);
    assert_eq!(header, [1, 8, 8, 1, 2, 4, 1, 1, 2]);
    assert_eq!(header.iter().sum::<usize>(), fragment::HDR);
    assert_eq!(header.iter().take(3).sum::<usize>(), fragment::PREFIX);

    let prefix = written(l, &img, &flush, position(&flush, "mov", marker));
    assert_eq!(prefix.iter().sum::<usize>(), fragment::PREFIX);
    let entry = written(l, &img, &flush, position(&flush, "or", record_kind));
    assert_eq!(entry.iter().sum::<usize>(), fragment::ENTRY_HDR);
    let marker_write = next_call(&sender, at).expect("the marker write");
    let late = written(l, &img, &sender, marker_write);
    assert_eq!(late.iter().sum::<usize>(), fragment::HDR - 1);
}

#[test]
fn the_server_line_reader_stores_the_line_cap() {
    image_or_skip!(l, img);
    let list = insns(l, &img, SV_CONNECTIONLESS);
    let reads = calls(&list, &img, LINE_READER.1);
    assert_eq!(reads.len(), 1, "one command-line read");
    let setup = call_setup(&list, reads[0]);
    assert!(sets(setup, "r8d", OOB_LINE_CAP as u64));
    assert!(
        !sets(setup, "r8d", OOB_LINE_CAP as u64 + 1),
        "control matched"
    );
    assert!(
        !sets(setup, "r8d", OOB_LINE_CAP as u64 - 1),
        "control matched"
    );
}

#[test]
fn menu_response_shape_agrees_with_both_handlers() {
    image_or_skip!(l, img);
    let argc = |list: &[Insn], n: i32| {
        list.iter().any(|i| {
            i.mnemonic() == "cmp" && i.text.contains("*4") && i.text.ends_with(&format!(",{n:#x}"))
        })
    };
    let args = [
        menu_response::SERVER_ID_ARG,
        menu_response::MENU_INDEX_ARG,
        menu_response::RESPONSE_ARG,
    ];
    for f in [f!(CMD_MENU_RESPONSE_F), f!(CMD_MENU_RESPONSE_CACHED_F)] {
        let list = insns(l, &img, f);
        assert!(argc(&list, menu_response::ARGC), "{}: argc", f.0);
        assert!(!argc(&list, menu_response::ARGC + 1), "{}: control", f.0);
        let reads = calls(&list, &img, addr::SV_CMD_ARGV_BUFFER);
        let index = |at: usize| (0..8).find(|&n| sets(call_setup(&list, at), "ecx", n as u64));
        let got: Vec<Option<i32>> = reads.iter().map(|&at| index(at)).collect();
        assert_eq!(got, args.map(Some), "{}: argv indices", f.0);
    }
}

#[test]
fn menu_responses_are_the_strings_the_handlers_load() {
    image_or_skip!(l, img);
    let rva_of = |s: &CStr| {
        let at = game_strings(&img, s.to_bytes());
        assert!(at.len() <= 1, "{s:?} is not unique");
        at.first().copied().map(Rva)
    };
    let loads = |f: (&'static str, Rva), s: &CStr| {
        let target = rva_of(s).unwrap_or_else(|| panic!("{s:?} is not a game string"));
        let rip = rip(target, 0);
        insns(l, &img, f)
            .iter()
            .any(|i| i.mnemonic() == "lea" && super::matcher::shows(i, &rip, img.image_base()))
    };
    let plain = f!(CMD_MENU_RESPONSE_F);
    let cached = f!(CMD_MENU_RESPONSE_CACHED_F);
    for s in [
        menu_response::BAD_SPAWN,
        menu_response::KILL_SERVER,
        menu_response::END_GAME,
        menu_response::END_ROUND,
    ] {
        assert!(loads(plain, s), "{}: {s:?}", plain.0);
    }
    for f in [plain, cached] {
        assert!(loads(f, menu_response::BAD), "{}: bad", f.0);
    }
    assert!(!loads(cached, menu_response::END_ROUND), "control matched");
    assert!(
        rva_of(menu_response::RESTART_LEVEL_ZM).is_none(),
        "the Zombies restart is ours"
    );
}

#[test]
fn steam_arguments_agree_with_the_game_calls() {
    image_or_skip!(l, img);
    let vcall = |list: &[Insn], slot: usize| {
        let s = Shows::VCall(slot * 8);
        list.iter()
            .position(|i| super::matcher::shows(i, &s, 0))
            .unwrap_or_else(|| panic!("no call through slot {slot}"))
    };
    let flag = FRIEND_FLAG_IMMEDIATE as u64;
    let friends = insns(l, &img, FRIENDS_REFRESH);
    let count = call_setup(&friends, vcall(&friends, steam::FRIENDS_GET_COUNT));
    let by_index = call_setup(&friends, vcall(&friends, steam::FRIENDS_GET_BY_INDEX));
    assert!(sets(count, "edx", flag) && sets(by_index, "r9d", flag));
    assert!(
        !sets(count, "edx", flag + 1) && !sets(by_index, "r9d", flag + 1),
        "control"
    );

    let create = steam::SWAP_ORDER
        .iter()
        .find(|s| s.name == "CreateLobby")
        .expect("CreateLobby is swapped");
    let lobby = insns(l, &img, f!(LOBBY_CREATE_AGAIN));
    let setup = call_setup(&lobby, vcall(&lobby, create.index));
    assert!(sets(setup, "edx", lobby_type::PUBLIC as u64));
    assert!(
        !sets(setup, "edx", lobby_type::FRIENDS_ONLY as u64),
        "control"
    );
}

const NOT_GAME_STRINGS: [&[u8]; 1] = [b"infoResponse"];

#[test]
fn command_names_are_strings_the_game_knows() {
    image_or_skip!(img);
    let known = |cmd: &[u8]| !game_strings(&img, cmd).is_empty();
    let more = [
        client_command::VIDEO_START,
        client_command::VIDEO_START_LOOPED,
        connectionless::REQUEST_STATS.to_bytes(),
    ];
    let names = connectionless::CLIENT_ACCEPTS.iter().chain(&more);
    for cmd in names {
        assert_eq!(
            known(cmd),
            !NOT_GAME_STRINGS.contains(cmd),
            "`{}`",
            String::from_utf8_lossy(cmd)
        );
    }
    assert!(!known(b"video_startX"), "control matched");
    assert!(
        !known(connectionless::REQUEST_STATS_NL.to_bytes()),
        "the newline form is ours"
    );
}
