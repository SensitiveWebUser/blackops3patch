// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

macro_rules! sides {
    ($($x:expr),+) => {
        [$(Side::new($crate::test_engine!(with_prs), $x)),+]
    };
}

mod handshake;
mod hold;
mod latency;
mod locking;
mod lockout;
mod password;
mod path;
mod post_tag;
mod queues;
mod send;
mod stale;
