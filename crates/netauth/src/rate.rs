// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::limits::{
    CONFIRM_FAIL_LONG_PERIOD_MS, CONFIRM_FAIL_PERIOD_MS, CONFIRM_FAILS, CONFIRM_FAILS_GLOBAL,
    CONFIRM_FAILS_LONG, LOCKOUT_ESCALATE_WINDOW_MS, LOCKOUT_MAX_MS, LOCKOUT_MS,
    RATE_INIT_GLOBAL_PER_S, RATE_INIT_PER_PEER, RATE_INIT_PERIOD_MS, RATE_LOCKOUTS, RATE_PEERS,
};

const PER_PEER: usize = RATE_INIT_PER_PEER as usize;
const GLOBAL: usize = RATE_INIT_GLOBAL_PER_S as usize;
const FAILS: usize = CONFIRM_FAILS as usize;
const FAIL_CAP: usize = CONFIRM_FAILS_GLOBAL as usize;
const GLOBAL_PERIOD_MS: u64 = 1000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RateVerdict {
    Allow,
    PeerLimited,
    GlobalLimited,
    LockedOut,
    FailuresCapped,
}

#[derive(Clone, Copy)]
struct Recent<const N: usize>([Option<u64>; N]);

impl<const N: usize> Recent<N> {
    const fn new() -> Self {
        Self([None; N])
    }

    fn full(&self, now_ms: u64, period_ms: u64) -> bool {
        self.0
            .iter()
            .all(|t| t.is_some_and(|t| now_ms.saturating_sub(t) < period_ms))
    }

    fn record(&mut self, now_ms: u64) {
        if let Some(t) = self.0.iter_mut().min() {
            *t = Some(now_ms);
        }
    }

    fn clear(&mut self) {
        self.0 = [None; N];
    }
}

#[derive(Clone, Copy)]
struct PeerRate {
    peer: u64,
    inits: Recent<PER_PEER>,
    last_ms: u64,
}

#[derive(Clone, Copy)]
struct Failures {
    peer: u64,
    fails: Recent<FAILS>,
    last_fail_ms: u64,
    locked_until_ms: Option<u64>,
    level: u32,
    long_count: u32,
    long_since_ms: u64,
    verified: bool,
}

fn lockout_for(level: u32) -> u64 {
    LOCKOUT_MS
        .checked_shl(level)
        .filter(|ms| *ms <= LOCKOUT_MAX_MS)
        .unwrap_or(LOCKOUT_MAX_MS)
}

const LEVEL_MAX: u32 = {
    let mut l = 0;
    while LOCKOUT_MS << l < LOCKOUT_MAX_MS {
        l += 1;
    }
    l
};

impl Failures {
    fn locked(&self, now_ms: u64) -> bool {
        self.locked_until_ms.is_some_and(|u| now_ms <= u)
    }

    fn live(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_fail_ms) < CONFIRM_FAIL_PERIOD_MS || self.locked(now_ms)
    }

    fn evict_key(&self, now_ms: u64) -> (u8, u64) {
        match self.locked_until_ms {
            Some(until) if now_ms <= until => (2, until),
            Some(until)
                if self.level > 0 && now_ms <= until.saturating_add(LOCKOUT_ESCALATE_WINDOW_MS) =>
            {
                (1, until)
            }
            _ => (0, self.last_fail_ms),
        }
    }
}

pub struct RateLimiter {
    peers: [Option<PeerRate>; RATE_PEERS],
    global: Recent<GLOBAL>,
    failures: [Option<Failures>; RATE_LOCKOUTS],
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl RateLimiter {
    pub const fn new() -> Self {
        Self {
            peers: [None; RATE_PEERS],
            global: Recent::new(),
            failures: [None; RATE_LOCKOUTS],
        }
    }

    fn locked(&self, peer: u64, now_ms: u64) -> bool {
        self.failures
            .iter()
            .flatten()
            .any(|f| f.peer == peer && f.locked(now_ms))
    }

    fn failures_capped(&self, now_ms: u64) -> bool {
        self.failures
            .iter()
            .flatten()
            .filter(|f| f.live(now_ms))
            .count()
            >= FAIL_CAP
    }

    pub fn on_init(&mut self, peer: u64, known: bool, now_ms: u64) -> RateVerdict {
        if self.locked(peer, now_ms) {
            return RateVerdict::LockedOut;
        }
        if self
            .peers
            .iter()
            .flatten()
            .any(|p| p.peer == peer && p.inits.full(now_ms, RATE_INIT_PERIOD_MS))
        {
            return RateVerdict::PeerLimited;
        }
        if !known && self.failures_capped(now_ms) {
            return RateVerdict::FailuresCapped;
        }
        if self.global.full(now_ms, GLOBAL_PERIOD_MS) {
            return RateVerdict::GlobalLimited;
        }
        self.global.record(now_ms);
        if let Some(p) = self.peer_entry(peer, now_ms) {
            p.inits.record(now_ms);
        }
        RateVerdict::Allow
    }

    pub fn on_confirm_failed(&mut self, peer: u64, now_ms: u64) {
        self.record_failure(peer, now_ms, true);
    }

    /// A failure that proved nothing about the password: counts toward the lockout, never raises
    /// its level alone.
    pub fn on_unproven(&mut self, peer: u64, now_ms: u64) {
        self.record_failure(peer, now_ms, false);
    }

    pub fn recent_failures(&self, peer: u64, now_ms: u64) -> u32 {
        self.failures
            .iter()
            .flatten()
            .find(|f| {
                f.peer == peer
                    && now_ms.saturating_sub(f.last_fail_ms) < CONFIRM_FAIL_LONG_PERIOD_MS
            })
            .map_or(0, |f| f.long_count)
    }

    pub fn note_verified(&mut self, peer: u64) {
        if let Some(f) = self.failures.iter_mut().flatten().find(|f| f.peer == peer) {
            f.verified = true;
        }
    }

    fn record_failure(&mut self, peer: u64, now_ms: u64, verified: bool) {
        let Some(f) = self.failure_entry(peer, now_ms) else {
            return;
        };
        f.fails.record(now_ms);
        f.last_fail_ms = f.last_fail_ms.max(now_ms);
        f.verified |= verified;
        if f.long_count == 0
            || now_ms.saturating_sub(f.long_since_ms) >= CONFIRM_FAIL_LONG_PERIOD_MS
        {
            f.long_since_ms = now_ms;
            f.long_count = 0;
        }
        f.long_count = f.long_count.saturating_add(1);
        let short = f.fails.full(now_ms, CONFIRM_FAIL_PERIOD_MS);
        let long = f.long_count > CONFIRM_FAILS_LONG;
        if (short || long) && !f.locked(now_ms) {
            f.fails.clear();
            let repeat = f
                .locked_until_ms
                .is_some_and(|u| now_ms <= u.saturating_add(LOCKOUT_ESCALATE_WINDOW_MS));
            f.level = match (repeat, f.verified) {
                (false, _) => 0,
                (true, true) => f.level.saturating_add(1).min(LEVEL_MAX),
                (true, false) => f.level,
            };
            f.verified = false;
            f.locked_until_ms = Some(now_ms.saturating_add(lockout_for(f.level)));
        }
    }

    pub fn reset(&mut self) {
        self.peers = [None; RATE_PEERS];
        self.global = Recent::new();
        self.failures = [None; RATE_LOCKOUTS];
    }

    pub fn on_established(&mut self, peer: u64) {
        for f in &mut self.failures {
            if f.is_some_and(|f| f.peer == peer) {
                *f = None;
            }
        }
    }

    fn peer_entry(&mut self, peer: u64, now_ms: u64) -> Option<&mut PeerRate> {
        let p = entry_for(
            &mut self.peers,
            |p| p.peer == peer,
            |p| p.last_ms,
            || PeerRate {
                peer,
                inits: Recent::new(),
                last_ms: now_ms,
            },
        )?;
        p.last_ms = p.last_ms.max(now_ms);
        Some(p)
    }

    fn failure_entry(&mut self, peer: u64, now_ms: u64) -> Option<&mut Failures> {
        entry_for(
            &mut self.failures,
            |f| f.peer == peer,
            |f| f.evict_key(now_ms),
            || Failures {
                peer,
                fails: Recent::new(),
                last_fail_ms: now_ms,
                locked_until_ms: None,
                level: 0,
                long_count: 0,
                long_since_ms: now_ms,
                verified: false,
            },
        )
    }
}

fn entry_for<T: Copy, K: Ord>(
    slots: &mut [Option<T>],
    mine: impl Fn(&T) -> bool,
    key: impl Fn(&T) -> K,
    fresh: impl FnOnce() -> T,
) -> Option<&mut T> {
    let at = match slots.iter().position(|e| e.as_ref().is_some_and(&mine)) {
        Some(i) => i,
        None => {
            let i = slots
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| e.as_ref().map(&key))
                .map(|(i, _)| i)?;
            *slots.get_mut(i)? = Some(fresh());
            i
        }
    };
    slots.get_mut(at)?.as_mut()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const F: u64 = CONFIRM_FAILS as u64;
    const N: u64 = RATE_INIT_PER_PEER as u64;
    const T0: u64 = 1_000_000;
    const P: u64 = 0x0110_0001_0000_0001;

    #[test]
    fn per_peer_inits_per_10s() {
        let mut r = RateLimiter::new();
        for t in [T0, T0].into_iter().chain((1..N - 1).map(|i| T0 + i)) {
            assert_eq!(r.on_init(P, false, t), RateVerdict::Allow);
        }
        assert_eq!(r.on_init(P, false, T0 + N), RateVerdict::PeerLimited);
        assert_eq!(
            r.on_init(P, false, T0 + RATE_INIT_PERIOD_MS - 1),
            RateVerdict::PeerLimited
        );
        assert_eq!(r.on_init(P + 1, false, T0 + N), RateVerdict::Allow);
        assert_eq!(
            r.on_init(P, false, T0 + RATE_INIT_PERIOD_MS),
            RateVerdict::Allow
        );
        assert_eq!(
            r.on_init(P, false, T0 + RATE_INIT_PERIOD_MS),
            RateVerdict::Allow
        );
        assert_eq!(
            r.on_init(P, false, T0 + RATE_INIT_PERIOD_MS),
            RateVerdict::PeerLimited
        );
    }

    #[test]
    fn recent_failures_end_after_a_quiet_period_or_a_session() {
        let mut r = RateLimiter::new();
        assert_eq!(r.recent_failures(P, T0), 0);
        r.on_unproven(P, T0);
        r.on_unproven(P, T0 + 20_000);
        assert_eq!(r.recent_failures(P + 1, T0 + 20_000), 0);
        let end = T0 + 20_000 + CONFIRM_FAIL_LONG_PERIOD_MS;
        assert_eq!(r.recent_failures(P, end - 1), 2);
        assert_eq!(r.recent_failures(P, end), 0);
        r.on_unproven(P, end);
        assert_eq!(r.recent_failures(P, end), 1);
        r.on_established(P);
        assert_eq!(r.recent_failures(P, end), 0);
    }

    #[test]
    fn global_64_per_second() {
        let mut r = RateLimiter::new();
        for i in 0..64 {
            assert_eq!(r.on_init(P + i, false, T0 + i), RateVerdict::Allow);
        }
        assert_eq!(
            r.on_init(P + 100, false, T0 + 999),
            RateVerdict::GlobalLimited
        );
        assert_eq!(r.on_init(P + 100, false, T0 + 1000), RateVerdict::Allow);
        assert_eq!(
            r.on_init(P + 101, false, T0 + 1000),
            RateVerdict::GlobalLimited
        );
        assert_eq!(r.on_init(P + 101, false, T0 + 1001), RateVerdict::Allow);
    }

    #[test]
    fn refused_inits_do_not_spend_global() {
        let mut r = RateLimiter::new();
        for _ in 0..1000 {
            let _ = r.on_init(P, false, T0);
        }
        for i in 1..=(u64::from(RATE_INIT_GLOBAL_PER_S) - N) {
            assert_eq!(r.on_init(P + i, false, T0), RateVerdict::Allow);
        }
        let mut r = RateLimiter::new();
        for i in 0..64 {
            assert_eq!(r.on_init(P + 1 + i, false, T0), RateVerdict::Allow);
        }
        for _ in 0..10 {
            assert_eq!(r.on_init(P, false, T0 + 1), RateVerdict::GlobalLimited);
        }
        assert_eq!(r.on_init(P, false, T0 + 1000), RateVerdict::Allow);
    }

    #[test]
    fn confirm_fails_lock_out_for_lockout_ms() {
        let mut r = RateLimiter::new();
        for i in 0..F - 1 {
            r.on_confirm_failed(P, T0 + 10 * i);
        }
        assert_eq!(r.on_init(P, false, T0 + 10 * F), RateVerdict::Allow);
        let locked_at = T0 + 10 * F + 10;
        r.on_confirm_failed(P, locked_at);
        assert_eq!(r.on_init(P, false, locked_at), RateVerdict::LockedOut);
        assert_eq!(
            r.on_init(P, false, locked_at + LOCKOUT_MS),
            RateVerdict::LockedOut
        );
        assert_eq!(
            r.on_init(P, false, locked_at + LOCKOUT_MS + 1),
            RateVerdict::Allow
        );
        assert_eq!(r.on_init(P + 1, false, locked_at), RateVerdict::Allow);
        let mut r = RateLimiter::new();
        let mid = T0 + CONFIRM_FAIL_PERIOD_MS / 2;
        let end = T0 + CONFIRM_FAIL_PERIOD_MS;
        r.on_confirm_failed(P, T0);
        for _ in 0..F - 2 {
            r.on_confirm_failed(P, mid);
        }
        r.on_confirm_failed(P, end);
        assert_eq!(r.on_init(P, false, end), RateVerdict::Allow);
        r.on_confirm_failed(P, end + 1);
        assert_eq!(r.on_init(P, false, end + 1), RateVerdict::LockedOut);
    }

    #[test]
    fn a_paced_guesser_is_locked_out_and_escalates() {
        let mut r = RateLimiter::new();
        let mut t = T0;
        let mut lockouts = Vec::new();
        let mut first = None;
        while lockouts.len() < 4 && t < T0 + 3_600_000 {
            if r.on_init(P, true, t) == RateVerdict::LockedOut {
                let start = t;
                while r.on_init(P, true, t) == RateVerdict::LockedOut {
                    t += 100;
                }
                lockouts.push(t - start);
                first.get_or_insert(start);
                continue;
            }
            r.on_confirm_failed(P, t);
            t += 6100;
        }
        let first = first.unwrap();
        assert!(first - T0 <= CONFIRM_FAIL_LONG_PERIOD_MS, "{}", first - T0);
        assert!(lockouts.windows(2).all(|w| w[1] > w[0]), "{lockouts:?}");
        assert!(lockouts[0] <= LOCKOUT_MS && lockouts[0] > LOCKOUT_MS - 6200);
    }

    #[test]
    fn unverified_guesses_never_escalate() {
        let mut r = RateLimiter::new();
        let mut t = T0;
        for _ in 0..6 {
            for _ in 0..F {
                r.on_unproven(P, t);
            }
            assert_eq!(r.on_init(P, true, t + LOCKOUT_MS), RateVerdict::LockedOut);
            assert_eq!(r.on_init(P, true, t + LOCKOUT_MS + 1), RateVerdict::Allow);
            t += LOCKOUT_MS + 1;
        }
        for _ in 0..F {
            r.on_unproven(P, t);
        }
        r.note_verified(P);
        t += LOCKOUT_MS + 1;
        for _ in 0..F {
            r.on_unproven(P, t);
        }
        assert_eq!(
            r.on_init(P, true, t + LOCKOUT_MS + 1),
            RateVerdict::LockedOut
        );
    }

    #[test]
    fn churn_does_not_evict_a_recently_escalated_entry() {
        let mut r = RateLimiter::new();
        let d1 = lockout_after_burst(&mut r, T0);
        let d2 = lockout_after_burst(&mut r, T0 + d1 + 1);
        assert_eq!(d2, 2 * LOCKOUT_MS);
        let ended = T0 + d1 + 1 + d2;
        for i in 0..(2 * RATE_LOCKOUTS as u64) {
            r.on_confirm_failed(P + 1000 + i, ended + 1 + i);
        }
        let t = ended + 2 * RATE_LOCKOUTS as u64 + 10;
        assert_eq!(lockout_after_burst(&mut r, t), 4 * LOCKOUT_MS);
    }

    fn lockout_after_burst(r: &mut RateLimiter, t: u64) -> u64 {
        for _ in 0..F {
            r.on_confirm_failed(P, t);
        }
        let mut lo = t;
        let mut hi = t + LOCKOUT_MAX_MS + 1;
        assert_eq!(r.on_init(P, true, hi), RateVerdict::Allow);
        while lo + 1 < hi {
            let mid = lo + (hi - lo) / 2;
            let mut probe = RateLimiter {
                peers: [None; RATE_PEERS],
                global: Recent::new(),
                failures: r.failures,
            };
            if probe.on_init(P, true, mid) == RateVerdict::LockedOut {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo - t
    }

    #[test]
    fn unconfirmed_expiry_counts_as_attempt() {
        let mut r = RateLimiter::new();
        for i in 0..F - 1 {
            r.on_unproven(P, T0 + 10 * i);
        }
        assert_eq!(r.on_init(P, false, T0 + 10 * F), RateVerdict::Allow);
        r.on_unproven(P, T0 + 10 * F);
        assert_eq!(r.on_init(P, false, T0 + 10 * F), RateVerdict::LockedOut);
        assert_eq!(
            r.on_init(P, false, T0 + 10 * F + LOCKOUT_MS + 1),
            RateVerdict::Allow
        );
        let mut r = RateLimiter::new();
        let mut t = T0;
        for _ in 0..F {
            r.on_unproven(P, t);
        }
        while r.on_init(P, true, t) == RateVerdict::LockedOut {
            t += 1000;
        }
        for _ in 0..F - 1 {
            r.on_unproven(P, t);
        }
        r.on_confirm_failed(P, t);
        let mut end = t;
        while r.on_init(P, true, end) == RateVerdict::LockedOut {
            end += 1000;
        }
        assert!(end - t > LOCKOUT_MS + 1000, "{}", end - t);
        let mut r = RateLimiter::new();
        for i in 0..3 {
            r.on_unproven(P, T0 + 6000 * i);
        }
        assert_eq!(r.on_init(P, false, T0 + 18_000), RateVerdict::Allow);
    }

    #[test]
    fn lockouts_hold_at_the_end_of_the_clock() {
        let mut r = RateLimiter::new();
        let second = u64::MAX - 1 - 2 * LOCKOUT_MS;
        for t in [second - LOCKOUT_MS - 1, second] {
            for _ in 0..F {
                r.on_confirm_failed(P, t);
            }
        }
        r.on_confirm_failed(P + 1, u64::MAX);
        for _ in 0..F {
            r.on_confirm_failed(P, u64::MAX);
        }
        assert_eq!(r.on_init(P, true, u64::MAX), RateVerdict::LockedOut);
        r.on_confirm_failed(P, 0);
        assert_eq!(r.on_init(P, true, 0), RateVerdict::LockedOut);
    }

    #[test]
    fn repeat_lockouts_double_up_to_the_cap() {
        let mut r = RateLimiter::new();
        let mut t = T0;
        let mut seen = Vec::new();
        for _ in 0..8 {
            let d = lockout_after_burst(&mut r, t);
            seen.push(d);
            t += d + 1;
        }
        assert_eq!(
            seen,
            [
                30_000, 60_000, 120_000, 240_000, 480_000, 900_000, 900_000, 900_000
            ]
        );
        assert_eq!(lockout_for(0), LOCKOUT_MS);
        assert_eq!(lockout_for(u32::MAX), LOCKOUT_MAX_MS);
    }

    #[test]
    fn escalation_resets_after_quiet_and_on_success() {
        let mut r = RateLimiter::new();
        let d1 = lockout_after_burst(&mut r, T0);
        let d2 = lockout_after_burst(&mut r, T0 + d1 + 1);
        assert_eq!((d1, d2), (30_000, 60_000));
        let ended = T0 + d1 + 1 + d2;
        let mut edge = RateLimiter {
            peers: [None; RATE_PEERS],
            global: Recent::new(),
            failures: r.failures,
        };
        assert_eq!(
            lockout_after_burst(&mut edge, ended + LOCKOUT_ESCALATE_WINDOW_MS),
            120_000
        );
        assert_eq!(
            lockout_after_burst(&mut r, ended + LOCKOUT_ESCALATE_WINDOW_MS + 1),
            30_000
        );
        let t = ended + 3 * LOCKOUT_ESCALATE_WINDOW_MS;
        let d = lockout_after_burst(&mut r, t);
        let d2 = lockout_after_burst(&mut r, t + d + 1);
        assert_eq!(d2, 60_000);
        r.on_established(P);
        assert_eq!(lockout_after_burst(&mut r, t + d + d2 + 2), 30_000);
    }

    #[test]
    fn established_clears_failures() {
        let mut r = RateLimiter::new();
        r.on_confirm_failed(P, T0);
        r.on_confirm_failed(P, T0 + 1);
        r.on_established(P);
        r.on_confirm_failed(P, T0 + 2);
        assert_eq!(r.on_init(P, false, T0 + 3), RateVerdict::Allow);
        for t in 4..4 + F {
            r.on_confirm_failed(P, T0 + t);
        }
        assert_eq!(r.on_init(P, false, T0 + 4 + F), RateVerdict::LockedOut);
        r.on_established(P);
        assert_eq!(r.on_init(P, false, T0 + 5 + F), RateVerdict::Allow);
        r.on_established(P + 1);
    }

    #[test]
    fn sybil_churn_keeps_lockout() {
        let mut r = RateLimiter::new();
        for t in 0..F {
            r.on_confirm_failed(P, T0 + t);
        }
        let last = T0 + F + 1499 * 16;
        assert!(last < T0 + F - 1 + LOCKOUT_MS);
        for i in 0..1500u64 {
            assert_eq!(
                r.on_init(P + 1 + i, false, T0 + F + i * 16),
                RateVerdict::Allow
            );
        }
        assert_eq!(r.on_init(P, false, last), RateVerdict::LockedOut);
        let mut r = RateLimiter::new();
        for _ in 0..F - 1 {
            r.on_confirm_failed(P, T0);
        }
        for i in 0..(4 * RATE_PEERS as u64) {
            assert_eq!(
                r.on_init(P + 1 + i, false, T0 + 1 + i * 16),
                RateVerdict::Allow
            );
        }
        r.on_confirm_failed(P, T0 + 10);
        assert_eq!(r.on_init(P, false, T0 + 11), RateVerdict::LockedOut);
    }

    #[test]
    fn failure_counts_survive_identity_churn() {
        let mut r = RateLimiter::new();
        let n = RATE_PEERS as u64 + 1;
        let mut t = T0;
        for _ in 0..F - 1 {
            for i in 0..n {
                r.on_confirm_failed(P + i, t);
                t += 50;
            }
        }
        for i in 0..n {
            assert_eq!(r.on_init(P + i, false, t), RateVerdict::Allow);
            r.on_confirm_failed(P + i, t);
            assert_eq!(r.on_init(P + i, false, t), RateVerdict::LockedOut);
            t += 16;
        }
        assert!(t < T0 + CONFIRM_FAIL_PERIOD_MS);
    }

    #[test]
    fn churning_identities_neither_lifts_lockouts_nor_blocks_new_peers() {
        let mut r = RateLimiter::new();
        for i in 0..RATE_PEERS as u64 {
            for _ in 0..F {
                r.on_confirm_failed(P + i, T0 + i);
            }
        }
        let mut t = T0 + 100;
        for n in 0..1500 {
            t = T0 + 100 + n * 16;
            assert_eq!(r.on_init(P + 10_000 + n, false, t), RateVerdict::Allow);
        }
        let check = t + 1;
        assert!(check < T0 + LOCKOUT_MS);
        assert!(
            (0..RATE_PEERS as u64)
                .all(|i| r.on_init(P + i, false, check) == RateVerdict::LockedOut)
        );
    }

    #[test]
    fn global_failure_cap_trips_at_the_live_identity_count() {
        let mut r = RateLimiter::new();
        let cap = u64::from(CONFIRM_FAILS_GLOBAL);
        let mut t = T0;
        for i in 0..cap {
            assert_eq!(r.on_init(P + 10_000 + i, false, t), RateVerdict::Allow);
            r.on_confirm_failed(P + i, t);
            r.on_confirm_failed(P + i, t + 50);
            t += 100;
        }
        let last = t - 50;
        assert!(last < T0 + CONFIRM_FAIL_PERIOD_MS);
        assert_eq!(
            r.on_init(P + 9001, false, last),
            RateVerdict::FailuresCapped
        );
        assert_eq!(r.on_init(P + 9001, true, last), RateVerdict::Allow);
        assert_eq!(r.on_init(P, false, last), RateVerdict::FailuresCapped);
        assert_eq!(
            r.on_init(P + 9002, false, T0 + 50 + CONFIRM_FAIL_PERIOD_MS - 1),
            RateVerdict::FailuresCapped
        );
        assert_eq!(
            r.on_init(P + 9002, false, T0 + 50 + CONFIRM_FAIL_PERIOD_MS),
            RateVerdict::Allow
        );
    }

    #[test]
    fn a_few_identities_failing_continuously_never_trip_the_cap() {
        let mut r = RateLimiter::new();
        let mut t = T0;
        for n in 0..6000u64 {
            for i in 0..3 {
                r.on_confirm_failed(P + i, t);
            }
            if n % 100 == 0 {
                assert_eq!(r.on_init(P + 9000 + n, false, t), RateVerdict::Allow);
            }
            t += 100;
        }
        assert_eq!(r.on_init(P, false, t), RateVerdict::LockedOut);
    }

    #[test]
    fn steady_guessers_hold_the_cap() {
        let mut r = RateLimiter::new();
        let cap = u64::from(CONFIRM_FAILS_GLOBAL);
        let mut t = T0;
        for round in 0..30u64 {
            for i in 0..cap {
                r.on_confirm_failed(P + i, t + i);
            }
            let check = t + cap;
            assert_eq!(
                r.on_init(P + 9000 + round, false, check),
                RateVerdict::FailuresCapped
            );
            assert_eq!(r.on_init(P + 9000 + round, true, check), RateVerdict::Allow);
            t += 20_000;
        }
        assert!(t - T0 >= 10 * 60_000);
        let quiet = t - 20_000 + cap + CONFIRM_FAIL_PERIOD_MS.max(LOCKOUT_MS) + 1;
        assert_eq!(r.on_init(P + 9999, false, quiet), RateVerdict::Allow);
    }

    #[test]
    fn a_full_lockout_list_gives_up_the_one_ending_soonest() {
        let mut r = RateLimiter::new();
        for i in 0..=RATE_LOCKOUTS as u64 {
            for _ in 0..F {
                r.on_confirm_failed(P + i, T0 + i);
            }
        }
        let t = T0 + RATE_LOCKOUTS as u64 + 1;
        assert_eq!(r.on_init(P, true, t), RateVerdict::Allow);
        assert!(
            (1..=RATE_LOCKOUTS as u64).all(|i| r.on_init(P + i, true, t) == RateVerdict::LockedOut)
        );
    }

    #[derive(Clone, Copy, Debug)]
    enum Op {
        Init,
        Fail,
        Establish,
    }

    #[derive(Default)]
    struct FailureModel {
        recent: Vec<u64>,
        window: Vec<u64>,
        locked_until: Option<u64>,
        level: u32,
    }

    impl FailureModel {
        fn locked(&self, now: u64) -> bool {
            self.locked_until.is_some_and(|u| now <= u)
        }

        fn fail(&mut self, now: u64) {
            self.recent.retain(|t| now - t < CONFIRM_FAIL_PERIOD_MS);
            self.recent.push(now);
            if self
                .window
                .first()
                .is_some_and(|t| now - t >= CONFIRM_FAIL_LONG_PERIOD_MS)
            {
                self.window.clear();
            }
            self.window.push(now);
            let over =
                self.recent.len() >= FAILS || self.window.len() > CONFIRM_FAILS_LONG as usize;
            if over && !self.locked(now) {
                self.recent.clear();
                let again = self
                    .locked_until
                    .is_some_and(|u| now <= u + LOCKOUT_ESCALATE_WINDOW_MS);
                self.level = if again { self.level + 1 } else { 0 };
                let ms = LOCKOUT_MS * 2u64.pow(self.level.min(10));
                self.locked_until = Some(now + ms.min(LOCKOUT_MAX_MS));
            }
        }
    }

    /// Runs `ops` (peer, what, step) on a limiter and the model, which must agree after each.
    fn locked_after_each(ops: impl IntoIterator<Item = (u64, Op, u64)>) -> Vec<bool> {
        let mut r = RateLimiter::new();
        let mut model: std::collections::HashMap<u64, FailureModel> = Default::default();
        let mut now = T0;
        ops.into_iter()
            .map(|(p, op, dt)| {
                now += dt;
                match op {
                    Op::Init => {}
                    Op::Fail => {
                        r.on_confirm_failed(p, now);
                        model.entry(p).or_default().fail(now);
                    }
                    Op::Establish => {
                        r.on_established(p);
                        model.remove(&p);
                    }
                }
                let locked = r.on_init(p, true, now) == RateVerdict::LockedOut;
                assert_eq!(locked, model.get(&p).is_some_and(|m| m.locked(now)));
                locked
            })
            .collect()
    }

    #[test]
    fn the_failure_model_sees_a_lockout_and_its_end() {
        let mut ops = vec![(P, Op::Fail, 1000); FAILS];
        ops.extend([(P, Op::Init, 1000), (P, Op::Establish, 0)]);
        let mut want = vec![false; FAILS - 1];
        want.extend([true, true, false]);
        assert_eq!(locked_after_each(ops), want);
    }

    /// Runs inits (peer, known, step) on a limiter, which must refuse a peer exactly when it has
    /// spent its budget.
    fn limited_at_each(ops: impl IntoIterator<Item = (u64, bool, u64)>) -> Vec<bool> {
        let mut r = RateLimiter::new();
        let mut allowed: std::collections::HashMap<u64, Vec<u64>> = Default::default();
        let mut now = T0;
        ops.into_iter()
            .map(|(p, known, dt)| {
                now += dt;
                let times = allowed.entry(p).or_default();
                times.retain(|t| now - t < RATE_INIT_PERIOD_MS);
                let limited = times.len() >= PER_PEER;
                let (want, spend) = if limited {
                    (RateVerdict::PeerLimited, None)
                } else {
                    (RateVerdict::Allow, Some(now))
                };
                assert_eq!(r.on_init(p, known, now), want);
                times.extend(spend);
                limited
            })
            .collect()
    }

    #[test]
    fn the_budget_model_sees_a_refusal_and_its_end() {
        let mut ops = vec![(P, false, 0); PER_PEER + 1];
        ops.push((P, false, RATE_INIT_PERIOD_MS));
        let mut want = vec![false; PER_PEER];
        want.extend([true, false]);
        assert_eq!(limited_at_each(ops), want);
    }

    #[test]
    fn a_full_table_keeps_the_budget_of_a_peer_still_asking() {
        let others = (1..=2 * RATE_PEERS as u64).map(|i| (P + i, false, 100));
        let ops = others.flat_map(|o| [o, (P, false, 100)]);
        let limited = limited_at_each(ops);
        assert!(limited.iter().skip(1).step_by(2).any(|l| *l));
    }

    proptest! {
        #[test]
        fn proptest_rate_never_panics(
            ops in proptest::collection::vec(
                (0u64..200, 0u8..3, 0u64..5000, any::<bool>()),
                0..500,
            ),
        ) {
            let mut r = RateLimiter::new();
            let mut now = 0u64;
            for (p, what, dt, known) in ops {
                now += dt;
                match what {
                    0 => { let _ = r.on_init(p, known, now); }
                    1 => r.on_confirm_failed(p, now),
                    _ => r.on_established(p),
                }
            }
            let _ = r.on_init(0, false, u64::MAX);
            r.on_confirm_failed(0, u64::MAX);
            let _ = r.on_init(0, false, 0);
        }

        #[test]
        fn proptest_lockouts_follow_the_failure_model(
            ops in proptest::collection::vec(
                (
                    0u64..3,
                    prop_oneof![2 => Just(Op::Init), 6 => Just(Op::Fail), 1 => Just(Op::Establish)],
                    0u64..2000,
                ),
                0..600,
            ),
        ) {
            locked_after_each(ops);
        }

        #[test]
        fn proptest_per_peer_admissions_follow_the_budget(
            ops in proptest::collection::vec(
                (prop_oneof![3 => 0u64..3, 1 => 3u64..1000], any::<bool>(), 0u64..800),
                0..800,
            ),
        ) {
            limited_at_each(ops);
        }
    }
}
