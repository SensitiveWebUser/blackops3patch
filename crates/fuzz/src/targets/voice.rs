// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use blackops3patch::net::voice::{packet_input, voice_filter};
use blackops3patch::protections::{CountWhileLogging, Decision, sites};
use game_data::layout::LOBBY_CLIENT_SLOTS;
use game_data::layout::voice_packet::{
    NUM_PACKETS, SIZE, SIZE_OF_VOICE_DATA, TALKER, VOICE_DATA, VOICE_DATA_CAP,
};

use crate::run::Target;

pub const VOICE: Target = Target {
    name: "voice",
    seeds: || {
        let packet = |lens: &[u8]| {
            let mut p = vec![0; VOICE_DATA];
            p[NUM_PACKETS] = lens.len() as u8;
            let total: u16 = lens.iter().map(|n| u16::from(*n)).sum();
            p[SIZE_OF_VOICE_DATA..][..2].copy_from_slice(&total.to_le_bytes());
            for n in lens {
                p.push(*n);
                p.resize(p.len() + usize::from(*n) - 1, 9);
            }
            p
        };
        vec![packet(&[5]), packet(&[20, 1, 30]), packet(&[239; 5])]
    },
    dict: &[],
    max_len: SIZE,
    gate_runs: 100_000,
    run: voice,
};

fn voice(b: &[u8]) {
    let mut p = [0; SIZE];
    p[..b.len()].copy_from_slice(b);
    let declared = usize::from(u16::from_le_bytes([
        p[SIZE_OF_VOICE_DATA],
        p[SIZE_OF_VOICE_DATA + 1],
    ]));
    let end = VOICE_DATA + declared.min(VOICE_DATA_CAP);
    let mut lengths = Vec::new();
    let mut at = VOICE_DATA;
    let mut inside = true;
    for _ in 0..p[NUM_PACKETS] {
        if at >= end || at + usize::from(p[at]) > end {
            inside = false;
            break;
        }
        lengths.push(p[at]);
        at += usize::from(p[at]);
    }
    let in_slots = usize::from(p[TALKER]) < LOBBY_CLIENT_SLOTS;
    let gate = sites::voice_packet(&packet_input(&p), &CountWhileLogging);
    assert_eq!(gate == Decision::Continue, inside && in_slots);
    for n in lengths {
        let mut decoded = false;
        let _ = voice_filter(
            u32::from(n),
            |i| sites::voice_subpacket(i, &CountWhileLogging),
            || decoded = true,
        );
        assert_eq!(decoded, n != 0, "the decoder is given length - 1");
    }
}
