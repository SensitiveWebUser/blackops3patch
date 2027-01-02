// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;
use core::ptr::NonNull;
use std::alloc::{Layout, alloc_zeroed, dealloc};

use game_data::layout::{
    HOST_HEARTBEAT_SIZE, JOIN_PARTY_SIZE, LOBBY_STATE_GAME_BLOB, LOBBY_STATE_GAME_SIZE,
};
use game_data::netproto::msg_type;

use crate::protections::net::lobby_inspect;
use crate::protections::{Decision, Telemetry};

const SIZE: usize = LOBBY_STATE_GAME_SIZE;
const ALIGN: usize = 16;

pub fn struct_for(msg_type: i32) -> Option<(usize, usize)> {
    match msg_type {
        msg_type::JOIN_PARTY => Some((JOIN_PARTY_SIZE, JOIN_PARTY_SIZE)),
        msg_type::LOBBY_STATE | msg_type::LOBBY_STATE_GAME => {
            Some((LOBBY_STATE_GAME_SIZE, LOBBY_STATE_GAME_BLOB))
        }
        msg_type::HOST_HEARTBEAT => Some((HOST_HEARTBEAT_SIZE, HOST_HEARTBEAT_SIZE)),
        _ => None,
    }
}

const _: () = assert!(
    JOIN_PARTY_SIZE <= SIZE && LOBBY_STATE_GAME_BLOB <= SIZE && HOST_HEARTBEAT_SIZE <= SIZE
);

pub struct Scratch<const N: usize>(NonNull<u8>);

impl<const N: usize> Scratch<N> {
    fn layout() -> Option<Layout> {
        const { assert!(N != 0) };
        Layout::from_size_align(N, ALIGN).ok()
    }

    pub fn alloc() -> Option<Self> {
        // SAFETY: the layout has a non-zero size.
        NonNull::new(unsafe { alloc_zeroed(Self::layout()?) }).map(Scratch)
    }

    fn bytes(&mut self) -> &mut [u8; N] {
        // SAFETY: from `alloc_zeroed` with N bytes, freed only by value, unique through `&mut self`.
        unsafe { &mut *self.0.as_ptr().cast::<[u8; N]>() }
    }

    /// The only way to release the buffer: a drop leaks it.
    fn free(self) {
        if let Some(layout) = Self::layout() {
            // SAFETY: from `alloc_zeroed` with this layout, and taken by value, so freed once.
            unsafe { dealloc(self.0.as_ptr(), layout) };
        }
    }
}

pub type Lent<const N: usize> = Cell<Option<Scratch<N>>>;

/// Runs `run` with the buffer of `cell`, which is empty meanwhile: a nested call gets a buffer of
/// its own, and after a game call that never returns here the next one does. `None` without memory.
pub fn lend<const N: usize, R>(
    cell: &Lent<N>,
    alloc: impl FnOnce() -> Option<Scratch<N>>,
    run: impl FnOnce(&mut [u8; N]) -> R,
) -> Option<R> {
    let mut scratch = cell.take().or_else(alloc)?;
    let r = run(scratch.bytes());
    if let Some(nested) = cell.replace(Some(scratch)) {
        nested.free();
    }
    Some(r)
}

/// A type without an inspector gets an empty struct and no buffer work. An unavailable buffer
/// refuses the message without calling `run`.
pub fn with_scratch(
    msg_type: i32,
    cell: &Lent<SIZE>,
    alloc: impl FnOnce() -> Option<Scratch<SIZE>>,
    t: &impl Telemetry,
    run: impl FnOnce(&mut [u8]) -> Decision,
) -> Decision {
    let Some((len, zero)) = struct_for(msg_type) else {
        return run(&mut []);
    };
    lend(cell, alloc, |bytes| {
        let out = bytes.get_mut(..len)?;
        out.get_mut(..zero)?.fill(0);
        Some(run(out))
    })
    .flatten()
    .unwrap_or_else(|| lobby_inspect::uninspected(msg_type, t))
}

std::thread_local! {
    static THREAD_SCRATCH: Lent<SIZE> = const { Cell::new(None) };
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
    use crate::protections::CountOnly;
    use crate::protections::recording::{Recording, serial};
    use crate::protections::sites::{LobbyMsgInput, prep_read_msg};
    use core::cell::RefCell;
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

    fn unused(cell: &Lent<SIZE>) -> bool {
        cell.replace(None).is_none()
    }

    fn gate(cell: &Lent<SIZE>, msg_type: i32, results: &[bool], ints: &[(usize, i32)]) -> Decision {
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
        let cell = Cell::new(None);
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
                assert!(unused(&cell), "{ty}");
                let d = with_thread_scratch(ty, &CountOnly, |out| {
                    assert!(out.is_empty(), "{ty}: thread buffer handed out");
                    want
                });
                assert_eq!(d, want, "{ty}");
            }
        }
    }

    #[test]
    fn a_failed_buffer_drops_the_message() {
        let _serial = serial();
        let owners = [
            (0x10, "NET-036"),
            (2, "NET-037"),
            (3, "NET-038"),
            (7, "NET-039"),
        ];
        let refused =
            |ty: i32, id: &str, cell: &Lent<SIZE>, alloc: fn() -> Option<Scratch<SIZE>>| {
                let t = Recording::new();
                t.now.set(1 << 40);
                let d = with_scratch(ty, cell, alloc, &t, |_| panic!("{ty}: buffer handed out"));
                assert_eq!(d, Decision::Block, "{ty}");
                let want = format!("protect: {id} enforce: blocked class=inspector-unavailable ");
                let lines = t.lines();
                assert_eq!(lines.len(), 1, "{ty}");
                assert!(lines[0].starts_with(&want), "{ty}: {}", lines[0]);
            };
        for (ty, id) in owners {
            assert!(struct_for(ty).is_some(), "{ty}");
            let cell = Cell::new(None);
            refused(ty, id, &cell, || None);
            assert!(unused(&cell));
        }
    }

    #[test]
    fn the_struct_is_sized_and_cleared_per_type() {
        let cell = Cell::new(None);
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
        let cell = Cell::new(None);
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
    fn the_thread_buffer_is_sized_and_cleared_and_a_nested_message_gets_its_own() {
        for (ty, len) in [
            (0x10, JOIN_PARTY_SIZE),
            (3, LOBBY_STATE_GAME_SIZE),
            (7, HOST_HEARTBEAT_SIZE),
        ] {
            let clean = |out: &[u8]| {
                assert_eq!(out.len(), len, "{ty}");
                let head = &out[..len.min(LOBBY_STATE_GAME_BLOB)];
                assert!(head.iter().all(|&b| b == 0), "{ty}");
            };
            for want in [Decision::Continue, Decision::Block] {
                let d = with_thread_scratch(ty, &CountOnly, |out| {
                    clean(out);
                    out.fill(0xAB);
                    let inner = with_thread_scratch(ty, &CountOnly, |own| {
                        clean(own);
                        own.fill(0xCD);
                        want
                    });
                    assert_eq!(inner, want, "{ty}: the nested message is judged");
                    assert!(out.iter().all(|&b| b == 0xAB), "{ty}: shared buffer");
                    Decision::Continue
                });
                assert_eq!(d, Decision::Continue, "{ty}");
            }
        }
    }

    #[test]
    fn a_game_call_that_never_returns_leaves_the_next_messages_inspected() {
        for ty in [0x10, 2, 3, 7] {
            let cell = Cell::new(None);
            let _ = with_scratch(ty, &cell, Scratch::alloc, &CountOnly, |_| {
                let allocs = Cell::new(0);
                for want in [Decision::Continue, Decision::Block, Decision::Continue] {
                    let alloc = || {
                        allocs.set(allocs.get() + 1);
                        Scratch::alloc()
                    };
                    let d = with_scratch(ty, &cell, alloc, &CountOnly, |out| {
                        assert!(!out.is_empty(), "{ty}");
                        want
                    });
                    assert_eq!(d, want, "{ty}");
                }
                assert_eq!(allocs.get(), 1, "{ty}: one new buffer serves them all");
                Decision::Continue
            });
        }
    }

    #[test]
    fn alloc_gives_a_zeroed_aligned_buffer() {
        let mut s = Scratch::<SIZE>::alloc().expect("allocated");
        assert_eq!(s.0.as_ptr().align_offset(ALIGN), 0);
        assert!(s.bytes().iter().all(|&b| b == 0));
        s.free();
    }
}
