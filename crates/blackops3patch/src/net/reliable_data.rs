// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::carried_member::{HOSTED_LEADER, SessionId};
use crate::net::info::{Packager, walk};
use crate::net::msg::LobbyMsgFn;
use crate::protections::Decision;
use crate::protections::sites::ReliableDataInput;
use core::cell::Cell;

use game_data::layout::lobby_msg_fields::reliable_data::{DATAMASK, FIELDS, LOBBY_TYPE};

pub fn package_parse(p: &mut (impl Packager + ?Sized)) -> Option<(u32, i32)> {
    if !walk(p, 0, FIELDS) {
        return None;
    }
    Some((p.i32_at(DATAMASK) as u32, p.i32_at(LOBBY_TYPE)))
}

std::thread_local! {
    static REFUSE_REMOVAL: Cell<bool> = const { Cell::new(false) };
}

/// Refuses only the handler's own call, known by its return address; every other caller is the
/// host's own and passes. 0 is the routine's own refusal.
pub fn member_remove_filter(
    return_to: usize,
    handler_return: usize,
    original: impl FnOnce() -> u8,
) -> u8 {
    if return_to == handler_return && REFUSE_REMOVAL.try_with(Cell::get).unwrap_or(false) {
        return 0;
    }
    original()
}

pub const EXPECTED_SENDER: SessionId = HOSTED_LEADER;

/// The leader is looked up only when the parse succeeded. A Block runs `original` with its
/// removal refused, or not at all when nothing would refuse it (`removal_hooked` false).
pub fn reliable_data_filter(
    sender: u64,
    parse: impl FnOnce() -> Option<(u32, i32)>,
    session_leader: impl FnOnce(i32) -> u64,
    gate: impl FnOnce(&ReliableDataInput) -> Decision,
    removal_hooked: bool,
    original: impl FnOnce(),
) -> Decision {
    let parsed = parse();
    let (datamask, session_leader) = parsed.map_or((0, 0), |(datamask, lobby_type)| {
        (datamask, session_leader(lobby_type))
    });
    let input = ReliableDataInput {
        parse_ok: parsed.is_some(),
        datamask,
        session_leader,
        sender,
    };
    let d = gate(&input);
    let refused = d == Decision::Block;
    let marked = REFUSE_REMOVAL.try_with(|r| r.set(refused)).is_ok();
    if !refused || (removal_hooked && marked) {
        original();
    }
    d
}

pub type MemberRemoveFn = unsafe extern "system" fn(i32, i32, u64, i32) -> u8;

pub static RELIABLE_DATA: Hook<LobbyMsgFn> = Hook::new(
    "hkLobbyMsg_ReliableData",
    game_data::addr::LOBBY_CLIENT_RELIABLE_HANDLER,
)
.protective();

pub static MEMBER_REMOVE: Hook<MemberRemoveFn> = Hook::new(
    "hkLobbyHost_RemoveMember",
    game_data::addr::LOBBY_HOST_REMOVE_MEMBER,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_lobby_host_remove_member, hk_lobby_reliable_data};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::carried_member::live_session_id;
    use crate::protections::{LiveTelemetry, sites};
    use core::ffi::c_void;

    pub unsafe extern "system" fn hk_lobby_reliable_data(
        controller: i32,
        from: *const c_void,
        sender: u64,
        lm: *mut c_void,
    ) {
        let Some(original) = RELIABLE_DATA.original() else {
            return;
        };
        let _ = reliable_data_filter(
            sender,
            || {
                crate::net::msg::parse_copy::<
                    { game_data::layout::lobby_msg_fields::reliable_data::SIZE },
                    _,
                >(lm, |p| package_parse(p))
            },
            |t| live_session_id(EXPECTED_SENDER, t),
            |i| sites::reliable_data(i, &LiveTelemetry),
            MEMBER_REMOVE.original().is_some(),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(controller, from, sender, lm) },
        );
    }

    #[repr(C)]
    #[derive(Clone, Copy, PartialEq, Eq, Debug)]
    struct TypeAndReason {
        lobby_type: i32,
        reason: i32,
    }

    /// Pushes nothing, so the game's stack above the body can still be unwound.
    macro_rules! remove_member_detour {
        ($(#[$m:meta])* $vis:vis fn $name:ident => $body:path) => {
            $(#[$m])*
            #[unsafe(naked)]
            $vis unsafe extern "system" fn $name(
                _controller: i32,
                _lobby_type: i32,
                _xuid: u64,
                _reason: i32,
            ) -> u8 {
                core::arch::naked_asm!(
                    "mov edx, edx",
                    "shl r9, 32",
                    "or rdx, r9",
                    "mov r9, [rsp]",
                    "jmp {body}",
                    body = sym $body,
                )
            }
        };
    }

    remove_member_detour! {
        pub fn hk_lobby_host_remove_member => lobby_host_remove_member
    }

    unsafe extern "system" fn lobby_host_remove_member(
        controller: i32,
        packed: TypeAndReason,
        xuid: u64,
        return_to: usize,
    ) -> u8 {
        let Some(original) = MEMBER_REMOVE.original() else {
            return 0;
        };
        let handler_return = crate::state::GAME
            .get()
            .map_or(0, |g| g.addr(game_data::addr::LOBBY_RELIABLE_REMOVE_RETURN));
        member_remove_filter(return_to, handler_return, || {
            // SAFETY: trampoline call with the game's own arguments.
            unsafe { original(controller, packed.lobby_type, xuid, packed.reason) }
        })
    }

    #[cfg(test)]
    mod tests {
        use super::TypeAndReason;
        use core::cell::Cell;

        type Seen = (i32, TypeAndReason, u64, usize);

        std::thread_local! {
            static SEEN: Cell<Option<Seen>> = const { Cell::new(None) };
        }

        remove_member_detour! { fn echo => echo_body }

        unsafe extern "system" fn echo_body(a: i32, b: TypeAndReason, c: u64, ret: usize) -> u8 {
            SEEN.set(Some((a, b, c, ret)));
            7
        }

        #[unsafe(naked)]
        unsafe extern "system" fn call_thunk(_after: *mut usize) -> u8 {
            core::arch::naked_asm!(
                "sub rsp, 0x28",
                "lea rax, [rip + 2f]",
                "mov [rcx], rax",
                "mov ecx, 1",
                "mov rdx, -1",
                "mov r8, 0x0110000000000002",
                "mov r9, 0x5555555500000009",
                "call {thunk}",
                "2:",
                "add rsp, 0x28",
                "ret",
                thunk = sym echo,
            )
        }

        #[test]
        fn the_detour_passes_its_arguments_and_its_callers_return_address() {
            let mut after = 0usize;
            // SAFETY: the stub keeps the ABI and writes only `after`.
            let r = unsafe { call_thunk(&mut after) };
            assert_eq!(r, 7);
            assert_ne!(after, 0);
            let packed = TypeAndReason {
                lobby_type: -1,
                reason: 9,
            };
            assert_eq!(SEEN.get(), Some((1, packed, 0x0110_0000_0000_0002, after)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;
    use crate::protections::net::reliable_data::LEADER_AUTHORITY_BITS;
    use core::cell::Cell;
    use proptest::prelude::*;

    const LEADER: u64 = 0x0110_0000_0000_0001;
    const MEMBER: u64 = 0x0110_0000_0000_0002;

    #[test]
    fn field_order_matches_exe_reader() {
        let mut p = ScriptedPackager::new(&[true, true])
            .with_int(0x0, LEADER_AUTHORITY_BITS as i32)
            .with_int(0x4, 1);
        assert_eq!(package_parse(&mut p), Some((LEADER_AUTHORITY_BITS, 1)));
        assert_eq!(p.log, ["uint datamask 0x0", "int lobbytype 0x4"]);
    }

    #[test]
    fn a_failed_field_is_a_failed_parse() {
        let mut p = ScriptedPackager::new(&[false, true]);
        assert_eq!(package_parse(&mut p), None);
        assert_eq!(p.log, ["uint datamask 0x0"]);
        let mut p = ScriptedPackager::new(&[true, false]);
        assert_eq!(package_parse(&mut p), None);
    }

    fn run(
        sender: u64,
        parsed: Option<(u32, i32)>,
        leader: u64,
        gate: impl FnOnce(&ReliableDataInput) -> Decision,
    ) -> (Decision, bool, Option<i32>) {
        let ran = Cell::new(false);
        let asked = Cell::new(None);
        let d = reliable_data_filter(
            sender,
            || parsed,
            |lt| {
                asked.set(Some(lt));
                leader
            },
            gate,
            true,
            || ran.set(true),
        );
        (d, ran.get(), asked.get())
    }

    fn site(i: &ReliableDataInput) -> Decision {
        crate::protections::sites::reliable_data(i, &crate::protections::CountOnly)
    }

    #[test]
    fn a_non_leader_authority_bit_is_observed_but_reaches_the_original() {
        assert_eq!(
            run(MEMBER, Some((LEADER_AUTHORITY_BITS, 1)), LEADER, site),
            (Decision::Continue, true, Some(1))
        );
    }

    const HANDLER_RETURN: usize = 0x500;

    fn remove_from(return_to: usize) -> (u8, bool) {
        let ran = Cell::new(false);
        let r = member_remove_filter(return_to, HANDLER_RETURN, || {
            ran.set(true);
            1
        });
        (r, ran.get())
    }

    fn handlers_removal() -> (u8, bool) {
        remove_from(HANDLER_RETURN)
    }

    fn hosts_removal() -> (u8, bool) {
        remove_from(HANDLER_RETURN + 1)
    }

    fn message(gate: Decision, removal_hooked: bool, original: impl FnOnce()) {
        let _ = reliable_data_filter(
            MEMBER,
            || Some((LEADER_AUTHORITY_BITS, 0)),
            |_| LEADER,
            |_| gate,
            removal_hooked,
            original,
        );
    }

    fn during_message(gate: Decision, removal_hooked: bool) -> Vec<(u8, bool)> {
        let mut removals = Vec::new();
        message(gate, removal_hooked, || {
            removals.extend([hosts_removal(), handlers_removal()]);
        });
        removals
    }

    #[test]
    fn a_block_refuses_only_the_messages_one_removal() {
        assert_eq!(
            during_message(Decision::Block, true),
            [(1, true), (0, false)]
        );
    }

    #[test]
    fn a_passed_messages_removal_runs() {
        assert_eq!(
            during_message(Decision::Continue, true),
            [(1, true), (1, true)]
        );
    }

    #[test]
    fn a_refusal_left_behind_touches_no_other_removal() {
        message(Decision::Block, true, || {});
        assert_eq!(hosts_removal(), (1, true));
        assert_eq!(
            during_message(Decision::Continue, true),
            [(1, true), (1, true)]
        );
    }

    #[test]
    fn a_block_without_the_removal_hook_drops_the_message() {
        assert!(during_message(Decision::Block, false).is_empty());
        assert_eq!(hosts_removal(), (1, true));
    }

    #[test]
    fn another_threads_removal_is_not_refused() {
        message(Decision::Block, true, || {
            assert_eq!(
                std::thread::spawn(handlers_removal).join().unwrap(),
                (1, true)
            );
        });
    }

    #[test]
    fn a_failed_parse_reaches_the_original_without_a_lookup() {
        let mut seen = None;
        let (d, ran, asked) = run(MEMBER, None, LEADER, |i| {
            seen = Some(*i);
            site(i)
        });
        assert_eq!((d, ran, asked), (Decision::Continue, true, None));
        assert!(!seen.unwrap().parse_ok);
    }

    #[test]
    fn the_gate_sees_the_parsed_mask_and_the_live_leader() {
        let mut seen = None;
        let _ = run(MEMBER, Some((LEADER_AUTHORITY_BITS, 1)), LEADER, |i| {
            seen = Some(*i);
            Decision::Continue
        });
        assert_eq!(
            seen,
            Some(ReliableDataInput {
                parse_ok: true,
                datamask: LEADER_AUTHORITY_BITS,
                session_leader: LEADER,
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
