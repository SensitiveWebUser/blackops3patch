// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::protections::Decision;
use crate::protections::sites::PresenceInput;
use game_data::layout::presence::{COUNT_FIELD, COUNT_MASK, COUNT_SHIFT, PARTY_SLOTS};

pub const MAX_COUNT: i32 = PARTY_SLOTS - 1;

pub fn clamp_presence(word: i32) -> i32 {
    let count = (word >> COUNT_SHIFT) & COUNT_FIELD;
    if count > MAX_COUNT {
        (word & !COUNT_MASK) | (MAX_COUNT << COUNT_SHIFT)
    } else {
        word
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PresenceAction {
    Drop,
    Serialize { write_back: Option<i32> },
}

pub fn presence_action(
    word: Option<i32>,
    gate: impl FnOnce(&PresenceInput) -> Decision,
    t: &impl crate::protections::Telemetry,
) -> PresenceAction {
    let Some(w) = word else {
        return PresenceAction::Drop;
    };
    if gate(&PresenceInput { word: w }) == Decision::Block {
        return PresenceAction::Drop;
    }
    let c = clamp_presence(w);
    report_presence(w, c, t);
    PresenceAction::Serialize {
        write_back: (c != w).then_some(c),
    }
}

pub type PresenceSerializeFn = unsafe extern "system" fn(usize, usize) -> i64;
pub type InitServerFn = unsafe extern "system" fn();

pub static LIVE_PRESENCE_SERIALIZE: Hook<PresenceSerializeFn> = Hook::new(
    "hkLivePresence_Serialize",
    game_data::addr::LIVE_PRESENCE_SERIALIZE,
)
.protective();
pub static LIVE_STEAM_INIT_SERVER: Hook<InitServerFn> = Hook::new(
    "hkLiveSteam_InitServer",
    game_data::addr::LIVE_STEAM_INIT_SERVER,
)
.protective();

// NET-027: The extra Steam game-server endpoint.
pub unsafe extern "system" fn hk_live_steam_init_server() {
    #[cfg(windows)]
    report_steam_init_server(&crate::protections::LiveTelemetry);
}

pub fn report_steam_init_server(t: &impl crate::protections::Telemetry) {
    crate::protections::activity::NET_027.count(crate::protections::activity::Verdict::Acted(0), t);
}

pub fn report_presence(word: i32, clamped: i32, t: &impl crate::protections::Telemetry) {
    crate::protections::activity::NET_026
        .count(crate::protections::activity::verdict(word == clamped, 0), t);
}

#[cfg(windows)]
pub use sys::hk_live_presence_serialize;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::protections::{LiveTelemetry, sites};

    /// # Safety
    /// A non-null `a1` must be the game's presence object.
    unsafe fn packed_word(a1: usize, a2: usize) -> Option<*mut i32> {
        if a1 == 0 || a2 == 0 {
            return None;
        }
        // SAFETY: `a1` is the game's presence object; `+COUNT_PTR` holds the packed-word pointer.
        let packed = unsafe {
            (a1.wrapping_add(game_data::layout::presence::COUNT_PTR) as *const *mut i32)
                .read_unaligned()
        };
        (!packed.is_null()).then_some(packed)
    }

    // NET-026: Presence data listing more players than a party holds.
    pub unsafe extern "system" fn hk_live_presence_serialize(a1: usize, a2: usize) -> i64 {
        // SAFETY: the game's own arguments.
        let packed = unsafe { packed_word(a1, a2) };
        // SAFETY: the game's packed presence word.
        let word = packed.map(|p| unsafe { p.read_unaligned() });
        let action = presence_action(
            word,
            |i| sites::presence_serialize(i, &LiveTelemetry),
            &LiveTelemetry,
        );
        let PresenceAction::Serialize { write_back } = action else {
            return 0;
        };
        if let (Some(p), Some(c)) = (packed, write_back) {
            // SAFETY: the game's own presence word, just read through the same pointer.
            unsafe { p.write_unaligned(c) };
        }
        match LIVE_PRESENCE_SERIALIZE.original() {
            // SAFETY: trampoline call with the game's own arguments.
            Some(original) => unsafe { original(a1, a2) },
            None => 0,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use core::sync::atomic::{AtomicU32, Ordering};
        use game_data::layout::presence::COUNT_PTR;

        static RUNS: AtomicU32 = AtomicU32::new(0);

        unsafe extern "system" fn word_seen(a1: usize, _: usize) -> i64 {
            RUNS.fetch_add(1, Ordering::Relaxed);
            // SAFETY: the test passes an object that holds the pointer.
            unsafe { ((a1 + COUNT_PTR) as *const *const i32).read().read() }.into()
        }

        #[test]
        fn the_count_is_clamped_before_the_game_reads_it() {
            let _original = LIVE_PRESENCE_SERIALIZE.stand_in(word_seen);
            for (word, seen) in [(0x44, 0x44), (0x4D, 0x45)] {
                let mut word: i32 = word;
                let mut object = [0usize; 4];
                object[COUNT_PTR / size_of::<usize>()] = (&raw mut word) as usize;
                // SAFETY: the object and the word outlive the call.
                let got = unsafe { hk_live_presence_serialize(object.as_ptr() as usize, 1) };
                assert_eq!((got, word), (seen.into(), seen));
            }
            let mut word = 0x44i32;
            let mut object = [0usize; 4];
            let no_word = object;
            object[COUNT_PTR / size_of::<usize>()] = (&raw mut word) as usize;
            for (a1, a2) in [
                (0, 1),
                (object.as_ptr() as usize, 0),
                (no_word.as_ptr() as usize, 1),
            ] {
                // SAFETY: a null argument, or an object that outlives the call.
                assert_eq!(unsafe { hk_live_presence_serialize(a1, a2) }, 0);
            }
            assert_eq!(RUNS.load(Ordering::Relaxed), 2, "a null never runs it");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_reports_activity() {
        use crate::protections::activity::{NET_026, NET_027};
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = (NET_026.take(), NET_027.take());
        for w in [3 << 2, 31 << 2] {
            let _ = presence_action(Some(w), |_| Decision::Continue, &t);
        }
        let _ = presence_action(None, |_| Decision::Continue, &t);
        let _ = presence_action(Some(31 << 2), |_| Decision::Block, &t);
        assert_eq!(counts(&NET_026), (2, 1, 1, 0), "drops are not counted");
        report_steam_init_server(&t);
        assert_eq!(counts(&NET_027), (1, 0, 1, 0));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn presence_count_rows() {
        for (before, after) in [
            (0x0000_0000u32, 0x0000_0000u32),
            (0x44, 0x44),
            (0x48, 0x44),
            (0x4C, 0x44),
            (0x7C, 0x44),
            (0x4D, 0x45),
            (0x13, 0x13),
            (0xFFFF_FFFF, 0xFFFF_FFC7),
        ] {
            assert_eq!(clamp_presence(before as i32) as u32, after, "{before:#x}");
        }
    }

    #[test]
    fn presence_action_rows() {
        use crate::protections::CountOnly;
        let go = |_: &PresenceInput| Decision::Continue;
        let no_gate = |_: &PresenceInput| -> Decision { panic!("gate must not run") };
        assert_eq!(
            presence_action(None, no_gate, &CountOnly),
            PresenceAction::Drop
        );
        assert_eq!(
            presence_action(Some(0x4C), go, &CountOnly),
            PresenceAction::Serialize {
                write_back: Some(0x44)
            }
        );
        assert_eq!(
            presence_action(Some(0x13), go, &CountOnly),
            PresenceAction::Serialize { write_back: None }
        );
        let block = |i: &PresenceInput| {
            assert_eq!(i.word, 0x4C, "the word as it came");
            Decision::Block
        };
        assert_eq!(
            presence_action(Some(0x4C), block, &CountOnly),
            PresenceAction::Drop
        );
    }

    fn slots_written(word: i32) -> i32 {
        ((word >> COUNT_SHIFT) & COUNT_FIELD) + 1
    }

    #[test]
    fn every_clamped_count_fits_the_party_array() {
        for count in 0..=COUNT_FIELD {
            let w = clamp_presence(count << COUNT_SHIFT);
            assert!(slots_written(w) <= PARTY_SLOTS, "count {count} -> {w:#x}");
        }
    }

    #[test]
    fn every_count_a_stock_peer_sends_is_unchanged() {
        for members in 1..=PARTY_SLOTS {
            let w = ((members - 1) << COUNT_SHIFT) | 0b11;
            assert_eq!(clamp_presence(w), w, "{members} members");
        }
    }

    proptest::proptest! {
        #[test]
        fn clamp_only_touches_the_count_bits(w: i32) {
            let c = clamp_presence(w);
            proptest::prop_assert_eq!(c & !COUNT_MASK, w & !COUNT_MASK);
            proptest::prop_assert!(((c >> 2) & 0x1F) <= MAX_COUNT);
        }

        #[test]
        fn presence_action_writes_only_a_changed_word(w: i32) {
            let got = presence_action(Some(w), |_| Decision::Continue, &crate::protections::CountOnly);
            let c = clamp_presence(w);
            proptest::prop_assert_eq!(got, PresenceAction::Serialize { write_back: (c != w).then_some(c) });
        }
    }
}
