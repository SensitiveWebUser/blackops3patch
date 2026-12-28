// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use proptest::prelude::*;

use super::fixtures::{MEMBER, Session};
use crate::game::misc_hooks::{
    CHARACTER_INDEX_REJECT, CharacterIndex, Directive, INPUT_CAP, ModelString,
    allocate_node_verdict, character_index, model_path_allowed, model_string_replacement,
    replace_directive_changed, system_info_copy,
};
use crate::protections::activity::Verdict;
use crate::protections::sites::{self, GsP2pInput, ParagonIconInput, RequirePathInput, VideoInput};
use crate::protections::{CountOnly, Decision};
use crate::steam::chat::{LobbyView, filter_chat_entry};

struct FixtureLobby(Session);

impl LobbyView for FixtureLobby {
    fn controlling_session(&self, _: i32) -> bool {
        true
    }
    fn session(&self, _: i32) -> Option<usize> {
        Some(1)
    }
    fn client_xuid(&self, _: usize, n: i32) -> Option<u64> {
        self.0.member(usize::try_from(n).ok()?)
    }
}

const STRANGER: u64 = 0x0110_0001_0000_0099;

fn chat(sender: u64, buf: &mut [u8], result: i32, cub: i32) -> i32 {
    let lobby = FixtureLobby(Session::host_and_member());
    filter_chat_entry(
        result,
        sender,
        &lobby,
        buf,
        cub,
        1,
        |i| sites::lobby_chat_entry(i, &CountOnly),
        &CountOnly,
    )
}

#[test]
fn steam_004_chat_from_outside_the_lobby_is_dropped() {
    for sender in [STRANGER, 0, u64::MAX] {
        let mut buf = *b"^1hello\0";
        assert_eq!(chat(sender, &mut buf, 8, 8), 0);
        assert_eq!(&buf, b"^1hello\0");
    }
    let mut buf = *b"hello\0\0\0";
    assert_eq!(chat(MEMBER, &mut buf, 6, 8), 6);
}

proptest! {
    #[test]
    fn steam_004_lying_chat_lengths_stay_in_the_buffer(
        bytes in prop::collection::vec(any::<u8>(), 1..64),
        result in any::<i32>(),
        cub in any::<i32>(),
    ) {
        let mut buf = bytes.clone();
        let n = buf.len();
        let got = chat(MEMBER, &mut buf, result, cub);
        prop_assert_eq!(got, result);
        prop_assert_eq!(buf.len(), n);
        if result > 0 && cub > 0 {
            let window = (cub as usize).min(n);
            prop_assert!(buf[..window].contains(&0), "the line is terminated inside cub");
        }
    }
}

#[test]
fn steam_007_over_long_and_deeply_nested_strings() {
    let mut out = vec![0u8; INPUT_CAP];
    assert_eq!(
        replace_directive_changed(&[b'a'; INPUT_CAP], &mut out).0,
        Directive::Reject
    );
    assert_eq!(
        replace_directive_changed(&[b'a'; 1 << 20], &mut out).0,
        Directive::Reject
    );
    let hostile: [Vec<u8>; 5] = [
        b"[{".repeat(2047),
        b"^B".repeat(2047),
        [&b"[{"[..], &[b'k'; 200][..], b"}]"].concat(),
        [&b"^B"[..], &[b'k'; 200][..], b"^B"].concat(),
        b"[{[{[{^B^B}]".repeat(300),
    ];
    for s in hostile {
        match replace_directive_changed(&s, &mut out).0 {
            Directive::Forward { len } => {
                assert!(len < out.len());
                assert_eq!(out[len], 0);
            }
            Directive::Reject => assert!(s.len() >= INPUT_CAP),
        }
    }
}

proptest! {
    #[test]
    fn steam_007_any_string_is_bounded(
        s in prop::collection::vec(prop_oneof![Just(b'['), Just(b'{'), Just(b'}'), Just(b']'), Just(b'^'), Just(b'B'), any::<u8>()], 0..5000),
    ) {
        let mut out = vec![0u8; INPUT_CAP];
        if let Directive::Forward { len } = replace_directive_changed(&s, &mut out).0 {
            prop_assert!(len < out.len());
            prop_assert_eq!(out[len], 0);
        }
    }
}

#[test]
fn steam_008_over_long_and_unterminated_model_strings() {
    let mut input = [0u8; INPUT_CAP];
    match model_string_replacement(&[b'x'; 1 << 16], &mut input) {
        ModelString::Forward { len } | ModelString::Replaced { len } => {
            assert!(len < INPUT_CAP)
        }
    }
    let unterminated = [&b"name $("[..], &[b'a'; 5000][..]].concat();
    assert!(matches!(
        model_string_replacement(&unterminated, &mut input),
        ModelString::Replaced { .. }
    ));
}

#[test]
fn steam_009_010_over_long_model_paths_are_refused() {
    let key63 = vec![b'k'; 63];
    let key64 = vec![b'k'; 64];
    assert!(model_path_allowed(&key63));
    assert!(!model_path_allowed(&key64));
    assert!(!model_path_allowed(
        &[&b"a."[..], &key64[..], b".b"].concat()
    ));
    assert!(!model_path_allowed(&[&[b'.'; 10][..], &key64[..]].concat()));
    assert_ne!(allocate_node_verdict(None, || 10), Verdict::Passed);
    assert_ne!(allocate_node_verdict(Some(&key64), || 10), Verdict::Passed);
    assert_ne!(allocate_node_verdict(Some(b"a.b"), || 0), Verdict::Passed);
    assert_eq!(
        allocate_node_verdict(Some(b"a.b"), || 0x8000),
        Verdict::Passed
    );
    assert_eq!(allocate_node_verdict(Some(b"a.b"), || 1), Verdict::Passed);
}

#[test]
fn steam_011_hostile_character_indices_get_the_hooks_refusal() {
    let mut mem = game_data::memory::fake::FakeMemory::new();
    mem.map(0, &[1; 0x2000]);
    for (table, index) in [(0usize, 0), (0x1000, -1), (0x1000, i32::MIN)] {
        assert_eq!(
            character_index(table, index, |_| false, &mem),
            CharacterIndex::Reject,
            "{table:#x} {index}"
        );
    }
    assert_eq!(
        character_index(0x1000, 3, |_| true, &mem),
        CharacterIndex::Reject
    );
    assert_eq!(CHARACTER_INDEX_REJECT, -1.0);
}

const GUARD: usize = 16;

#[test]
fn steam_016_short_version_buffers_are_never_overrun() {
    let text = contracts::version::VERSION_FULL.as_bytes();
    for n in 0..text.len() + 3 {
        let mut b = vec![0xEEu8; n + GUARD];
        let ok = system_info_copy(&mut b[..n]);
        assert!(b[n..].iter().all(|&g| g == 0xEE), "wrote past {n}");
        if n == 0 {
            assert!(!ok);
            continue;
        }
        let k = text.len().min(n - 1);
        assert!(ok);
        assert_eq!(&b[..k], &text[..k], "n={n}");
        assert_eq!(b[k], 0, "n={n}");
    }
}

proptest! {
    #[test]
    fn steam_018_any_expansion_is_bounded_to_the_destination(
        formatted in prop::collection::vec(1u8..=255, 0..3000),
        dest_len in 1usize..512,
    ) {
        use crate::game::server_command_text::{needs_truncation, servercmd_text_bound};
        let mut b = vec![0xEEu8; dest_len + GUARD];
        let truncated = servercmd_text_bound(&formatted, &mut b[..dest_len]);
        let n = formatted.len().min(dest_len - 1);
        prop_assert_eq!(truncated, needs_truncation(&formatted, dest_len));
        prop_assert_eq!(&b[..n], &formatted[..n]);
        prop_assert_eq!(b[n], 0);
        prop_assert!(b[dest_len..].iter().all(|&g| g == 0xEE), "wrote past the destination");
    }
}

#[test]
fn steam_020_remote_video_requests_are_refused() {
    let site = |i: VideoInput<'_>| sites::remote_video(&i, &CountOnly);
    for cmd in [&b"video_start"[..], b"VIDEO_START_LOOPED", b"Video_Start"] {
        for client_num in [1, 17, i32::MAX, -1] {
            assert_eq!(
                site(VideoInput::ClientCommand {
                    client_num,
                    command: cmd
                }),
                Decision::Block
            );
        }
    }
    for name in [&b"http://x/y.mp4"[..], b"HTTPS://x", b"https://"] {
        assert_eq!(
            site(VideoInput::Cinematic { name, flags: 0 }),
            Decision::Block
        );
    }
}

#[test]
fn steam_021_xanim_appends_past_the_list_are_skipped() {
    use crate::game::demo_xanim::demo_xanim_filter;
    use crate::protections::steam::demo_xanim_cap::DEMO_MAX_XANIMS;
    for count in [DEMO_MAX_XANIMS, DEMO_MAX_XANIMS + 1, i32::MAX, -1, i32::MIN] {
        let ran = demo_xanim_filter(
            Some(count),
            |e| {
                crate::protections::sanitized(
                    &crate::protections::registry::STEAM_021,
                    e,
                    &CountOnly,
                )
            },
            || unreachable!("appended at {count}"),
        );
        assert!(!ran, "{count}");
    }
}

proptest! {
    #[test]
    fn steam_025_paragon_ids_outside_the_table_are_refused(
        id in prop_oneof![i32::MIN..0, 64..=i32::MAX], record in any::<Option<u32>>(),
    ) {
        prop_assert_eq!(
            sites::paragon_icon(&ParagonIconInput { id, record }, &CountOnly),
            Decision::Block
        );
    }

    #[test]
    fn steam_031_require_names_past_the_stack_buffer_are_refused(len in 0x100usize..) {
        prop_assert_eq!(
            sites::require_path(&RequirePathInput { len }, &CountOnly),
            Decision::Block
        );
    }

    #[test]
    fn steam_032_p2p_packets_past_the_pump_buffer_are_refused(size in 0x1001u32..) {
        prop_assert_eq!(
            sites::gs_p2p_pending(&GsP2pInput { size }, &CountOnly),
            Decision::Block
        );
    }
}

#[test]
fn steam_030_server_error_text_never_becomes_the_format() {
    use crate::game::sys_error_format::{ArgRegs, sys_error_route};
    let (global, requested) = (0x4000usize, 0x6000usize);
    let literal = 0x5000usize;
    for fmt in [global, requested] {
        let routed = sys_error_route(
            ArgRegs { rcx: fmt, rdx: 7 },
            [Some(global), Some(requested)],
            literal,
            |e| {
                crate::protections::sanitized(
                    &crate::protections::registry::STEAM_030,
                    e,
                    &CountOnly,
                )
            },
        );
        assert_eq!((routed.rcx, routed.rdx), (literal, fmt));
    }
}

#[test]
fn steam_042_malformed_ticket_messages_are_dropped() {
    use crate::net::p2p::{P2pVerdict, classify_and_report_p2p};
    use game_data::layout::p2p_ticket::{KIND_REQUEST, KIND_TICKET, LENGTH, RECORD_SIZE};
    let verdict = |kind: u32, length: u32, size: usize| {
        let mut r = vec![0u8; size];
        r[..4].copy_from_slice(&kind.to_le_bytes());
        r[LENGTH..LENGTH + 4].copy_from_slice(&length.to_le_bytes());
        classify_and_report_p2p(
            &r,
            size as u32,
            true,
            || true,
            |i| sites::read_p2p_packet(i, &CountOnly),
            &CountOnly,
        )
    };
    assert_eq!(verdict(KIND_TICKET, 240, RECORD_SIZE), P2pVerdict::Pass);
    assert_eq!(verdict(KIND_TICKET, 0x400, RECORD_SIZE), P2pVerdict::Pass);
    assert_eq!(verdict(KIND_TICKET, 0x401, RECORD_SIZE), P2pVerdict::Drop);
    assert_eq!(
        verdict(KIND_TICKET, u32::MAX, RECORD_SIZE),
        P2pVerdict::Drop
    );
    assert_eq!(verdict(KIND_TICKET, 240, 0x40), P2pVerdict::Drop);
    assert_eq!(verdict(KIND_REQUEST, 0, 0x10), P2pVerdict::Pass);
    assert_eq!(verdict(KIND_REQUEST, 0, 0x8), P2pVerdict::Drop);
}
