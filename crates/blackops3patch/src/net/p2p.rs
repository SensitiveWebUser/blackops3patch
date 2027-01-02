// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub use crate::net::instant::IM_LOBBY_MESSAGE;
pub use game_data::layout::instant_message::{
    CBUF as IM_CBUF_A, DW_CONNECTED as IM_DW_CONNECTED, JOIN_REQUEST as IM_JOIN_REQUEST,
};

use crate::protections::sites::P2pInput;
use crate::protections::{Decision, Telemetry, activity};
use game_data::layout::p2p_im::TYPE_OFFSET;

use crate::net::admission::{LOBBY_MESSAGE, Peers, admitted};
use crate::net::auth::AuthMode;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum P2pVerdict {
    Pass,
    Drop,
}

pub fn degraded_verdict(mode: AuthMode) -> Option<P2pVerdict> {
    mode.refuses_remote().then_some(P2pVerdict::Drop)
}

#[derive(Clone, Copy, Debug)]
pub struct PeerPacket<'a> {
    pub data: &'a [u8],
    pub size: u32,
    pub xuid: u64,
}

/// Whether a packet reaches the game; none does until peer authentication is ready. `p.size` is the
/// size Steam reports, which can be larger than `p.data`.
pub fn classify_peer(
    p: &PeerPacket<'_>,
    mode: AuthMode,
    friends_only: bool,
    peers: &mut impl Peers,
    gate: impl FnOnce(&P2pInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> P2pVerdict {
    if let Some(v) = degraded_verdict(mode) {
        return v;
    }
    let admitted = || admitted(p.xuid, LOBBY_MESSAGE, peers).is_some();
    classify_and_report_p2p(p.data, p.size, friends_only, admitted, gate, t)
}

#[cfg(windows)]
pub fn classify_peer_live(p: &PeerPacket<'_>) -> P2pVerdict {
    use crate::protections::{LiveTelemetry, sites};
    classify_peer(
        p,
        crate::net::auth::mode(),
        crate::net::live::friends_only(),
        &mut crate::net::admission::LivePeers::default(),
        |i| sites::read_p2p_packet(i, &LiveTelemetry),
        &LiveTelemetry,
    )
}

// NET-011: Raw P2P join and command packets.
// NET-012: Lobby messages from non-friends in friends-only mode.
// STEAM-002: Raw P2P packets of refused kinds, read through Steam.
/// `admitted` is called only for a lobby message in friends-only mode. A gate Block is a Drop.
fn classify_and_report_p2p(
    data: &[u8],
    msg_size: u32,
    friends_only: bool,
    admitted: impl FnOnce() -> bool,
    gate: impl FnOnce(&P2pInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> P2pVerdict {
    let (verdict, reason) = decide(data, msg_size, friends_only, admitted, gate);
    count_p2p(verdict, reason, friends_only, t);
    verdict
}

fn decide(
    data: &[u8],
    msg_size: u32,
    friends_only: bool,
    admitted: impl FnOnce() -> bool,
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
        IM_LOBBY_MESSAGE if friends_only && !admitted() => (Drop, P2P_LOBBY_MESSAGE),
        IM_LOBBY_MESSAGE => (Pass, P2P_LOBBY_MESSAGE),
        IM_JOIN_REQUEST => (Drop, P2P_JOIN_REQUEST),
        IM_CBUF_A => (Drop, P2P_CBUF),
        IM_DW_CONNECTED => (Drop, P2P_DW_CONNECTED),
        _ => (Pass, P2P_SITE),
    }
}

pub const MAX_READS_PER_CALL: usize = 64;

pub trait PeerQueue {
    /// Dequeues the next packet into the caller's buffer and gives the size Steam reports for it;
    /// `None` when there is none.
    fn read(&mut self) -> Option<u32>;
    fn verdict(&mut self) -> P2pVerdict;
    /// Size of the packet now at the head of the queue.
    fn next_size(&mut self) -> Option<u32>;
}

// STEAM-002: Raw P2P packets of refused kinds, read through Steam.
/// Skips refused packets. After a skip, reads only a packet that fits `cap`; a first packet larger
/// than `cap` is read once and never skipped past.
pub fn read_admitted(q: &mut impl PeerQueue, cap: u32) -> bool {
    for n in 0..MAX_READS_PER_CALL {
        let next = q.next_size();
        if n > 0 && !next.is_some_and(|size| size <= cap) {
            return false;
        }
        let Some(size) = q.read() else {
            return false;
        };
        if size > cap || next.is_some_and(|size| size > cap) {
            return n == 0 && q.verdict() == P2pVerdict::Pass;
        }
        if q.verdict() == P2pVerdict::Pass {
            return true;
        }
    }
    false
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
crate::protections::class_names! {
    pub fn p2p_class => [
        "p2p-short-packet",
        "p2p-lobby-message-from-non-friend",
        "p2p-join-request",
        "p2p-cbuf",
        "p2p-site-gate",
        "p2p-dw-connected",
    ];
}

fn count_p2p(verdict: P2pVerdict, reason: u8, friends_only: bool, t: &impl Telemetry) {
    if !t.may_log() {
        return;
    }
    let v = activity::verdict(verdict == P2pVerdict::Pass, reason);
    activity::STEAM_002.count_again(v, t);
    match reason {
        P2P_LOBBY_MESSAGE if friends_only => activity::NET_012.count(v, t),
        P2P_LOBBY_MESSAGE => {}
        P2P_SITE => activity::NET_011.count_again(v, t),
        _ => activity::NET_011.count(v, t),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attacks::fixtures::SERVER;
    use crate::net::admission::PeerClass;
    use crate::net::admission::testkit::{ALL, FakePeers};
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
        assert_eq!((s.checked(), s.passed, s.acted), (7, 2, 5));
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
        assert_eq!((s.checked(), s.acted), (1, 1));
        assert_eq!(s.reasons[usize::from(P2P_SITE)], 1);
        assert_eq!(counts(&activity::NET_011), (1, 0, 1, 0));
        assert_eq!(counts(&activity::NET_012), (0, 0, 0, 0));
        let v = classify_and_report_p2p(&p, 8, true, || false, |_| Decision::Continue, &t);
        assert_eq!(v, P2pVerdict::Drop);
        assert_eq!(counts(&activity::NET_012), (1, 0, 1, 0));
        assert_eq!(counts(&activity::NET_011), (0, 0, 0, 0));
    }

    #[test]
    fn one_refused_packet_adds_one_to_the_total() {
        use crate::protections::recording::{Recording, serial};
        use crate::protections::sites::read_p2p_packet;
        use game_data::layout::p2p_ticket::KIND_TICKET;

        let _serial = serial();
        let short = vec![0u8; 3];
        let ticket = KIND_TICKET.to_le_bytes().to_vec();
        for (what, data, friends_only) in [
            ("a short packet", &short, false),
            ("a short packet, friends only", &short, true),
            ("a join request", &buf(8, IM_JOIN_REQUEST), false),
            (
                "a stranger's lobby message",
                &buf(8, IM_LOBBY_MESSAGE),
                true,
            ),
            ("a malformed ticket", &ticket, false),
        ] {
            let t = Recording::new();
            let v = classify_and_report_p2p(
                data,
                data.len() as u32,
                friends_only,
                || false,
                |i| read_p2p_packet(i, &t),
                &t,
            );
            assert_eq!(v, P2pVerdict::Drop, "{what}");
            assert_eq!(t.total(), 1, "{what}");
        }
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

    const PLAYER: u64 = 0x0110_0001_0000_0001;

    fn classify_from(
        xuid: u64,
        ty: u8,
        mode: AuthMode,
        friends_only: bool,
        peers: &mut FakePeers,
    ) -> P2pVerdict {
        let data = &buf(64, ty);
        let p = PeerPacket {
            data,
            size: 10,
            xuid,
        };
        let gate = |_: &P2pInput<'_>| Decision::Continue;
        classify_peer(&p, mode, friends_only, peers, gate, &CountOnly)
    }

    #[test]
    fn only_the_lobby_message_classes_pass_the_friends_gate() {
        use PeerClass::*;
        for class in ALL {
            let from = |xuid, friends_only| {
                let peers = &mut FakePeers::holding(&[class]);
                classify_from(xuid, IM_LOBBY_MESSAGE, AuthMode::Ready, friends_only, peers)
            };
            let pass_if = |pass| {
                if pass {
                    P2pVerdict::Pass
                } else {
                    P2pVerdict::Drop
                }
            };
            let player = pass_if(matches!(class, Friend | Asked));
            assert_eq!(from(PLAYER, true), player, "player held as {class:?}");
            let server = pass_if(class == BoundServer);
            assert_eq!(from(SERVER, true), server, "server held as {class:?}");
            assert_eq!(from(PLAYER, false), P2pVerdict::Pass, "gate off, {class:?}");
        }
    }

    #[test]
    fn nothing_passes_or_is_looked_up_until_auth_is_ready() {
        for mode in [AuthMode::Starting, AuthMode::Unavailable] {
            for ty in 0..=u8::MAX {
                for friends_only in [false, true] {
                    let mut peers = FakePeers::holding(&[PeerClass::Friend, PeerClass::Asked]);
                    let v = classify_from(PLAYER, ty, mode, friends_only, &mut peers);
                    assert_eq!(v, P2pVerdict::Drop, "{mode:?} {ty:#x}");
                    assert!(peers.asked.is_empty(), "{mode:?} {ty:#x}");
                }
            }
        }
    }

    struct Queue {
        packets: std::collections::VecDeque<(u32, P2pVerdict)>,
        current: Option<(u32, P2pVerdict)>,
        reads: usize,
    }

    impl Queue {
        fn of(packets: &[(u32, P2pVerdict)]) -> Self {
            Self {
                packets: packets.iter().copied().collect(),
                current: None,
                reads: 0,
            }
        }
    }

    impl PeerQueue for Queue {
        fn read(&mut self) -> Option<u32> {
            self.current = self.packets.pop_front();
            self.reads += usize::from(self.current.is_some());
            self.current.map(|p| p.0)
        }
        fn verdict(&mut self) -> P2pVerdict {
            self.current.expect("a verdict follows a read").1
        }
        fn next_size(&mut self) -> Option<u32> {
            self.packets.front().map(|p| p.0)
        }
    }

    #[test]
    fn a_read_skips_dropped_packets() {
        use P2pVerdict::{Drop, Pass};
        let mut q = Queue::of(&[(8, Drop), (8, Drop), (9, Pass), (8, Pass)]);
        assert!(read_admitted(&mut q, 16));
        assert_eq!((q.reads, q.current), (3, Some((9, Pass))));
        assert!(read_admitted(&mut q, 16));
        assert_eq!(q.reads, 4);
        assert!(!read_admitted(&mut q, 16));
        assert_eq!(q.reads, 4);

        let mut q = Queue::of(&[(8, Drop)]);
        assert!(!read_admitted(&mut q, 16));
        assert_eq!(q.reads, 1);
    }

    #[test]
    fn the_callers_own_oversize_read_takes_nothing_else() {
        use P2pVerdict::{Drop, Pass};
        for first in [Drop, Pass] {
            let mut q = Queue::of(&[(17, first), (8, Pass)]);
            assert_eq!(read_admitted(&mut q, 16), first == Pass);
            assert_eq!((q.reads, q.packets.len()), (1, 1), "{first:?}");
        }
    }

    #[test]
    fn the_callers_oversize_read_is_single_when_steam_reports_the_cut_size() {
        struct Cut(Queue, u32);
        impl PeerQueue for Cut {
            fn read(&mut self) -> Option<u32> {
                self.0.read().map(|size| size.min(self.1))
            }
            fn verdict(&mut self) -> P2pVerdict {
                self.0.verdict()
            }
            fn next_size(&mut self) -> Option<u32> {
                self.0.next_size()
            }
        }
        let mut q = Cut(
            Queue::of(&[(17, P2pVerdict::Drop), (8, P2pVerdict::Pass)]),
            16,
        );
        assert!(!read_admitted(&mut q, 16));
        assert_eq!((q.0.reads, q.0.packets.len()), (1, 1));
    }

    #[test]
    fn a_read_stops_before_a_packet_larger_than_the_buffer() {
        use P2pVerdict::{Drop, Pass};
        let mut q = Queue::of(&[(8, Drop), (17, Pass), (8, Pass)]);
        assert!(!read_admitted(&mut q, 16));
        assert_eq!(
            (q.reads, q.packets.len()),
            (1, 2),
            "the large one stays queued"
        );
        let mut q = Queue::of(&[(4, Drop), (200, Pass)]);
        assert!(!read_admitted(&mut q, 4), "a caller that reads exact sizes");
        assert_eq!((q.reads, q.packets.len()), (1, 1));
        let mut q = Queue::of(&[(8, Drop), (16, Pass)]);
        assert!(read_admitted(&mut q, 16));
    }

    #[test]
    fn a_packet_that_grew_past_the_buffer_after_the_peek_is_not_returned() {
        struct Racy(usize);
        impl PeerQueue for Racy {
            fn read(&mut self) -> Option<u32> {
                self.0 += 1;
                Some(if self.0 == 1 { 8 } else { 17 })
            }
            fn verdict(&mut self) -> P2pVerdict {
                if self.0 == 1 {
                    P2pVerdict::Drop
                } else {
                    P2pVerdict::Pass
                }
            }
            fn next_size(&mut self) -> Option<u32> {
                Some(8)
            }
        }
        let mut q = Racy(0);
        assert!(!read_admitted(&mut q, 16));
        assert_eq!(q.0, 2);
    }

    #[test]
    fn a_read_is_bounded_under_a_flood() {
        let flood = vec![(8, P2pVerdict::Drop); MAX_READS_PER_CALL * 2];
        let mut q = Queue::of(&flood);
        assert!(!read_admitted(&mut q, 16));
        assert_eq!(q.reads, MAX_READS_PER_CALL);
    }

    proptest::proptest! {
        #[test]
        fn never_panics(data in proptest::collection::vec(proptest::num::u8::ANY, 0..16), size: u32, fo: bool, fr: bool) {
            let _ = classify(&data, size, fo, || fr);
        }

        #[test]
        fn a_read_returns_only_a_passed_packet(
            packets in proptest::collection::vec((0u32..32, proptest::bool::ANY), 0..200),
            cap in 0u32..32,
        ) {
            let packets: Vec<_> = packets
                .into_iter()
                .map(|(n, pass)| (n, if pass { P2pVerdict::Pass } else { P2pVerdict::Drop }))
                .collect();
            let mut q = Queue::of(&packets);
            let got = read_admitted(&mut q, cap);
            proptest::prop_assert!(q.reads <= MAX_READS_PER_CALL);
            if got {
                let (size, verdict) = q.current.expect("a returned packet was read");
                proptest::prop_assert_eq!(verdict, P2pVerdict::Pass);
                proptest::prop_assert!(size <= cap || q.reads == 1);
            }
            if q.reads > 1 {
                proptest::prop_assert!(q.current.is_some_and(|p| p.0 <= cap));
            }
        }
    }
}
