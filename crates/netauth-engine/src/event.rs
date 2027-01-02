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
    PeerBusy,
    Other,
    LocalLimit,
}

impl RejectWhy {
    /// What to say about the peer.
    pub fn words(self) -> &'static str {
        match self {
            RejectWhy::WrongPassword => "failed the identity check: wrong password",
            RejectWhy::LockedOut => "not let in: too many failed attempts",
            RejectWhy::Malformed => "failed the identity check: malformed",
            RejectWhy::TableFull => "not let in: no session could be opened here",
            RejectWhy::PeerBusy => "refused us: too many attempts, or no room there",
            RejectWhy::Other => "not connected: other",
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

named! {
    pub enum DropWhy {
        Tag => "tag",
        Replay => "replay",
        Identity => "identity",
        Other => "other",
    }
}

impl DropWhy {
    pub fn of(c: PeerAuthClass) -> DropWhy {
        match c {
            PeerAuthClass::DatagramTag | PeerAuthClass::ImTag => DropWhy::Tag,
            PeerAuthClass::DatagramReplay | PeerAuthClass::ImReplay => DropWhy::Replay,
            PeerAuthClass::DatagramIdentity | PeerAuthClass::ImIdentity => DropWhy::Identity,
            _ => DropWhy::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PacketCount {
    Sealed,
    Opened,
    Dropped(DropWhy),
}
