// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use crate::class::PeerAuthClass;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Nick(u32);

impl Nick {
    pub const UNKNOWN: Nick = Nick(0);

    pub const fn from_label(label: u32) -> Nick {
        Nick(label)
    }

    pub const fn label(self) -> u32 {
        self.0
    }
}

impl fmt::Display for Nick {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => f.write_str("peer ?"),
            n => write!(f, "peer {n}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RejectWhy {
    WrongPassword,
    LockedOut,
    Malformed,
    TableFull,
    Other,
    LocalLimit,
}

impl RejectWhy {
    pub fn word(self) -> &'static str {
        match self {
            RejectWhy::WrongPassword => "wrong password",
            RejectWhy::LockedOut => "locked out",
            RejectWhy::Malformed => "malformed",
            RejectWhy::TableFull => "session table full",
            RejectWhy::Other => "other",
            RejectWhy::LocalLimit => "not started: local limit",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Event {
    Contact { inbound: bool },
    HsStarted { initiator: bool },
    Established,
    Rejected(RejectWhy),
    TimedOut,
    Rekeyed,
    Expired,
    Evicted,
    ExemptArmed,
    ExemptUsed,
    ExemptEnded,
    LocalLockout,
    AddressVerified,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DropWhy {
    Tag,
    Replay,
    Identity,
    Other,
}

impl DropWhy {
    pub const ALL: [DropWhy; 4] = [
        DropWhy::Tag,
        DropWhy::Replay,
        DropWhy::Identity,
        DropWhy::Other,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub fn word(self) -> &'static str {
        match self {
            DropWhy::Tag => "tag",
            DropWhy::Replay => "replay",
            DropWhy::Identity => "identity",
            DropWhy::Other => "other",
        }
    }

    pub fn of(c: PeerAuthClass) -> DropWhy {
        match c {
            PeerAuthClass::DatagramTag | PeerAuthClass::ImTag => DropWhy::Tag,
            PeerAuthClass::DatagramReplay | PeerAuthClass::ImReplay => DropWhy::Replay,
            PeerAuthClass::DatagramIdentity | PeerAuthClass::ImIdentity => DropWhy::Identity,
            _ => DropWhy::Other,
        }
    }
}

const _: () = assert!(DropWhy::Other.index() + 1 == DropWhy::ALL.len());

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PacketCount {
    Sealed,
    Opened,
    Dropped(DropWhy),
}
