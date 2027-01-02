// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::path::PathBuf;

use contracts::files::{DEVDUMP_MARKER, PATCH_DLL, PROXY_DLL};

fn main() {
    println!("cargo:rerun-if-env-changed=BLACKOPS3PATCH_PAYLOAD_DIR");
    if std::env::var_os("CARGO_FEATURE_EMBED_PAYLOAD").is_none() {
        return;
    }
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let dir = match std::env::var_os("BLACKOPS3PATCH_PAYLOAD_DIR") {
        Some(d) => manifest.join(d),
        None => manifest.join("assets"),
    };
    let mut missing = Vec::new();
    for name in [PATCH_DLL, PROXY_DLL] {
        let path = dir.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() && m.len() > 0 => {}
            Ok(_) => missing.push(format!("{} (empty or not a file)", path.display())),
            Err(e) => missing.push(format!("{} ({e})", path.display())),
        }
    }
    if !missing.is_empty() {
        eprintln!(
            "error: feature `embed-payload` needs the staged DLLs, and these are missing:\n  {}\n\
             Run `cargo xtask dist` (or `./build --installer`), which builds, verifies and stages \
             them. Set BLACKOPS3PATCH_PAYLOAD_DIR to embed from somewhere else.",
            missing.join("\n  ")
        );
        std::process::exit(1);
    }
    let patch = dir.join(PATCH_DLL);
    let marked = |image: &[u8]| {
        let mut windows = image.windows(DEVDUMP_MARKER.len());
        windows.any(|w| w == DEVDUMP_MARKER)
    };
    match std::fs::read(&patch) {
        Ok(bytes) if !marked(&bytes) => {}
        Ok(_) => {
            eprintln!(
                "error: {} is a devdump build: it can dump the game's decrypted image \
                 and is never embedded in an installer. Run `cargo xtask dist` (or \
                 `./build --installer`) to stage release DLLs.",
                patch.display()
            );
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("error: reading {}: {e}", patch.display());
            std::process::exit(1);
        }
    }
    for (var, name) in [
        ("BLACKOPS3PATCH_PATCH_DLL_PATH", PATCH_DLL),
        ("BLACKOPS3PATCH_PROXY_DLL_PATH", PROXY_DLL),
    ] {
        println!("cargo:rustc-env={var}={}", dir.join(name).display());
    }
}
