// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::lobby_inspect::{self, InspectFail, MESSAGE_TYPE_HOST_HEARTBEAT};
use crate::net::info::{Packager, walk};
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, InputClass, Protection, Switch, registry};
use game_data::layout::host_heartbeat::{self as hb, MAX_NOMINEES};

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum HeartbeatNomineesClass {
    OversizedNominees,
    Unavailable = lobby_inspect::UNAVAILABLE_CODE,
}

impl InputClass for HeartbeatNomineesClass {
    fn name(self) -> &'static str {
        match self {
            HeartbeatNomineesClass::OversizedNominees => "heartbeat-oversized-nominees",
            HeartbeatNomineesClass::Unavailable => lobby_inspect::InspectorUnavailable.name(),
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

impl crate::protections::activity::ClassTable for HeartbeatNomineesClass {
    const VARIANTS: &'static [Self] = &[
        HeartbeatNomineesClass::OversizedNominees,
        HeartbeatNomineesClass::Unavailable,
    ];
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
        match lobby_inspect::inspect_input(input, MESSAGE_TYPE_HOST_HEARTBEAT) {
            Some(InspectFail::NomineeOverflow) => Some(Evidence {
                class: HeartbeatNomineesClass::OversizedNominees,
                value: None,
            }),
            Some(InspectFail::Unavailable) => Some(Evidence {
                class: HeartbeatNomineesClass::Unavailable,
                value: None,
            }),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::ScriptedPackager;
    use super::*;
    use core::cell::RefCell;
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
        let cell =
            RefCell::new(ScriptedPackager::new(answers).cleared_for(MESSAGE_TYPE_HOST_HEARTBEAT));
        let input = LobbyMsgInput {
            msg_type: MESSAGE_TYPE_HOST_HEARTBEAT,
            packager: &cell,
        };
        let got = HeartbeatNominees::inspect(&input).map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        let log = cell.into_inner().log;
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
            let cell = RefCell::new(p);
            let input = LobbyMsgInput {
                msg_type: MESSAGE_TYPE_HOST_HEARTBEAT,
                packager: &cell,
            };
            assert!(HeartbeatNominees::inspect(&input).is_none(), "{n}");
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
        let end = |line: &String| -> Option<usize> {
            let mut it = line.split(' ');
            let width = match it.next()? {
                "int" => 4,
                "xuid" => 8,
                _ => return None,
            };
            let off = usize::from_str_radix(it.nth(1)?.strip_prefix("0x")?, 16).ok()?;
            Some(off + width)
        };
        let max = log.iter().filter_map(end).max().unwrap();
        assert_eq!(max, game_data::layout::HOST_HEARTBEAT_SIZE);
    }

    #[test]
    fn class_name_is_heartbeat_oversized_nominees() {
        assert_eq!(
            HeartbeatNomineesClass::OversizedNominees.name(),
            "heartbeat-oversized-nominees"
        );
    }

    #[test]
    fn net_039_switch_matches_id() {
        assert_eq!(HeartbeatNominees::switch().id(), HeartbeatNominees::ID);
    }

    #[test]
    fn inspects_only_its_own_type() {
        let mut a = answers(MAX_NOMINEES);
        *a.last_mut().unwrap() = true;
        for ty in [0, 2, 3, 0x10, 0x107, -1] {
            let cell = RefCell::new(ScriptedPackager::new(&a));
            let input = LobbyMsgInput {
                msg_type: ty,
                packager: &cell,
            };
            assert!(HeartbeatNominees::inspect(&input).is_none(), "{ty}");
            assert!(cell.borrow().log.is_empty(), "{ty}");
        }
    }

    proptest! {
        #[test]
        fn heartbeat_inspect_never_panics(
            results in prop::collection::vec(any::<bool>(), 0..128),
            array_start in any::<bool>(),
            msg_type in prop_oneof![Just(MESSAGE_TYPE_HOST_HEARTBEAT), any::<i32>()],
        ) {
            let mut p = ScriptedPackager::new(&results).cleared_for(msg_type);
            p.array_start_result = array_start;
            let cell = RefCell::new(p);
            let input = LobbyMsgInput { msg_type, packager: &cell };
            let got = HeartbeatNominees::inspect(&input);
            if msg_type != MESSAGE_TYPE_HOST_HEARTBEAT {
                prop_assert!(got.is_none());
            }
            let log = &cell.borrow().log;
            prop_assert!(log.iter().filter(|l| l.starts_with("xuid")).count() <= MAX_NOMINEES);
            prop_assert!(!log.iter().any(|l| l == "xuid xuid 0xa0"));
        }
    }
}
