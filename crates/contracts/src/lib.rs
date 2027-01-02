// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

pub mod checklist;
pub mod conf;
pub mod crashlog;
pub mod exports;
pub mod files;
pub mod game_build;
pub mod mods_answers;
pub mod password;
pub mod protect;
pub mod sha256;
pub mod start;
#[cfg(any(test, feature = "test-support"))]
pub mod test_dir;
pub mod version;
