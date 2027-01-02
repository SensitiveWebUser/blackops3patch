// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::anchors::{FASTFILE_CHUNK_PRODUCER, FASTFILE_CHUNK_READER, FASTFILE_LOADER};
use game_data::layout::fastfile_chunk::{
    BUFFER, JOB_PACKING, JOB_RING, JOB_SLOT, LEFT, RING, SLOT_STRIDE, SOURCE, STORED, UNPACKED,
};

use super::matcher::{Expect, access, calls_to, imm, row, via};
use super::{controls_miss, function_insns, rows_hold};

pub(super) fn rows(delta: usize) -> Vec<Expect> {
    let unpack = f!(FASTFILE_CHUNK_UNPACK);
    let shifted = |op, base, disp| via(op, base, disp + delta);
    let buffer = usize::try_from(BUFFER).expect("a length");
    vec![
        row(unpack, shifted("QWORD", "rcx", JOB_SLOT), "the job's slot"),
        row(
            unpack,
            shifted("DWORD", "rdi", JOB_PACKING),
            "the job's packing",
        ),
        row(
            unpack,
            shifted("QWORD", "rbx", SOURCE),
            "where the chunk lies",
        ),
        row(
            FASTFILE_CHUNK_PRODUCER,
            imm(
                "add",
                (usize::try_from(RING).expect("a length") + delta) as u64,
            ),
            "the producer goes back to the ring's start this far in",
        ),
        row(
            FASTFILE_CHUNK_PRODUCER,
            access("QWORD", 0x70 + JOB_RING + delta),
            "the producer gives the job the ring",
        ),
        row(unpack, shifted("DWORD", "rbx", STORED), "the stored length"),
        row(
            unpack,
            shifted("DWORD", "rbx", UNPACKED),
            "the unpacked length",
        ),
        row(
            unpack,
            shifted("DWORD", "rbx", LEFT),
            "the length left to read",
        ),
        row(
            unpack,
            imm("mov", (buffer + delta) as u64),
            "the capacity the game gives its own unpackers",
        ),
        row(
            FASTFILE_CHUNK_READER,
            imm("imul", (SLOT_STRIDE + delta) as u64),
            "the slot stride",
        ),
        row(
            FASTFILE_CHUNK_READER,
            access("DWORD", LEFT + delta),
            "the reader takes the length left from the slot",
        ),
    ]
}

#[test]
fn fastfile_chunk_layout_agrees_with_the_unpacker_and_the_reader() {
    image_or_skip!(l, img);
    rows_hold(l, &img, &rows(0), "fastfile chunk");
    controls_miss(l, &img, &rows(1));

    let base = img.image_base();
    let driver = function_insns(l, &img, FASTFILE_LOADER.1.0).expect("the driver");
    assert!(
        !calls_to(&driver, addr::FASTFILE_CHUNK_UNPACK, base).is_empty(),
        "the driver does not call the unpacker"
    );
}
