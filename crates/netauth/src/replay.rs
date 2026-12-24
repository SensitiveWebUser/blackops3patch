// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::limits::{COUNTER_MAX, WINDOW};

const WORDS: usize = 16;
const _: () = assert!(WORDS * 64 == WINDOW as usize);

pub struct Window {
    high: u32,
    bits: [u64; WORDS],
}

impl Default for Window {
    fn default() -> Self {
        Self::new()
    }
}

impl Window {
    pub const fn new() -> Self {
        Self {
            high: 0,
            bits: [0; WORDS],
        }
    }

    pub fn check(&self, c: u32) -> bool {
        if c == 0 || c > COUNTER_MAX {
            return false;
        }
        match self.high.checked_sub(c) {
            None => true,
            Some(d) => d < WINDOW && !self.seen(d),
        }
    }

    /// Accepts and records `c`; repeats the check, so a caller that skipped `check` is still safe.
    pub fn commit(&mut self, c: u32) -> bool {
        if !self.check(c) {
            return false;
        }
        match c.checked_sub(self.high) {
            Some(up) if up > 0 => {
                self.slide(up);
                self.high = c;
                self.mark(0);
            }
            _ => {
                if let Some(d) = self.high.checked_sub(c) {
                    self.mark(d);
                }
            }
        }
        true
    }

    #[cfg(test)]
    pub fn high(&self) -> u32 {
        self.high
    }

    fn seen(&self, d: u32) -> bool {
        self.bits
            .get(word(d))
            .is_some_and(|w| (w >> (d & 63)) & 1 != 0)
    }

    fn mark(&mut self, d: u32) {
        if let Some(w) = self.bits.get_mut(word(d)) {
            *w |= 1 << (d & 63);
        }
    }

    fn slide(&mut self, up: u32) {
        if up >= WINDOW {
            self.bits = [0; WORDS];
            return;
        }
        let ws = word(up);
        let bs = up & 63;
        for i in (0..WORDS).rev() {
            let src = |back: usize| {
                i.checked_sub(back)
                    .and_then(|j| self.bits.get(j))
                    .copied()
                    .unwrap_or(0)
            };
            let same = src(ws).checked_shl(bs).unwrap_or(0);
            let carry = ws
                .checked_add(1)
                .map_or(0, src)
                .checked_shr(64u32.saturating_sub(bs))
                .unwrap_or(0);
            if let Some(w) = self.bits.get_mut(i) {
                *w = same | carry;
            }
        }
    }
}

fn word(d: u32) -> usize {
    (d >> 6) as usize
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use proptest::prelude::*;

    fn after_2000() -> Window {
        let mut w = Window::new();
        for c in (1..=2000).filter(|c| *c != 976 && *c != 977) {
            assert!(w.commit(c), "c = {c}");
        }
        assert_eq!(w.high(), 2000);
        w
    }

    fn dense(n: u32) -> Window {
        let mut w = Window::new();
        for c in 1..=n {
            assert!(w.commit(c));
        }
        w
    }

    #[test]
    fn new_window_accepts_1_rejects_0() {
        let mut w = Window::new();
        assert!(!w.check(0));
        assert!(!w.commit(0));
        assert_eq!(w.high(), 0);
        assert!(w.check(1));
        assert!(w.commit(1));
        assert_eq!(w.high(), 1);
    }

    #[test]
    fn duplicate_rejected() {
        let mut w = Window::new();
        assert!(w.commit(5));
        assert!(!w.check(5));
        assert!(!w.commit(5));
        assert!(w.commit(3));
        assert!(!w.commit(3));
        assert!(w.commit(4));
        assert_eq!(w.high(), 5);
    }

    #[test]
    fn c_977_accepted_high_minus_c_1023() {
        let mut w = after_2000();
        assert!(w.check(977));
        assert!(w.commit(977));
        assert!(!w.commit(977));
        assert_eq!(w.high(), 2000);
    }

    #[test]
    fn c_976_rejected_high_minus_c_1024() {
        let mut w = after_2000();
        assert!(!w.check(976));
        assert!(!w.commit(976));
        assert!(!w.check(1));
    }

    #[test]
    fn c_2001_accepted() {
        let mut w = after_2000();
        assert!(w.commit(2001));
        assert_eq!(w.high(), 2001);
        assert!(!w.check(977));
        assert!(!w.check(2000));
    }

    #[test]
    fn shift_1023_keeps_oldest_bit() {
        let mut w = dense(1024);
        assert!(w.commit(2047));
        assert!(!w.check(1024));
        assert!(!w.check(1023));
        for c in 1025..=2046 {
            assert!(w.check(c), "c = {c}");
        }
    }

    #[test]
    fn shift_1024_clears() {
        let mut w = dense(1024);
        assert!(w.commit(2048));
        for c in 1025..=2047 {
            assert!(w.check(c), "c = {c}");
        }
        assert!(!w.check(1024));
    }

    #[test]
    fn shift_1025_clears() {
        let mut w = dense(1024);
        assert!(w.commit(2049));
        for c in 1026..=2048 {
            assert!(w.check(c), "c = {c}");
        }
        assert!(!w.check(1025));
    }

    #[test]
    fn shift_counter_max_minus_1() {
        let mut w = dense(64);
        assert!(w.commit(COUNTER_MAX - 1));
        assert_eq!(w.high(), COUNTER_MAX - 1);
        assert!(!w.check(1));
        assert!(!w.check(COUNTER_MAX - 1));
        assert!(w.check(COUNTER_MAX - 2));
        assert!(w.check(COUNTER_MAX - WINDOW));
        assert!(!w.check(COUNTER_MAX - WINDOW - 1));
        assert!(w.check(COUNTER_MAX));
    }

    #[test]
    fn counter_max_accepted_once() {
        let mut w = Window::new();
        assert!(w.commit(COUNTER_MAX));
        assert!(!w.commit(COUNTER_MAX));
        assert_eq!(w.high(), COUNTER_MAX);
        let mut w = Window::new();
        for c in [COUNTER_MAX + 1, u32::MAX] {
            assert!(!w.check(c));
            assert!(!w.commit(c));
        }
        assert_eq!(w.high(), 0);
    }

    #[test]
    fn commit_rechecks() {
        let mut w = after_2000();
        let before = (w.high(), w.bits);
        for c in [0, 1, 976, 1999, 2000, COUNTER_MAX + 1] {
            assert!(!w.commit(c), "c = {c}");
        }
        assert_eq!((w.high(), w.bits), before);
    }

    proptest! {
        #[test]
        fn proptest_window_never_panics(cs in proptest::collection::vec(any::<u32>(), 0..64)) {
            let mut w = Window::new();
            for c in cs {
                let _ = w.check(c);
                let _ = w.commit(c);
            }
        }

        #[test]
        fn proptest_window_matches_set_model(
            start in 0u32..=COUNTER_MAX,
            steps in proptest::collection::vec(-1100i64..=1100, 1..200),
        ) {
            let mut w = Window::new();
            let mut seen = BTreeSet::new();
            let mut high = 0u32;
            let mut c = i64::from(start);
            for s in steps {
                c += s;
                let Ok(c) = u32::try_from(c.clamp(0, i64::from(u32::MAX))) else { continue };
                let want = c != 0
                    && c <= COUNTER_MAX
                    && !seen.contains(&c)
                    && (c > high || high - c < WINDOW);
                prop_assert_eq!(w.check(c), want, "c = {}", c);
                prop_assert_eq!(w.commit(c), want, "c = {}", c);
                if want {
                    seen.insert(c);
                    high = high.max(c);
                }
                prop_assert_eq!(w.high(), high);
            }
        }
    }
}
