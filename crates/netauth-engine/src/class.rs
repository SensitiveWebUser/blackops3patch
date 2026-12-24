// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum PeerAuthClass {
    DatagramLength,
    DatagramNoSession,
    DatagramTag,
    DatagramReplay,
    DatagramIdentity,
    ImTrailerMissing,
    ImNoSession,
    ImTag,
    ImReplay,
    ImIdentity,
    HandshakeMalformed,
    HandshakeConfirm,
    HandshakeRate,
}

impl PeerAuthClass {
    pub const ALL: [PeerAuthClass; 13] = [
        PeerAuthClass::DatagramLength,
        PeerAuthClass::DatagramNoSession,
        PeerAuthClass::DatagramTag,
        PeerAuthClass::DatagramReplay,
        PeerAuthClass::DatagramIdentity,
        PeerAuthClass::ImTrailerMissing,
        PeerAuthClass::ImNoSession,
        PeerAuthClass::ImTag,
        PeerAuthClass::ImReplay,
        PeerAuthClass::ImIdentity,
        PeerAuthClass::HandshakeMalformed,
        PeerAuthClass::HandshakeConfirm,
        PeerAuthClass::HandshakeRate,
    ];
}
