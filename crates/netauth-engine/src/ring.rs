// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::UnsafeCell;
use core::mem::MaybeUninit;
use core::sync::atomic::{AtomicUsize, Ordering};

use zeroize::Zeroize;

struct Cell<T> {
    seq: AtomicUsize,
    val: UnsafeCell<MaybeUninit<T>>,
}

pub struct Ring<T, const N: usize> {
    cells: [Cell<T>; N],
    head: AtomicUsize,
    tail: AtomicUsize,
}

// SAFETY: each cell has one owner between claiming and publishing it, so `T: Send` suffices.
unsafe impl<T: Send, const N: usize> Sync for Ring<T, N> {}
// SAFETY: as above; the ring owns its values.
unsafe impl<T: Send, const N: usize> Send for Ring<T, N> {}

impl<T, const N: usize> Ring<T, N> {
    const MASK: usize = {
        assert!(N.is_power_of_two() && N >= 2);
        N - 1
    };

    pub const fn new() -> Self {
        Self {
            cells: [const {
                Cell {
                    seq: AtomicUsize::new(0),
                    val: UnsafeCell::new(MaybeUninit::uninit()),
                }
            }; N],
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    fn turn(&self, pos: usize) -> Option<(&Cell<T>, usize)> {
        let i = pos & Self::MASK;
        let c = self.cells.get(i)?;
        Some((c, c.seq.load(Ordering::Acquire).wrapping_add(i)))
    }

    fn publish(c: &Cell<T>, i: usize, turn: usize) {
        c.seq.store(turn.wrapping_sub(i), Ordering::Release);
    }

    pub fn try_push(&self, t: T) -> Result<(), T> {
        let mut pos = self.tail.load(Ordering::Relaxed);
        loop {
            let Some((c, turn)) = self.turn(pos) else {
                return Err(t);
            };
            let dif = turn.wrapping_sub(pos).cast_signed();
            if dif == 0 {
                match self.tail.compare_exchange_weak(
                    pos,
                    pos.wrapping_add(1),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        // SAFETY: winning the producer-turn exchange gives sole access to the cell.
                        unsafe { (*c.val.get()).write(t) };
                        Self::publish(c, pos & Self::MASK, pos.wrapping_add(1));
                        return Ok(());
                    }
                    Err(now) => pos = now,
                }
            } else if dif < 0 {
                return Err(t);
            } else {
                pos = self.tail.load(Ordering::Relaxed);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.head.load(Ordering::Acquire) == self.tail.load(Ordering::Acquire)
    }

    pub fn try_pop(&self) -> Option<T> {
        let mut pos = self.head.load(Ordering::Relaxed);
        loop {
            let (c, turn) = self.turn(pos)?;
            let dif = turn.wrapping_sub(pos.wrapping_add(1)).cast_signed();
            if dif == 0 {
                match self.head.compare_exchange_weak(
                    pos,
                    pos.wrapping_add(1),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        // SAFETY: winning the turn gives sole access until the publish below.
                        let val = unsafe { &mut *c.val.get() };
                        // SAFETY: the producer published this value, and it is read out once.
                        let t = unsafe { val.assume_init_read() };
                        core::slice::from_mut(val).zeroize();
                        Self::publish(c, pos & Self::MASK, pos.wrapping_add(N));
                        return Some(t);
                    }
                    Err(now) => pos = now,
                }
            } else if dif < 0 {
                return None;
            } else {
                pos = self.head.load(Ordering::Relaxed);
            }
        }
    }
}

impl<T, const N: usize> Default for Ring<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> Drop for Ring<T, N> {
    fn drop(&mut self) {
        while self.try_pop().is_some() {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    use super::*;

    #[test]
    fn ring_is_fifo_and_bounded() {
        let r: Ring<u32, 4> = Ring::new();
        assert_eq!(r.try_pop(), None);
        for i in 0..4 {
            assert_eq!(r.try_push(i), Ok(()));
        }
        assert_eq!(r.try_push(9), Err(9));
        assert_eq!(r.try_pop(), Some(0));
        assert_eq!(r.try_push(4), Ok(()));
        assert_eq!(
            (0..5).map(|_| r.try_pop()).collect::<Vec<_>>(),
            [Some(1), Some(2), Some(3), Some(4), None]
        );
        for i in 0..1000 {
            assert_eq!(r.try_push(i), Ok(()));
            assert_eq!(r.try_pop(), Some(i));
        }
    }

    #[test]
    fn ring_drop_drops_queued_values() {
        let live = Arc::new(());
        {
            let r: Ring<Arc<()>, 8> = Ring::new();
            for _ in 0..5 {
                assert!(r.try_push(Arc::clone(&live)).is_ok());
            }
            assert_eq!(Arc::strong_count(&live), 6);
        }
        assert_eq!(Arc::strong_count(&live), 1);
    }

    #[test]
    fn a_taken_value_is_wiped_from_its_cell() {
        let r: Ring<[u8; 64], 4> = Ring::new();
        assert_eq!(r.try_push([0xA5; 64]), Ok(()));
        assert_eq!(r.try_pop(), Some([0xA5; 64]));
        // SAFETY: nothing else uses the ring, and the cell was written, then read or wiped.
        let left = unsafe { (*r.cells[0].val.get()).assume_init_read() };
        assert_eq!(left, [0; 64]);
    }

    #[test]
    fn ring_loses_and_duplicates_nothing_under_contention() {
        let r: &'static Ring<u64, 16> = Box::leak(Box::new(Ring::new()));
        let sum = Arc::new(AtomicU64::new(0));
        let count = Arc::new(AtomicU64::new(0));
        const PER: u64 = 20_000;
        std::thread::scope(|s| {
            for p in 0..3u64 {
                s.spawn(move || {
                    for i in 0..PER {
                        let mut v = p * PER + i + 1;
                        while let Err(back) = r.try_push(v) {
                            v = back;
                            std::hint::spin_loop();
                        }
                    }
                });
            }
            for _ in 0..2 {
                let (sum, count) = (Arc::clone(&sum), Arc::clone(&count));
                s.spawn(move || {
                    while count.load(Ordering::Relaxed) < 3 * PER {
                        if let Some(v) = r.try_pop() {
                            sum.fetch_add(v, Ordering::Relaxed);
                            count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let n = 3 * PER;
        assert_eq!(sum.load(Ordering::Relaxed), n * (n + 1) / 2);
        assert_eq!(r.try_pop(), None);
    }
}
