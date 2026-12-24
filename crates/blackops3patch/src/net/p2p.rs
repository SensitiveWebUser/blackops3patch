// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub use crate::net::instant::IM_LOBBY_MESSAGE;
pub use game_data::layout::instant_message::{
    CBUF as IM_CBUF_A, DW_CONNECTED as IM_DW_CONNECTED, JOIN_REQUEST as IM_JOIN_REQUEST,
};

use crate::protections::sites::P2pInput;
use crate::protections::{Decision, Telemetry, activity};
use game_data::layout::p2p_im::TYPE_OFFSET;

use crate::net::auth::AuthMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum P2pVerdict {
    Pass,
    Drop,
}

pub fn degraded_verdict(mode: AuthMode) -> Option<P2pVerdict> {
    mode.refuses_remote().then_some(P2pVerdict::Drop)
}

// NET-011: Raw P2P join and command packets.
// NET-012: Lobby messages from non-friends in friends-only mode.
// STEAM-002: Raw P2P packets of refused kinds, read through Steam.
/// Drops 0x68 from a non-friend while friends-only is on; 102, 101 and 109 always; and anything of
/// 5 bytes or less, since the game's P2P handler never checks the size before it reads.
/// `is_friend` is called at most once (it may call Steam). A gate Block is Drop.
/// Counted under the branch it actually took.
pub fn classify_and_report_p2p(
    data: &[u8],
    msg_size: u32,
    friends_only: bool,
    is_friend: impl FnOnce() -> bool,
    gate: impl FnOnce(&P2pInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> P2pVerdict {
    let (verdict, reason) = decide(data, msg_size, friends_only, is_friend, gate);
    count_p2p(verdict, reason, friends_only, t);
    verdict
}

fn decide(
    data: &[u8],
    msg_size: u32,
    friends_only: bool,
    is_friend: impl FnOnce() -> bool,
    gate: impl FnOnce(&P2pInput<'_>) -> Decision,
) -> (P2pVerdict, u8) {
    use P2pVerdict::{Drop, Pass};
    if gate(&P2pInput { data, msg_size }) == Decision::Block {
        return (Drop, P2P_SITE);
    }
    let Some(t) = type_byte(data, msg_size) else {
        return (Drop, P2P_SHORT);
    };
    match t {
        IM_LOBBY_MESSAGE if friends_only && !is_friend() => (Drop, P2P_LOBBY_MESSAGE),
        IM_LOBBY_MESSAGE => (Pass, P2P_LOBBY_MESSAGE),
        IM_JOIN_REQUEST => (Drop, P2P_JOIN_REQUEST),
        IM_CBUF_A => (Drop, P2P_CBUF),
        IM_DW_CONNECTED => (Drop, P2P_DW_CONNECTED),
        _ => (Pass, P2P_SITE),
    }
}

fn type_byte(data: &[u8], msg_size: u32) -> Option<u8> {
    if usize::try_from(msg_size).is_ok_and(|n| n <= TYPE_OFFSET) {
        return None;
    }
    data.get(TYPE_OFFSET).copied()
}

const P2P_SHORT: u8 = 0;
const P2P_LOBBY_MESSAGE: u8 = 1;
const P2P_JOIN_REQUEST: u8 = 2;
const P2P_CBUF: u8 = 3;
const P2P_SITE: u8 = 4;
const P2P_DW_CONNECTED: u8 = 5;
const P2P_CLASSES: [&str; 6] = [
    "p2p-short-packet",
    "p2p-lobby-message-from-non-friend",
    "p2p-join-request",
    "p2p-cbuf",
    "p2p-site-gate",
    "p2p-dw-connected",
];

pub fn p2p_class(code: u8) -> Option<&'static str> {
    activity::named(&P2P_CLASSES, code)
}

fn count_p2p(verdict: P2pVerdict, reason: u8, friends_only: bool, t: &impl Telemetry) {
    if !t.may_log() {
        return;
    }
    let v = activity::verdict(verdict == P2pVerdict::Pass, reason);
    activity::STEAM_002.count(v, t);
    if reason == P2P_LOBBY_MESSAGE {
        if friends_only {
            activity::NET_012.count(v, t);
        }
    } else {
        activity::NET_011.count(v, t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::CountOnly;
    use core::cell::Cell;

    fn classify(
        data: &[u8],
        msg_size: u32,
        friends_only: bool,
        is_friend: impl FnOnce() -> bool,
    ) -> P2pVerdict {
        report(data, msg_size, friends_only, is_friend, &CountOnly)
    }

    fn report(
        data: &[u8],
        msg_size: u32,
        friends_only: bool,
        is_friend: impl FnOnce() -> bool,
        t: &impl Telemetry,
    ) -> P2pVerdict {
        classify_and_report_p2p(
            data,
            msg_size,
            friends_only,
            is_friend,
            |_| Decision::Continue,
            t,
        )
    }

    fn buf(cub: usize, t: u8) -> Vec<u8> {
        let mut b = vec![0u8; cub];
        if cub > 5 {
            b[5] = t;
        }
        b
    }

    #[test]
    fn p2p_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let _serial = crate::protections::recording::serial();
        let t = Recording::new();
        let _ = (
            activity::STEAM_002.take(),
            activity::NET_011.take(),
            activity::NET_012.take(),
        );
        let packet = |ty: u8| [0, 0, 0, 0, 0, ty, 0, 0];
        for (ty, friend) in [
            (100, false),
            (102, false),
            (104, true),
            (104, false),
            (101, false),
            (109, false),
        ] {
            let p = packet(ty);
            report(&p, 8, true, || friend, &t);
        }
        let short = [0u8; 3];
        report(&short, 3, true, || true, &t);
        let s = activity::STEAM_002.take();
        assert_eq!((s.checked, s.passed, s.acted), (7, 2, 5));
        assert_eq!(
            (s.reasons[0], s.reasons[1], s.reasons[2]),
            (1, 1, 1),
            "short, non-friend lobby message, join request"
        );
        assert_eq!(
            (
                s.reasons[usize::from(P2P_CBUF)],
                s.reasons[usize::from(P2P_DW_CONNECTED)]
            ),
            (1, 1)
        );
        assert_eq!(p2p_class(P2P_CBUF), Some("p2p-cbuf"));
        assert_eq!(p2p_class(P2P_DW_CONNECTED), Some("p2p-dw-connected"));
        assert_eq!(counts(&activity::NET_011), (5, 1, 4, 0));
        assert_eq!(counts(&activity::NET_012), (2, 1, 1, 0));
        report(&packet(104), 8, false, || false, &t);
        assert_eq!(counts(&activity::NET_012), (0, 0, 0, 0));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn a_gate_block_is_counted_as_the_site_gate() {
        use crate::protections::recording::{Recording, counts};
        let _serial = crate::protections::recording::serial();
        let t = Recording::new();
        let _ = (
            activity::STEAM_002.take(),
            activity::NET_011.take(),
            activity::NET_012.take(),
        );
        let p = buf(8, IM_LOBBY_MESSAGE);
        let v = classify_and_report_p2p(&p, 8, true, || true, |_| Decision::Block, &t);
        assert_eq!(v, P2pVerdict::Drop);
        let s = activity::STEAM_002.take();
        assert_eq!((s.checked, s.acted), (1, 1));
        assert_eq!(s.reasons[usize::from(P2P_SITE)], 1);
        assert_eq!(counts(&activity::NET_011), (1, 0, 1, 0));
        assert_eq!(counts(&activity::NET_012), (0, 0, 0, 0));
        let v = classify_and_report_p2p(&p, 8, true, || false, |_| Decision::Continue, &t);
        assert_eq!(v, P2pVerdict::Drop);
        assert_eq!(counts(&activity::NET_012), (1, 0, 1, 0));
        assert_eq!(counts(&activity::NET_011), (0, 0, 0, 0));
    }

    #[test]
    fn read_p2p_packet_gate_block_takes_existing_drop_path() {
        let data = buf(64, 0x68);
        let seen = Cell::new(None);
        let v = classify_and_report_p2p(
            &data,
            10,
            true,
            || panic!("friends must not be asked"),
            |i| {
                seen.set(Some((i.data.len(), i.msg_size)));
                Decision::Block
            },
            &CountOnly,
        );
        assert_eq!(v, P2pVerdict::Drop);
        assert_eq!(seen.get(), Some((64, 10)));
        let v = classify_and_report_p2p(
            &buf(64, 0x67),
            10,
            false,
            || false,
            |_| Decision::Block,
            &CountOnly,
        );
        assert_eq!(v, P2pVerdict::Drop);
    }

    #[test]
    fn p2p_drops_until_auth_is_ready() {
        for m in [AuthMode::Starting, AuthMode::Unavailable] {
            assert_eq!(degraded_verdict(m), Some(P2pVerdict::Drop), "{m:?}");
        }
        assert_eq!(degraded_verdict(AuthMode::Ready), None);
    }

    #[test]
    fn p2p_record_rows() {
        use P2pVerdict::*;
        let rows: &[(usize, u32, u8, bool, bool, P2pVerdict)] = &[
            (64, 10, 0x68, true, false, Drop),
            (64, 10, 0x68, true, true, Pass),
            (64, 10, 0x68, false, false, Pass),
            (64, 10, 0x66, false, true, Drop),
            (64, 10, 0x65, false, true, Drop),
            (64, 10, 0x6D, false, true, Drop),
            (64, 10, 0x67, true, false, Pass),
            (64, 5, 0x66, false, false, Drop),
            (5, 10, 0x66, false, false, Drop),
            (64, 5, 0x67, false, false, Drop),
            (5, 10, 0x67, false, false, Drop),
            (64, 10, 0xE6, true, false, Pass),
            (0, 100, 0x00, true, false, Drop),
            (64, 0, 0x66, true, false, Drop),
            (6, u32::MAX, 0x66, true, false, Drop),
        ];
        for &(cub, size, t, fo, fr, want) in rows {
            assert_eq!(
                classify(&buf(cub, t), size, fo, || fr),
                want,
                "cub={cub} size={size} t={t:#x} fo={fo} fr={fr}"
            );
        }
    }

    #[test]
    fn friends_are_consulted_only_for_lobby_messages_with_friends_only() {
        for t in [0x66u8, 0x65, 0x6D, 0x67, 0x00] {
            let asked = Cell::new(false);
            let _ = classify(&buf(64, t), 10, true, || {
                asked.set(true);
                false
            });
            assert!(!asked.get(), "t={t:#x}");
        }
        let asked = Cell::new(false);
        let _ = classify(&buf(64, 0x68), 10, false, || {
            asked.set(true);
            false
        });
        assert!(!asked.get());
    }

    proptest::proptest! {
        #[test]
        fn never_panics(data in proptest::collection::vec(proptest::num::u8::ANY, 0..16), size: u32, fo: bool, fr: bool) {
            let _ = classify(&data, size, fo, || fr);
        }
    }
}
