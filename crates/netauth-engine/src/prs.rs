// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, Ordering};
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

use contracts::conf::{PASSWORD_MAX, clean_value};
use netauth::cpace::Mode;
use zeroize::Zeroizing;

const CONFIGURE_RETRY: Duration = Duration::from_millis(10);

#[derive(Debug, PartialEq, Eq)]
pub enum Configure {
    Unchanged,
    Set { pw_gen: u32 },
    Cleared { pw_gen: u32 },
    Refused,
    Busy,
}

pub struct PrsCopy {
    pub pw_gen: u32,
    pub mode: Mode,
    pub bytes: Zeroizing<[u8; PASSWORD_MAX]>,
    pub len: usize,
}

impl PrsCopy {
    pub fn prs(&self) -> &[u8] {
        self.bytes.get(..self.len).unwrap_or_default()
    }
}

impl fmt::Debug for PrsCopy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PrsCopy")
            .field("pw_gen", &self.pw_gen)
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

struct Gen {
    pw_gen: u32,
    at_ms: u64,
    prs: Zeroizing<Vec<u8>>,
}

impl Gen {
    fn initial() -> Self {
        Self {
            pw_gen: 0,
            at_ms: 0,
            prs: Zeroizing::new(Vec::new()),
        }
    }

    fn copy(&self) -> PrsCopy {
        let mut bytes = Zeroizing::new([0u8; PASSWORD_MAX]);
        let len = self.prs.len().min(PASSWORD_MAX);
        if let (Some(dst), Some(src)) = (bytes.get_mut(..len), self.prs.get(..len)) {
            dst.copy_from_slice(src);
        }
        PrsCopy {
            pw_gen: self.pw_gen,
            mode: if len == 0 {
                Mode::NoPassword
            } else {
                Mode::Password
            },
            bytes,
            len,
        }
    }
}

struct Inner {
    cur: Option<Gen>,
    prev: Option<Gen>,
    next_gen: u32,
}

impl Inner {
    fn current(&self) -> PrsCopy {
        self.cur
            .as_ref()
            .map_or_else(|| Gen::initial().copy(), Gen::copy)
    }

    fn by_gen(&self, pw_gen: u32) -> Option<PrsCopy> {
        match self.cur.as_ref() {
            Some(c) if c.pw_gen == pw_gen => return Some(c.copy()),
            None if pw_gen == 0 => return Some(Gen::initial().copy()),
            _ => {}
        }
        self.prev
            .as_ref()
            .filter(|p| p.pw_gen == pw_gen)
            .map(Gen::copy)
    }
}

pub struct PrsState {
    inner: RwLock<Inner>,
    unavailable: AtomicBool,
    has_password: AtomicBool,
}

impl PrsState {
    pub const fn new() -> Self {
        Self {
            inner: RwLock::new(Inner {
                cur: None,
                prev: None,
                next_gen: 1,
            }),
            unavailable: AtomicBool::new(false),
            has_password: AtomicBool::new(false),
        }
    }

    pub fn configure(&self, pw: &[u8], now_ms: u64) -> Configure {
        if self.is_unavailable() {
            return Configure::Refused;
        }
        let prs = clean_value(pw, PASSWORD_MAX);
        let mut bytes = Zeroizing::new(Vec::with_capacity(prs.len()));
        bytes.extend_from_slice(prs);
        let Some(mut inner) = self.try_write_bounded() else {
            return Configure::Busy;
        };
        if self.is_unavailable() {
            return Configure::Refused;
        }
        let current: &[u8] = inner.cur.as_ref().map_or(&[], |c| &c.prs);
        if current == prs {
            return Configure::Unchanged;
        }
        let pw_gen = inner.next_gen;
        let Some(next_gen) = pw_gen.checked_add(1) else {
            return Configure::Refused;
        };
        let new = Gen {
            pw_gen,
            at_ms: now_ms,
            prs: bytes,
        };
        let old = inner.cur.replace(new).unwrap_or_else(Gen::initial);
        inner.prev = Some(old);
        inner.next_gen = next_gen;
        self.has_password.store(!prs.is_empty(), Ordering::Release);
        if prs.is_empty() {
            Configure::Cleared { pw_gen }
        } else {
            Configure::Set { pw_gen }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn current(&self) -> Option<PrsCopy> {
        self.try_read().map(|i| i.current())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn by_gen(&self, pw_gen: u32) -> Option<PrsCopy> {
        self.try_read()?.by_gen(pw_gen)
    }

    /// The remembered generation if it is still kept (`true`), else the current one, from one
    /// read: `None` means the lock is busy, never that the generation is gone.
    pub fn remembered_or_current(&self, remembered: Option<u32>) -> Option<(PrsCopy, bool)> {
        let inner = self.try_read()?;
        let kept = remembered.and_then(|g| inner.by_gen(g));
        let is_remembered = kept.is_some();
        Some((kept.unwrap_or_else(|| inner.current()), is_remembered))
    }

    pub fn has_password(&self) -> bool {
        !self.is_unavailable() && self.has_password.load(Ordering::Acquire)
    }

    pub fn mark_unavailable(&self) {
        crate::locks::may_block();
        self.unavailable.store(true, Ordering::Release);
        self.has_password.store(false, Ordering::Release);
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        inner.cur = None;
        inner.prev = None;
    }

    /// Calls `set` with the previous, then the current generation and their change times. Returns
    /// the current one, or `None` to retry later. Call it with the session table's lock held.
    pub fn sync_sessions(&self, mut set: impl FnMut(u32, u64)) -> Option<u32> {
        let inner = self.try_read()?;
        if let Some(p) = &inner.prev {
            set(p.pw_gen, p.at_ms);
        }
        let (pw_gen, at_ms) = inner.cur.as_ref().map_or((0, 0), |c| (c.pw_gen, c.at_ms));
        set(pw_gen, at_ms);
        Some(pw_gen)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn hold_for_test(&self) -> impl Sized + '_ {
        self.inner.write().unwrap_or_else(PoisonError::into_inner)
    }

    fn is_unavailable(&self) -> bool {
        self.unavailable.load(Ordering::Acquire)
    }

    fn try_read(&self) -> Option<RwLockReadGuard<'_, Inner>> {
        if self.is_unavailable() {
            return None;
        }
        crate::locks::tolerate(self.inner.try_read())
    }

    fn try_write_bounded(&self) -> Option<RwLockWriteGuard<'_, Inner>> {
        crate::locks::may_block();
        let start = Instant::now();
        loop {
            match crate::locks::tolerate(self.inner.try_write()) {
                Some(g) => return Some(g),
                None if start.elapsed() < CONFIGURE_RETRY => std::thread::yield_now(),
                None => return None,
            }
        }
    }
}

impl Default for PrsState {
    fn default() -> Self {
        Self::new()
    }
}

pub static PRS: PrsState = PrsState::new();

#[cfg(test)]
mod tests {
    use super::*;

    fn set(pw_gen: u32) -> Configure {
        Configure::Set { pw_gen }
    }

    fn cur(s: &PrsState) -> PrsCopy {
        s.current().expect("uncontended")
    }

    #[test]
    fn no_password_is_mode_0_gen_0() {
        let s = PrsState::new();
        let c = cur(&s);
        assert_eq!((c.pw_gen, c.mode, c.prs()), (0, Mode::NoPassword, &b""[..]));
        assert!(!s.has_password());
        assert!(s.by_gen(0).is_some());
        assert!(s.by_gen(1).is_none());
    }

    #[test]
    fn set_makes_old_current_previous() {
        let s = PrsState::new();
        assert_eq!(s.configure(b"alpha", 10), set(1));
        assert!(s.has_password());
        let c = cur(&s);
        assert_eq!(
            (c.pw_gen, c.mode, c.prs()),
            (1, Mode::Password, &b"alpha"[..])
        );
        let p = s.by_gen(0).expect("generation 0 is now the previous one");
        assert_eq!((p.mode, p.prs()), (Mode::NoPassword, &b""[..]));

        assert_eq!(s.configure(b"beta", 20), set(2));
        assert_eq!(cur(&s).prs(), b"beta");
        assert_eq!(s.by_gen(1).expect("previous").prs(), b"alpha");
    }

    #[test]
    fn by_gen_returns_current_and_previous_only() {
        let s = PrsState::new();
        s.configure(b"a", 1);
        s.configure(b"b", 2);
        assert_eq!(s.by_gen(2).map(|c| c.pw_gen), Some(2));
        assert_eq!(s.by_gen(1).map(|c| c.pw_gen), Some(1));
        for g in [0, 3, u32::MAX] {
            assert!(s.by_gen(g).is_none(), "generation {g}");
        }
    }

    #[test]
    fn third_change_drops_oldest() {
        let s = PrsState::new();
        s.configure(b"a", 1);
        s.configure(b"b", 2);
        assert_eq!(s.configure(b"c", 3), set(3));
        assert!(s.by_gen(0).is_none());
        assert!(s.by_gen(1).is_none());
        assert_eq!(s.by_gen(2).expect("previous").prs(), b"b");
        assert_eq!(s.by_gen(3).expect("current").prs(), b"c");
    }

    #[test]
    fn clear_is_a_generation() {
        let s = PrsState::new();
        s.configure(b"a", 1);
        assert_eq!(s.configure(b"", 2), Configure::Cleared { pw_gen: 2 });
        assert!(!s.has_password());
        let c = cur(&s);
        assert_eq!((c.pw_gen, c.mode, c.len), (2, Mode::NoPassword, 0));
        assert_eq!(s.by_gen(1).expect("previous").prs(), b"a");
        assert_eq!(s.configure(b"", 3), Configure::Unchanged);
        assert_eq!(s.configure(b" \t", 3), Configure::Unchanged);
    }

    #[test]
    fn same_bytes_unchanged() {
        let s = PrsState::new();
        assert_eq!(s.configure(b"", 1), Configure::Unchanged);
        assert_eq!(s.configure(b"pw", 2), set(1));
        assert_eq!(s.configure(b"pw", 3), Configure::Unchanged);
        assert_eq!(s.configure(b"  pw\r\n", 4), Configure::Unchanged);
        assert_eq!(cur(&s).pw_gen, 1);
        assert_eq!(
            s.by_gen(0).map(|c| c.mode),
            Some(Mode::NoPassword),
            "an unchanged call does not rotate"
        );
        assert_eq!(s.configure(b"PW", 5), set(2));
    }

    #[test]
    fn whitespace_and_nul_rules_as_before() {
        let s = PrsState::new();
        s.configure(b" \t pw word \x0b\x0c\r\n", 1);
        assert_eq!(cur(&s).prs(), b"pw word", "outer trim only");
        s.configure(b" pw \0 tail", 2);
        assert_eq!(cur(&s).prs(), b"pw", "cut at NUL, then trimmed");
        s.configure(b"\0pw", 3);
        assert_eq!(cur(&s).mode, Mode::NoPassword, "a leading NUL is empty");
        s.configure("\u{a0}x".as_bytes(), 4);
        assert_eq!(cur(&s).prs(), "\u{a0}x".as_bytes());

        let long = [b'a'; PASSWORD_MAX + 7];
        s.configure(&long, 5);
        let c = cur(&s);
        assert_eq!(c.len, PASSWORD_MAX, "capped");
        assert!(c.prs().iter().all(|&b| b == b'a'));
        let mut padded = vec![b' '; 5];
        padded.extend_from_slice(&[b'b'; PASSWORD_MAX]);
        s.configure(&padded, 6);
        assert_eq!(cur(&s).len, PASSWORD_MAX);
        assert!(cur(&s).prs().iter().all(|&b| b == b'b'));
    }

    #[test]
    fn unavailable_refuses_configure() {
        let s = PrsState::new();
        s.configure(b"a", 1);
        s.configure(b"b", 2);
        s.mark_unavailable();
        assert!(s.current().is_none());
        assert!(s.by_gen(1).is_none() && s.by_gen(2).is_none());
        assert!(!s.has_password());
        assert_eq!(s.configure(b"c", 3), Configure::Refused);
        assert_eq!(s.configure(b"", 3), Configure::Refused);
        assert!(s.current().is_none());
        let inner = s.inner.read().unwrap_or_else(PoisonError::into_inner);
        assert!(inner.cur.is_none() && inner.prev.is_none());
    }

    #[test]
    fn copy_debug_redacted() {
        let s = PrsState::new();
        s.configure(b"hunter2-secret", 1);
        let c = cur(&s);
        let shown = format!("{c:?}");
        assert!(!shown.contains("hunter2"), "{}", shown.len());
        assert!(!shown.contains("104, 117"), "no byte list");
        assert!(shown.contains("pw_gen: 1"));
        assert_eq!(
            format!("{:?}", Configure::Set { pw_gen: 1 }),
            "Set { pw_gen: 1 }"
        );
    }

    #[test]
    fn configure_never_blocks_readers() {
        let s = PrsState::new();
        s.configure(b"a", 1);
        let held = s.inner.read().unwrap_or_else(PoisonError::into_inner);
        let t = Instant::now();
        let r = s.configure(b"b", 2);
        let took = t.elapsed();
        assert_eq!(r, Configure::Busy, "busy, not refused: the caller retries");
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert_eq!(s.current().map(|c| c.pw_gen), Some(1));
        drop(held);
        assert_eq!(s.configure(b"b", 3), set(2));

        let w = s.inner.write().unwrap_or_else(PoisonError::into_inner);
        assert!(s.current().is_none());
        assert!(s.by_gen(2).is_none());
        drop(w);
    }

    #[test]
    fn a_remembered_generation_is_never_swapped_for_the_current_one_when_busy() {
        let s = PrsState::new();
        s.configure(b"old", 1);
        s.configure(b"new", 2);
        let pick = |g| s.remembered_or_current(g).map(|(c, kept)| (c.pw_gen, kept));
        assert_eq!(pick(Some(1)), Some((1, true)));
        assert_eq!(pick(Some(0)), Some((2, false)));
        assert_eq!(pick(None), Some((2, false)));
        let done = AtomicBool::new(false);
        std::thread::scope(|t| {
            t.spawn(|| {
                while !done.load(Ordering::Acquire) {
                    drop(s.hold_for_test());
                    std::hint::spin_loop();
                }
            });
            let (mut busy, mut read, mut swapped) = (0, 0, 0);
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(500)
                || ((busy == 0 || read == 0) && start.elapsed() < Duration::from_secs(30))
            {
                match pick(Some(1)) {
                    None => busy += 1,
                    Some((1, true)) => read += 1,
                    Some(_) => swapped += 1,
                }
            }
            done.store(true, Ordering::Release);
            assert_eq!(swapped, 0);
            assert!(busy > 0 && read > 0, "{busy} {read}");
        });
    }

    #[test]
    fn copy_is_independent_of_later_changes() {
        let s = PrsState::new();
        s.configure(b"first", 1);
        let c = cur(&s);
        s.configure(b"second", 2);
        s.configure(b"third", 3);
        assert_eq!(c.prs(), b"first");
    }

    #[test]
    fn sync_replays_previous_then_current_with_change_times() {
        let s = PrsState::new();
        let mut k = Vec::new();
        assert!(s.sync_sessions(|g, at| k.push((g, at))).is_some());
        assert_eq!(k, [(0, 0)]);

        s.configure(b"a", 100);
        let mut k = Vec::new();
        assert!(s.sync_sessions(|g, at| k.push((g, at))).is_some());
        assert_eq!(k, [(0, 0), (1, 100)]);

        s.configure(b"", 250);
        s.configure(b"b", 400);
        let mut k = Vec::new();
        assert!(s.sync_sessions(|g, at| k.push((g, at))).is_some());
        assert_eq!(k, [(2, 250), (3, 400)]);

        let held = s.inner.write().unwrap_or_else(PoisonError::into_inner);
        let mut k = Vec::new();
        assert!(s.sync_sessions(|g, at| k.push((g, at))).is_none());
        assert!(k.is_empty());
        drop(held);

        s.mark_unavailable();
        let mut k = Vec::new();
        assert!(s.sync_sessions(|g, at| k.push((g, at))).is_none());
        assert!(k.is_empty());
    }

    #[test]
    fn sync_into_the_session_table_is_repeatable() {
        use netauth::handshake::Established;
        use netauth::session::{Kind, SessionTable};

        const PEER: u64 = 0x0110_0001_0000_0042;
        const STRANGER: u64 = 0x0110_0001_0000_0043;
        let est = Established::for_test(PEER, 7, 9, [1, 2, 3, 4].map(|b| [b; 16]));

        let s = PrsState::new();
        let mut t = SessionTable::new();
        s.configure(b"a", 5);
        assert!(s.sync_sessions(|g, at| t.set_password_gen(g, at)).is_some());
        t.install(est, 1, Kind::Member, 6).expect("installed");
        assert_eq!(t.remembered_gen(PEER, 7), Some(1));
        assert_eq!(t.remembered_gen(STRANGER, 7), None);

        assert!(s.sync_sessions(|g, at| t.set_password_gen(g, at)).is_some());
        assert!(s.sync_sessions(|g, at| t.set_password_gen(g, at)).is_some());
        assert_eq!(t.remembered_gen(PEER, 8), Some(1));

        s.configure(b"b", 10);
        assert!(s.sync_sessions(|g, at| t.set_password_gen(g, at)).is_some());
        assert!(s.sync_sessions(|g, at| t.set_password_gen(g, at)).is_some());
        assert_eq!(t.remembered_gen(PEER, 11), Some(1));
        assert_eq!(s.by_gen(1).map(|c| c.len), Some(1));
        assert_eq!(t.remembered_gen(STRANGER, 11), None);
    }
}
