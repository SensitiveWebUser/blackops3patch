// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, TryLockError};

use crate::{LineBuf, Timestamp, render_event};

pub const RECENT_MAX: usize = 12;
const WORDS: usize = 24;
pub const RECENT_BYTES: usize = WORDS * 8;

struct Slot {
    len: AtomicUsize,
    words: [AtomicU64; WORDS],
}

/// The last events, readable while a crash holds every lock.
pub struct Recent {
    slots: [Slot; RECENT_MAX],
    next: AtomicUsize,
    writer: Mutex<()>,
}

impl Default for Recent {
    fn default() -> Self {
        Self::new()
    }
}

impl Recent {
    pub const fn new() -> Self {
        Self {
            slots: [const {
                Slot {
                    len: AtomicUsize::new(0),
                    words: [const { AtomicU64::new(0) }; WORDS],
                }
            }; RECENT_MAX],
            next: AtomicUsize::new(0),
            writer: Mutex::new(()),
        }
    }

    pub fn push(&self, ts: Timestamp, tag: &str, args: fmt::Arguments<'_>) {
        let _one = match self.writer.try_lock() {
            Ok(g) => g,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        let mut line = LineBuf::<RECENT_BYTES>::new();
        render_event(&mut line, ts, tag, args);
        let n = self.next.load(Ordering::Relaxed);
        let Some(slot) = self.slots.get(n % RECENT_MAX) else {
            return;
        };
        slot.len.store(0, Ordering::Release);
        for (w, b) in slot.words.iter().zip(line.as_bytes().chunks(8)) {
            let mut whole = [0u8; 8];
            for (to, from) in whole.iter_mut().zip(b) {
                *to = *from;
            }
            w.store(u64::from_le_bytes(whole), Ordering::Relaxed);
        }
        slot.len.store(line.len(), Ordering::Release);
        self.next.store(n.wrapping_add(1), Ordering::Release);
    }

    /// Oldest first. Takes no lock and allocates nothing.
    pub fn each(&self, mut f: impl FnMut(&[u8])) {
        let next = self.next.load(Ordering::Acquire);
        for i in 0..RECENT_MAX {
            let Some(slot) = self.slots.get(next.wrapping_add(i) % RECENT_MAX) else {
                continue;
            };
            let len = slot.len.load(Ordering::Acquire).min(RECENT_BYTES);
            if len == 0 {
                continue;
            }
            let mut bytes = [0u8; RECENT_BYTES];
            for (to, w) in bytes.chunks_mut(8).zip(&slot.words) {
                to.copy_from_slice(&w.load(Ordering::Relaxed).to_le_bytes());
            }
            f(bytes.get(..len).unwrap_or_default());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(r: &Recent) -> Vec<String> {
        let mut out = Vec::new();
        r.each(|b| out.push(String::from_utf8(b.to_vec()).unwrap()));
        out
    }

    #[test]
    fn keeps_the_newest_events_oldest_first() {
        let r = Recent::new();
        assert!(all(&r).is_empty());
        for i in 0..RECENT_MAX + 3 {
            r.push(Timestamp::default(), "TEST", format_args!("event {i}"));
        }
        let got = all(&r);
        assert_eq!(got.len(), RECENT_MAX);
        assert!(got[0].ends_with("event 3"), "{}", got[0]);
        assert!(got[RECENT_MAX - 1].ends_with(&format!("event {}", RECENT_MAX + 2)));
    }

    #[test]
    fn an_over_long_event_is_cut_and_stays_text() {
        let r = Recent::new();
        r.push(
            Timestamp::default(),
            "TEST",
            format_args!("{}", "é".repeat(400)),
        );
        assert!(all(&r)[0].len() <= RECENT_BYTES);
    }

    #[test]
    fn a_held_writer_never_blocks_the_reader() {
        let r = Recent::new();
        r.push(Timestamp::default(), "TEST", format_args!("kept"));
        let _held = r.writer.lock().unwrap();
        r.push(Timestamp::default(), "TEST", format_args!("skipped"));
        assert_eq!(all(&r).len(), 1);
    }
}
