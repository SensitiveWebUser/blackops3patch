// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let def = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("dsound.def");
    if let Err(e) = std::fs::write(&def, contracts::exports::dsound_module_definition()) {
        eprintln!("error: cannot write {}: {e}", def.display());
        std::process::exit(1);
    }
    let arg = match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("msvc") => format!("/DEF:{}", def.display()),
        _ => format!("-Wl,{}", def.display()),
    };
    println!("cargo:rustc-cdylib-link-arg={arg}");
}
