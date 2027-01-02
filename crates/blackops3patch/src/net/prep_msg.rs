// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use game_data::layout::LOBBY_MSG_PAYLOAD_EXTENT;

use super::msg::LobbyMsgBuf;
use crate::hooks::Hook;
use crate::protections::Decision;

/// Runs `original`, then asks `gate` about a copy of the accepted message: the game's own read
/// position must not move. False when either refuses.
pub fn prep_read_msg(
    original: impl FnOnce() -> bool,
    copy: impl FnOnce() -> [u8; LOBBY_MSG_PAYLOAD_EXTENT],
    gate: impl FnOnce(i32, &mut LobbyMsgBuf) -> Decision,
) -> bool {
    if !original() {
        return false;
    }
    let mut lm = LobbyMsgBuf::with_payload(&copy());
    let msg_type = lm.msg_type();
    gate(msg_type, &mut lm) == Decision::Continue
}

pub type PrepWriteMsgFn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32, i32) -> u8;
pub type PrepReadMsgFn = unsafe extern "system" fn(*mut c_void) -> u8;

pub static PREP_WRITE_MSG: Hook<PrepWriteMsgFn> = Hook::new(
    "hkLobbyMsgRW_PrepWriteMsg",
    game_data::addr::LOBBY_MSG_RW_PREP_WRITE_MSG,
)
.protective();
pub static PREP_READ_MSG: Hook<PrepReadMsgFn> = Hook::new(
    "hkLobbyMsgRW_PrepReadMsg",
    game_data::addr::LOBBY_MSG_RW_PREP_READ_MSG,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_prep_read_msg, hk_prep_write_msg};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::protections::LiveTelemetry;
    use crate::protections::once::LOBBY_MESSAGE;
    use game_data::netproto::msg_type::JOIN_PARTY;

    pub unsafe extern "system" fn hk_prep_write_msg(
        lobby_msg: *mut c_void,
        data: *mut c_void,
        length: i32,
        msg_type: i32,
    ) -> u8 {
        let Some(original) = PREP_WRITE_MSG.original() else {
            return 0;
        };
        LOBBY_MESSAGE.next();
        crate::net::auth::resolve::on_lobby_msg_write_live(msg_type);
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(lobby_msg, data, length, msg_type) }
    }

    pub unsafe extern "system" fn hk_prep_read_msg(lm: *mut c_void) -> u8 {
        let Some(original) = PREP_READ_MSG.original() else {
            return 0;
        };
        LOBBY_MESSAGE.next();
        u8::from(prep_read_msg(
            // SAFETY: trampoline call with the game's own argument.
            || unsafe { original(lm) } != 0,
            // SAFETY: `lm` is the non-null LobbyMsg the original just accepted.
            || unsafe { crate::net::msg::read_payload(lm) },
            |msg_type, copy| {
                if !crate::net::auth::dedicated::read_allowed(msg_type) {
                    return Decision::Block;
                }
                super::super::scratch::with_thread_scratch(msg_type, &LiveTelemetry, |out| {
                    let packager = core::cell::RefCell::new(
                        crate::net::packager::LivePackager::over(copy, out),
                    );
                    let decision = crate::protections::sites::prep_read_msg(
                        &crate::protections::sites::LobbyMsgInput {
                            msg_type,
                            packager: &packager,
                        },
                        &LiveTelemetry,
                    );
                    if msg_type == JOIN_PARTY && decision == Decision::Continue {
                        crate::net::vouch::on_party_live(&*packager.borrow());
                    }
                    decision
                })
            },
        ))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::protections::Telemetry as _;
        use crate::protections::recording::Recording;
        use core::ptr::null_mut;

        unsafe extern "system" fn refuse_read(_: *mut c_void) -> u8 {
            0
        }

        unsafe extern "system" fn refuse_write(
            _: *mut c_void,
            _: *mut c_void,
            _: i32,
            _: i32,
        ) -> u8 {
            0
        }

        #[test]
        fn each_message_is_counted_on_its_own() {
            let _read = PREP_READ_MSG.stand_in(refuse_read);
            let _write = PREP_WRITE_MSG.stand_in(refuse_write);
            let t = Recording::new();
            let acted = || {
                LOBBY_MESSAGE.of(&t).add_to_total();
                t.total()
            };
            assert_eq!((acted(), acted()), (1, 1));
            // SAFETY: a refused message is never read.
            assert_eq!(unsafe { hk_prep_read_msg(null_mut()) }, 0);
            assert_eq!(acted(), 2);
            // SAFETY: the stand-in reads none of its arguments.
            let written = unsafe { hk_prep_write_msg(null_mut(), null_mut(), 0, 0) };
            assert_eq!(written, 0);
            assert_eq!(acted(), 3);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{Call, FnPackager, put_i32};
    use core::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    #[test]
    fn prep_read_rejects_a_failed_original_without_reading() {
        assert!(!prep_read_msg(
            || false,
            || panic!("no copy"),
            |_, _| panic!("gate must not run")
        ));
    }

    #[test]
    fn prep_read_msg_gate_block_takes_existing_drop_path() {
        let mut copy = [0u8; LOBBY_MSG_PAYLOAD_EXTENT];
        copy[0x38..0x3C].copy_from_slice(&7i32.to_le_bytes());
        let seen = Cell::new(None);
        assert!(!prep_read_msg(
            || true,
            || copy,
            |ty, lm| {
                seen.set(Some((ty, lm.0[..LOBBY_MSG_PAYLOAD_EXTENT] == copy)));
                Decision::Block
            }
        ));
        assert_eq!(seen.get(), Some((7, true)));
        assert!(prep_read_msg(|| true, || copy, |_, _| Decision::Continue));
    }

    #[test]
    fn copy_is_used_real_readcount_untouched() {
        use crate::net::msg::OFF_MSG_TYPE;
        use crate::protections::CountOnly;
        use crate::protections::sites::{LobbyMsgInput, prep_read_msg as site};

        const OFF_READCOUNT: usize = core::mem::offset_of!(game_data::layout::MsgT, readcount);

        fn readcount(lm: &LobbyMsgBuf) -> u32 {
            u32::from_le_bytes(lm.0[OFF_READCOUNT..OFF_READCOUNT + 4].try_into().unwrap())
        }
        fn set_readcount(lm: &mut LobbyMsgBuf, rc: u32) {
            lm.0[OFF_READCOUNT..OFF_READCOUNT + 4].copy_from_slice(&rc.to_le_bytes());
        }

        let mut start = LobbyMsgBuf::zeroed();
        start.0[OFF_MSG_TYPE..OFF_MSG_TYPE + 4].copy_from_slice(&0x10i32.to_le_bytes());
        set_readcount(&mut start, 9);
        let real = RefCell::new(start);
        let copy_start = Cell::new(0u32);
        let copy_end = Cell::new(0u32);
        let run = |count: i32| {
            *real.borrow_mut() = start;
            prep_read_msg(
                || true,
                || {
                    real.borrow().0[..LOBBY_MSG_PAYLOAD_EXTENT]
                        .try_into()
                        .unwrap()
                },
                |ty, copy| {
                    copy_start.set(readcount(copy));
                    let mut results: VecDeque<bool> = [true; 27].into();
                    results.extend([false, true]);
                    let mut out = vec![0u8; game_data::layout::JOIN_PARTY_SIZE];
                    let reader = FnPackager::new(&mut out, |c, out: &mut [u8]| {
                        set_readcount(copy, readcount(copy) + 1);
                        if matches!(c, Call::ArrayStart(_)) {
                            return true;
                        }
                        let ok = results.pop_front().unwrap_or(false);
                        if ok && let Call::Int(_, 0x18) = c {
                            put_i32(out, 0x18, count);
                        }
                        ok
                    });
                    let cell = RefCell::new(reader);
                    let d = site(
                        &LobbyMsgInput {
                            msg_type: ty,
                            packager: &cell,
                        },
                        &CountOnly,
                    );
                    drop(cell);
                    copy_end.set(readcount(copy));
                    d
                },
            )
        };
        for (count, accepted) in [(19, false), (1, true)] {
            assert_eq!(run(count), accepted, "{count} members");
            assert_eq!(
                copy_start.get(),
                9,
                "the copy starts where the game's reader is"
            );
            assert!(copy_end.get() > 9, "the inspector read the copy");
            assert_eq!(*real.borrow(), start, "the real message is untouched");
        }
    }

    proptest::proptest! {
        #[test]
        fn prep_read_msg_never_panics(
            original: bool, block: bool,
            copy in proptest::collection::vec(proptest::num::u8::ANY, LOBBY_MSG_PAYLOAD_EXTENT),
        ) {
            let mut arr = [0u8; LOBBY_MSG_PAYLOAD_EXTENT];
            arr.copy_from_slice(&copy);
            let got = prep_read_msg(|| original, || arr, |_, _| {
                if block { Decision::Block } else { Decision::Continue }
            });
            proptest::prop_assert_eq!(got, original && !block);
        }
    }
}
