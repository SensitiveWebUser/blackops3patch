// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use contracts::files::{GAME_EXE, data_dir};

use crate::error::ErrorCode;

pub fn looks_like_game_dir(dir: &Path) -> bool {
    dir.join(GAME_EXE).is_file()
}

pub fn require_game_dir(dir: &Path) -> io::Result<()> {
    require_game_dir_as(dir, crate::running_elevated())
}

/// When `elevated`, also refuses a folder with a link anywhere in its path.
pub(crate) fn require_game_dir_as(dir: &Path, elevated: bool) -> io::Result<()> {
    if !looks_like_game_dir(dir) {
        return Err(ErrorCode::NotAGameDir.io(io::ErrorKind::NotFound));
    }
    if elevated && dir.ancestors().any(is_link) {
        return Err(ErrorCode::LinkedGameDir.io(io::ErrorKind::InvalidInput));
    }
    Ok(())
}

pub(crate) fn ensure_data_dir(dir: &Path) -> io::Result<PathBuf> {
    ensure_data_dir_as(dir, crate::running_elevated())
}

pub(crate) fn ensure_data_dir_as(dir: &Path, elevated: bool) -> io::Result<PathBuf> {
    let data = data_dir(dir);
    match fs::create_dir(&data) {
        Ok(()) => return Ok(data),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    if elevated && is_link(&data) {
        return Err(ErrorCode::LinkedGameDir.io(io::ErrorKind::InvalidInput));
    }
    Ok(data)
}

pub(crate) fn is_link(p: &Path) -> bool {
    if p.as_os_str().is_empty() {
        return false;
    }
    fs::symlink_metadata(p).map_or(true, |m| m.file_type().is_symlink())
}

pub(crate) fn not_found_ok<T>(r: io::Result<T>) -> io::Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub(crate) fn remove_entry(p: &Path) -> io::Result<()> {
    let Some(meta) = not_found_ok(fs::symlink_metadata(p))? else {
        return Ok(());
    };
    let kind = meta.file_type();
    if kind.is_dir() {
        fs::remove_dir_all(p)
    } else if kind.is_symlink() {
        fs::remove_file(p).or_else(|_| fs::remove_dir(p))
    } else {
        fs::remove_file(p)
    }
}

/// Whether it is ERROR_SHARING_VIOLATION or ERROR_LOCK_VIOLATION. Always false off Windows.
pub fn is_file_in_use(e: &io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

const PATIENCE: Duration = Duration::from_millis(1500);

/// Retries `op` while another program may be holding the file. Blocks: worker threads only.
pub(crate) fn patiently<T>(op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let held = |e: &io::Error| cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33));
    retry_while(held, PATIENCE, op)
}

/// `patiently` for a read the window waits for: only while the file is in use, and not for long.
pub(crate) fn briefly<T>(op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    retry_while(is_file_in_use, Duration::from_millis(500), op)
}

fn retry_while<T>(
    retry: impl Fn(&io::Error) -> bool,
    limit: Duration,
    mut op: impl FnMut() -> io::Result<T>,
) -> io::Result<T> {
    let start = Instant::now();
    loop {
        match op() {
            Err(e) if retry(&e) && start.elapsed() < limit => {
                std::thread::sleep(Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    #[test]
    fn retries_only_the_errors_asked_for_and_only_for_so_long() {
        let busy = |e: &io::Error| e.kind() == io::ErrorKind::WouldBlock;
        let fail = |kind| Err::<(), _>(io::Error::from(kind));
        let limit = Duration::from_millis(400);
        let mut calls = 0;
        let done = retry_while(busy, limit, || {
            calls += 1;
            if calls < 3 {
                fail(io::ErrorKind::WouldBlock)
            } else {
                Ok(())
            }
        });
        assert!(done.is_ok());
        assert_eq!(calls, 3);

        calls = 0;
        let e = retry_while(busy, limit, || {
            calls += 1;
            fail(io::ErrorKind::NotFound)
        });
        assert_eq!(e.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(calls, 1);

        let start = Instant::now();
        let e = retry_while(busy, limit, || fail(io::ErrorKind::WouldBlock));
        assert_eq!(e.unwrap_err().kind(), io::ErrorKind::WouldBlock);
        assert!(start.elapsed() >= limit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{folder_link, stub_game_dir, tmpdir};

    #[test]
    fn an_elevated_write_refuses_a_linked_folder() {
        let g = stub_game_dir("guard-linked-real");
        let base = tmpdir("guard-linked");
        let link = base.join("game");
        let parent_link = base.join("parent");
        if !folder_link(&g, &link) || !folder_link(g.parent().unwrap(), &parent_link) {
            return;
        }
        let via_parent = parent_link.join(g.file_name().unwrap());

        for linked in [&link, &via_parent] {
            let e = require_game_dir_as(linked, true).unwrap_err();
            assert_eq!(
                ErrorCode::from_io(&e),
                ErrorCode::LinkedGameDir,
                "{}",
                linked.display()
            );
            assert_eq!(ErrorCode::from_install_io(&e), ErrorCode::LinkedGameDir);
            require_game_dir_as(linked, false).unwrap();
        }
        require_game_dir_as(&g, true).unwrap();
        let e = require_game_dir_as(&base, true).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::NotAGameDir);
    }

    #[test]
    fn an_elevated_write_refuses_a_linked_patch_folder() {
        let g = stub_game_dir("guard-datalink");
        let elsewhere = tmpdir("guard-datalink-target");
        if !folder_link(&elsewhere, &data_dir(&g)) {
            return;
        }
        let e = ensure_data_dir_as(&g, true).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedGameDir);
        assert_eq!(ensure_data_dir_as(&g, false).unwrap(), data_dir(&g));
        let plain = stub_game_dir("guard-dataplain");
        assert_eq!(ensure_data_dir_as(&plain, true).unwrap(), data_dir(&plain));
        assert!(data_dir(&plain).is_dir());
        assert_eq!(ensure_data_dir_as(&plain, true).unwrap(), data_dir(&plain));
    }
}
