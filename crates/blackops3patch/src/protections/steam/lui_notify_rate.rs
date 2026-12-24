// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::lui_model_spam::{LUI_NOTIFY_MAX_COUNT, arg_count_ok};
use crate::protections::sites::LuiNotifyInput;
use crate::protections::{Evidence, Protection, Switch, registry};

pub const LUI_NOTIFY_BURST: u64 = 32_768;

pub const LUI_NOTIFY_PER_SEC: u64 = 32_768;

const MILLI: u64 = 1000;

pub const fn lui_notify_cost(count: i32) -> u64 {
    let n = if count < 0 || count > LUI_NOTIFY_MAX_COUNT {
        LUI_NOTIFY_MAX_COUNT
    } else {
        count
    };
    (n as u64).saturating_add(1)
}

/// A bad shape is skipped only while the shape check enforces (it drops it first); otherwise it
/// is charged like any command.
pub fn admit(
    bucket: &mut TokenBucket,
    now_ms: u64,
    argc: i32,
    count: i32,
    len: usize,
    shape_enforced: bool,
) -> bool {
    if shape_enforced && !arg_count_ok(argc, count, len) {
        return true;
    }
    bucket.take(now_ms, lui_notify_cost(count))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenBucket {
    milli: u64,
    last_ms: Option<u64>,
}

impl TokenBucket {
    pub const fn new() -> Self {
        Self {
            milli: LUI_NOTIFY_BURST * MILLI,
            last_ms: None,
        }
    }

    /// A refused take spends nothing; a clock that goes backwards refills nothing.
    pub fn take(&mut self, now_ms: u64, cost: u64) -> bool {
        let elapsed = self.last_ms.map_or(0, |last| now_ms.saturating_sub(last));
        if self.last_ms.is_none_or(|last| now_ms > last) {
            self.last_ms = Some(now_ms);
        }
        self.milli = self
            .milli
            .saturating_add(elapsed.saturating_mul(LUI_NOTIFY_PER_SEC))
            .min(LUI_NOTIFY_BURST * MILLI);
        match self.milli.checked_sub(cost.saturating_mul(MILLI)) {
            Some(left) => {
                self.milli = left;
                true
            }
            None => false,
        }
    }
}

impl Default for TokenBucket {
    fn default() -> Self {
        Self::new()
    }
}

input_class! {
    pub enum LuiNotifyRateClass {
        Rate => "lui-notify-rate",
    }
}

pub struct LuiNotifyRate;

impl Protection for LuiNotifyRate {
    const ID: &'static str = "STEAM-034";
    type Input<'a> = LuiNotifyInput;
    type Class = LuiNotifyRateClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_034
    }

    // STEAM-034: Floods of host menu events.
    fn inspect(i: &LuiNotifyInput) -> Option<Evidence<LuiNotifyRateClass>> {
        let class = rate_class(i)?;
        Some(Evidence { class, value: None })
    }
}

fn rate_class(i: &LuiNotifyInput) -> Option<LuiNotifyRateClass> {
    (!i.within_rate).then_some(LuiNotifyRateClass::Rate)
}

#[cfg(test)]
mod tests {
    use super::super::lui_model_spam::tests::{input, received, sender_wire};
    use super::super::lui_model_spam::{LUI_NOTIFY_FIXED_TOKENS, LUI_NOTIFY_WIRE_MAX, shape_class};
    use super::*;
    use crate::protections::InputClass;
    use proptest::prelude::*;

    fn class(i: LuiNotifyInput) -> Option<LuiNotifyRateClass> {
        LuiNotifyRate::inspect(&i).map(|e| e.class)
    }

    #[test]
    fn steam_034_flags_only_what_the_bucket_refused() {
        assert_eq!(
            class(received("D 5 2 1 2", 2, false)),
            Some(LuiNotifyRateClass::Rate)
        );
        assert_eq!(class(received("D 5 2 1 2", 2, true)), None);
    }

    #[test]
    fn steam_034_is_judged_apart_from_the_shape() {
        let bad_shape = received("D 5 2 1 2 3 4", 2, true);
        assert!(shape_class(&bad_shape).is_some());
        assert_eq!(rate_class(&bad_shape), None);
        let over_rate = received("D 5 2 1 2", 2, false);
        assert_eq!(shape_class(&over_rate), None);
        assert_eq!(rate_class(&over_rate), Some(LuiNotifyRateClass::Rate));
    }

    #[test]
    fn cost_is_count_plus_one() {
        assert_eq!(lui_notify_cost(0), 1);
        assert_eq!(lui_notify_cost(1), 2);
        assert_eq!(lui_notify_cost(124), 125);
        assert_eq!(
            lui_notify_cost(LUI_NOTIFY_MAX_COUNT),
            LUI_NOTIFY_MAX_COUNT as u64 + 1
        );
        assert_eq!(lui_notify_cost(-1), LUI_NOTIFY_MAX_COUNT as u64 + 1);
        assert_eq!(lui_notify_cost(i32::MAX), LUI_NOTIFY_MAX_COUNT as u64 + 1);
    }

    fn admit_sent(b: &mut TokenBucket, now: u64, event: i32, args: &[i32]) -> bool {
        let count = args.len() as i32;
        let i = received(&sender_wire(event, count, args), count, true);
        admit(b, now, i.argc, i.count, i.len, true)
    }

    #[test]
    fn token_bucket_spends_the_weighted_cost() {
        let mut b = TokenBucket::new();
        assert!(b.take(1_000, LUI_NOTIFY_BURST - 10));
        assert!(!b.take(1_000, 11), "a refused take spends nothing");
        assert!(b.take(1_000, 10));
        assert!(!b.take(1_000, 1));
        assert!(!b.take(1_001, 33));
        assert!(b.take(1_001, 32));
    }

    #[test]
    fn token_bucket_passes_a_window_of_the_largest_untruncated_commands() {
        let untruncated = |n: usize| {
            let i = received(&sender_wire(7, n as i32, &vec![1; n]), n as i32, true);
            i.argc == n as i32 + LUI_NOTIFY_FIXED_TOKENS
        };
        let largest = (0..300).rev().find(|&n| untruncated(n)).unwrap();
        assert_eq!(largest, 124);
        let args = vec![1; largest];
        let mut b = TokenBucket::new();
        for n in 0..128 {
            assert!(admit_sent(&mut b, 2_000, 7, &args), "command {n}");
        }
    }

    #[test]
    fn token_bucket_limits_a_max_count_attacker_to_about_16_a_second() {
        let mut b = TokenBucket::new();
        let cmd = |b: &mut TokenBucket, now| {
            admit(b, now, 100, LUI_NOTIFY_MAX_COUNT, LUI_NOTIFY_WIRE_MAX, true)
        };
        let mut burst = 0;
        while cmd(&mut b, 0) {
            burst += 1;
        }
        assert_eq!(burst, 16);
        let mut passed = 0u64;
        for now in 1..=10_000u64 {
            if cmd(&mut b, now) {
                passed += 1;
            }
        }
        let expected = 10 * LUI_NOTIFY_PER_SEC / (LUI_NOTIFY_MAX_COUNT as u64 + 1);
        assert!(passed.abs_diff(expected) <= 1, "{passed} vs {expected}");
    }

    #[test]
    fn malformed_commands_spend_nothing_while_the_shape_check_enforces() {
        let mut b = TokenBucket::new();
        let full = b;
        for _ in 0..100_000 {
            assert!(admit(&mut b, 3_000, 3, i32::MAX, 14, true));
            assert!(admit(&mut b, 3_000, 3, -1, 6, true));
            assert!(admit(
                &mut b,
                3_000,
                100,
                LUI_NOTIFY_MAX_COUNT + 1,
                LUI_NOTIFY_WIRE_MAX,
                true
            ));
        }
        assert_eq!(b, full, "never touched");
        let mut burst = 0;
        while admit(
            &mut b,
            3_000,
            100,
            LUI_NOTIFY_MAX_COUNT,
            LUI_NOTIFY_WIRE_MAX,
            true,
        ) {
            burst += 1;
        }
        assert_eq!(burst, 16, "the full burst is still there");
    }

    #[test]
    fn malformed_commands_pay_the_highest_cost_when_the_shape_check_lets_them_through() {
        let mut b = TokenBucket::new();
        let mut passed = 0;
        while admit(&mut b, 3_000, 3, i32::MAX, 14, false) {
            passed += 1;
        }
        assert_eq!(
            passed, 16,
            "limited exactly like the largest well-shaped command"
        );
        assert!(!admit(&mut b, 3_000, 3, -1, 6, false));
    }

    #[test]
    fn token_bucket_sustains_legitimate_traffic_indefinitely() {
        let mut b = TokenBucket::new();
        for frame in 0..1_200u64 {
            for _ in 0..6 {
                assert!(b.take(frame * 50, 126), "frame {frame}");
            }
        }
    }

    #[test]
    fn token_bucket_never_refills_past_the_burst() {
        let mut b = TokenBucket::new();
        assert!(b.take(5_000, LUI_NOTIFY_BURST));
        assert!(!b.take(5_000, 1));
        assert!(b.take(1_000_000, LUI_NOTIFY_BURST));
        assert!(!b.take(1_000_000, 1));
    }

    #[test]
    fn token_bucket_ignores_a_clock_that_goes_backwards() {
        let mut b = TokenBucket::new();
        assert!(b.take(10_000, LUI_NOTIFY_BURST));
        assert!(!b.take(9_000, 1));
        assert!(!b.take(10_000, 1));
        assert!(b.take(10_001, 32));
    }

    #[test]
    fn steam_034_class_names_are_fixed() {
        assert_eq!(LuiNotifyRateClass::Rate.name(), "lui-notify-rate");
    }

    #[test]
    fn steam_034_switch_matches_id() {
        assert_eq!(LuiNotifyRate::switch().id(), LuiNotifyRate::ID);
    }

    proptest! {
        #[test]
        fn steam_034_inspect_never_panics(
            argc in any::<i32>(),
            count in any::<i32>(),
            len in any::<usize>(),
            r in any::<bool>(),
        ) {
            let _ = LuiNotifyRate::inspect(&input(argc, count, len, r));
        }

        #[test]
        fn token_bucket_never_panics(
            steps in proptest::collection::vec((any::<u64>(), any::<u64>()), 0..64),
        ) {
            let mut b = TokenBucket::new();
            for (now, cost) in steps {
                let _ = b.take(now, cost);
            }
        }

        #[test]
        fn admit_never_spends_for_a_failed_shape(
            argc in any::<i32>(),
            count in any::<i32>(),
            len in any::<usize>(),
        ) {
            let mut b = TokenBucket::new();
            let _ = b.take(0, LUI_NOTIFY_BURST - 1);
            let before = b;
            let ok = admit(&mut b, 0, argc, count, len, true);
            if !arg_count_ok(argc, count, len) {
                prop_assert!(ok);
                prop_assert_eq!(b, before);
            }
        }

        #[test]
        fn admit_always_rates_when_the_shape_check_does_not_enforce(
            argc in any::<i32>(),
            count in any::<i32>(),
            len in any::<usize>(),
        ) {
            let mut b = TokenBucket::new();
            let _ = b.take(0, LUI_NOTIFY_BURST - 1);
            prop_assert!(!admit(&mut b, 0, argc, count, len, false));
        }
    }
}
