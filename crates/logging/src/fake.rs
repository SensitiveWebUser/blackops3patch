// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{Clock, Sink, Timestamp};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

pub const TS: Timestamp = Timestamp {
    year: 2026,
    month: 11,
    day: 14,
    hour: 13,
    minute: 5,
    second: 22,
    millis: 123,
};

#[derive(Default, Debug)]
pub struct MemorySink {
    pub written: Vec<u8>,
    pub previous: Vec<u8>,
    pub rotations: u32,
    pub opens: u32,
    pub refused: u32,
    pub closes: u32,
    pub open: bool,
    pub fail_open: bool,
    pub fail_append: bool,
    pub fail_rotate: bool,
}

impl Sink for MemorySink {
    fn ensure_open(&mut self) -> std::io::Result<u64> {
        if self.fail_open {
            self.refused = self.refused.saturating_add(1);
            return Err(std::io::Error::other("MemorySink: open refused"));
        }
        if !self.open {
            self.opens = self.opens.saturating_add(1);
            self.open = true;
        }
        Ok(self.written.len() as u64)
    }

    fn append(&mut self, line: &[u8]) -> std::io::Result<()> {
        if !self.open {
            return Err(std::io::Error::other("MemorySink: not open"));
        }
        if self.fail_append {
            return Err(std::io::Error::other("MemorySink: append refused"));
        }
        self.written.extend_from_slice(line);
        Ok(())
    }

    fn rotate(&mut self) -> std::io::Result<()> {
        self.open = false;
        if self.fail_rotate {
            return Err(std::io::Error::other("MemorySink: rotate refused"));
        }
        self.rotations = self.rotations.saturating_add(1);
        self.previous = core::mem::take(&mut self.written);
        Ok(())
    }

    fn close(&mut self) {
        if self.open {
            self.closes = self.closes.saturating_add(1);
        }
        self.open = false;
    }

    fn missing(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct FakeClock {
    pub time: Timestamp,
    pub thread: u32,
}

impl Clock for FakeClock {
    fn now(&self) -> Timestamp {
        self.time
    }

    fn thread_id(&self) -> u32 {
        self.thread
    }
}

pub struct NullSink;

impl Sink for NullSink {
    fn ensure_open(&mut self) -> std::io::Result<u64> {
        Ok(0)
    }
    fn append(&mut self, line: &[u8]) -> std::io::Result<()> {
        std::hint::black_box(line);
        Ok(())
    }
    fn rotate(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    fn close(&mut self) {}
    fn missing(&self) -> bool {
        false
    }
}

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let p = std::env::temp_dir().join(format!(
            "blackops3patch-logging-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
