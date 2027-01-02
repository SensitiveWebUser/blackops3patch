// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

named! {
    pub enum Refusal {
        DatagramNoRoom => "datagram-no-room",
        DatagramUnresolved => "datagram-unresolved",
        FragmentOverCap => "fragment-over-cap",
        BundleMalformed => "bundle-malformed",
        ImNoRoom => "im-no-room",
        ImDemonwareRoute => "im-demonware-route",
        QueueFull => "queue-full",
        SessionTableFull => "session-table-full",
        LocalBusy => "local-busy",
        LockBusy => "lock-busy",
        LocalLockout => "local-lockout",
        NoteLost => "auth-note-lost",
        EventLost => "auth-event-lost",
        RejectLost => "reject-lost",
        PathUnverified => "path-unverified",
        PathTokenStale => "path-token-stale",
        CtlOutFull => "ctl-out-full",
        PathInUse => "path-in-use",
        PathGlobal => "path-global",
        PathNoSession => "path-no-session",
        HeldFull => "held-full",
        HeldExpired => "held-expired",
        HeldStale => "held-stale",
        ImSendFailed => "im-send-failed",
        DatagramSendFailed => "datagram-send-failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusal_names_are_unique() {
        let names: std::collections::BTreeSet<_> = Refusal::ALL.iter().map(|r| r.name()).collect();
        assert_eq!(names.len(), Refusal::ALL.len());
    }
}
