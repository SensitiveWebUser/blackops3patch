// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Mutex, TryLockError};

use crate::{LineBuf, Timestamp, render_event};

const RECENT_MAX: usize = 12;
const WORDS: usize = 24;
pub const RECENT_BYTES: usize = WORDS * 8;

const LEN_BITS: u32 = 8;
const LEN_MASK: usize = (1 << LEN_BITS) - 1;
const _: () = assert!(RECENT_BYTES <= LEN_MASK);

struct Slot {
    state: AtomicUsize,
    words: [AtomicU64; WORDS],
}

impl Slot {
    /// `state` is 0 while the words change, else unique to the push that wrote them.
    fn write(&self, push: usize, line: &[u8]) {
        self.state.store(0, Ordering::Relaxed);
        fence(Ordering::Release);
        for (w, b) in self.words.iter().zip(line.chunks(8)) {
            let mut whole = [0u8; 8];
            for (to, from) in whole.iter_mut().zip(b) {
                *to = *from;
            }
            w.store(u64::from_le_bytes(whole), Ordering::Relaxed);
        }
        let state = push.wrapping_add(1) << LEN_BITS | line.len();
        self.state.store(state, Ordering::Release);
    }

    /// None for an empty slot or one that changed during the copy. Never waits or retries.
    fn read<'a>(&self, out: &'a mut [u8; RECENT_BYTES]) -> Option<&'a [u8]> {
        let state = self.state.load(Ordering::Acquire);
        if state == 0 {
            return None;
        }
        for (to, w) in out.as_chunks_mut::<8>().0.iter_mut().zip(&self.words) {
            *to = w.load(Ordering::Relaxed).to_le_bytes();
        }
        fence(Ordering::Acquire);
        if self.state.load(Ordering::Relaxed) != state {
            return None;
        }
        out.get(..state & LEN_MASK)
    }
}

pub(crate) struct Recent {
    slots: [Slot; RECENT_MAX],
    next: AtomicUsize,
    writer: Mutex<()>,
}

impl Recent {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [const {
                Slot {
                    state: AtomicUsize::new(0),
                    words: [const { AtomicU64::new(0) }; WORDS],
                }
            }; RECENT_MAX],
            next: AtomicUsize::new(0),
            writer: Mutex::new(()),
        }
    }

    pub(crate) fn push(&self, ts: Timestamp, tag: &str, args: fmt::Arguments<'_>) {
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
        slot.write(n, line.as_bytes());
        self.next.store(n.wrapping_add(1), Ordering::Release);
    }

    /// Oldest first. Takes no lock and allocates nothing.
    pub(crate) fn each(&self, mut f: impl FnMut(&[u8])) {
        let next = self.next.load(Ordering::Acquire);
        for i in 0..RECENT_MAX {
            let Some(slot) = self.slots.get(next.wrapping_add(i) % RECENT_MAX) else {
                continue;
            };
            if let Some(line) = slot.read(&mut [0; RECENT_BYTES]) {
                f(line);
            }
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
        let line = &all(&r)[0];
        assert!(line.starts_with("0000-00-00 00:00:00.000 TEST "), "{line}");
        assert!(line.ends_with("é..."), "{line}");
        assert!(line.len() > RECENT_BYTES - 2, "{}", line.len());
    }

    #[test]
    fn an_event_overwritten_while_it_is_read_is_skipped_not_mixed() {
        use core::sync::atomic::AtomicBool;
        let pushes = if cfg!(miri) { 100 } else { 50_000 };
        let r = Recent::new();
        let done = AtomicBool::new(false);
        std::thread::scope(|s| {
            s.spawn(|| {
                for i in 0..pushes {
                    let c = char::from(b'a' + (i % 26) as u8);
                    let text = c.to_string().repeat(20 + i % 100);
                    r.push(Timestamp::default(), "TEST", format_args!("{text}"));
                }
                done.store(true, Ordering::Relaxed);
            });
            while !done.load(Ordering::Relaxed) {
                r.each(|line| {
                    let line = core::str::from_utf8(line).unwrap();
                    let text = line.rsplit(' ').next().unwrap();
                    let c = text.chars().next().unwrap();
                    assert!(text.len() >= 20 && text.chars().all(|x| x == c), "{line}");
                });
            }
        });
        assert_eq!(all(&r).len(), RECENT_MAX);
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
