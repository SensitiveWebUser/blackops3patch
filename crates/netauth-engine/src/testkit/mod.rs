// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::sync::atomic::{AtomicU64, Ordering};

use crate::engine::Engine;
use crate::locks::LockId;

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Try(LockId),
    FailedTry,
    NextTick,
}

type Meanwhile = (Step, Box<dyn FnOnce()>);

std::thread_local! {
    static MEANWHILE: RefCell<Option<Meanwhile>> = const { RefCell::new(None) };
}

/// Runs `f` once, when this thread next comes to `at`: just before a try, or right after a failed
/// one.
pub fn meanwhile(at: Step, f: impl FnOnce() + 'static) {
    MEANWHILE.with(|m| *m.borrow_mut() = Some((at, Box::new(f))));
}

pub fn reach(at: Step) {
    let due = MEANWHILE.try_with(|m| m.borrow_mut().take_if(|(s, _)| *s == at));
    if let Ok(Some((_, f))) = due {
        f();
    }
}

pub fn drain_jobs(e: &Engine) -> usize {
    let mut n = 0;
    while let Some(j) = e.rings.pop_job() {
        assert!(e.rings.done.try_push(crate::worker::run(j)).is_ok());
        n += 1;
    }
    n
}

/// Every lock of the engine, held until the result is dropped.
pub fn lock_all(e: &Engine) -> impl Sized {
    (
        e.driver.lock_for_test(),
        e.sessions.lock_for_test(),
        e.addr.lock_for_test(),
        e.dgq.lock_for_test(),
        e.imq.lock_for_test(),
        e.ctl.lock_for_test(),
        e.hold.lock_for_test(),
    )
}

const SPLITMIX_STEP: u64 = 0x9E37_79B9_7F4A_7C15;

fn splitmix_mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

pub fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(SPLITMIX_STEP);
    splitmix_mix(*state)
}

pub fn splitmix_shared(state: &AtomicU64) -> u64 {
    let before = state.fetch_add(SPLITMIX_STEP, Ordering::Relaxed);
    splitmix_mix(before.wrapping_add(SPLITMIX_STEP))
}

pub fn splitmix_fill(state: &AtomicU64, out: &mut [u8]) {
    for c in out.chunks_mut(8) {
        c.copy_from_slice(&splitmix_shared(state).to_le_bytes()[..c.len()]);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splitmix_gives_the_published_sequence() {
        let want = [
            0xE220_A839_7B1D_CDAF,
            0x6E78_9E6A_A1B9_65F4,
            0x06C4_5D18_8009_454F,
        ];
        let mut state = 0;
        assert_eq!([(); 3].map(|()| splitmix(&mut state)), want);
        let mut bytes = [0u8; 24];
        splitmix_fill(&AtomicU64::new(0), &mut bytes);
        assert_eq!(bytes, *want.map(u64::to_le_bytes).as_flattened());
    }
}
