// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;
use core::ops::{Deref, DerefMut};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError, TryLockResult};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum LockId {
    Driver = 0,
    Sessions = 1,
    Addr = 2,
    DgQ = 3,
    ImQ = 4,
    CtlQ = 5,
    Hold = 6,
    Prs = 7,
}

impl LockId {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

const LOCKS: usize = 8;

std::thread_local! {
    static HELD: Cell<[u8; LOCKS]> = const { Cell::new([0; LOCKS]) };
    #[cfg(any(test, feature = "test-support"))]
    static ACQUIRED: Cell<u32> = const { Cell::new(0) };
    #[cfg(any(test, feature = "test-support"))]
    static GAME_THREAD: Cell<bool> = const { Cell::new(false) };
    #[cfg(any(test, feature = "test-support"))]
    static WRITES: Cell<[u32; LOCKS]> = const { Cell::new([0; LOCKS]) };
}

fn held_bits(h: &[u8; LOCKS]) -> u8 {
    h.iter()
        .enumerate()
        .fold(0, |m, (i, n)| if *n > 0 { m | (1 << i) } else { m })
}

pub fn tolerate<G>(r: TryLockResult<G>) -> Option<G> {
    match r {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Up to `tries` tries of `take`, and at least one.
pub fn bounded<G>(tries: usize, mut take: impl FnMut() -> Option<G>) -> Option<G> {
    for _ in 0..tries.max(1) {
        if let Some(g) = take() {
            return Some(g);
        }
        #[cfg(any(test, feature = "test-support"))]
        crate::testkit::reach(crate::testkit::Step::FailedTry);
        core::hint::spin_loop();
    }
    None
}

pub fn held_count() -> usize {
    HELD.try_with(|h| h.get().iter().filter(|n| **n > 0).count())
        .unwrap_or(0)
}

#[cfg(any(test, feature = "test-support"))]
pub fn acquired() -> u32 {
    ACQUIRED.try_with(Cell::get).unwrap_or(0)
}

#[cfg(any(test, feature = "test-support"))]
pub fn writes(id: LockId) -> u32 {
    WRITES
        .try_with(|w| w.get().get(id as usize).copied().unwrap_or(0))
        .unwrap_or(0)
}

#[cfg(any(test, feature = "test-support"))]
pub struct GameThread;

#[cfg(any(test, feature = "test-support"))]
impl Drop for GameThread {
    fn drop(&mut self) {
        let _ = GAME_THREAD.try_with(|g| g.set(false));
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn game_thread() -> GameThread {
    let _ = GAME_THREAD.try_with(|g| g.set(true));
    GameThread
}

/// Called by everything that can wait; in tests a thread marked with `game_thread` panics here.
pub fn may_block() {
    #[cfg(any(test, feature = "test-support"))]
    assert!(
        !GAME_THREAD.try_with(Cell::get).unwrap_or(false),
        "a game thread reached a blocking call"
    );
}

fn order_ok(held: u8, id: LockId) -> bool {
    held & !id.bit().wrapping_sub(1) == 0
}

fn enter(id: LockId) {
    let _ = HELD.try_with(|h| {
        let mut held = h.get();
        let bits = held_bits(&held);
        debug_assert!(
            order_ok(bits, id),
            "auth lock {id:?} taken out of order (held {bits:#08b})"
        );
        if let Some(n) = held.get_mut(id as usize) {
            *n = n.saturating_add(1);
        }
        h.set(held);
    });
    #[cfg(any(test, feature = "test-support"))]
    let _ = ACQUIRED.try_with(|a| a.set(a.get().saturating_add(1)));
}

fn leave(id: LockId) {
    let _ = HELD.try_with(|h| {
        let mut held = h.get();
        if let Some(n) = held.get_mut(id as usize) {
            *n = n.saturating_sub(1);
        }
        h.set(held);
    });
}

#[must_use]
pub struct Leaf(LockId);

impl Drop for Leaf {
    fn drop(&mut self) {
        leave(self.0);
    }
}

pub fn leaf(id: LockId) -> Leaf {
    enter(id);
    Leaf(id)
}

pub struct Ordered<T> {
    id: LockId,
    lock: RwLock<T>,
}

pub struct Guard<'a, T> {
    id: LockId,
    g: RwLockWriteGuard<'a, T>,
}

pub struct ReadGuard<'a, T> {
    id: LockId,
    g: RwLockReadGuard<'a, T>,
}

impl<T> Ordered<T> {
    pub const fn new(id: LockId, value: T) -> Self {
        Self {
            id,
            lock: RwLock::new(value),
        }
    }

    pub fn try_lock(&self) -> Option<Guard<'_, T>> {
        #[cfg(any(test, feature = "test-support"))]
        crate::testkit::reach(crate::testkit::Step::Try(self.id));
        enter(self.id);
        let Some(g) = tolerate(self.lock.try_write()) else {
            leave(self.id);
            return None;
        };
        #[cfg(any(test, feature = "test-support"))]
        let _ = WRITES.try_with(|w| {
            let mut n = w.get();
            if let Some(c) = n.get_mut(self.id as usize) {
                *c = c.saturating_add(1);
            }
            w.set(n);
        });
        Some(Guard { id: self.id, g })
    }

    pub fn try_lock_bounded(&self, tries: usize) -> Option<Guard<'_, T>> {
        bounded(tries, || self.try_lock())
    }

    pub fn try_read(&self) -> Option<ReadGuard<'_, T>> {
        enter(self.id);
        let Some(g) = tolerate(self.lock.try_read()) else {
            leave(self.id);
            return None;
        };
        Some(ReadGuard { id: self.id, g })
    }

    pub fn try_read_bounded(&self, tries: usize) -> Option<ReadGuard<'_, T>> {
        bounded(tries, || self.try_read())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lock_for_test(&self) -> Guard<'_, T> {
        may_block();
        enter(self.id);
        let g = self
            .lock
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Guard { id: self.id, g }
    }
}

impl<T> Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.g
    }
}

impl<T> DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.g
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        leave(self.id);
    }
}

impl<T> Deref for ReadGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.g
    }
}

impl<T> Drop for ReadGuard<'_, T> {
    fn drop(&mut self) {
        leave(self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_order_acquisitions_are_counted_and_released() {
        let a = Ordered::new(LockId::Driver, 1u8);
        let b = Ordered::new(LockId::Sessions, 2u8);
        let p = Ordered::new(LockId::ImQ, 3u8);
        assert_eq!(held_count(), 0);
        {
            let ga = a.try_lock().unwrap();
            let gb = b.try_read().unwrap();
            let gp = p.try_lock_bounded(4).unwrap();
            let l = leaf(LockId::Prs);
            assert_eq!(held_count(), 4);
            assert_eq!((*ga, *gb, *gp), (1, 2, 3));
            drop(l);
            assert_eq!(held_count(), 3);
        }
        assert_eq!(held_count(), 0);
        let _gp = p.try_lock().unwrap();
        let _l = leaf(LockId::Prs);
        assert_eq!(held_count(), 2);
    }

    #[test]
    fn a_bounded_try_stops_at_its_last_one() {
        for (tries, needed, want) in [(0, 1, true), (1, 2, false), (3, 3, true), (3, 4, false)] {
            let mut n = 0;
            let got = bounded(tries, || {
                n += 1;
                (n == needed).then_some(())
            });
            assert_eq!(got.is_some(), want, "{tries}/{needed}");
            assert_eq!(n, needed.min(tries.max(1)), "{tries}/{needed}");
        }
    }

    #[test]
    fn a_failed_try_holds_nothing() {
        let a = Ordered::new(LockId::Sessions, ());
        let held = a.try_lock().unwrap();
        let other = std::thread::scope(|s| {
            s.spawn(|| {
                let r = (a.try_lock().is_none(), a.try_read().is_none());
                (r, held_count())
            })
            .join()
            .unwrap()
        });
        assert_eq!(other, ((true, true), 0));
        drop(held);
        assert_eq!(held_count(), 0);
    }

    #[test]
    fn a_second_hold_of_a_held_lock_keeps_it_recorded() {
        let a = Ordered::new(LockId::Addr, ());
        let r1 = a.try_read().unwrap();
        assert_eq!(held_count(), 1);
        HELD.with(|h| {
            let mut v = h.get();
            v[LockId::Addr as usize] += 1;
            h.set(v);
        });
        leave(LockId::Addr);
        assert_eq!(held_count(), 1);
        drop(r1);
        assert_eq!(held_count(), 0);
    }

    #[test]
    #[should_panic(expected = "blocking call")]
    fn a_game_thread_may_not_block() {
        let _g = game_thread();
        may_block();
    }

    #[test]
    fn order_ok_allows_only_later_locks() {
        let held = LockId::Sessions.bit() | LockId::Addr.bit();
        assert!(order_ok(held, LockId::DgQ));
        assert!(order_ok(held, LockId::Prs));
        assert!(!order_ok(held, LockId::Addr));
        assert!(!order_ok(held, LockId::Sessions));
        assert!(!order_ok(held, LockId::Driver));
        assert!(order_ok(0, LockId::Driver));
    }

    #[test]
    #[should_panic(expected = "out of order")]
    fn out_of_order_try_panics_in_tests() {
        let s = Ordered::new(LockId::Sessions, ());
        let d = Ordered::new(LockId::Driver, ());
        let _gs = s.try_lock();
        let _gd = d.try_lock();
    }
}
