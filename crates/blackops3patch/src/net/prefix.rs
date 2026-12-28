// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use game_data::layout::LOBBY_MSG_PAYLOAD_EXTENT;

use super::msg::LobbyMsgBuf;
use crate::hooks::Hook;
use crate::protections::Decision;

/// A failed original rejects without reading anything. `gate` sees only accepted messages, over a
/// `LobbyMsg` of our own holding a copy, so inspectors never advance the game's read position.
/// A Block is the original's own failure value, `false`.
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
        crate::net::auth::resolve::on_lobby_msg_write_live(msg_type);
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(lobby_msg, data, length, msg_type) }
    }

    // NET-036 to NET-040: Lobby messages are checked on a copy before the game reads them.
    pub unsafe extern "system" fn hk_prep_read_msg(lm: *mut c_void) -> u8 {
        let Some(original) = PREP_READ_MSG.original() else {
            return 0;
        };
        u8::from(prep_read_msg(
            // SAFETY: trampoline call with the game's own argument.
            || unsafe { original(lm) } != 0,
            // SAFETY: `lm` is the non-null LobbyMsg the original just accepted.
            || unsafe { crate::net::msg::read_payload(lm) },
            |msg_type, copy| {
                if !crate::net::auth::dedicated::read_allowed(msg_type) {
                    return crate::protections::Decision::Block;
                }
                super::super::scratch::with_thread_scratch(msg_type, &LiveTelemetry, |out| {
                    let packager = core::cell::RefCell::new(
                        crate::net::info_response::LivePackager::over(copy, out),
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{Call, FnPackager, put_i32};
    use core::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    #[test]
    fn no_prefix_on_the_wire() {
        let mut lm = LobbyMsgBuf::zeroed();
        let off = crate::net::msg::OFF_READCOUNT;
        lm.0[off..off + 4].copy_from_slice(&9u32.to_le_bytes());
        let copy: [u8; LOBBY_MSG_PAYLOAD_EXTENT] =
            lm.0[..LOBBY_MSG_PAYLOAD_EXTENT].try_into().unwrap();
        let seen = Cell::new(0u32);
        assert!(prep_read_msg(
            || true,
            || copy,
            |_, c| {
                seen.set(u32::from_le_bytes(c.0[off..off + 4].try_into().unwrap()));
                Decision::Continue
            }
        ));
        assert_eq!(seen.get(), 9, "no byte was read ahead of the game");
    }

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
        use crate::net::msg::{OFF_MSG_TYPE, OFF_READCOUNT};
        use crate::protections::CountOnly;
        use crate::protections::sites::{LobbyMsgInput, prep_read_msg as site};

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
