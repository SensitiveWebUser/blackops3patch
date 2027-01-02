// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::{self, p2p_ticket};

use crate::net::admission::{PeerClass, testkit::FakePeers};
use crate::net::auth::AuthMode;
use crate::net::msg::{LobbyMsgBuf, OFF_MSG_TYPE, OFF_PACKAGE_TYPE};
use crate::net::p2p::{P2pVerdict, PeerPacket, classify_peer};
use crate::protections::recording::switch;
use crate::protections::{CountOnly, Decision, Mode, Protection, check, sites};

fn put(b: &mut [u8], off: usize, v: &[u8]) {
    b[off..off + v.len()].copy_from_slice(v);
}

macro_rules! put_le {
    ($b:expr, $off:expr, $v:expr) => {
        put($b, $off, &$v.to_le_bytes())
    };
}

pub const HOST: u64 = 0x0110_0001_0000_0001;
pub const MEMBER: u64 = 0x0110_0001_0000_0002;
pub const STRANGER: u64 = 0x0110_0001_0000_0009;
pub const SERVER: u64 = 0x0130_0001_0000_0001;

pub fn enforcing<P: Protection>(i: &P::Input<'_>) -> Decision {
    check::<P>(&switch(P::ID, Mode::Enforce), i, &CountOnly)
}

/// A lobby message that is being read.
pub fn lobby_reading(msg_type: i32) -> LobbyMsgBuf {
    let mut lm = LobbyMsgBuf::zeroed();
    put_le!(&mut lm.0, OFF_MSG_TYPE, msg_type);
    put_le!(&mut lm.0, OFF_PACKAGE_TYPE, layout::PACKAGE_TYPE_READ);
    lm
}

pub use game_data::layout::p2p_im::TYPE_OFFSET as P2P_TYPE_OFFSET;

pub fn p2p_record(im_type: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; P2P_TYPE_OFFSET];
    b.push(im_type);
    b.extend_from_slice(body);
    b
}

/// A Steam ticket message of `size` bytes that claims a ticket of `length`.
pub fn ticket_record(kind: u32, length: u32, size: usize) -> Vec<u8> {
    let mut r = vec![0u8; size.max(8)];
    put_le!(&mut r, 0, kind);
    put_le!(&mut r, p2p_ticket::LENGTH, length);
    r.truncate(size);
    r
}

pub fn p2p(record: &[u8], msg_size: u32, friend: bool) -> P2pVerdict {
    let held = friend.then_some(PeerClass::Friend);
    p2p_from(MEMBER, record, msg_size, held.as_slice())
}

pub fn p2p_from(xuid: u64, data: &[u8], size: u32, held: &[PeerClass]) -> P2pVerdict {
    classify_peer(
        &PeerPacket { data, size, xuid },
        AuthMode::Ready,
        true,
        &mut FakePeers::holding(held),
        |i| sites::read_p2p_packet(i, &CountOnly),
        &CountOnly,
    )
}

mod tests {
    use super::*;

    #[test]
    fn lobby_fixture_reads_back_through_lobby_msg_buf() {
        let lm = lobby_reading(0x10);
        assert_eq!(lm.msg_type(), 0x10);
        assert!(crate::net::msg::is_read_package(lm.package_type()));
    }

    #[test]
    fn p2p_fixture_places_its_type() {
        assert_eq!(p2p_record(104, &[1])[P2P_TYPE_OFFSET], 104);
    }
}
