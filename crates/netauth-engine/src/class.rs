// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

named! {
    pub enum PeerAuthClass {
        DatagramLength => "datagram-length",
        DatagramNoSession => "datagram-no-session",
        DatagramTag => "datagram-tag",
        DatagramReplay => "datagram-replay",
        DatagramIdentity => "datagram-identity",
        ImTrailerMissing => "im-trailer-missing",
        ImNoSession => "im-no-session",
        ImTag => "im-tag",
        ImReplay => "im-replay",
        ImIdentity => "im-identity",
        HandshakeMalformed => "handshake-malformed",
        HandshakeConfirm => "handshake-confirm",
        HandshakeRate => "handshake-rate",
        FragmentCommand => "fragment-command",
    }
}
