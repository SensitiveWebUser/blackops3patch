// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::addr;
use game_data::caps::{CONNECT_ADDRESS_BUF, USER_NAME_CAP};
use game_data::layout::presence::PARTY_SLOT_LEN;

use super::matcher::{Expect, Shows};
use super::{Image, check, loaded, skip};

fn as_u64(v: usize) -> u64 {
    v as u64
}

fn rows(cap: u64, connect: u64, slot: u64) -> [Expect; 3] {
    [
        Expect {
            func: f!(LIVE_USER_GET_NAME),
            shows: Shows::Imm {
                mnemonic: "cmp",
                imm: cap,
            },
            proves: "the user-name copy's cap",
        },
        Expect {
            func: f!(LOBBY_JOIN_SOURCE_IP),
            shows: Shows::Imm {
                mnemonic: "mov",
                imm: connect,
            },
            proves: "the saved connect address's size",
        },
        Expect {
            func: f!(LIVE_PRESENCE_SERIALIZE),
            shows: Shows::Imm {
                mnemonic: "imul",
                imm: slot,
            },
            proves: "one presence party slot",
        },
    ]
}

#[test]
fn gap_sizes_agree_with_the_image() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let (cap, connect, slot) = (
        u64::from(USER_NAME_CAP.unsigned_abs()),
        as_u64(CONNECT_ADDRESS_BUF),
        as_u64(PARTY_SLOT_LEN),
    );
    let bad = check(l, &img, &rows(cap, connect, slot));
    assert!(
        bad.is_empty(),
        "{} rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    for delta in [1u64.wrapping_neg(), 1] {
        let off = rows(
            cap.wrapping_add(delta),
            connect.wrapping_add(delta),
            slot.wrapping_add(delta),
        );
        for c in &off {
            assert_eq!(
                check(l, &img, core::slice::from_ref(c)).len(),
                1,
                "an off-by-one control matched {}",
                c.func.0
            );
        }
    }
}
