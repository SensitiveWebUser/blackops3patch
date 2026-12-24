// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::LobbyChatInput;
use crate::protections::{Decision, Telemetry, activity};
use game_data::layout::LOBBY_CLIENT_SLOTS_I32;

pub use game_data::layout::lobby_kind::{
    MODULE_CLIENT as LOBBY_MODULE_CLIENT, TYPE_GAME as LOBBY_TYPE_GAME,
    TYPE_PRIVATE as LOBBY_TYPE_PRIVATE,
};

pub trait LobbyView {
    fn controlling_session(&self, module: i32) -> bool;
    fn session(&self, lobby_type: i32) -> Option<usize>;
    fn client_xuid(&self, session: usize, n: i32) -> Option<u64>;
}

pub fn sender_in_lobby(sender: u64, lobby: &impl LobbyView) -> bool {
    let lobby_type = if lobby.controlling_session(LOBBY_MODULE_CLIENT) {
        LOBBY_TYPE_GAME
    } else {
        LOBBY_TYPE_PRIVATE
    };
    let Some(session) = lobby.session(lobby_type) else {
        return false;
    };
    (0..LOBBY_CLIENT_SLOTS_I32).any(|n| lobby.client_xuid(session, n) == Some(sender))
}

pub trait ChatBuffer {
    fn capacity(&self) -> usize;
    fn written(&mut self, n: usize) -> &mut [u8];
    fn terminate(&mut self, i: usize);
}

impl ChatBuffer for [u8] {
    fn capacity(&self) -> usize {
        self.len()
    }
    fn written(&mut self, n: usize) -> &mut [u8] {
        let n = n.min(self.len());
        self.get_mut(..n).unwrap_or_default()
    }
    fn terminate(&mut self, i: usize) {
        if let Some(b) = self.get_mut(i) {
            *b = 0;
        }
    }
}

// STEAM-004: Lobby chat from outsiders, or with hostile text.
/// A sender outside the lobby gets 0 and an untouched buffer; otherwise `result` is unchanged.
#[allow(clippy::too_many_arguments)]
pub fn filter_chat_entry<B: ChatBuffer + ?Sized>(
    result: i32,
    sender: u64,
    lobby: &impl LobbyView,
    buf: &mut B,
    cub: i32,
    entry_type: i32,
    gate: impl FnOnce(&LobbyChatInput) -> Decision,
    t: &impl Telemetry,
) -> i32 {
    if gate(&LobbyChatInput { result, entry_type }) == Decision::Block {
        return 0;
    }
    let member = sender_in_lobby(sender, lobby);
    activity::STEAM_004.each(
        "lobby chat entry",
        activity::verdict(member, CHAT_NOT_IN_LOBBY),
        t,
    );
    if !member {
        return 0;
    }
    sanitize_chat(buf, result, cub)
}

const CHAT_NOT_IN_LOBBY: u8 = 0;
const CHAT_CLASSES: [&str; 1] = ["chat-sender-not-in-lobby"];

pub fn chat_class(code: u8) -> Option<&'static str> {
    activity::named(&CHAT_CLASSES, code)
}

/// Reads only `buf[..min(result, cub)]`; writes at most one NUL past it. Returns `result`
/// unchanged, even when the line was shortened.
pub fn sanitize_chat<B: ChatBuffer + ?Sized>(buf: &mut B, result: i32, cub: i32) -> i32 {
    let cap = buf.capacity();
    if result <= 0 || cap == 0 || cub <= 0 {
        return result;
    }
    let cub = usize::try_from(cub).unwrap_or(0).min(cap);
    let limit = usize::try_from(result).unwrap_or(0).min(cub);
    let written = buf.written(limit);
    let limit = written.len();

    let mut len = written.iter().position(|&b| b == 0).unwrap_or(limit);
    let mut terminate_at = None;
    if len == limit && limit > 0 {
        if limit < cub {
            terminate_at = Some(limit);
        } else {
            let last = limit.saturating_sub(1);
            if let Some(b) = written.get_mut(last) {
                *b = 0;
            }
            len = last;
        }
    }

    if let Some(msg) = written.get_mut(..len) {
        for i in 0..msg.len() {
            let next = msg.get(i.wrapping_add(1)).copied();
            let Some(c) = msg.get_mut(i) else { break };
            if must_replace(*c, next) {
                *c = b'.';
            }
        }
    }
    if let Some(i) = terminate_at {
        buf.terminate(i);
    }
    result
}

fn must_replace(c: u8, next: Option<u8>) -> bool {
    match c {
        b'^' | b'%' => true,
        b'$' => next == Some(b'('),
        b'[' => next == Some(b'{'),
        _ => !(0x20..=0x7E).contains(&c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const FILL: u8 = 0x5A;

    fn run(input: &[u8], result: i32, cub: i32) -> (Vec<u8>, i32) {
        let mut buf = vec![FILL; 64.max(input.len())];
        buf[..input.len()].copy_from_slice(input);
        let r = sanitize_chat(&mut buf[..], result, cub);
        (buf, r)
    }

    type Row<'a> = (&'a [u8], i32, i32, &'a [u8]);

    #[test]
    fn sanitize_chat_vectors() {
        let rows: &[Row<'_>] = &[
            (
                b"hello\0",
                6,
                64,
                &[0x68, 0x65, 0x6C, 0x6C, 0x6F, 0, FILL, FILL],
            ),
            (
                &[0x5E, 0x31, 0x68, 0x69, 0x25, 0x73, 0],
                7,
                64,
                &[0x2E, 0x31, 0x68, 0x69, 0x2E, 0x73, 0, FILL],
            ),
            (
                &[0x24, 0x28, 0x78, 0x29, 0x24, 0x79, 0],
                7,
                64,
                &[0x2E, 0x28, 0x78, 0x29, 0x24, 0x79, 0, FILL],
            ),
            (&[0x61, 0x24, 0], 3, 64, &[0x61, 0x24, 0, FILL]),
            (
                &[0x5B, 0x7B, 0x61, 0x7D, 0x5D, 0x5B, 0x62, 0],
                8,
                64,
                &[0x2E, 0x7B, 0x61, 0x7D, 0x5D, 0x5B, 0x62, 0],
            ),
            (
                &[0x61, 0x01, 0x7F, 0x80, 0xFF, 0x62, 0],
                7,
                64,
                &[0x61, 0x2E, 0x2E, 0x2E, 0x2E, 0x62, 0, FILL],
            ),
            (
                &[0x61, 0x09, 0x62, 0x0A, 0x63, 0],
                6,
                64,
                &[0x61, 0x2E, 0x62, 0x2E, 0x63, 0, FILL],
            ),
            (&[0x5E, 0x31, 0], 0, 64, &[0x5E, 0x31, 0, FILL]),
            (
                &[0x5E, 0x61, 0x62, 0x63],
                4,
                64,
                &[0x2E, 0x61, 0x62, 0x63, 0, FILL],
            ),
            (
                &[0x5E, 0x61, 0, 0x5E, 0x62],
                5,
                64,
                &[0x2E, 0x61, 0, 0x5E, 0x62, FILL],
            ),
            (&[0x5E, 0x61, 0], 3, -1, &[0x5E, 0x61, 0, FILL]),
        ];
        for (i, (input, result, cub, want)) in rows.iter().enumerate() {
            let (buf, r) = run(input, *result, *cub);
            assert_eq!(&buf[..want.len()], *want, "row {i}");
            assert_eq!(r, *result, "row {i} return");
        }
    }

    #[test]
    fn unterminated_full_buffer_drops_the_last_byte() {
        let mut buf = vec![0x5E, 0x61, 0x62, 0x63, FILL, FILL];
        assert_eq!(sanitize_chat(&mut buf[..], 4, 4), 4);
        assert_eq!(buf, [0x2E, 0x61, 0x62, 0, FILL, FILL]);
    }

    #[test]
    fn result_larger_than_cub_is_bounded_by_cub() {
        let mut buf = b"abcdef".to_vec();
        assert_eq!(sanitize_chat(&mut buf[..], 6, 3), 6);
        assert_eq!(buf, [0x61, 0x62, 0, 0x64, 0x65, 0x66]);
    }

    #[test]
    fn empty_buffer_is_a_null_pv_data() {
        let mut buf: [u8; 0] = [];
        assert_eq!(sanitize_chat(&mut buf[..], 5, 64), 5);
    }

    #[test]
    fn cub_beyond_the_slice_is_clamped_to_the_slice() {
        let mut buf = [0x5E, 0x61];
        assert_eq!(sanitize_chat(&mut buf[..], 2, 64), 2);
        assert_eq!(buf, [0x2E, 0]);
    }

    struct PartlyFilled {
        bytes: Vec<u8>,
        filled: usize,
        terminated: Vec<usize>,
    }

    impl ChatBuffer for PartlyFilled {
        fn capacity(&self) -> usize {
            self.bytes.len()
        }
        fn written(&mut self, n: usize) -> &mut [u8] {
            assert!(
                n <= self.filled,
                "asked for {n} bytes, only {} written",
                self.filled
            );
            &mut self.bytes[..n]
        }
        fn terminate(&mut self, i: usize) {
            self.terminated.push(i);
            self.bytes[i] = 0;
        }
    }

    #[test]
    fn only_the_bytes_steam_wrote_are_borrowed() {
        let mut bytes = vec![FILL; 64];
        bytes[..3].copy_from_slice(b"^ab");
        let mut b = PartlyFilled {
            bytes,
            filled: 3,
            terminated: Vec::new(),
        };
        assert_eq!(sanitize_chat(&mut b, 3, 64), 3);
        assert_eq!(b.terminated, [3]);
        assert_eq!(&b.bytes[..5], &[b'.', b'a', b'b', 0, FILL]);

        let mut bytes = vec![FILL; 64];
        bytes[..3].copy_from_slice(b"%x\0");
        let mut b = PartlyFilled {
            bytes,
            filled: 3,
            terminated: Vec::new(),
        };
        assert_eq!(sanitize_chat(&mut b, 3, 64), 3);
        assert!(b.terminated.is_empty());
        assert_eq!(&b.bytes[..4], &[b'.', b'x', 0, FILL]);
    }

    struct FakeLobby {
        controlling: bool,
        sessions: [Option<usize>; 2],
        clients: Vec<Option<u64>>,
        asked: RefCell<Vec<i32>>,
    }

    impl LobbyView for FakeLobby {
        fn controlling_session(&self, module: i32) -> bool {
            assert_eq!(module, LOBBY_MODULE_CLIENT);
            self.controlling
        }
        fn session(&self, lobby_type: i32) -> Option<usize> {
            self.asked.borrow_mut().push(lobby_type);
            self.sessions[lobby_type as usize]
        }
        fn client_xuid(&self, session: usize, n: i32) -> Option<u64> {
            assert!(n < LOBBY_CLIENT_SLOTS_I32);
            if Some(session) != self.sessions[if self.controlling { 1 } else { 0 }] {
                return None;
            }
            self.clients.get(n as usize).copied().flatten()
        }
    }

    fn lobby(controlling: bool, clients: Vec<Option<u64>>) -> FakeLobby {
        FakeLobby {
            controlling,
            sessions: [Some(0x100), Some(0x200)],
            clients,
            asked: RefCell::new(Vec::new()),
        }
    }

    fn open(_: &LobbyChatInput) -> Decision {
        Decision::Continue
    }

    fn filter(l: &FakeLobby, sender: u64, buf: &mut [u8], ty: i32) -> i32 {
        filter_chat_entry(
            3,
            sender,
            l,
            buf,
            64,
            ty,
            open,
            &crate::protections::CountOnly,
        )
    }

    #[test]
    fn lobby_chat_entry_gate_block_takes_existing_drop_path() {
        let l = lobby(true, vec![Some(42)]);
        let mut buf = b"^x\0".to_vec();
        let seen = core::cell::Cell::new(None);
        let r = filter_chat_entry(
            3,
            42,
            &l,
            &mut buf[..],
            64,
            1,
            |i| {
                seen.set(Some((i.result, i.entry_type)));
                Decision::Block
            },
            &crate::protections::CountOnly,
        );
        assert_eq!(r, 0);
        assert_eq!(buf, b"^x\0");
        assert!(l.asked.borrow().is_empty());
        assert_eq!(seen.get(), Some((3, 1)));
    }

    #[test]
    fn chat_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = activity::STEAM_004.take();
        let l = lobby(true, vec![Some(42)]);
        let mut buf = b"hi\0".to_vec();
        assert_eq!(
            filter_chat_entry(3, 42, &l, &mut buf[..], 64, 1, open, &t),
            3
        );
        t.now.set(1_000);
        assert_eq!(
            filter_chat_entry(3, 99, &l, &mut buf[..], 64, 1, open, &t),
            0
        );
        assert_eq!(counts(&activity::STEAM_004), (2, 1, 1, 0));
        assert_eq!(
            t.lines(),
            [
                "protect: STEAM-004 checked lobby chat entry: passed",
                "protect: STEAM-004 checked lobby chat entry: blocked (chat-sender-not-in-lobby)",
            ]
        );
    }

    #[test]
    fn sender_not_in_lobby_returns_zero_and_leaves_the_buffer() {
        let l = lobby(false, vec![Some(1), None, Some(2)]);
        let mut buf = b"^x\0".to_vec();
        assert_eq!(filter(&l, 99, &mut buf, 1), 0);
        assert_eq!(buf, b"^x\0");
    }

    #[test]
    fn sender_in_lobby_is_sanitised_and_keeps_result() {
        let mut clients = vec![None; 18];
        clients[17] = Some(42);
        let l = lobby(true, clients);
        let mut buf = b"^x\0".to_vec();
        assert_eq!(filter(&l, 42, &mut buf, 1), 3);
        assert_eq!(buf, b".x\0");
    }

    #[test]
    fn an_entry_of_any_type_is_sanitised() {
        for ty in [0, -1, 1, 5] {
            let l = lobby(true, vec![Some(42)]);
            let mut buf = b"^x\0".to_vec();
            assert_eq!(filter(&l, 42, &mut buf, ty), 3, "{ty}");
            assert_eq!(buf, b".x\0", "{ty}");
        }
    }

    #[test]
    fn controlling_session_selects_the_game_lobby_else_private() {
        let l = lobby(true, vec![]);
        sender_in_lobby(1, &l);
        assert_eq!(*l.asked.borrow(), [LOBBY_TYPE_GAME]);
        let l = lobby(false, vec![]);
        sender_in_lobby(1, &l);
        assert_eq!(*l.asked.borrow(), [LOBBY_TYPE_PRIVATE]);
    }

    #[test]
    fn null_session_counts_as_not_found() {
        let mut l = lobby(false, vec![Some(7)]);
        l.sessions = [None, None];
        assert!(!sender_in_lobby(7, &l));
    }

    fn claimed_len() -> impl proptest::strategy::Strategy<Value = i32> {
        proptest::prop_oneof![
            proptest::strategy::Just(i32::MIN),
            proptest::strategy::Just(i32::MAX),
            -4i32..5000,
        ]
    }

    proptest::proptest! {
        #[test]
        fn sanitiser_borrows_only_written_bytes(
            cap in 0usize..80,
            result in -4i32..100,
            cub in -4i32..100,
        ) {
            let filled = usize::try_from(result).unwrap_or(0)
                .min(usize::try_from(cub).unwrap_or(0))
                .min(cap);
            let mut b = PartlyFilled { bytes: vec![b'a'; cap], filled, terminated: Vec::new() };
            proptest::prop_assert_eq!(sanitize_chat(&mut b, result, cub), result);
            for &i in &b.terminated {
                proptest::prop_assert_eq!(i, filled);
            }
        }

        #[test]
        fn sanitiser_stays_in_bounds(
            input in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
            result in claimed_len(),
            cub in claimed_len(),
        ) {
            let mut buf = input.clone();
            proptest::prop_assert_eq!(sanitize_chat(&mut buf[..], result, cub), result);
            let end = usize::try_from(cub).unwrap_or(0).min(buf.len());
            proptest::prop_assert_eq!(&buf[end..], &input[end..]);
            if result > 0 && cub > 0 && end > 0 {
                let nul = buf[..end].iter().position(|&b| b == 0);
                proptest::prop_assert!(nul.is_some());
                let line = &buf[..nul.unwrap()];
                proptest::prop_assert!(line.iter().all(|b| (0x20..=0x7E).contains(b)));
                proptest::prop_assert!(!line.iter().any(|&b| b == b'^' || b == b'%'));
                let binding = |w: &[u8]| w == *b"$(" || w == *b"[{";
                proptest::prop_assert!(!line.windows(2).any(binding));
            }
        }
    }

    #[test]
    fn a_client_past_slot_17_is_not_seen() {
        let mut clients = vec![None; 19];
        clients[18] = Some(5);
        assert!(!sender_in_lobby(5, &lobby(false, clients)));
    }

    proptest::proptest! {
        #[test]
        fn filter_chat_entry_never_panics(
            mut input in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
            result: i32, cub: i32, ty: i32, sender: u64, controlling: bool, block: bool,
            clients in proptest::collection::vec(proptest::option::of(proptest::num::u64::ANY), 0..24),
        ) {
            let l = lobby(controlling, clients);
            let _ = filter_chat_entry(result, sender, &l, &mut input[..], cub, ty, |_| {
                if block { Decision::Block } else { Decision::Continue }
            }, &crate::protections::CountOnly);
        }
    }
}
