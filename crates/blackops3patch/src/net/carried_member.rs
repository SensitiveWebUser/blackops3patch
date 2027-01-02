// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::protections::Decision;
use crate::protections::sites::CarriedXuidInput;
use game_data::layout::lobby_session::{
    HOST_XUID, LEADER_XUID_0D, MEMBER_SLOTS, MEMBER_STRIDE, MEMBERS,
};
use game_data::{Memory, MemoryExt, Rva, addr};

const HOSTED: Rva = addr::LOBBY_SESSION_FOR_TYPE_0D;
const JOINED: Rva = addr::LOBBY_SESSION_GET_SESSION;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SessionId {
    getter: Rva,
    offset: usize,
}

pub const HOST: SessionId = SessionId {
    getter: JOINED,
    offset: HOST_XUID,
};
pub const HOSTED_LEADER: SessionId = SessionId {
    getter: HOSTED,
    offset: LEADER_XUID_0D,
};

pub fn session_id(mem: &impl Memory, session: usize, offset: usize) -> u64 {
    if session == 0 {
        return 0;
    }
    mem.u64(session.wrapping_add(offset)).unwrap_or(0)
}

pub fn session_has_member(mem: &impl Memory, session: usize, xuid: u64) -> bool {
    session != 0
        && xuid != 0
        && (0..MEMBER_SLOTS).any(|i| {
            let slot = session
                .wrapping_add(MEMBERS)
                .wrapping_add(i.wrapping_mul(MEMBER_STRIDE));
            mem.u64(slot).is_ok_and(|x| x == xuid)
        })
}

pub fn carried_xuid_filter<L>(
    sender: u64,
    parse: impl FnOnce() -> Option<(L, u64)>,
    is_member: impl FnOnce(L, u64) -> bool,
    gate: impl FnOnce(&CarriedXuidInput) -> Decision,
    original: impl FnOnce(),
) -> Decision {
    let parsed = parse();
    let input = CarriedXuidInput {
        parse_ok: parsed.is_some(),
        carried_xuid: parsed.as_ref().map_or(0, |&(_, xuid)| xuid),
        sender,
        carried_is_member: parsed.is_some_and(|(lobby, xuid)| is_member(lobby, xuid)),
    };
    gate(&input).then(original)
}

#[cfg(windows)]
pub(crate) use sys::filter_carried;
#[cfg(windows)]
pub use sys::{
    joined_session, live_client_session_has_member, live_session_has_member, live_session_id,
};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::{Hook, game_fn};
    use crate::mem::DirectMemory;
    use crate::net::msg::{LobbyMsgFn, parse_copy};
    use crate::net::packager::LivePackager;
    use core::ffi::c_void;

    type SessionFn = unsafe extern "system" fn(i32) -> usize;

    /// The detour body for a handler that acts on the member its `N`-byte message names.
    ///
    /// # Safety
    /// The tuple must hold the arguments the game called `hook`'s detour with.
    pub(crate) unsafe fn filter_carried<const N: usize, L>(
        hook: &Hook<LobbyMsgFn>,
        (controller, from, sender, lm): (i32, *const c_void, u64, *mut c_void),
        parse: impl FnOnce(&mut LivePackager<'_>) -> Option<(L, u64)>,
        is_member: impl FnOnce(L, u64) -> bool,
        gate: impl FnOnce(&CarriedXuidInput) -> Decision,
    ) {
        let Some(original) = hook.original() else {
            return;
        };
        let _ = carried_xuid_filter(
            sender,
            // SAFETY: the message the game passed its handler, per the caller, or null.
            || unsafe { parse_copy::<N, _>(lm, parse) },
            is_member,
            gate,
            // SAFETY: trampoline call with the game's own arguments, per the caller.
            || unsafe { original(controller, from, sender, lm) },
        );
    }

    pub fn live_session_id(id: SessionId, lobby_type: i32) -> u64 {
        let (mem, session) = live_session(id.getter, lobby_type);
        session_id(&mem, session, id.offset)
    }

    pub fn live_session_has_member(lobby_type: i32, xuid: u64) -> bool {
        let (mem, session) = live_session(HOSTED, lobby_type);
        session_has_member(&mem, session, xuid)
    }

    pub fn live_client_session_has_member(lobby_type: i32, xuid: u64) -> bool {
        let (mem, session) = live_session(JOINED, lobby_type);
        session_has_member(&mem, session, xuid)
    }

    /// The address of the lobby we joined, 0 for none.
    pub fn joined_session(lobby_type: i32) -> usize {
        session_at(JOINED, lobby_type)
    }

    fn live_session(getter: Rva, lobby_type: i32) -> (DirectMemory, usize) {
        let session = session_at(getter, lobby_type);
        // SAFETY: a non-null session is a static record, which holds every offset read.
        (unsafe { DirectMemory::trusting() }, session)
    }

    fn session_at(getter: Rva, lobby_type: i32) -> usize {
        // SAFETY: both getters passed here are `LobbySession*(i32)`.
        let get = unsafe { game_fn::<SessionFn>(getter) };
        // SAFETY: a pure lookup into the game's static session array; any type is accepted.
        get.map_or(0, |get| unsafe { get(lobby_type) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;
    use crate::protections::sites;
    use core::cell::Cell;
    use game_data::memory::fake::FakeMemory;

    const BASE: usize = 0x1000;
    const LEN: usize = MEMBERS + MEMBER_SLOTS * MEMBER_STRIDE;
    const ID: u64 = 0x0110_0000_0000_0001;

    fn session(word_at: Option<usize>) -> FakeMemory {
        let mut m = FakeMemory::new();
        m.map(BASE, &[0; LEN]);
        if let Some(at) = word_at {
            m.write(BASE + at, &ID.to_le_bytes());
        }
        m
    }

    #[test]
    fn every_slots_first_word_is_searched() {
        for i in 0..MEMBER_SLOTS {
            let s = session(Some(MEMBERS + i * MEMBER_STRIDE));
            assert!(session_has_member(&s, BASE, ID), "slot {i}");
            assert!(!session_has_member(&s, BASE, ID + 1), "slot {i}");
        }
    }

    #[test]
    fn an_id_elsewhere_in_the_session_is_not_a_member() {
        assert!(!session_has_member(&session(Some(MEMBERS - 8)), BASE, ID));
        assert!(!session_has_member(&session(Some(MEMBERS + 8)), BASE, ID));
    }

    #[test]
    fn no_session_and_no_id_have_no_member() {
        assert!(!session_has_member(&session(Some(MEMBERS)), 0, ID));
        assert!(!session_has_member(&session(None), BASE, 0));
    }

    #[test]
    fn each_rule_reads_the_session_its_handler_reads() {
        use crate::net::{content_relay, host_disconnect, reliable_data};
        for (rule, id, getter, offset) in [
            (
                "host disconnect",
                host_disconnect::EXPECTED_SENDER,
                addr::LOBBY_SESSION_GET_SESSION,
                HOST_XUID,
            ),
            (
                "content relay",
                content_relay::EXPECTED_SENDER,
                addr::LOBBY_SESSION_GET_SESSION,
                HOST_XUID,
            ),
            (
                "reliable data",
                reliable_data::EXPECTED_SENDER,
                addr::LOBBY_SESSION_FOR_TYPE_0D,
                LEADER_XUID_0D,
            ),
        ] {
            assert_eq!(id, SessionId { getter, offset }, "{rule}");
        }
    }

    #[test]
    fn an_id_is_read_at_its_offset_and_no_session_has_none() {
        let s = session(Some(HOST_XUID));
        assert_eq!(session_id(&s, BASE, HOST.offset), ID);
        assert_eq!(session_id(&s, BASE, HOSTED_LEADER.offset), 0);
        assert_eq!(session_id(&s, 0, HOST.offset), 0);
    }

    const OTHER: u64 = ID + 1;

    fn run(
        parsed: Option<u64>,
        gate: impl FnOnce(&CarriedXuidInput) -> Decision,
    ) -> (Decision, bool) {
        let ran = Cell::new(false);
        let d = carried_xuid_filter(
            ID,
            || parsed.map(|x| (1, x)),
            |t, x| t == 1 && x == OTHER,
            gate,
            || ran.set(true),
        );
        (d, ran.get())
    }

    #[test]
    fn a_blocking_gate_skips_the_original() {
        assert_eq!(
            run(Some(OTHER), |_| Decision::Block),
            (Decision::Block, false)
        );
    }

    #[test]
    fn the_gate_sees_the_parsed_xuid_and_the_sender() {
        for carried_xuid in [OTHER, ID] {
            let seen = |i: &CarriedXuidInput| {
                let want = CarriedXuidInput {
                    parse_ok: true,
                    carried_xuid,
                    sender: ID,
                    carried_is_member: carried_xuid == OTHER,
                };
                assert_eq!(*i, want);
                Decision::Continue
            };
            assert_eq!(run(Some(carried_xuid), seen), (Decision::Continue, true));
        }
    }

    #[test]
    fn a_failed_parse_asks_for_no_member_and_reaches_the_original() {
        let ran = Cell::new(false);
        let d = carried_xuid_filter(
            ID,
            || None::<(i32, u64)>,
            |_, _| panic!("no id to look up"),
            |i| {
                assert!(!i.parse_ok && !i.carried_is_member);
                Decision::Continue
            },
            || ran.set(true),
        );
        assert_eq!((d, ran.get()), (Decision::Continue, true));
    }

    type Site = fn(&CarriedXuidInput, &Recording) -> Decision;
    const SITES: [(&str, Site); 4] = [
        ("NET-048", |i, t| sites::client_disconnect(i, t)),
        ("NET-051", |i, t| sites::peer_info(i, t)),
        ("NET-054", |i, t| sites::agreement_response(i, t)),
        ("NET-055", |i, t| sites::migrate_test(i, t)),
    ];

    #[test]
    fn a_message_naming_another_is_observed_but_reaches_the_original() {
        for (id, site) in SITES {
            let t = Recording::quiet();
            let got = run(Some(OTHER), |i| site(i, &t));
            assert_eq!(got, (Decision::Continue, true), "{id}");
        }
    }

    #[test]
    fn a_guests_message_passes_and_logs_the_id_facts() {
        for (id, site) in SITES {
            let t = Recording::new();
            t.now.set(1_000_000);
            let i = CarriedXuidInput {
                parse_ok: true,
                carried_xuid: 0x9C3E_5A71_D204_8B6F,
                sender: ID,
                carried_is_member: true,
            };
            assert_eq!(site(&i, &t), Decision::Continue);
            let lines = t.lines().join("\n");
            assert!(lines.contains(&format!("{id} ids: same=no")), "{lines}");
            assert!(
                lines.contains("carried-top16=0x9C3E carried-member=yes"),
                "{lines}"
            );
            assert!(!lines.contains("would block"), "{lines}");
        }
    }
}
