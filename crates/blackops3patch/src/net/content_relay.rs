// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::carried_member::{HOST, SessionId};
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;
use crate::protections::Decision;
use crate::protections::sites::ContentRelayInput;

use game_data::layout::lobby_msg_fields::content_relay::{FIELDS, LOBBY_TYPE};

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<i32> {
    if !walk(p, 0, FIELDS) {
        return None;
    }
    Some(p.i32_at(LOBBY_TYPE))
}

pub const EXPECTED_SENDER: SessionId = HOST;

pub fn content_relay_filter(
    sender: u64,
    parse: impl FnOnce() -> Option<i32>,
    session_host: impl FnOnce(i32) -> u64,
    gate: impl FnOnce(&ContentRelayInput) -> Decision,
    original: impl FnOnce(),
) -> Decision {
    let parsed = parse();
    let input = ContentRelayInput {
        parse_ok: parsed.is_some(),
        session_host: parsed.map_or(0, session_host),
        sender,
    };
    let d = gate(&input);
    if d == Decision::Continue {
        original();
    }
    d
}

pub static CONTENT_RELAY: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_ClientContent",
    game_data::addr::LOBBY_CLIENT_CONTENT_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_client_content;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::live_session_id;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_client_content(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = CONTENT_RELAY.original() else {
            return;
        };
        let _ = content_relay_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::content_relay::SIZE },
                    _,
                >(lm, |p| package_parse(p))
            },
            |t| live_session_id(EXPECTED_SENDER, t),
            |i| sites::content_relay(i, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(controller, from, sender, lm) },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;
    use core::cell::Cell;
    use proptest::prelude::*;

    const HOST: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;

    #[test]
    fn field_order_matches_exe_reader() {
        let mut p = ScriptedPackager::new(&[true, true])
            .with_int(0x0, 1)
            .with_int(0x4, 1);
        assert_eq!(package_parse(&mut p), Some(1));
        assert_eq!(p.log, ["uint datamask 0x0", "int lobbytype 0x4"]);
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[false, true]);
        assert_eq!(package_parse(&mut p), None);
        assert_eq!(p.log, ["uint datamask 0x0"]);
    }

    fn run(
        sender: u64,
        parsed: Option<i32>,
        host: u64,
        gate: impl FnOnce(&ContentRelayInput) -> Decision,
    ) -> (Decision, bool, Option<i32>) {
        let ran = Cell::new(false);
        let asked = Cell::new(None);
        let d = content_relay_filter(
            sender,
            || parsed,
            |lt| {
                asked.set(Some(lt));
                host
            },
            gate,
            || ran.set(true),
        );
        (d, ran.get(), asked.get())
    }

    fn site(i: &ContentRelayInput) -> Decision {
        crate::protections::sites::content_relay(i, &crate::protections::CountOnly)
    }

    #[test]
    fn a_non_host_relay_is_observed_but_reaches_the_original() {
        assert_eq!(
            run(MEMBER, Some(1), HOST, site),
            (Decision::Continue, true, Some(1))
        );
    }

    #[test]
    fn a_blocking_gate_skips_the_original() {
        assert_eq!(
            run(MEMBER, Some(0), HOST, |_| Decision::Block),
            (Decision::Block, false, Some(0))
        );
    }

    #[test]
    fn a_failed_parse_reaches_the_original_without_a_lookup() {
        let mut seen = None;
        let (d, ran, asked) = run(MEMBER, None, HOST, |i| {
            seen = Some(*i);
            site(i)
        });
        assert_eq!((d, ran, asked), (Decision::Continue, true, None));
        assert!(!seen.unwrap().parse_ok);
    }

    #[test]
    fn the_gate_sees_the_live_host_and_the_sender() {
        let mut seen = None;
        let _ = run(MEMBER, Some(1), HOST, |i| {
            seen = Some(*i);
            Decision::Continue
        });
        assert_eq!(
            seen,
            Some(ContentRelayInput {
                parse_ok: true,
                session_host: HOST,
                sender: MEMBER,
            })
        );
    }

    proptest! {
        #[test]
        fn package_parse_never_panics(results in prop::collection::vec(any::<bool>(), 0..8)) {
            let holds =
                crate::net::scripted::chain_parse_holds(&results, 2, |p| package_parse(p).is_some());
            prop_assert!(holds);
        }
    }
}
