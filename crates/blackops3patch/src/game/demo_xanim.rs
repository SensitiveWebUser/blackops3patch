// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::protections::steam::demo_xanim_cap::{DemoXanimCap, DemoXanimCapClass};
use crate::protections::{Evidence, Protection};

pub type DemoAddXanimFn = unsafe extern "system" fn(u32, i32);

pub fn demo_xanim_filter(
    count: Option<i32>,
    sanitize: impl FnOnce(Option<Evidence<DemoXanimCapClass>>) -> bool,
    original: impl FnOnce(),
) -> bool {
    if let Some(count) = count {
        let full = DemoXanimCap::inspect(&count);
        let skip = full.is_some();
        if sanitize(full) && skip {
            return false;
        }
    }
    original();
    true
}

pub static DEMO_ADD_XANIM: Hook<DemoAddXanimFn> =
    Hook::new("hkDemo_AddXAnim", game_data::addr::DEMO_ADD_XANIM).protective();

#[cfg(windows)]
pub use sys::hk_demo_add_xanim;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_ptr;
    use crate::protections::{LiveTelemetry, registry, sanitized};

    // STEAM-021: The demo recorder's animation list overflowing.
    pub unsafe extern "system" fn hk_demo_add_xanim(name: u32, kind: i32) {
        let Some(original) = DEMO_ADD_XANIM.original() else {
            return;
        };
        // SAFETY: the list's i32 count, a global in the game image.
        let count = game_ptr(game_data::addr::DEMO_XANIM_COUNT)
            .map(|p| unsafe { p.cast::<i32>().as_ptr().read_volatile() });
        let _ = demo_xanim_filter(
            count,
            |full| sanitized(&registry::STEAM_021, full, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(name, kind) },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::steam::demo_xanim_cap::DEMO_MAX_XANIMS;
    use crate::protections::{CountOnly, Lock, Mode, Stage, Switch, sanitized};

    fn run(count: Option<i32>, mode: Mode) -> bool {
        let sw = Switch::new("STEAM-021", Stage::Beta, Mode::Enforce, Lock::Free);
        let _ = sw.set(mode);
        let mut ran = false;
        let added = demo_xanim_filter(count, |f| sanitized(&sw, f, &CountOnly), || ran = true);
        assert_eq!(added, ran);
        ran
    }

    #[test]
    fn below_the_cap_the_original_adds() {
        assert!(run(Some(0), Mode::Enforce));
        assert!(run(Some(DEMO_MAX_XANIMS - 1), Mode::Enforce));
    }

    #[test]
    fn at_the_cap_the_add_is_skipped() {
        assert!(!run(Some(DEMO_MAX_XANIMS), Mode::Enforce));
        assert!(!run(Some(i32::MAX), Mode::Enforce));
        assert!(!run(Some(-1), Mode::Enforce));
    }

    #[test]
    fn off_and_observe_call_the_original_at_the_cap() {
        assert!(run(Some(DEMO_MAX_XANIMS), Mode::Off));
        assert!(run(Some(DEMO_MAX_XANIMS), Mode::Observe));
    }

    #[test]
    fn an_unreadable_count_calls_the_original() {
        assert!(run(None, Mode::Enforce));
    }

    #[test]
    fn the_registered_switch_skips_at_the_cap() {
        let mut ran = false;
        let added = demo_xanim_filter(
            Some(DEMO_MAX_XANIMS),
            |f| sanitized(&crate::protections::registry::STEAM_021, f, &CountOnly),
            || ran = true,
        );
        assert!(!added && !ran);
    }
}
