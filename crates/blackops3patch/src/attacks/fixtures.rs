// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::{offset_of, size_of};

use game_data::layout::{self, LobbyMsg, MsgT, lobby_session, netadr};

use crate::net::msg::{LobbyMsgBuf, MsgBuf};

fn put(b: &mut [u8], off: usize, v: &[u8]) {
    b[off..off + v.len()].copy_from_slice(v);
}

macro_rules! put_le {
    ($b:expr, $off:expr, $v:expr) => {
        put($b, $off, &$v.to_le_bytes())
    };
}

fn u64_at(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn i32_at(b: &[u8], off: usize) -> i32 {
    i32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

pub const HOST: u64 = 0x0110_0001_0000_0001;
pub const MEMBER: u64 = 0x0110_0001_0000_0002;

#[derive(Clone, Copy, Debug, Default)]
pub struct Msg {
    pub overflowed: u32,
    pub read_only: u32,
    pub data: u64,
    pub split_data: u64,
    pub maxsize: u32,
    pub cursize: u32,
    pub split_size: u32,
    pub readcount: u32,
}

impl Msg {
    pub fn read_only(data: u64, len: u32) -> Self {
        Self {
            read_only: 1,
            data,
            maxsize: len,
            cursize: len,
            ..Self::default()
        }
    }

    pub fn bytes(&self) -> [u8; size_of::<MsgT>()] {
        let mut b = [0u8; size_of::<MsgT>()];
        put_le!(&mut b, offset_of!(MsgT, overflowed), self.overflowed);
        put_le!(&mut b, offset_of!(MsgT, read_only), self.read_only);
        put_le!(&mut b, offset_of!(MsgT, data), self.data);
        put_le!(&mut b, offset_of!(MsgT, split_data), self.split_data);
        put_le!(&mut b, offset_of!(MsgT, maxsize), self.maxsize);
        put_le!(&mut b, offset_of!(MsgT, cursize), self.cursize);
        put_le!(&mut b, offset_of!(MsgT, split_size), self.split_size);
        put_le!(&mut b, offset_of!(MsgT, readcount), self.readcount);
        b
    }

    pub fn buf(&self) -> MsgBuf {
        MsgBuf(self.bytes())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Lobby {
    pub msg: Msg,
    pub msg_type: i32,
    pub encode_flags: u8,
    pub package_type: i32,
}

impl Lobby {
    pub fn reading(msg_type: i32, msg: Msg) -> Self {
        Self {
            msg,
            msg_type,
            encode_flags: 0,
            package_type: layout::PACKAGE_TYPE_READ,
        }
    }

    pub fn bytes(&self) -> [u8; size_of::<LobbyMsg>()] {
        let mut b = [0u8; size_of::<LobbyMsg>()];
        put(&mut b, offset_of!(LobbyMsg, msg), &self.msg.bytes());
        put_le!(&mut b, offset_of!(LobbyMsg, msg_type), self.msg_type);
        put_le!(
            &mut b,
            offset_of!(LobbyMsg, encode_flags),
            self.encode_flags
        );
        put_le!(
            &mut b,
            offset_of!(LobbyMsg, package_type),
            self.package_type
        );
        b
    }

    pub fn buf(&self) -> LobbyMsgBuf {
        LobbyMsgBuf(self.bytes())
    }
}

pub fn netadr(ip: [u8; 4], port: u16, ty: u32) -> [u8; netadr::SIZE] {
    let mut b = [0u8; netadr::SIZE];
    put(&mut b, netadr::IP, &ip);
    put_le!(&mut b, netadr::PORT, port);
    put_le!(&mut b, netadr::TYPE, ty);
    b
}

pub struct Session {
    pub bytes: Vec<u8>,
}

impl Session {
    pub const LEN: usize =
        lobby_session::MEMBERS + lobby_session::MEMBER_SLOTS * lobby_session::MEMBER_STRIDE;

    pub fn new(host: u64, host_adr: [u8; netadr::SIZE], members: &[u64]) -> Self {
        assert!(members.len() <= lobby_session::MEMBER_SLOTS);
        let mut bytes = vec![0u8; Self::LEN];
        put_le!(&mut bytes, lobby_session::HOST_XUID, host);
        put(&mut bytes, lobby_session::HOST_ADR, &host_adr);
        for (i, x) in members.iter().enumerate() {
            let slot = lobby_session::MEMBERS + i * lobby_session::MEMBER_STRIDE;
            put_le!(&mut bytes, slot, x);
            put_le!(
                &mut bytes,
                slot + lobby_session::MEMBER_PTR,
                0x1000 + i as u64
            );
        }
        Self { bytes }
    }

    pub fn host_and_member() -> Self {
        Self::new(HOST, [0; netadr::SIZE], &[HOST, MEMBER])
    }

    pub fn host(&self) -> u64 {
        u64_at(&self.bytes, lobby_session::HOST_XUID)
    }

    pub fn member(&self, n: usize) -> Option<u64> {
        if n >= lobby_session::MEMBER_SLOTS {
            return None;
        }
        let slot = lobby_session::MEMBERS + n * lobby_session::MEMBER_STRIDE;
        let xuid = u64_at(&self.bytes, slot);
        let ptr = u64_at(&self.bytes, slot + lobby_session::MEMBER_PTR);
        (xuid != 0 && ptr != 0).then_some(xuid)
    }
}

pub struct Client {
    pub bytes: Vec<u8>,
}

impl Client {
    pub fn new(sequence: i32, acknowledge: i32) -> Self {
        let mut bytes = vec![0u8; layout::CLIENT_RELIABLE_ACKNOWLEDGE + 4];
        put_le!(&mut bytes, layout::CLIENT_RELIABLE_SEQUENCE, sequence);
        put_le!(&mut bytes, layout::CLIENT_RELIABLE_ACKNOWLEDGE, acknowledge);
        Self { bytes }
    }

    pub fn sequence(&self) -> i32 {
        i32_at(&self.bytes, layout::CLIENT_RELIABLE_SEQUENCE)
    }

    pub fn acknowledge(&self) -> i32 {
        i32_at(&self.bytes, layout::CLIENT_RELIABLE_ACKNOWLEDGE)
    }
}

pub const P2P_TYPE_OFFSET: usize = 5;

pub fn p2p_record(im_type: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; P2P_TYPE_OFFSET];
    b.push(im_type);
    b.extend_from_slice(body);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msg_fixture_reads_back_through_msg_buf() {
        let m = Msg {
            overflowed: 0x31,
            cursize: 40,
            readcount: 8,
            split_size: 3,
            ..Msg::read_only(0x1000, 64)
        }
        .buf();
        assert_eq!(m.overflowed(), 0x31);
        assert_eq!((m.data(), m.maxsize(), m.cursize()), (0x1000, 64, 40));
        assert_eq!((m.readcount(), m.split_size(), m.unread()), (8, 3, 32));
    }

    #[test]
    fn lobby_fixture_reads_back_through_lobby_msg_buf() {
        let msg = Msg::read_only(0, 4);
        let lm = Lobby::reading(0x10, msg).buf();
        assert_eq!(lm.msg_type(), 0x10);
        assert_eq!(lm.package_type(), layout::PACKAGE_TYPE_READ);
        assert!(crate::net::msg::is_read_package(lm.package_type()));
        let at = offset_of!(LobbyMsg, msg);
        assert_eq!(lm.0[at..at + size_of::<MsgT>()], msg.bytes());
    }

    #[test]
    fn netadr_fixture_places_its_fields() {
        let adr = netadr([10, 0, 0, 1], 3074, netadr::TYPE_IP);
        assert_eq!(&adr[netadr::IP..netadr::IP + 4], &[10, 0, 0, 1]);
        assert_eq!(
            u16::from_le_bytes([adr[netadr::PORT], adr[netadr::PORT + 1]]),
            3074
        );
        assert_eq!(
            u32::from_le_bytes(adr[netadr::TYPE..netadr::TYPE + 4].try_into().unwrap()),
            netadr::TYPE_IP
        );
    }

    #[test]
    fn session_fixture_reads_back_its_host_and_members() {
        let adr = netadr([10, 0, 0, 1], 3074, netadr::TYPE_IP);
        let s = Session::new(7, adr, &[7, 8]);
        assert_eq!(s.host(), 7);
        assert_eq!(
            (s.member(0), s.member(1), s.member(2)),
            (Some(7), Some(8), None)
        );
        assert_eq!(
            &s.bytes[lobby_session::HOST_ADR..lobby_session::HOST_ADR + netadr::SIZE],
            &adr
        );
    }

    #[test]
    fn client_and_p2p_fixtures_place_their_fields() {
        let c = Client::new(100, 99);
        assert_eq!((c.sequence(), c.acknowledge()), (100, 99));
        assert_eq!(p2p_record(104, &[1])[P2P_TYPE_OFFSET], 104);
    }
}
