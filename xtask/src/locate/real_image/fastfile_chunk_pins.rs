// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::anchors::{FASTFILE_CHUNK_PRODUCER, FASTFILE_CHUNK_READER, FASTFILE_LOADER};
use game_data::layout::fastfile_chunk::{
    BUFFER, JOB_PACKING, JOB_RING, JOB_SLOT, LEFT, RING, SLOT_STRIDE, SOURCE, STORED, UNPACKED,
};

use super::matcher::{Expect, Shows, call_target};
use super::{Image, check, function_insns, loaded, skip};

fn rows(delta: usize) -> Vec<Expect> {
    let unpack = ("FASTFILE_CHUNK_UNPACK", addr::FASTFILE_CHUNK_UNPACK);
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let via = |op, base, disp| Shows::Via {
        op,
        base,
        disp: disp + delta,
    };
    let buffer = usize::try_from(BUFFER).expect("a length");
    vec![
        row(unpack, via("QWORD", "rcx", JOB_SLOT), "the job's slot"),
        row(
            unpack,
            via("DWORD", "rdi", JOB_PACKING),
            "the job's packing",
        ),
        row(unpack, via("QWORD", "rbx", SOURCE), "where the chunk lies"),
        row(
            FASTFILE_CHUNK_PRODUCER,
            Shows::Imm {
                mnemonic: "add",
                imm: (usize::try_from(RING).expect("a length") + delta) as u64,
            },
            "the producer goes back to the ring's start this far in",
        ),
        row(
            FASTFILE_CHUNK_PRODUCER,
            Shows::Access {
                width: "QWORD",
                disp: 0x70 + JOB_RING + delta,
                imm: None,
            },
            "the producer gives the job the ring",
        ),
        row(unpack, via("DWORD", "rbx", STORED), "the stored length"),
        row(unpack, via("DWORD", "rbx", UNPACKED), "the unpacked length"),
        row(unpack, via("DWORD", "rbx", LEFT), "the length left to read"),
        row(
            unpack,
            Shows::Imm {
                mnemonic: "mov",
                imm: (buffer + delta) as u64,
            },
            "the capacity the game gives its own unpackers",
        ),
        row(
            FASTFILE_CHUNK_READER,
            Shows::Imm {
                mnemonic: "imul",
                imm: (SLOT_STRIDE + delta) as u64,
            },
            "the slot stride",
        ),
        row(
            FASTFILE_CHUNK_READER,
            Shows::Access {
                width: "DWORD",
                disp: LEFT + delta,
                imm: None,
            },
            "the reader takes the length left from the slot",
        ),
    ]
}

#[test]
fn fastfile_chunk_layout_agrees_with_the_unpacker_and_the_reader() {
    let Some(l) = loaded() else {
        skip();
        return;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    img.require_supported().expect("not the supported build");
    let bad = check(l, &img, &rows(0));
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let off = rows(1);
    assert_eq!(check(l, &img, &off).len(), off.len(), "a control matched");

    let base = img.image_base();
    let driver = function_insns(l, &img, FASTFILE_LOADER.1.0).expect("the driver");
    assert!(
        driver
            .iter()
            .any(|i| call_target(i, base) == Some(addr::FASTFILE_CHUNK_UNPACK.0)),
        "the driver does not call the unpacker"
    );
}
