// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

pub mod addrbook;
#[cfg(test)]
mod bench;
pub mod cpace;
pub mod geometry;
pub mod handshake;
pub mod hold;
pub mod keys;
pub mod limits;
pub mod mac;
pub mod path;
pub mod pool;
pub mod rate;
pub mod replay;
pub mod session;
pub mod slot;
pub mod trailer;
