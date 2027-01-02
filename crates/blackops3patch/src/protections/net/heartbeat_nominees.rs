// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::lobby_inspect::{self, InspectFail};
use crate::net::packager::{Packager, walk};
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::host_heartbeat::{self as hb, MAX_NOMINEES};
use game_data::netproto::msg_type;

#[cfg(test)]
pub(super) const HEADER_CALLS: usize = 3;

pub fn package_inspect(p: &mut (impl Packager + ?Sized)) -> Option<InspectFail> {
    let header = walk(p, 0, hb::HEADER);
    let _ = p.array_start(c"nomineelist");
    if !header {
        return None;
    }
    let mut n = 0usize;
    while p.element(n < MAX_NOMINEES) {
        if n >= MAX_NOMINEES {
            return Some(InspectFail::NomineeOverflow);
        }
        if !walk(
            p,
            hb::NOMINEES.wrapping_add(n.wrapping_mul(hb::NOMINEE_STRIDE)),
            hb::NOMINEE,
        ) {
            return None;
        }
        n = n.wrapping_add(1);
    }
    None
}

input_class! {
    pub enum HeartbeatNomineesClass {
        OversizedNominees => "heartbeat-oversized-nominees",
        Unavailable = lobby_inspect::UNAVAILABLE_CODE => lobby_inspect::UNAVAILABLE_NAME,
    }
}

pub struct HeartbeatNominees;

impl Protection for HeartbeatNominees {
    const ID: &'static str = "NET-039";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = HeartbeatNomineesClass;

    fn switch() -> &'static Switch {
        &registry::NET_039
    }

    // NET-039: Host heartbeats with more than 18 nominees.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<HeartbeatNomineesClass>> {
        match lobby_inspect::inspect_input(input, msg_type::HOST_HEARTBEAT) {
            Some(InspectFail::NomineeOverflow) => {
                Some(Evidence::of(HeartbeatNomineesClass::OversizedNominees))
            }
            Some(InspectFail::Unavailable) => {
                Some(Evidence::of(HeartbeatNomineesClass::Unavailable))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::{ScriptedPackager, field_end};
    use super::*;
    use proptest::prelude::*;

    fn answers(n: usize) -> Vec<bool> {
        let mut r = vec![true; HEADER_CALLS];
        for _ in 0..n {
            r.extend([true, true]);
        }
        r.push(false);
        r
    }

    fn run(answers: &[bool]) -> (Option<HeartbeatNomineesClass>, Vec<String>, bool) {
        let p = ScriptedPackager::new(answers).cleared_for(msg_type::HOST_HEARTBEAT);
        let (got, log) = p.asked(msg_type::HOST_HEARTBEAT, HeartbeatNominees::inspect);
        let got = got.map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        let calls = log.iter().filter(|l| !l.starts_with("array")).count();
        (got, log, calls == answers.len())
    }

    #[test]
    fn heartbeat_accepts_max_legal_18_nominees() {
        for n in 0..=MAX_NOMINEES {
            let (got, log, exact) = run(&answers(n));
            assert_eq!(got, None, "{n} nominees");
            assert!(exact, "{n} nominees: {log:?}");
        }
    }

    #[test]
    fn heartbeat_19_nominees_flagged() {
        let mut a = answers(MAX_NOMINEES);
        *a.last_mut().unwrap() = true;
        let (got, log, exact) = run(&a);
        assert_eq!(got, Some(HeartbeatNomineesClass::OversizedNominees));
        assert!(exact, "{log:?}");
        assert!(!log.iter().any(|l| l == "xuid xuid 0xa0"), "{log:?}");
        let mut more = answers(MAX_NOMINEES);
        more.pop();
        more.extend([true; 40]);
        assert_eq!(
            run(&more).0,
            Some(HeartbeatNomineesClass::OversizedNominees)
        );
    }

    #[test]
    fn field_order_matches_exe_reader() {
        let (got, log, _) = run(&answers(2));
        assert_eq!(got, None);
        let want = [
            "int heartbeatnum 0x0",
            "int lobbytype 0x4",
            "int lasthosttimems 0xc",
            "array nomineelist",
            "element true",
            "xuid xuid 0x10",
            "element true",
            "xuid xuid 0x18",
            "element true",
        ];
        assert_eq!(log, want);
    }

    #[test]
    fn array_start_result_is_ignored_as_the_reader_does() {
        for n in [0, MAX_NOMINEES] {
            let a = answers(n);
            let mut p = ScriptedPackager::new(&a);
            p.array_start_result = false;
            let (got, _) = p.asked(msg_type::HOST_HEARTBEAT, HeartbeatNominees::inspect);
            assert!(got.is_none(), "{n}");
        }
    }

    #[test]
    fn a_failed_field_passes_as_the_game_drops_it_itself() {
        for at in 0..HEADER_CALLS {
            let mut a = vec![true; HEADER_CALLS];
            a[at] = false;
            a.extend([true; 60]);
            let (got, log, _) = run(&a);
            assert_eq!(got, None, "header field {at}");
            assert!(!log.iter().any(|l| l.starts_with("element")), "{log:?}");
        }
        for k in 0..MAX_NOMINEES {
            let mut a = answers(k);
            a.pop();
            a.extend([true, false]);
            a.extend([true; 60]);
            let (got, log, _) = run(&a);
            assert_eq!(got, None, "nominee {k}");
            assert_eq!(
                log.last().map(String::as_str),
                Some(&*format!("xuid xuid {:#x}", hb::NOMINEES + k * 8))
            );
        }
    }

    #[test]
    fn every_slot_fits_the_heartbeat_struct() {
        let (_, log, _) = run(&answers(MAX_NOMINEES));
        let max = log.iter().filter_map(|l| field_end(l)).max().unwrap();
        assert_eq!(max, game_data::layout::HOST_HEARTBEAT_SIZE);
    }

    proptest! {
        #[test]
        fn heartbeat_inspect_never_panics(
            results in prop::collection::vec(
                prop_oneof![999 => Just(true), 1 => Just(false)],
                0..128,
            ),
            array_start in any::<bool>(),
            msg_type in prop_oneof![Just(msg_type::HOST_HEARTBEAT), any::<i32>()],
        ) {
            let mut p = ScriptedPackager::new(&results).cleared_for(msg_type);
            p.array_start_result = array_start;
            let (got, log) = p.asked(msg_type, HeartbeatNominees::inspect);
            if msg_type != msg_type::HOST_HEARTBEAT {
                prop_assert!(got.is_none());
            }
            prop_assert!(log.iter().filter(|l| l.starts_with("xuid")).count() <= MAX_NOMINEES);
            prop_assert!(!log.iter().any(|l| l == "xuid xuid 0xa0"));
        }
    }
}
