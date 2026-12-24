// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

pub mod addr;
pub mod anchors;
pub mod arxan;
pub mod build_detect;
pub mod campaign;
pub mod caps;
pub mod exceptions;
pub mod layout;
pub mod live;
pub mod memory;
pub mod netproto;
pub mod patches;
pub mod steam;

pub use addr::{Game, Rva};
pub use memory::{MappedImage, Memory, MemoryExt, Unreadable};
