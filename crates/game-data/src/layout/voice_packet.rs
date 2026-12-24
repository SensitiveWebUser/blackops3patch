// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const SIZE: usize = 0x4C0;
pub const TALKER: usize = 4;
pub const SIZE_OF_VOICE_DATA: usize = 0xC;
pub const NUM_PACKETS: usize = 0xE;
pub const VOICE_DATA: usize = 0xF;
pub const VOICE_DATA_CAP: usize = 0x4AE;

const _: () = assert!(TALKER < SIZE_OF_VOICE_DATA);
const _: () = assert!(SIZE_OF_VOICE_DATA + 2 <= NUM_PACKETS);
const _: () = assert!(NUM_PACKETS < VOICE_DATA);
const _: () = assert!(VOICE_DATA + VOICE_DATA_CAP <= SIZE);
