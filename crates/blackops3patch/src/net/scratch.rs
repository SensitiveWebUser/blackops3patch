// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::ptr::NonNull;
use std::alloc::{Layout, alloc_zeroed};

use game_data::layout::{
    HOST_HEARTBEAT_SIZE, JOIN_PARTY_SIZE, LOBBY_STATE_GAME_BLOB, LOBBY_STATE_GAME_SIZE,
};

use crate::protections::net::lobby_inspect::{
    self, MESSAGE_TYPE_HOST_HEARTBEAT, MESSAGE_TYPE_JOIN_PARTY, MESSAGE_TYPE_LOBBY_STATE,
    MESSAGE_TYPE_LOBBY_STATE_GAME,
};
use crate::protections::{Decision, Telemetry};

const SIZE: usize = LOBBY_STATE_GAME_SIZE;
const ALIGN: usize = 16;

pub fn struct_for(msg_type: i32) -> Option<(usize, usize)> {
    match msg_type {
        MESSAGE_TYPE_JOIN_PARTY => Some((JOIN_PARTY_SIZE, JOIN_PARTY_SIZE)),
        MESSAGE_TYPE_LOBBY_STATE | MESSAGE_TYPE_LOBBY_STATE_GAME => {
            Some((LOBBY_STATE_GAME_SIZE, LOBBY_STATE_GAME_BLOB))
        }
        MESSAGE_TYPE_HOST_HEARTBEAT => Some((HOST_HEARTBEAT_SIZE, HOST_HEARTBEAT_SIZE)),
        _ => None,
    }
}

const _: () = assert!(
    JOIN_PARTY_SIZE <= SIZE && LOBBY_STATE_GAME_BLOB <= SIZE && HOST_HEARTBEAT_SIZE <= SIZE
);

pub struct Scratch(NonNull<u8>);

impl Scratch {
    pub fn alloc() -> Option<Self> {
        let layout = Layout::from_size_align(SIZE, ALIGN).ok()?;
        // SAFETY: `layout` has a non-zero size.
        NonNull::new(unsafe { alloc_zeroed(layout) }).map(Scratch)
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: from `alloc_zeroed` with SIZE bytes, never freed, unique through `&mut self`.
        unsafe { core::slice::from_raw_parts_mut(self.0.as_ptr(), SIZE) }
    }
}

/// A type without an inspector gets an empty struct and no buffer work. An unavailable buffer
/// refuses the message without calling `run`.
pub fn with_scratch(
    msg_type: i32,
    cell: &RefCell<Option<Scratch>>,
    alloc: impl FnOnce() -> Option<Scratch>,
    t: &impl Telemetry,
    run: impl FnOnce(&mut [u8]) -> Decision,
) -> Decision {
    let Some((len, zero)) = struct_for(msg_type) else {
        return run(&mut []);
    };
    let Ok(mut slot) = cell.try_borrow_mut() else {
        return lobby_inspect::uninspected(msg_type, t);
    };
    if slot.is_none() {
        *slot = alloc();
    }
    let Some(scratch) = slot.as_mut() else {
        return lobby_inspect::uninspected(msg_type, t);
    };
    let Some(out) = scratch.bytes().get_mut(..len) else {
        return lobby_inspect::uninspected(msg_type, t);
    };
    let Some(head) = out.get_mut(..zero) else {
        return lobby_inspect::uninspected(msg_type, t);
    };
    head.fill(0);
    run(out)
}

std::thread_local! {
    static THREAD_SCRATCH: RefCell<Option<Scratch>> = const { RefCell::new(None) };
}

pub fn with_thread_scratch(
    msg_type: i32,
    t: &impl Telemetry,
    run: impl FnOnce(&mut [u8]) -> Decision,
) -> Decision {
    if struct_for(msg_type).is_none() {
        return run(&mut []);
    }
    THREAD_SCRATCH
        .try_with(|cell| with_scratch(msg_type, cell, Scratch::alloc, t, run))
        .unwrap_or_else(|_| lobby_inspect::uninspected(msg_type, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{Call, FnPackager, put_i32};
    use crate::protections::sites::{LobbyMsgInput, prep_read_msg};
    use crate::protections::{CountOnly, LOG_PERIOD_MS, Telemetry};
    use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use logging::Level;
    use std::collections::VecDeque;

    fn slice_packager<'a>(
        out: &'a mut [u8],
        results: &[bool],
        ints: &[(usize, i32)],
    ) -> FnPackager<&'a mut [u8], impl FnMut(Call<'_>, &mut [u8]) -> bool> {
        let mut results: VecDeque<bool> = results.iter().copied().collect();
        let ints = ints.to_vec();
        FnPackager::new(out, move |c, out: &mut [u8]| {
            if matches!(c, Call::ArrayStart(_)) {
                return true;
            }
            let ok = results.pop_front().unwrap_or(false);
            if ok
                && let Call::Int(_, o) = c
                && let Some(&(_, v)) = ints.iter().find(|(at, _)| *at == o)
            {
                put_i32(out, o, v);
            }
            ok
        })
    }

    fn gate(
        cell: &RefCell<Option<Scratch>>,
        msg_type: i32,
        results: &[bool],
        ints: &[(usize, i32)],
    ) -> Decision {
        with_scratch(msg_type, cell, Scratch::alloc, &CountOnly, |out| {
            let p = RefCell::new(slice_packager(out, results, ints));
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                &CountOnly,
            )
        })
    }

    #[test]
    fn non_inspected_type_never_touches_the_buffer() {
        let cell = RefCell::new(None);
        for ty in [0, 1, 4, 5, 6, 8, 0xF, 0x11, 0x107, 0x110, -1] {
            for want in [Decision::Continue, Decision::Block] {
                let d = with_scratch(
                    ty,
                    &cell,
                    || panic!("{ty}: buffer created"),
                    &CountOnly,
                    |out| {
                        assert!(out.is_empty(), "{ty}: buffer handed out");
                        want
                    },
                );
                assert_eq!(d, want, "{ty}");
                assert!(cell.borrow().is_none(), "{ty}");
                let d = with_thread_scratch(ty, &CountOnly, |out| {
                    assert!(out.is_empty(), "{ty}: thread buffer handed out");
                    want
                });
                assert_eq!(d, want, "{ty}");
            }
        }
    }

    #[test]
    fn a_borrowed_buffer_still_refuses_an_out_of_range_type() {
        let cell = RefCell::new(Scratch::alloc());
        let _held = cell.borrow_mut();
        let d = with_scratch(
            0x107,
            &cell,
            || panic!("created while borrowed"),
            &CountOnly,
            |out| {
                assert!(
                    out.is_empty(),
                    "a type with no struct must not get a buffer"
                );
                let p = RefCell::new(slice_packager(out, &[], &[]));
                prep_read_msg(
                    &LobbyMsgInput {
                        msg_type: 0x107,
                        packager: &p,
                    },
                    &CountOnly,
                )
            },
        );
        assert_eq!(d, Decision::Block);
    }

    struct Capture(RefCell<Vec<String>>);
    impl Telemetry for Capture {
        fn now_ms(&self) -> u64 {
            static NOW: AtomicU64 = AtomicU64::new(1 << 40);
            NOW.fetch_add(LOG_PERIOD_MS * 2, Relaxed)
        }
        fn log(&self, _: Level, args: core::fmt::Arguments<'_>) {
            self.0.borrow_mut().push(args.to_string());
        }
    }

    #[test]
    fn a_taken_or_failed_buffer_drops_the_message() {
        let _serial = crate::protections::recording::serial();
        let owners = [
            (0x10, "NET-036"),
            (2, "NET-037"),
            (3, "NET-038"),
            (7, "NET-039"),
        ];
        let refused =
            |ty: i32, id: &str, cell: &RefCell<Option<Scratch>>, alloc: fn() -> Option<Scratch>| {
                let t = Capture(RefCell::new(Vec::new()));
                let d = with_scratch(ty, cell, alloc, &t, |_| panic!("{ty}: buffer handed out"));
                assert_eq!(d, Decision::Block, "{ty}");
                let want = format!("protect: {id} enforce: blocked class=inspector-unavailable ");
                let lines = t.0.borrow();
                assert_eq!(lines.len(), 1, "{ty}");
                assert!(lines[0].starts_with(&want), "{ty}: {}", lines[0]);
            };
        for (ty, id) in owners {
            assert!(struct_for(ty).is_some(), "{ty}");
            let cell = RefCell::new(None);
            refused(ty, id, &cell, || None);
            assert!(cell.borrow().is_none());
        }
        let cell = RefCell::new(Scratch::alloc());
        let _held = cell.borrow_mut();
        for (ty, id) in owners {
            refused(ty, id, &cell, || panic!("created again"));
        }
    }

    #[test]
    fn the_struct_is_sized_and_cleared_per_type() {
        let cell = RefCell::new(None);
        let seen = |ty| {
            let mut got = (0, true);
            let _ = with_scratch(ty, &cell, Scratch::alloc, &CountOnly, |out| {
                got = (
                    out.len(),
                    out[..LOBBY_STATE_GAME_BLOB.min(out.len())]
                        .iter()
                        .all(|&b| b == 0),
                );
                out.fill(0xAB);
                Decision::Continue
            });
            got
        };
        assert_eq!(seen(0x10), (JOIN_PARTY_SIZE, true));
        assert_eq!(seen(2), (LOBBY_STATE_GAME_SIZE, true));
        assert_eq!(seen(3), (LOBBY_STATE_GAME_SIZE, true));
        assert_eq!(seen(7), (HOST_HEARTBEAT_SIZE, true));
        assert_eq!(seen(0x10), (JOIN_PARTY_SIZE, true));
    }

    #[test]
    fn reuse_leaves_no_stale_data() {
        let cell = RefCell::new(None);
        let mut jp = vec![true; 20];
        jp.extend([false, true]);
        let mut jp2 = vec![true; 20];
        jp2.extend([true; 7]);
        jp2.extend([true; 7]);
        jp2.extend([false, true]);
        assert_eq!(gate(&cell, 0x10, &jp, &[(0x18, 19)]), Decision::Block);
        assert_eq!(gate(&cell, 0x10, &jp, &[]), Decision::Continue);
        assert_eq!(gate(&cell, 0x10, &jp2, &[(0x18, 2)]), Decision::Continue);
        assert_eq!(gate(&cell, 0x10, &jp, &[]), Decision::Continue);

        let mut ls = vec![true; 19];
        ls.extend([false, true, true, false]);
        ls.extend([true; 11]);
        ls.push(true);
        let mut refused = ls.clone();
        refused.push(false);
        ls.extend([false, false, true]);
        ls.extend([true; 6]);
        let mode1 = (0x14, 1);
        let mainmode = (0x8, 1);
        assert_eq!(
            gate(&cell, 3, &refused, &[mode1, mainmode, (0x5454, 217)]),
            Decision::Block
        );
        assert_eq!(gate(&cell, 3, &ls, &[mode1, mainmode]), Decision::Continue);
        assert_eq!(
            gate(&cell, 3, &ls, &[mode1, mainmode, (0x5454, 0)]),
            Decision::Continue
        );
        assert_eq!(gate(&cell, 0x10, &jp, &[]), Decision::Continue);
    }

    #[test]
    fn the_thread_buffer_is_sized_cleared_and_refuses_reentry() {
        for (ty, len) in [
            (0x10, JOIN_PARTY_SIZE),
            (3, LOBBY_STATE_GAME_SIZE),
            (7, HOST_HEARTBEAT_SIZE),
        ] {
            for _ in 0..2 {
                let d = with_thread_scratch(ty, &CountOnly, |out| {
                    assert_eq!(out.len(), len, "{ty}");
                    assert!(
                        out[..len.min(LOBBY_STATE_GAME_BLOB)]
                            .iter()
                            .all(|&b| b == 0)
                    );
                    out.fill(0xAB);
                    let inner = with_thread_scratch(ty, &CountOnly, |_| {
                        panic!("{ty}: buffer handed out twice")
                    });
                    assert_eq!(inner, Decision::Block, "{ty}: re-entry must refuse");
                    Decision::Continue
                });
                assert_eq!(d, Decision::Continue, "{ty}");
            }
        }
    }

    #[test]
    fn alloc_gives_a_zeroed_aligned_buffer() {
        let mut s = Scratch::alloc().expect("allocated");
        assert_eq!(s.0.as_ptr().align_offset(ALIGN), 0);
        assert!(s.bytes().iter().all(|&b| b == 0));
        assert_eq!(s.bytes().len(), SIZE);
    }
}
