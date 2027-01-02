// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};

use crate::hooks::Hook;
use crate::protections::Decision;
use crate::protections::sites::ReliableAckInput;

pub type ExecuteClientMessageFn = unsafe extern "system" fn(*mut c_void, *mut c_void);
pub type DropClientFn = unsafe extern "system" fn(*mut c_void, *const c_char, bool, bool);

/// On Block, `clamp` then `drop`, without the original; on Continue, run `original`.
pub fn reliable_ack_filter(
    input: ReliableAckInput,
    gate: impl FnOnce(&ReliableAckInput) -> Decision,
    clamp: impl FnOnce(i32),
    drop: impl FnOnce(),
    original: impl FnOnce(),
) -> Decision {
    let d = gate(&input);
    match d {
        Decision::Continue => original(),
        Decision::Block => {
            clamp(input.sequence);
            drop();
        }
    }
    d
}

pub fn execute_client_message(
    fields: Option<ReliableAckInput>,
    gate: impl FnOnce(&ReliableAckInput) -> Decision,
    clamp: impl FnOnce(i32),
    drop: impl FnOnce(),
    original: impl FnOnce(),
) {
    match fields {
        None => original(),
        Some(input) => {
            let _ = reliable_ack_filter(input, gate, clamp, drop, original);
        }
    }
}

pub static EXECUTE_CLIENT_MESSAGE: Hook<ExecuteClientMessageFn> = Hook::new(
    "hkSV_ExecuteClientMessage",
    game_data::addr::SV_EXECUTE_CLIENT_MESSAGE,
)
.protective();

#[cfg(windows)]
pub use sys::hk_sv_execute_client_message;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::{game_fn, game_ptr};
    use crate::protections::{LiveTelemetry, sites};
    use game_data::addr;
    use game_data::layout::{CLIENT_RELIABLE_ACKNOWLEDGE, CLIENT_RELIABLE_SEQUENCE};

    /// # Safety
    /// A non-null `client` must be the game's live client record.
    unsafe fn read_fields(client: *mut c_void) -> Option<ReliableAckInput> {
        if client.is_null() {
            return None;
        }
        let at = |off: usize| client.cast::<u8>().wrapping_add(off).cast::<i32>();
        // SAFETY: the caller's live client record holds both fields.
        unsafe {
            Some(ReliableAckInput {
                sequence: at(CLIENT_RELIABLE_SEQUENCE).read_volatile(),
                acknowledge: at(CLIENT_RELIABLE_ACKNOWLEDGE).read_volatile(),
            })
        }
    }

    // NET-044: A client confirming commands you never sent.
    pub unsafe extern "system" fn hk_sv_execute_client_message(
        client: *mut c_void,
        msg: *mut c_void,
    ) {
        let Some(original) = EXECUTE_CLIENT_MESSAGE.original() else {
            return;
        };
        // SAFETY: the game's own argument.
        let fields = unsafe { read_fields(client) };
        let ack = client
            .cast::<u8>()
            .wrapping_add(CLIENT_RELIABLE_ACKNOWLEDGE)
            .cast::<i32>();
        execute_client_message(
            fields,
            |i| sites::client_reliable_ack(i, &LiveTelemetry),
            // SAFETY: only reached for a non-null client, whose field was read above.
            |s| unsafe { ack.write_volatile(s) },
            || {
                // SAFETY: the address has this signature, and both pointers are the game's own.
                unsafe {
                    if let (Some(drop), Some(reason)) = (
                        game_fn::<DropClientFn>(addr::SV_DROP_CLIENT),
                        game_ptr(addr::EXE_LOST_RELIABLE_COMMANDS),
                    ) {
                        drop(client, reason.as_ptr().cast(), true, true);
                    }
                }
            },
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(client, msg) },
        );
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use core::ptr::null_mut;
        use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

        static RUNS: AtomicU32 = AtomicU32::new(0);

        unsafe extern "system" fn run(_: *mut c_void, _: *mut c_void) {
            RUNS.fetch_add(1, Relaxed);
        }

        #[test]
        fn a_refused_acknowledge_is_written_back_and_the_message_dropped() {
            const SEQUENCE: i32 = 40;
            let _original = EXECUTE_CLIENT_MESSAGE.stand_in(run);
            for (acknowledge, after, runs) in [(SEQUENCE - 1, SEQUENCE - 1, 1), (41, SEQUENCE, 0)] {
                let mut client = vec![0i32; CLIENT_RELIABLE_ACKNOWLEDGE / 4 + 2];
                client[CLIENT_RELIABLE_SEQUENCE / 4] = SEQUENCE;
                client[CLIENT_RELIABLE_ACKNOWLEDGE / 4] = acknowledge;
                RUNS.store(0, Relaxed);
                // SAFETY: a client record that holds both fields; the stand-in reads nothing.
                unsafe { hk_sv_execute_client_message(client.as_mut_ptr().cast(), null_mut()) };
                let mut want = vec![0i32; client.len()];
                want[CLIENT_RELIABLE_SEQUENCE / 4] = SEQUENCE;
                want[CLIENT_RELIABLE_ACKNOWLEDGE / 4] = after;
                assert!(client == want, "{acknowledge}: only the field is written");
                assert_eq!(RUNS.load(Relaxed), runs, "{acknowledge}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::CountOnly;
    use crate::protections::sites;
    use core::cell::RefCell;

    fn run(sequence: i32, acknowledge: i32) -> (Decision, Vec<String>) {
        let log = RefCell::new(Vec::new());
        let d = reliable_ack_filter(
            ReliableAckInput {
                sequence,
                acknowledge,
            },
            |i| sites::client_reliable_ack(i, &CountOnly),
            |s| log.borrow_mut().push(format!("clamp {s}")),
            || log.borrow_mut().push("drop".to_string()),
            || log.borrow_mut().push("original".to_string()),
        );
        (d, log.into_inner())
    }

    fn hook(fields: Option<(i32, i32)>) -> Vec<String> {
        let log = RefCell::new(Vec::new());
        execute_client_message(
            fields.map(|(sequence, acknowledge)| ReliableAckInput {
                sequence,
                acknowledge,
            }),
            |i| {
                log.borrow_mut().push("gate".to_string());
                sites::client_reliable_ack(i, &CountOnly)
            },
            |s| log.borrow_mut().push(format!("clamp {s}")),
            || log.borrow_mut().push("drop".to_string()),
            || log.borrow_mut().push("original".to_string()),
        );
        log.into_inner()
    }

    #[test]
    fn a_null_client_reaches_the_original_ungated() {
        assert_eq!(hook(None), ["original"]);
    }

    #[test]
    fn the_hook_gates_a_client_once() {
        assert_eq!(hook(Some((100, 100))), ["gate", "original"]);
        assert_eq!(hook(Some((100, 101))), ["gate", "clamp 100", "drop"]);
    }

    #[test]
    fn a_trailing_ack_reaches_the_original() {
        assert_eq!(run(100, 100), (Decision::Continue, vec!["original".into()]));
        assert_eq!(run(100, 28), (Decision::Continue, vec!["original".into()]));
        assert_eq!(
            run(i32::MIN, i32::MAX),
            (Decision::Continue, vec!["original".into()])
        );
    }

    #[test]
    fn an_ack_ahead_is_clamped_then_dropped_without_the_original() {
        assert_eq!(
            run(100, 101),
            (
                Decision::Block,
                vec!["clamp 100".to_string(), "drop".to_string()]
            )
        );
        assert_eq!(
            run(5, i32::MAX),
            (
                Decision::Block,
                vec!["clamp 5".to_string(), "drop".to_string()]
            )
        );
    }
}
