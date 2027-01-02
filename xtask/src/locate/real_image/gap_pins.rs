// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::caps::{CONNECT_ADDRESS_BUF, USER_NAME_CAP};
use game_data::layout::presence::PARTY_SLOT_LEN;

use super::matcher::{Expect, imm, row};
use super::{as_u64, controls_miss, rows_hold};

fn rows(cap: u64, connect: u64, slot: u64) -> [Expect; 3] {
    [
        row(
            f!(LIVE_USER_GET_NAME),
            imm("cmp", cap),
            "the user-name copy's cap",
        ),
        row(
            f!(LOBBY_JOIN_SOURCE_IP),
            imm("mov", connect),
            "the saved connect address's size",
        ),
        row(
            f!(LIVE_PRESENCE_SERIALIZE),
            imm("imul", slot),
            "one presence party slot",
        ),
    ]
}

#[test]
fn gap_sizes_agree_with_the_image() {
    image_or_skip!(l, img);
    let (cap, connect, slot) = (
        u64::from(USER_NAME_CAP.unsigned_abs()),
        as_u64(CONNECT_ADDRESS_BUF),
        as_u64(PARTY_SLOT_LEN),
    );
    rows_hold(l, &img, &rows(cap, connect, slot), "gap size");
    for delta in [1u64.wrapping_neg(), 1] {
        let off = rows(
            cap.wrapping_add(delta),
            connect.wrapping_add(delta),
            slot.wrapping_add(delta),
        );
        controls_miss(l, &img, &off);
    }
}
