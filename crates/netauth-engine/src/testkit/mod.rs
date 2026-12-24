// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU64, Ordering};

use crate::engine::Engine;

pub const A: u64 = 0x0110_0001_0000_0001;
pub const B: u64 = 0x0110_0001_0000_0002;
pub const T0: u64 = 1_000_000;

#[macro_export]
macro_rules! test_engine {
    () => {{ $crate::test_engine!(with_prs).0 }};
    (with_prs) => {{
        static PRS: $crate::prs::PrsState = $crate::prs::PrsState::new();
        static E: $crate::engine::Engine = $crate::engine::Engine::new(&PRS);
        (&E, &PRS)
    }};
}

pub fn drain_jobs(e: &Engine) -> usize {
    let mut n = 0;
    while let Some(j) = e.rings.pop_job() {
        assert!(e.rings.done.try_push(crate::worker::run(j)).is_ok());
        n += 1;
    }
    n
}

pub fn splitmix_fill(state: &AtomicU64, out: &mut [u8]) {
    for c in out.chunks_mut(8) {
        let mut z = state
            .fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed)
            .wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        c.copy_from_slice(&z.to_le_bytes()[..c.len()]);
    }
}

pub fn e0(dest: u64, src: u64, body: &[u8]) -> Vec<u8> {
    let mut p = vec![netauth::geometry::E0_MARKER];
    p.extend_from_slice(&dest.to_le_bytes());
    p.extend_from_slice(&src.to_le_bytes());
    p.extend_from_slice(body);
    p
}

pub mod fixture;
