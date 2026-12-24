// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contracts::exports::PATCH_EXPORTS;
use contracts::files::{GAME_EXE, PROXY_MARKER};
use pe::Layout;
use pe::test_image::{Spec, build};

use crate::payload::Payload;

#[derive(Debug)]
pub struct TempDir(PathBuf);

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fresh(kind: &str, tag: &str) -> TempDir {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("bo3p-{kind}-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

pub fn tmpdir(tag: &str) -> TempDir {
    fresh("test", tag)
}

pub fn stub_game_dir(tag: &str) -> TempDir {
    let dir = fresh("game", tag);
    std::fs::write(dir.join(GAME_EXE), b"").unwrap();
    dir
}

pub fn data_path(game: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(contracts::files::data_dir(game)).unwrap();
    contracts::files::data_file(game, name)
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
