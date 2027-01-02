// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::lobby_msg_fields::host_disconnect;

use crate::hooks::Hook;
use crate::net::carried_member::{HOST, SessionId};
use crate::net::msg::LobbyMsgFn;
use crate::net::packager::{Packager, walk};
use crate::protections::Decision;
use crate::protections::sites::HostDisconnectInput;

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<(i32, u64)> {
    if !walk(p, 0, host_disconnect::FIELDS) {
        return None;
    }
    let xuid = p.u64_at(host_disconnect::XUID);
    Some((p.i32_at(host_disconnect::LOBBY_TYPE), xuid))
}

pub const EXPECTED_SENDER: SessionId = HOST;

pub fn host_disconnect_filter(
    sender: u64,
    parse: impl FnOnce() -> Option<(i32, u64)>,
    session_host: impl FnOnce(i32) -> u64,
    gate: impl FnOnce(&HostDisconnectInput) -> Decision,
    original: impl FnOnce(),
) -> Decision {
    let parsed = parse();
    let (carried_xuid, session_host) = parsed.map_or((0, 0), |(lobby_type, xuid)| {
        (xuid, session_host(lobby_type))
    });
    let input = HostDisconnectInput {
        parse_ok: parsed.is_some(),
        carried_xuid,
        session_host,
        sender,
    };
    gate(&input).then(original)
}

pub static HOST_DISCONNECT: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_HostDisconnect",
    game_data::addr::LOBBY_HOST_DISCONNECT_HANDLER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_lobby_host_disconnect;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::live_session_id;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    // NET-041: A forged "the host left" message.
    pub unsafe extern "system" fn hk_lobby_host_disconnect(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = HOST_DISCONNECT.original() else {
            return;
        };
        let _ = host_disconnect_filter(
            sender,
            || {
                // SAFETY: null, or the readable LobbyMsg the dispatcher passes its handler.
                unsafe {
                    crate::net::msg::parse_copy::<{ host_disconnect::SIZE }, _>(lm, |p| {
                        package_parse(p)
                    })
                }
            },
            |t| live_session_id(EXPECTED_SENDER, t),
            |i| sites::host_disconnect(i, &LiveTelemetry),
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

    const HOST: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;

    #[test]
    fn field_order_matches_exe_reader() {
        let mut p = ScriptedPackager::new(&[true, true])
            .with_int(0x0, 1)
            .with_xuid(0x8, HOST);
        assert_eq!(package_parse(&mut p), Some((1, HOST)));
        assert_eq!(p.log, ["int lobbytype 0x0", "xuid xuid 0x8"]);
    }

    #[test]
    fn a_field_refused_on_the_copy_and_in_the_game_counts_once() {
        use crate::net::scripted::behind_field_checks;
        use crate::protections::once::LOBBY_MESSAGE;
        use crate::protections::recording::{Recording, serial};
        let _serial = serial();
        let t = Recording::new();
        for messages in 1..=2 {
            LOBBY_MESSAGE.next();
            for read in ["the copy", "the game's own"] {
                let mut p = behind_field_checks(&[(0x0, 2)], &t);
                assert_eq!(package_parse(&mut p), None, "{read}");
                assert_eq!(t.total(), messages, "{read}");
            }
        }
    }

    fn run(
        sender: u64,
        parsed: Option<(i32, u64)>,
        host: u64,
        gate: impl FnOnce(&HostDisconnectInput) -> Decision,
    ) -> (Decision, bool, Option<i32>) {
        let ran = Cell::new(false);
        let asked = Cell::new(None);
        let d = host_disconnect_filter(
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

    fn site(i: &HostDisconnectInput) -> Decision {
        crate::protections::sites::host_disconnect(i, &crate::protections::CountOnly)
    }

    #[test]
    fn the_host_reaches_the_original() {
        assert_eq!(
            run(HOST, Some((1, HOST)), HOST, site),
            (Decision::Continue, true, Some(1))
        );
    }

    #[test]
    fn a_non_host_claiming_the_host_never_reaches_the_original() {
        assert_eq!(
            run(MEMBER, Some((0, HOST)), HOST, site),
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
        let i = seen.unwrap();
        assert!(!i.parse_ok);
        assert_eq!(i.session_host, 0);
    }

    #[test]
    fn an_unknown_session_reaches_the_original() {
        assert_eq!(
            run(MEMBER, Some((5, HOST)), 0, site),
            (Decision::Continue, true, Some(5))
        );
    }

    #[test]
    fn the_gate_sees_the_parsed_fields_and_the_live_host() {
        let mut seen = None;
        let _ = run(MEMBER, Some((1, MEMBER)), HOST, |i| {
            seen = Some(*i);
            Decision::Continue
        });
        assert_eq!(
            seen,
            Some(HostDisconnectInput {
                parse_ok: true,
                carried_xuid: MEMBER,
                session_host: HOST,
                sender: MEMBER,
            })
        );
    }
}
