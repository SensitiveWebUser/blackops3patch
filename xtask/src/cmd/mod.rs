// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

mod bindings;
mod build;
mod check;
mod dist;
mod fuzz;
mod locate;
mod notices;
mod protections;
mod test;

pub(crate) use fuzz::{RUSTC_ENV as FUZZ_RUSTC_ENV, rustc as fuzz_rustc};
