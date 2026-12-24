// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::Path;

pub fn append(path: &Path, line: &str) {
    use std::io::Write;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn size(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|m| m.len())
}

pub fn truncate(path: &Path) {
    let _ = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp {
        dir: PathBuf,
        file: PathBuf,
    }

    impl core::ops::Deref for Temp {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.file
        }
    }

    impl AsRef<Path> for Temp {
        fn as_ref(&self) -> &Path {
            &self.file
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    fn temp(name: &str) -> Temp {
        let dir =
            std::env::temp_dir().join(format!("dsound-proxy-log-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("blackops3patch-dsound.log");
        Temp { dir, file }
    }

    #[test]
    fn append_creates_then_appends_bytes_verbatim() {
        let p = temp("append");
        assert_eq!(size(&p), None);
        append(&p, "one\r\n");
        append(&p, "two\r\n");
        assert_eq!(std::fs::read(&p).unwrap(), b"one\r\ntwo\r\n");
        assert_eq!(size(&p), Some(10));
    }

    #[test]
    fn truncate_empties_and_never_creates() {
        let p = temp("truncate");
        truncate(&p);
        assert!(!p.exists());
        append(&p, "x\r\n");
        truncate(&p);
        assert_eq!(size(&p), Some(0));
        append(&p, "y\r\n");
        assert_eq!(std::fs::read(&p).unwrap(), b"y\r\n");
    }

    #[test]
    fn failures_are_silent() {
        let p = Path::new("/nonexistent-dir-for-dsound-proxy-test/x.log");
        append(p, "x");
        truncate(p);
        assert_eq!(size(p), None);
    }
}
