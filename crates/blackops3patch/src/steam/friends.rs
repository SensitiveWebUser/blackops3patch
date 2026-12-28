// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashSet;
use std::sync::{PoisonError, RwLock};

pub const REFRESH_INTERVAL_MS: u64 = 30_000;
pub use game_data::steam::FRIEND_FLAG_IMMEDIATE;

pub trait FriendsApi {
    fn count(&self) -> i32;
    fn by_index(&self, i: i32) -> u64;
}

pub trait FriendsEnv {
    type Api: FriendsApi;
    fn tick_ms(&self) -> u64;
    fn ui_level_running(&self) -> bool;
    fn api(&self) -> Option<Self::Api>;
}

pub struct FriendsCache {
    set: RwLock<Option<HashSet<u64>>>,
    next_refresh_ms: AtomicU64,
}

impl FriendsCache {
    pub const fn new() -> Self {
        Self {
            set: RwLock::new(None),
            next_refresh_ms: AtomicU64::new(0),
        }
    }

    pub fn contains(&self, x: u64) -> bool {
        let guard = self.set.read().unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().is_some_and(|s| s.contains(&x))
    }

    /// How many friends the list holds, or `None` before it was first read.
    pub fn known(&self) -> Option<usize> {
        let guard = self.set.read().unwrap_or_else(PoisonError::into_inner);
        guard.as_ref().map(HashSet::len)
    }

    fn unfilled(&self) -> bool {
        let guard = self.set.read().unwrap_or_else(PoisonError::into_inner);
        guard.is_none()
    }

    // STEAM-003: An out-of-date friends list.
    /// The first fill happens wherever it is first needed; later ones only at the menus.
    /// Steam is called with no lock held.
    pub fn is_friend(&self, xuid: u64, env: &impl FriendsEnv) -> bool {
        let now = env.tick_ms();
        let due = now >= self.next_refresh_ms.load(Ordering::Relaxed);
        if !due || !(env.ui_level_running() || self.unfilled()) {
            return self.contains(xuid);
        }
        let Some(api) = env.api() else {
            return self.contains(xuid);
        };

        let n = api.count();
        let mut refreshed = HashSet::with_capacity(usize::try_from(n).unwrap_or(0).min(4096));
        for i in 0..n.max(0) {
            let id = api.by_index(i);
            if id != 0 {
                refreshed.insert(id);
            }
        }
        self.next_refresh_ms.store(
            env.tick_ms().saturating_add(REFRESH_INTERVAL_MS),
            Ordering::Relaxed,
        );

        let (found, old) = {
            let mut guard = self.set.write().unwrap_or_else(PoisonError::into_inner);
            let found = refreshed.contains(&xuid);
            (found, guard.replace(refreshed))
        };
        drop(old);
        found
    }

    #[cfg(test)]
    fn next_refresh(&self) -> u64 {
        self.next_refresh_ms.load(Ordering::Relaxed)
    }
}

impl Default for FriendsCache {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const A: u64 = 0x0110_0001_0000_000A;
    const B: u64 = 0x0110_0001_0000_000B;
    const C: u64 = 0x0110_0001_0000_000C;

    #[derive(Clone)]
    struct List(Vec<u64>, i32);

    impl FriendsApi for List {
        fn count(&self) -> i32 {
            self.1
        }
        fn by_index(&self, i: i32) -> u64 {
            self.0[i as usize]
        }
    }

    struct Env {
        now: Cell<u64>,
        ui: Cell<bool>,
        list: RefCell<Option<List>>,
        api_calls: Cell<u32>,
    }

    impl Env {
        fn new(list: &[u64]) -> Self {
            Self {
                now: Cell::new(0),
                ui: Cell::new(true),
                list: RefCell::new(Some(List(list.to_vec(), list.len() as i32))),
                api_calls: Cell::new(0),
            }
        }
        fn set_list(&self, list: &[u64]) {
            *self.list.borrow_mut() = Some(List(list.to_vec(), list.len() as i32));
        }
    }

    impl FriendsEnv for Env {
        type Api = List;
        fn tick_ms(&self) -> u64 {
            self.now.get()
        }
        fn ui_level_running(&self) -> bool {
            self.ui.get()
        }
        fn api(&self) -> Option<List> {
            self.api_calls.set(self.api_calls.get() + 1);
            self.list.borrow().clone()
        }
    }

    #[test]
    fn refresh_schedule_ui_gate_and_null_interface() {
        let c = FriendsCache::new();
        let env = Env::new(&[A, B, 0]);

        assert!(c.is_friend(A, &env));
        assert!(c.contains(B));
        assert!(!c.contains(0));
        assert_eq!(c.next_refresh(), 30_000);

        env.now.set(29_999);
        env.set_list(&[C]);
        assert!(!c.is_friend(C, &env));
        assert!(c.is_friend(A, &env));

        env.now.set(30_000);
        assert!(c.is_friend(C, &env));
        assert!(!c.is_friend(A, &env));
        assert_eq!(c.next_refresh(), 60_000);

        env.now.set(60_000);
        env.ui.set(false);
        env.set_list(&[A]);
        assert!(!c.is_friend(A, &env));
        assert_eq!(c.next_refresh(), 60_000);

        env.now.set(90_000);
        env.ui.set(true);
        *env.list.borrow_mut() = None;
        assert!(c.is_friend(C, &env));
        assert_eq!(c.next_refresh(), 60_000);
    }

    #[test]
    fn the_first_fill_does_not_wait_for_the_ui() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        env.ui.set(false);
        assert!(c.is_friend(A, &env));
        assert_eq!(env.api_calls.get(), 1);

        env.now.set(REFRESH_INTERVAL_MS);
        env.set_list(&[B]);
        assert!(c.is_friend(A, &env));
        assert!(!c.is_friend(B, &env));
        assert_eq!(env.api_calls.get(), 1);
    }

    #[test]
    fn a_missing_interface_leaves_the_first_fill_owed() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        env.ui.set(false);
        let list = env.list.borrow_mut().take();
        assert!(!c.is_friend(A, &env));
        *env.list.borrow_mut() = list;
        assert!(c.is_friend(A, &env));
    }

    #[test]
    fn negative_count_is_an_empty_successful_refresh() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        assert!(c.is_friend(A, &env));
        env.now.set(40_000);
        *env.list.borrow_mut() = Some(List(vec![], -1));
        assert!(!c.is_friend(A, &env));
        assert_eq!(c.next_refresh(), 70_000);
    }

    #[test]
    fn next_refresh_is_scheduled_from_the_tick_after_steam_returns() {
        struct Slow(Cell<u64>);
        impl FriendsEnv for Slow {
            type Api = List;
            fn tick_ms(&self) -> u64 {
                let t = self.0.get();
                self.0.set(t + 5);
                t
            }
            fn ui_level_running(&self) -> bool {
                true
            }
            fn api(&self) -> Option<List> {
                Some(List(vec![A], 1))
            }
        }
        let c = FriendsCache::new();
        assert!(c.is_friend(A, &Slow(Cell::new(100))));
        assert_eq!(c.next_refresh(), 105 + REFRESH_INTERVAL_MS);
    }
}
