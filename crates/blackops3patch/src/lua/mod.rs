// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub mod ansi;
pub mod consent;
pub mod io_open;
pub mod io_popen;
pub mod loadlib;
pub mod mod_name;
pub mod open_url;
pub mod origin;
pub mod own_files;
pub mod require_loaders;

pub type LuaCFn = unsafe extern "system" fn(*mut core::ffi::c_void) -> i32;
