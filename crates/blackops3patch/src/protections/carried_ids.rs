// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::AtomicU64;

use logging::Level;

use super::sites::CarriedXuidInput;
use super::{LOG_PERIOD_MS, Telemetry, claim_period};
use crate::net::steam_id::is_individual_xuid;

impl CarriedXuidInput {
    /// Whether the message names another player's account. A split-screen guest's ID always passes.
    pub const fn names_another(&self) -> bool {
        self.parse_ok
            && is_individual_xuid(self.carried_xuid)
            && self.sender != 0
            && self.sender != self.carried_xuid
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CarriedIds {
    same: bool,
    sender_individual: bool,
    carried_individual: bool,
    carried_top16: u16,
    carried_member: bool,
}

impl CarriedIds {
    pub const fn of(
        parse_ok: bool,
        carried: u64,
        sender: u64,
        carried_member: bool,
    ) -> Option<CarriedIds> {
        if !parse_ok || carried == 0 || sender == 0 {
            return None;
        }
        let top = carried.to_be_bytes();
        Some(CarriedIds {
            same: carried == sender,
            sender_individual: is_individual_xuid(sender),
            carried_individual: is_individual_xuid(carried),
            carried_top16: u16::from_be_bytes([top[0], top[1]]),
            carried_member,
        })
    }
}

const fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

impl fmt::Display for CarriedIds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "same={} sender-individual={} carried-individual={} carried-top16=0x{:04X} \
             carried-member={}",
            yes(self.same),
            yes(self.sender_individual),
            yes(self.carried_individual),
            self.carried_top16,
            yes(self.carried_member),
        )
    }
}

#[derive(Default)]
pub struct IdLines {
    same_next_ms: AtomicU64,
    differ_next_ms: AtomicU64,
}

impl IdLines {
    pub const fn new() -> IdLines {
        IdLines {
            same_next_ms: AtomicU64::new(0),
            differ_next_ms: AtomicU64::new(0),
        }
    }

    pub fn log(&self, id: &str, ids: Option<CarriedIds>, t: &impl Telemetry) {
        let Some(ids) = ids.filter(|_| t.may_log()) else {
            return;
        };
        let slot = if ids.same {
            &self.same_next_ms
        } else {
            &self.differ_next_ms
        };
        if claim_period(slot, t.now_ms(), LOG_PERIOD_MS) {
            t.log(Level::Info, format_args!("protect: {id} ids: {ids}"));
        }
    }
}

#[cfg(test)]
pub mod testkit {
    use super::CarriedXuidInput;
    use crate::protections::{Evidence, Protection};

    pub fn flags_only_another<P>(class: P::Class)
    where
        P: for<'a> Protection<Input<'a> = CarriedXuidInput>,
        P::Class: PartialEq + core::fmt::Debug,
    {
        const OWN: u64 = 0x0110_0000_0000_0001;
        const ANOTHER: u64 = 0x0110_0000_0000_0002;
        const GUEST: u64 = 0x9C3E_5A71_D204_8B6F;
        let verdict = |carried_xuid| {
            P::inspect(&CarriedXuidInput {
                parse_ok: true,
                carried_xuid,
                sender: OWN,
                carried_is_member: true,
            })
        };
        assert_eq!(verdict(OWN), None, "the sender's own id");
        assert_eq!(verdict(GUEST), None, "a guest's id");
        assert_eq!(verdict(ANOTHER), Some(Evidence::of(class)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;
    use proptest::prelude::*;

    const OWNER: u64 = 0x0110_0001_2345_6789;
    const OTHER: u64 = 0x0110_0001_0BAD_CAFE;
    const GUEST: u64 = 0x9C3E_5A71_D204_8B6F;

    fn line(carried: u64, sender: u64, member: bool) -> Vec<String> {
        let t = Recording::new();
        IdLines::new().log("NET-048", CarriedIds::of(true, carried, sender, member), &t);
        t.lines()
    }

    #[test]
    fn a_guests_line_shows_every_fact() {
        assert_eq!(
            line(GUEST, OWNER, true),
            [
                "protect: NET-048 ids: same=no sender-individual=yes carried-individual=no \
              carried-top16=0x9C3E carried-member=yes"
            ]
        );
    }

    #[test]
    fn an_own_id_and_another_account_read_differently() {
        assert_eq!(
            line(OWNER, OWNER, true),
            [
                "protect: NET-048 ids: same=yes sender-individual=yes carried-individual=yes \
              carried-top16=0x0110 carried-member=yes"
            ]
        );
        assert_eq!(
            line(OTHER, OWNER, false),
            [
                "protect: NET-048 ids: same=no sender-individual=yes carried-individual=yes \
              carried-top16=0x0110 carried-member=no"
            ]
        );
    }

    #[test]
    fn nothing_to_compare_writes_nothing() {
        assert_eq!(CarriedIds::of(false, GUEST, OWNER, true), None);
        assert_eq!(CarriedIds::of(true, 0, OWNER, true), None);
        assert_eq!(CarriedIds::of(true, GUEST, 0, true), None);
    }

    #[test]
    fn nothing_is_written_while_logging_is_off() {
        let (t, lines) = (Recording::quiet(), IdLines::new());
        let ids = CarriedIds::of(true, GUEST, OWNER, true);
        lines.log("NET-048", ids, &t);
        assert!(t.lines().is_empty());
        t.may_log.set(true);
        lines.log("NET-048", ids, &t);
        assert_eq!(t.lines().len(), 1);
    }

    #[test]
    fn a_flood_gets_one_line_of_each_kind_per_period() {
        let (t, lines) = (Recording::new(), IdLines::new());
        let flood = || {
            for _ in 0..100 {
                lines.log("NET-048", CarriedIds::of(true, OWNER, OWNER, true), &t);
                lines.log("NET-048", CarriedIds::of(true, GUEST, OWNER, true), &t);
            }
        };
        flood();
        t.now.set(LOG_PERIOD_MS - 1);
        flood();
        assert_eq!(t.lines().len(), 2);
        t.now.set(LOG_PERIOD_MS);
        flood();
        assert_eq!(t.lines().len(), 4);
    }

    proptest! {
        #[test]
        fn the_line_depends_on_no_low_bit(carried in 1u64.., sender in 1u64.., low in any::<u32>()) {
            let other = (carried & !u64::from(u32::MAX)) | u64::from(low);
            prop_assume!(other != 0 && other != sender && carried != sender);
            prop_assert_eq!(
                CarriedIds::of(true, carried, sender, true),
                CarriedIds::of(true, other, sender, true)
            );
        }
    }

    fn names_another(parse_ok: bool, carried_xuid: u64, sender: u64) -> bool {
        CarriedXuidInput {
            parse_ok,
            carried_xuid,
            sender,
            carried_is_member: true,
        }
        .names_another()
    }

    #[test]
    fn only_another_account_from_a_known_sender_is_another() {
        assert!(names_another(true, OTHER, OWNER));
        assert!(names_another(true, OWNER, GUEST));
        assert!(!names_another(true, OWNER, OWNER));
        assert!(!names_another(true, GUEST, OWNER));
        assert!(!names_another(true, OTHER, 0));
        assert!(!names_another(true, 0, OWNER));
        assert!(!names_another(true, 0, 0));
        assert!(!names_another(false, OTHER, OWNER));
    }

    #[test]
    fn a_guest_whose_id_looks_individual_is_another() {
        let lookalike = (GUEST & 0xF000_0FFF_FFFF_FFFF) | 0x0110_0000_0000_0001;
        assert!(names_another(true, lookalike, OWNER));
    }

    proptest! {
        #[test]
        fn names_another_matches_the_rule(
            parse_ok in any::<bool>(),
            carried in prop_oneof![Just(0u64), Just(OWNER), Just(OTHER), Just(GUEST), any::<u64>()],
            sender in prop_oneof![Just(0u64), Just(OWNER), Just(OTHER), Just(GUEST), any::<u64>()],
        ) {
            let passes =
                !parse_ok || !is_individual_xuid(carried) || sender == 0 || sender == carried;
            prop_assert_eq!(names_another(parse_ok, carried, sender), !passes);
        }
    }
}
