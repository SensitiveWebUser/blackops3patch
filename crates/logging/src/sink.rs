// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

pub struct FileSink {
    path: PathBuf,
    rotated: PathBuf,
    file: Option<File>,
}

impl FileSink {
    pub fn new(dir: &Path, file_name: &str, rotated_name: &str) -> Self {
        Self {
            path: dir.join(file_name),
            rotated: dir.join(rotated_name),
            file: None,
        }
    }

    fn open(path: &Path) -> io::Result<File> {
        OpenOptions::new().append(true).create(true).open(path)
    }
}

impl crate::Sink for FileSink {
    fn ensure_open(&mut self) -> io::Result<u64> {
        let f = match &mut self.file {
            Some(f) => f,
            slot @ None => slot.insert(Self::open(&self.path)?),
        };
        Ok(f.metadata()?.len())
    }

    fn append(&mut self, line: &[u8]) -> io::Result<()> {
        match &mut self.file {
            Some(f) => f.write_all(line),
            None => Err(io::Error::other("log not open")),
        }
    }

    /// Replaces the old log, even a read-only one. A missing file is not an error; any other
    /// failure is, and keeps the old log.
    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        let rename = || std::fs::rename(&self.path, &self.rotated);
        let moved = match rename() {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                let writable = std::fs::metadata(&self.path)?.permissions();
                std::fs::set_permissions(&self.rotated, writable)?;
                rename()
            }
            moved => moved,
        };
        match moved {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    fn close(&mut self) {
        self.file = None;
    }

    fn missing(&self) -> bool {
        let Some(_file) = &self.file else {
            return false;
        };
        #[cfg(windows)]
        if crate::os::delete_pending(_file) {
            return true;
        }
        std::fs::metadata(&self.path).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sink as _;
    use crate::fake::TempDir;

    fn sink(dir: &TempDir) -> FileSink {
        FileSink::new(dir.path(), "trace.log", "trace.log.1")
    }

    fn read(dir: &TempDir, name: &str) -> Option<Vec<u8>> {
        std::fs::read(dir.path().join(name)).ok()
    }

    #[test]
    fn the_file_is_created_in_the_given_directory_not_the_working_directory() {
        let dir = TempDir::new("create");
        let mut s = sink(&dir);
        assert_eq!(s.ensure_open().unwrap(), 0);
        s.append(b"one\r\n").unwrap();
        assert_eq!(read(&dir, "trace.log").unwrap(), b"one\r\n");
    }

    #[test]
    fn each_line_is_on_disk_as_soon_as_append_returns() {
        let dir = TempDir::new("flush");
        let mut s = sink(&dir);
        s.ensure_open().unwrap();
        s.append(b"a\r\n").unwrap();
        assert_eq!(read(&dir, "trace.log").unwrap(), b"a\r\n");
        s.append(b"b\r\n").unwrap();
        assert_eq!(read(&dir, "trace.log").unwrap(), b"a\r\nb\r\n");
    }

    #[test]
    fn reopening_appends_and_reports_the_existing_length() {
        let dir = TempDir::new("reopen");
        std::fs::write(dir.path().join("trace.log"), b"old session\r\n").unwrap();
        let mut s = sink(&dir);
        assert_eq!(s.ensure_open().unwrap(), 13);
        s.append(b"new\r\n").unwrap();
        s.close();
        assert_eq!(s.ensure_open().unwrap(), 18);
        assert_eq!(read(&dir, "trace.log").unwrap(), b"old session\r\nnew\r\n");
    }

    #[test]
    fn append_before_open_is_an_error_not_a_panic() {
        let dir = TempDir::new("closed");
        let mut s = sink(&dir);
        assert!(s.append(b"x").is_err());
        s.ensure_open().unwrap();
        s.close();
        assert!(s.append(b"x").is_err());
    }

    #[test]
    fn rotate_moves_the_log_to_dot_one_replacing_the_previous_one() {
        let dir = TempDir::new("rotate");
        std::fs::write(dir.path().join("trace.log.1"), b"ancient").unwrap();
        let mut s = sink(&dir);
        s.ensure_open().unwrap();
        s.append(b"current\r\n").unwrap();
        s.rotate().unwrap();
        assert_eq!(read(&dir, "trace.log.1").unwrap(), b"current\r\n");
        assert_eq!(read(&dir, "trace.log"), None);
        assert_eq!(s.ensure_open().unwrap(), 0);
        s.append(b"fresh\r\n").unwrap();
        assert_eq!(read(&dir, "trace.log").unwrap(), b"fresh\r\n");
    }

    #[test]
    fn a_log_that_cannot_be_moved_keeps_the_previous_one() {
        let dir = TempDir::new("rotate-blocked");
        let log = dir.path().join("trace.log");
        std::fs::write(dir.path().join("trace.log.1"), b"ancient").unwrap();
        #[cfg(windows)]
        let _held = {
            use std::os::windows::fs::OpenOptionsExt as _;
            use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
            std::fs::write(&log, b"current").unwrap();
            OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .open(&log)
                .unwrap()
        };
        #[cfg(not(windows))]
        std::fs::create_dir(&log).unwrap();
        assert!(sink(&dir).rotate().is_err());
        assert_eq!(read(&dir, "trace.log.1").unwrap(), b"ancient");
    }

    #[test]
    fn rotate_replaces_a_read_only_previous_log() {
        let dir = TempDir::new("rotate-read-only");
        let old = dir.path().join("trace.log.1");
        std::fs::write(&old, b"ancient").unwrap();
        let mut locked = std::fs::metadata(&old).unwrap().permissions();
        locked.set_readonly(true);
        std::fs::set_permissions(&old, locked).unwrap();
        let mut s = sink(&dir);
        s.ensure_open().unwrap();
        s.append(b"current\r\n").unwrap();
        s.rotate().unwrap();
        assert_eq!(read(&dir, "trace.log.1").unwrap(), b"current\r\n");
    }

    #[test]
    fn rotate_without_any_files_is_fine() {
        let dir = TempDir::new("rotate-empty");
        let mut s = sink(&dir);
        s.rotate().unwrap();
        assert_eq!(read(&dir, "trace.log.1"), None);
    }

    #[test]
    fn a_missing_directory_is_an_open_error() {
        let dir = TempDir::new("missing");
        let mut s = FileSink::new(&dir.path().join("nope"), "trace.log", "trace.log.1");
        assert!(s.ensure_open().is_err());
    }

    #[test]
    fn close_releases_the_file_so_the_user_can_delete_it() {
        let dir = TempDir::new("delete");
        let mut s = sink(&dir);
        s.ensure_open().unwrap();
        s.append(b"x\r\n").unwrap();
        s.close();
        std::fs::remove_file(dir.path().join("trace.log")).unwrap();
        assert_eq!(s.ensure_open().unwrap(), 0);
    }
}
