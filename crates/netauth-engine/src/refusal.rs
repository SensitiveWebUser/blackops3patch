// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SizeClass {
    Datagram,
    Fragment,
    Instant,
}

impl SizeClass {
    pub const ALL: [SizeClass; 3] = [SizeClass::Datagram, SizeClass::Fragment, SizeClass::Instant];

    pub fn name(self) -> &'static str {
        match self {
            SizeClass::Datagram => "datagram",
            SizeClass::Fragment => "fragment",
            SizeClass::Instant => "instant-message",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refusal {
    DatagramNoRoom,
    DatagramUnresolved,
    FragmentOverCap,
    BundleMalformed,
    ImNoRoom,
    ImDemonwareRoute,
    QueueFull,
    SessionTableFull,
    LocalBusy,
    LockBusy,
    LocalLockout,
    NoteLost,
    EventLost,
    RejectLost,
    PathUnverified,
    PathTokenStale,
    CtlOutFull,
    PathInUse,
    PathGlobal,
    PathNoSession,
    HeldFull,
    HeldExpired,
    HeldStale,
}

impl Refusal {
    pub const ALL: [Refusal; 23] = [
        Refusal::DatagramNoRoom,
        Refusal::DatagramUnresolved,
        Refusal::FragmentOverCap,
        Refusal::BundleMalformed,
        Refusal::ImNoRoom,
        Refusal::ImDemonwareRoute,
        Refusal::QueueFull,
        Refusal::SessionTableFull,
        Refusal::LocalBusy,
        Refusal::LockBusy,
        Refusal::LocalLockout,
        Refusal::NoteLost,
        Refusal::EventLost,
        Refusal::RejectLost,
        Refusal::PathUnverified,
        Refusal::PathTokenStale,
        Refusal::CtlOutFull,
        Refusal::PathInUse,
        Refusal::PathGlobal,
        Refusal::PathNoSession,
        Refusal::HeldFull,
        Refusal::HeldExpired,
        Refusal::HeldStale,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Refusal::DatagramNoRoom => "datagram-no-room",
            Refusal::DatagramUnresolved => "datagram-unresolved",
            Refusal::FragmentOverCap => "fragment-over-cap",
            Refusal::BundleMalformed => "bundle-malformed",
            Refusal::ImNoRoom => "im-no-room",
            Refusal::ImDemonwareRoute => "im-demonware-route",
            Refusal::QueueFull => "queue-full",
            Refusal::SessionTableFull => "session-table-full",
            Refusal::LocalBusy => "local-busy",
            Refusal::LockBusy => "lock-busy",
            Refusal::LocalLockout => "local-lockout",
            Refusal::NoteLost => "auth-note-lost",
            Refusal::EventLost => "auth-event-lost",
            Refusal::RejectLost => "reject-lost",
            Refusal::PathUnverified => "path-unverified",
            Refusal::PathTokenStale => "path-token-stale",
            Refusal::CtlOutFull => "ctl-out-full",
            Refusal::PathInUse => "path-in-use",
            Refusal::PathGlobal => "path-global",
            Refusal::PathNoSession => "path-no-session",
            Refusal::HeldFull => "held-full",
            Refusal::HeldExpired => "held-expired",
            Refusal::HeldStale => "held-stale",
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}
