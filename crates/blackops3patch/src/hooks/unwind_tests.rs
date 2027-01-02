// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, RtlLookupFunctionEntry, RtlVirtualUnwind, UNW_FLAG_NHANDLER,
};

#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

/// Where the stub's first call is, and how far it moved the stack pointer before it.
fn first_call(stub: usize) -> (usize, usize) {
    let (mut at, mut depth) = (0, 0);
    while at < 0x80 {
        // SAFETY: every stub is longer than the bytes read before its first call.
        let code = unsafe { ((stub + at) as *const [u8; 5]).read() };
        let (len, moved) = match code {
            [0xE8, ..] => return (at, depth),
            [0x50..=0x57, ..] => (1, 8),
            [0x41, 0x50..=0x57, ..] => (2, 8),
            [0x48, 0x83, 0xEC, n, _] => (4, usize::from(n)),
            [0x48 | 0x4C, 0x89, _, 0x24, _] => (5, 0),
            [0x48, 0x8D, _, 0x24, _] | [0x0F, 0x11, _, 0x24, _] => (5, 0),
            other => panic!("an instruction this test does not know: {other:x?} at {at:#x}"),
        };
        at += len;
        depth += moved;
    }
    panic!("no call");
}

/// The return address and the stack pointer a stack walk finds from `pc`, with `stack` below it.
fn caller_of(pc: usize, stack: &[usize]) -> (usize, usize) {
    let mut cx = AlignedContext(CONTEXT {
        Rip: pc as u64,
        Rsp: stack.as_ptr() as u64,
        ..CONTEXT::default()
    });
    let (mut base, mut handler, mut frame) = (0, core::ptr::null_mut(), 0);
    // SAFETY: `pc` is in this module, and `stack` is larger than any stub's frame.
    unsafe {
        let entry = RtlLookupFunctionEntry(pc as u64, &mut base, core::ptr::null_mut());
        assert!(!entry.is_null(), "no unwind data");
        RtlVirtualUnwind(
            UNW_FLAG_NHANDLER,
            base,
            pc as u64,
            entry,
            &mut cx.0,
            &mut handler,
            &mut frame,
            core::ptr::null_mut(),
        );
    }
    (cx.0.Rip as usize, cx.0.Rsp as usize)
}

#[test]
fn a_stack_walk_passes_through_every_stub_that_moves_the_stack() {
    use crate::game::{cinematic, lui_notify, sys_error_format};
    use crate::lua::{io_open, own_files};
    const CALL_LEN: usize = 5;
    for (name, stub, frame) in [
        (
            "hk_cg_parse_lui_notify",
            lui_notify::hk_cg_parse_lui_notify as *const () as usize,
            0x48,
        ),
        (
            "hk_client_command",
            cinematic::hk_client_command as *const () as usize,
            0x48,
        ),
        (
            "hk_hks_io_lines",
            io_open::hk_hks_io_lines as *const () as usize,
            0x48,
        ),
        (
            "hk_hks_profile_memory_stats",
            own_files::hk_hks_profile_memory_stats as *const () as usize,
            0x48,
        ),
        (
            "hk_hks_profile_graph_heap",
            own_files::hk_hks_profile_graph_heap as *const () as usize,
            0x48,
        ),
        (
            "hk_sys_error",
            sys_error_format::hk_sys_error as *const () as usize,
            0x68,
        ),
    ] {
        let (call, depth) = first_call(stub);
        assert_eq!(depth, frame, "{name}");
        let stack: [usize; 32] = core::array::from_fn(|i| 0x1000 + i);
        let caller = depth / size_of::<usize>();
        let want = (stack[caller], &raw const stack[caller + 1] as usize);
        for pc in [stub + call, stub + call + CALL_LEN] {
            assert_eq!(caller_of(pc, &stack), want, "{name}");
        }
    }
}
