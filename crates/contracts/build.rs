// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

include!("src/build_id.rs");

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/build_id.rs");
    println!("cargo:rerun-if-env-changed=BLACKOPS3PATCH_BUILD_ID");
    let given = std::env::var_os("BLACKOPS3PATCH_BUILD_ID").unwrap_or_default();
    let id = match given.to_str() {
        Some("") => "unknown",
        Some(id) if is_build_id(id) => id,
        _ => {
            eprintln!(
                "error: BLACKOPS3PATCH_BUILD_ID must be 12 lowercase hex digits of the commit, \
                 optionally followed by -dirty, or `unknown`"
            );
            std::process::exit(1);
        }
    };
    println!("cargo:rustc-env=BLACKOPS3PATCH_COMMIT={id}");
}
