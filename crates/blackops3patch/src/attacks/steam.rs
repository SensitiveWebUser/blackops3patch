// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use proptest::prelude::*;

use super::fixtures::{HOST, MEMBER, STRANGER, enforcing, p2p, p2p_record, ticket_record};
use crate::game::misc_hooks::{
    CHARACTER_INDEX_REJECT, CharacterIndex, Directive, INPUT_CAP, ModelString,
    allocate_node_verdict, character_index, model_path_allowed, model_string_replacement,
    replace_directive_changed, tests::on_bytes::system_info_copy,
};
use crate::protections::activity::Verdict;
use crate::protections::sites::{self, GsP2pInput, RequirePathInput, VideoInput};
use crate::protections::{CountOnly, Decision};
use crate::steam::chat::{LobbyView, filter_chat_entry};

#[test]
fn steam_002_a_read_gives_the_game_only_an_ordinary_packet() {
    use crate::net::p2p::{
        IM_CBUF_A, IM_DW_CONNECTED, IM_JOIN_REQUEST, IM_LOBBY_MESSAGE, P2pVerdict, PeerQueue,
        read_admitted,
    };
    struct Waiting(std::collections::VecDeque<Vec<u8>>, Vec<u8>);
    impl PeerQueue for Waiting {
        fn read(&mut self) -> Option<u32> {
            self.1 = self.0.pop_front()?;
            Some(self.1.len() as u32)
        }
        fn verdict(&mut self) -> P2pVerdict {
            p2p(&self.1, self.1.len() as u32, false)
        }
        fn next_size(&mut self) -> Option<u32> {
            self.0.front().map(|record| record.len() as u32)
        }
    }
    let refused = [
        IM_JOIN_REQUEST,
        IM_CBUF_A,
        IM_DW_CONNECTED,
        IM_LOBBY_MESSAGE,
    ]
    .map(|kind| p2p_record(kind, &[0; 8]));
    let ordinary = p2p_record(0x10, b"voice");
    let mut q = Waiting(refused.clone().into(), Vec::new());
    q.0.push_back(ordinary.clone());
    q.0.extend(refused);
    assert!(read_admitted(&mut q, 64));
    assert_eq!(q.1, ordinary);
    assert_eq!(q.0.len(), 4, "read past the packet it returned");
    assert!(!read_admitted(&mut q, 64));
    assert!(q.0.is_empty());
}

struct FixtureLobby;

impl LobbyView for FixtureLobby {
    fn controlling_session(&self, _: i32) -> bool {
        true
    }
    fn session(&self, _: i32) -> Option<usize> {
        Some(1)
    }
    fn client_xuid(&self, _: usize, n: i32) -> Option<u64> {
        [HOST, MEMBER].get(usize::try_from(n).ok()?).copied()
    }
}

fn chat(sender: u64, buf: &mut [u8], result: i32, cub: i32) -> i32 {
    filter_chat_entry(
        result,
        sender,
        &FixtureLobby,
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
        result in prop_oneof![any::<i32>(), 0..64],
        cub in prop_oneof![any::<i32>(), 0..64],
    ) {
        let mut buf = bytes.clone();
        let got = chat(MEMBER, &mut buf, result, cub);
        prop_assert_eq!(got, result);
        if result > 0 && cub > 0 {
            let window = (cub as usize).min(bytes.len());
            prop_assert!(buf[..window].contains(&0), "the line is terminated inside cub");
            prop_assert_eq!(&buf[window..], &bytes[window..], "nothing past cub is written");
        } else {
            prop_assert_eq!(buf, bytes);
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
    assert_eq!(
        replace_directive_changed(b"plain text", &mut out),
        (Directive::Forward { len: 10 }, false)
    );
    assert_eq!(&out[..11], b"plain text\0");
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
    assert_eq!(
        model_string_replacement(b"plain text", &mut input),
        ModelString::Forward { len: 10 }
    );
    assert_eq!(&input[..11], b"plain text\0");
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
    assert_eq!(
        character_index(0x1000, 3, |_| false, &mem),
        CharacterIndex::CallOriginal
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
        use crate::game::misc_hooks::tests::on_bytes::copy_truncated;
        use crate::game::server_command_text::needs_truncation;
        let mut b = vec![0xEEu8; dest_len + GUARD];
        let copied = copy_truncated(&mut b[..dest_len], &formatted);
        let n = formatted.len().min(dest_len - 1);
        prop_assert_eq!(copied, n);
        prop_assert_eq!(needs_truncation(&formatted, dest_len), n < formatted.len());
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
    for normal in [
        VideoInput::ClientCommand {
            client_num: 0,
            command: b"video_start",
        },
        VideoInput::Cinematic {
            name: b"intro",
            flags: 0,
        },
    ] {
        assert_eq!(site(normal), Decision::Continue);
    }
}

#[test]
fn steam_021_xanim_appends_past_the_list_are_skipped() {
    use crate::game::demo_xanim::demo_xanim_filter;
    use crate::protections::steam::demo_xanim_cap::DEMO_MAX_XANIMS;
    let appended = |count| {
        let called = core::cell::Cell::new(false);
        let ran = demo_xanim_filter(
            Some(count),
            |e| {
                crate::protections::sanitized(
                    &crate::protections::registry::STEAM_021,
                    e,
                    &CountOnly,
                )
            },
            || called.set(true),
        );
        assert_eq!(ran, called.get(), "{count}");
        ran
    };
    for count in [DEMO_MAX_XANIMS, DEMO_MAX_XANIMS + 1, i32::MAX, -1, i32::MIN] {
        assert!(!appended(count), "{count}");
    }
    assert!(appended(DEMO_MAX_XANIMS - 1));
}

proptest! {
    #[test]
    fn steam_025_paragon_ids_outside_the_table_are_refused(
        bad in prop_oneof![i32::MIN..0, 64..=i32::MAX, -4..0, 64..68], good in 0..64i32,
    ) {
        use crate::game::paragon_icon::paragon_icon_input;
        use crate::protections::steam::paragon_icon_index::{
            PARAGON_ICON_MODE_STRIDE, PARAGON_ICON_RECORD,
        };
        const TABLE: usize = 0x2000_0000;
        let icon = |id, lookup: &dyn Fn(i32, i32) -> usize| {
            sites::paragon_icon(&paragon_icon_input(1, id, lookup, Some(TABLE)), &CountOnly)
        };
        let found = |mode: i32, id: i32| {
            TABLE + mode as usize * PARAGON_ICON_MODE_STRIDE + id as usize * PARAGON_ICON_RECORD
        };
        prop_assert_eq!(icon(bad, &|_, id| unreachable!("looked up {id}")), Decision::Block);
        prop_assert_eq!(icon(good, &|mode, _| found(mode, 64)), Decision::Block);
        prop_assert_eq!(icon(good, &found), Decision::Continue);
    }

    #[test]
    fn steam_031_require_names_past_the_stack_buffer_are_refused(
        len in prop_oneof![0x100usize.., 0x100usize..0x104],
    ) {
        prop_assert_eq!(
            sites::require_path(&RequirePathInput { len }, &CountOnly),
            Decision::Block
        );
    }

    #[test]
    fn steam_032_p2p_packets_past_the_pump_buffer_are_refused(
        size in prop_oneof![0x1000u32.., 0x1000u32..0x1004],
    ) {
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
    let route = |fmt| {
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
        (routed.rcx, routed.rdx)
    };
    for fmt in [global, requested] {
        assert_eq!(route(fmt), (literal, fmt));
    }
    assert_eq!(route(0x7000), (0x7000, 7), "the game's own format");
}

#[test]
fn steam_042_malformed_ticket_messages_are_dropped() {
    use crate::net::p2p::P2pVerdict;
    use game_data::layout::p2p_ticket::{KIND_REQUEST, KIND_TICKET, RECORD_SIZE};
    let verdict = |kind: u32, length: u32, size: usize| {
        p2p(&ticket_record(kind, length, size), size as u32, true)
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

#[test]
fn steam_005_every_lobby_is_friends_only() {
    use crate::steam::replace::{FRIENDS_ONLY_LOBBY_TYPE, create_lobby_type};
    for asked in [0, 1, 2, 3, -1, i32::MAX] {
        assert_eq!(create_lobby_type(asked), FRIENDS_ONLY_LOBBY_TYPE, "{asked}");
    }
}

#[test]
fn steam_006_a_silent_exit_becomes_a_recorded_crash() {
    use crate::steam::iat::must_fault;
    assert!((0..64).all(|feature| must_fault(feature) == (feature == 23)));
}

proptest! {
    #[test]
    fn steam_012_no_copy_runs_with_a_size_outside_an_int(size in any::<i64>(), null in any::<bool>()) {
        use crate::game::misc_hooks::{QmemcpyAction, qmemcpy_action};
        let forwarded = qmemcpy_action(size, null) == QmemcpyAction::Forward;
        prop_assert_eq!(forwarded, (0..=0x7FFF_FFFF).contains(&size));
    }
}

#[test]
fn steam_013_a_server_cannot_subscribe_you_to_workshop_items() {
    use crate::game::misc_hooks::subscribe_ugc_allowed;
    assert!(!subscribe_ugc_allowed(false));
    assert!(subscribe_ugc_allowed(true), "the player's own setting");
}

#[test]
fn steam_019_034_impossible_menu_events_drop_and_floods_run_out() {
    use crate::protections::sites::{LuiNotifyInput, lui_notify};
    use crate::protections::steam::lui_notify_rate::{LuiNotifyRate, TokenBucket, admit};
    let event = |argc, count, len| LuiNotifyInput {
        argc,
        count,
        len,
        within_rate: true,
    };
    assert_eq!(lui_notify(&event(5, 2, 9), &CountOnly), Decision::Continue);
    for (argc, count, len) in [(9, 2, 17), (3, i32::MAX, 14), (3, -1, 6), (0, 0, 0)] {
        let d = lui_notify(&event(argc, count, len), &CountOnly);
        assert_eq!(d, Decision::Block, "{argc} {count} {len}");
    }
    let mut bucket = TokenBucket::new();
    let passed = (0..1_000)
        .filter(|_| {
            let i = LuiNotifyInput {
                within_rate: admit(&mut bucket, 1, 127, 124, 253),
                ..event(127, 124, 253)
            };
            enforcing::<LuiNotifyRate>(&i) == Decision::Continue
        })
        .count();
    assert!((128..300).contains(&passed), "{passed} of a flood of 1000");
}

#[test]
fn steam_024_the_debug_server_has_no_way_back() {
    use crate::game::havok::{HAVOK_VDB_SERVE, hk_havok_vdb_serve};
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static SERVED: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn serve(_: *mut core::ffi::c_void, _: i32) {
        SERVED.fetch_add(1, Relaxed);
    }
    let _original = HAVOK_VDB_SERVE.stand_in(serve);
    // SAFETY: the replacement reads nothing.
    unsafe { hk_havok_vdb_serve(core::ptr::null_mut(), 25001) };
    assert_eq!(SERVED.load(Relaxed), 0, "the game's own server was started");
    assert_eq!(
        crate::protections::registry::STEAM_024.mode(),
        crate::protections::Mode::Enforce
    );
}

#[test]
fn steam_033_a_script_opens_only_a_web_link_the_player_allowed() {
    use crate::lua::open_url::{OpenUrlEnv, OpenUrlInput, Outcome, WebUrl, answer, handle};
    use std::cell::RefCell;
    #[derive(Default)]
    struct Player {
        says_ok: bool,
        box_open: bool,
        asked: RefCell<Vec<String>>,
        opened: RefCell<Vec<String>>,
    }
    impl OpenUrlEnv for Player {
        fn start(&self, web: WebUrl) -> bool {
            if !self.box_open {
                let _ = answer(&web, self);
            }
            !self.box_open
        }
        fn ask(&self, host: &str) -> bool {
            self.asked.borrow_mut().push(host.to_owned());
            self.says_ok
        }
        fn pause(&self) {}
        fn open(&self, url: &str) -> bool {
            self.opened.borrow_mut().push(url.to_owned());
            true
        }
        fn gate(&self, _: &OpenUrlInput) {}
    }
    let opened = |says_ok, link: &[u8]| {
        let p = Player {
            says_ok,
            ..Player::default()
        };
        let asked = handle(Some(link), &p) == Outcome::Asking;
        let links = p.opened.into_inner();
        assert!(links.iter().all(|l| l.starts_with("https://")), "{links:?}");
        (asked, links.len())
    };
    assert_eq!(opened(true, b"https://example.com/a"), (true, 1));
    assert_eq!(opened(true, b"http://example.com/a"), (true, 1));
    assert_eq!(opened(false, b"https://example.com/a"), (true, 0));
    let busy = Player {
        says_ok: true,
        box_open: true,
        ..Player::default()
    };
    let second = handle(Some(b"https://example.com/b"), &busy);
    assert_eq!(second, Outcome::NotAsked);
    assert!(busy.asked.borrow().is_empty() && busy.opened.borrow().is_empty());
    for link in [
        &b"file:///C:/Windows/System32/calc.exe"[..],
        b"C:\\Windows\\System32\\calc.exe",
        b"\\\\server\\share\\a.exe",
        b"steam://run/1",
        b"https://user@example.com/",
        b"https://example.com/\" & calc",
        b"https://",
        b"",
    ] {
        let text = String::from_utf8_lossy(link);
        assert_eq!(opened(true, link), (false, 0), "{text}");
    }
}

#[test]
fn steam_035_036_script_files_are_recorded_and_programs_refused() {
    use crate::lua::io_open::{Dirs, describe};
    use crate::protections::steam::io_open::{Access, Place};
    use crate::protections::steam::io_popen::IoPopen;
    use game_data::memory::fake::FakeMemory;
    let seen = |path: &str, mode: &str| {
        let mut m = FakeMemory::new();
        for (at, text) in [(0x1000, path), (0x8000, mode)] {
            let mut page = text.as_bytes().to_vec();
            page.resize(0x1000, 0);
            m.map(at, &page);
        }
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let dirs = Dirs {
            game: "C:\\Game",
            patch: "C:\\Game",
            cwd: "C:\\Game",
        };
        describe(&m, 0x1000, 0x8000, text, Some(dirs)).opened
    };
    assert_eq!(seen("mods\\a.txt", "r"), Some((Access::Read, Place::Game)));
    assert_eq!(
        seen("..\\Users\\a.txt", "w"),
        Some((Access::Write, Place::Elsewhere))
    );
    assert_eq!(enforcing::<IoPopen>(&()), Decision::Block);
}

#[test]
fn steam_037_040_a_map_cannot_load_past_its_memory_unseen() {
    use crate::protections::Protection;
    use crate::protections::steam::asset_pointer::{AssetPointer, AssetPointers};
    use crate::protections::steam::asset_stream::{AssetLoad, AssetStream, Block};
    let block = Some(Block {
        base: 0x1_0000,
        size: 0x1000,
    });
    let load = |dest, size| {
        AssetStream::inspect(&AssetLoad {
            index: 1,
            block,
            dest,
            size,
            deferred: 0,
        })
        .is_some()
    };
    assert!(!load(0x1_0000, 0x1000));
    for (dest, size) in [
        (0x1_0000, 0x1001),
        (0x1_0FFF, 2),
        (0xFFFF, 1),
        (0x1_1000, 1),
        (0x1_0000, -1),
        (usize::MAX, 8),
    ] {
        assert!(load(dest, size), "{dest:#x} {size:#x}");
    }
    let points = |block, offset, reads| {
        AssetPointers::inspect(&AssetPointer {
            index: 1,
            offset,
            reads,
            block,
        })
        .is_some()
    };
    assert!(!points(block, 0xFF8, 8));
    for (offset, reads) in [(0xFF9, 8), (0x1000, 1), (u64::MAX, 8), (u64::MAX - 3, 8)] {
        assert!(points(block, offset, reads), "{offset:#x}");
    }
    assert!(points(None, 0, 8), "a block with no memory");

    use crate::protections::activity::{STEAM_037, STEAM_040};
    use crate::protections::recording::Recording;
    use crate::protections::steam::{asset_pointer::asset_pointer, asset_stream::asset_load};
    let _serial = crate::protections::recording::serial();
    let t = Recording::new();
    let _ = (STEAM_037.take(), STEAM_040.take());
    for size in [0x10, 0x1001, 0x1002] {
        let i = AssetLoad {
            index: 1,
            block,
            dest: 0x1_0000,
            size,
            deferred: 0,
        };
        asset_load(&i, &t);
    }
    for offset in [0, 0xFF9, 0xFFA] {
        let i = AssetPointer {
            index: 1,
            offset,
            reads: 8,
            block,
        };
        asset_pointer(&i, &t);
    }
    for a in [&STEAM_037, &STEAM_040] {
        let s = a.take();
        assert_eq!((s.checked(), s.passed, s.recorded), (3, 1, 2), "{}", a.id());
        assert_eq!((s.acted, s.would), (0, 0), "{} blocks nothing", a.id());
    }
}

#[test]
fn steam_039_a_map_chunk_never_outgrows_its_buffers() {
    use crate::protections::steam::chunk_length::{Chunk, chunk_length};
    const BUFFER: i32 = 0x4_0000;
    let ring = 0x100_0000;
    let chunk = |packing, stored, unpacked, into: usize| Chunk {
        packing,
        stored,
        unpacked,
        source: ring + into,
        ring,
    };
    assert_eq!(chunk_length(&chunk(1, 0x100, BUFFER, 0), &CountOnly), None);
    for bad in [
        chunk(1, 0x100, BUFFER + 1, 0),
        chunk(1, 0x100, -1, 0),
        chunk(0, BUFFER + 1, 0x100, 0),
        chunk(0, i32::MAX, i32::MAX, 0),
        chunk(1, i32::MIN, 0x100, 0),
        chunk(1, 0x100, 0x100, 0x80_0000 - 0x10),
    ] {
        let cut = chunk_length(&bad, &CountOnly).expect("a hostile chunk is cut");
        assert!((0..=BUFFER).contains(&cut.unpacked), "{bad:?} -> {cut:?}");
        assert!(cut.stored >= 0, "{bad:?} -> {cut:?}");
        let end = cut.source - cut.ring + cut.stored as usize;
        assert!(end <= 0x80_0000, "{bad:?} ends at {end:#x}");
    }
}

#[test]
fn steam_041_host_text_never_keeps_a_broken_escape() {
    use crate::game::misc_hooks::WrappedTextClass::{Console, CountedLines};
    use crate::game::misc_hooks::clean_wrapped_text;
    for class in [Console, CountedLines] {
        assert_eq!(clean_wrapped_text(b"plain ^1red^7 text", class), None);
        for text in [&b"^B"[..], b"^Bnever closed", b"^H", b"^I\x01\x01\x01"] {
            let clean = clean_wrapped_text(text, class).expect("a broken escape is changed");
            assert_eq!(clean.len(), text.len() + 1, "{class:?} {text:?}");
            assert_eq!(
                clean_wrapped_text(&clean[..text.len()], class),
                None,
                "{class:?} {text:?}: cleaned once"
            );
        }
    }
}
