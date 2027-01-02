// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::sites::LuiNotifyInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::caps;

pub const LUI_NOTIFY_FIXED_TOKENS: i32 = game_data::layout::lui_notify::FIXED_TOKENS;

pub const LUI_NOTIFY_WIRE_MAX: usize = caps::LUI_NOTIFY_SENDER_BUF - 1;

pub const LUI_NOTIFY_TRUNCATED_MIN: usize = LUI_NOTIFY_WIRE_MAX - 1;

pub const LUI_NOTIFY_MAX_COUNT: i32 = caps::SCRIPT_VM_STACK_VALUES - 2;

pub const fn arg_count_ok(argc: i32, count: i32, len: usize) -> bool {
    if count < 0 || count > LUI_NOTIFY_MAX_COUNT || argc < LUI_NOTIFY_FIXED_TOKENS {
        return false;
    }
    if len > LUI_NOTIFY_WIRE_MAX {
        return false;
    }
    let full = count.saturating_add(LUI_NOTIFY_FIXED_TOKENS);
    argc == full || (argc < full && len >= LUI_NOTIFY_TRUNCATED_MIN)
}

input_class! {
    pub enum LuiModelSpamClass {
        ArgCount => "lui-notify-arg-count",
    }
}

pub struct LuiModelSpam;

impl Protection for LuiModelSpam {
    const ID: &'static str = "STEAM-019";
    type Input<'a> = LuiNotifyInput;
    type Class = LuiModelSpamClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_019
    }

    // STEAM-019: Host menu events with an impossible argument count.
    fn inspect(i: &LuiNotifyInput) -> Option<Evidence<LuiModelSpamClass>> {
        (!arg_count_ok(i.argc, i.count, i.len)).then_some(Evidence::of(LuiModelSpamClass::ArgCount))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use proptest::prelude::*;

    pub(crate) fn input(argc: i32, count: i32, len: usize, within_rate: bool) -> LuiNotifyInput {
        LuiNotifyInput {
            argc,
            count,
            len,
            within_rate,
        }
    }

    fn class(i: LuiNotifyInput) -> Option<LuiModelSpamClass> {
        LuiModelSpam::inspect(&i).map(|e| e.class)
    }

    pub(crate) fn sender_wire(event: i32, count: i32, args: &[i32]) -> String {
        let mut s = format!("D {event} {count}");
        for a in args {
            for piece in [" ".to_string(), a.to_string()] {
                let room = LUI_NOTIFY_WIRE_MAX.saturating_sub(s.len());
                s.push_str(&piece[..piece.len().min(room)]);
            }
        }
        s
    }

    pub(crate) fn received(cmd: &str, count: i32, within_rate: bool) -> LuiNotifyInput {
        let toks: Vec<&str> = cmd.split_whitespace().collect();
        let len = toks.iter().map(|t| t.len()).sum::<usize>() + toks.len().saturating_sub(1);
        input(toks.len() as i32, count, len, within_rate)
    }

    fn sent(event: i32, args: &[i32]) -> Option<LuiModelSpamClass> {
        let count = args.len() as i32;
        class(received(&sender_wire(event, count, args), count, true))
    }

    #[test]
    fn steam_019_passes_what_the_game_sends() {
        assert_eq!(sent(7, &[]), None);
        assert_eq!(sent(7, &[1]), None);
        assert_eq!(sent(9, &[42, 0]), None);
        assert_eq!(sent(255, &[-2_147_483_648, 4, 99, 0]), None);
        assert_eq!(sent(3, &[1; 125]), None);
    }

    #[test]
    fn steam_019_passes_a_truncated_legitimate_shape() {
        for args in [vec![123_456; 200], vec![7; 130], vec![-1_000_000_000; 40]] {
            let count = args.len() as i32;
            let i = received(&sender_wire(12, count, &args), count, true);
            assert!(i.argc < count + 3, "really truncated");
            assert!(i.len >= LUI_NOTIFY_WIRE_MAX - 1, "{}", i.len);
            assert_eq!(class(i), None, "{count}");
        }
        let cut = sender_wire(255, 300, &[123_456; 36]);
        assert_eq!((cut.len(), cut.ends_with(' ')), (LUI_NOTIFY_WIRE_MAX, true));
        let i = received(&cut, 300, true);
        assert_eq!(i.len, LUI_NOTIFY_WIRE_MAX - 1);
        assert_eq!(class(i), None);
    }

    #[test]
    fn steam_019_flags_a_shape_the_sender_cannot_build() {
        let flagged = |i| assert_eq!(class(i), Some(LuiModelSpamClass::ArgCount), "{i:?}");
        flagged(received("D 1 2147483647", i32::MAX, true));
        flagged(received("D 1 2147483647 5", i32::MAX, true));
        flagged(received("D 5 4 1", 4, true));
        flagged(received("D 5 1 1 2", 1, true));
        flagged(received("D 5 -1", -1, true));
        flagged(received("D 5", 0, true));
        flagged(input(0, 0, 0, true));
        flagged(input(3, 0, LUI_NOTIFY_WIRE_MAX + 1, true));
        flagged(input(
            100,
            LUI_NOTIFY_MAX_COUNT + 1,
            LUI_NOTIFY_WIRE_MAX,
            true,
        ));
        assert_eq!(
            class(input(100, LUI_NOTIFY_MAX_COUNT, LUI_NOTIFY_WIRE_MAX, true)),
            None
        );
    }

    #[test]
    fn steam_019_ignores_the_rate_verdict() {
        assert_eq!(class(received("D 5 2 1 2", 2, false)), None);
        for within_rate in [true, false] {
            assert_eq!(
                class(received("D 5 2 1 2 3 4", 2, within_rate)),
                Some(LuiModelSpamClass::ArgCount)
            );
        }
    }

    proptest! {
        #[test]
        fn steam_019_flags_iff_the_sender_cannot_build_the_shape(
            (argc, count) in (
                prop_oneof![
                    -2..2i32,
                    LUI_NOTIFY_MAX_COUNT - 2..LUI_NOTIFY_MAX_COUNT + 3,
                    0..LUI_NOTIFY_MAX_COUNT,
                    any::<i32>(),
                ],
                prop_oneof![Just(None), (-2..2i32).prop_map(Some)],
                prop_oneof![0..8i32, 0..LUI_NOTIFY_MAX_COUNT, any::<i32>()],
            ).prop_map(|(count, near, far)| {
                let full = count.saturating_add(LUI_NOTIFY_FIXED_TOKENS);
                (near.map_or(far, |d| full.saturating_add(d)), count)
            }),
            len in prop_oneof![
                0..LUI_NOTIFY_WIRE_MAX,
                LUI_NOTIFY_WIRE_MAX - 3..LUI_NOTIFY_WIRE_MAX + 3,
                any::<usize>(),
            ],
            r in any::<bool>(),
        ) {
            let missing = i64::from(count) + i64::from(LUI_NOTIFY_FIXED_TOKENS) - i64::from(argc);
            let cut_short = len == LUI_NOTIFY_WIRE_MAX || len == LUI_NOTIFY_WIRE_MAX - 1;
            let sendable = (0..=LUI_NOTIFY_MAX_COUNT).contains(&count)
                && argc >= LUI_NOTIFY_FIXED_TOKENS
                && len <= LUI_NOTIFY_WIRE_MAX
                && (missing == 0 || (missing > 0 && cut_short));
            let want = (!sendable).then_some(LuiModelSpamClass::ArgCount);
            prop_assert_eq!(class(input(argc, count, len, r)), want);
        }
    }
}
