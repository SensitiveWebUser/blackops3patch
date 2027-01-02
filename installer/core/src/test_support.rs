// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};

use contracts::exports::PATCH_EXPORTS;
use contracts::files::{GAME_EXE, PROXY_MARKER};
pub use contracts::test_dir::TempDir;
use pe::Layout;
use pe::test_image::{Spec, build};

use crate::payload::Payload;

pub fn tmpdir(tag: &str) -> TempDir {
    TempDir::new(&format!("test-{tag}"))
}

pub fn stub_game_dir(tag: &str) -> TempDir {
    let dir = TempDir::new(&format!("game-{tag}"));
    std::fs::write(dir.join(GAME_EXE), b"").unwrap();
    dir
}

pub fn data_path(game: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(contracts::files::data_dir(game)).unwrap();
    contracts::files::data_file(game, name)
}

pub fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// False if no folder link can be made; anywhere but under Wine that panics.
pub fn folder_link(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(made || std::env::var_os("WINEPREFIX").is_some());
    if !made {
        eprintln!("skipped: no folder links here");
    }
    made
}

/// Another program reading `path` without sharing it, which lets go after a moment.
#[cfg(windows)]
pub fn held_briefly(path: &Path) -> std::thread::JoinHandle<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    let reader = options.read(true).share_mode(0).open(path).unwrap();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(200));
        drop(reader);
    })
}

#[cfg(unix)]
pub fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

pub fn dll_exporting(names: &[&str]) -> Vec<u8> {
    let pairs: Vec<(&str, u32)> = names
        .iter()
        .zip((0x1000u32..).step_by(0x10))
        .map(|(n, rva)| (*n, rva))
        .collect();
    build(&Spec::with_exports(&pairs), Layout::File).bytes
}

pub fn payload() -> &'static Payload {
    let mut proxy = b"MZ proxy build N ... ".to_vec();
    proxy.extend_from_slice(PROXY_MARKER);
    proxy.extend_from_slice(b"\0 ... ");
    Box::leak(Box::new(Payload {
        patch_dll: Box::leak(dll_exporting(&PATCH_EXPORTS).into_boxed_slice()),
        proxy_dll: Box::leak(proxy.into_boxed_slice()),
    }))
}
