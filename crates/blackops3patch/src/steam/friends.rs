// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashSet;
use std::sync::{PoisonError, RwLock};

pub const REFRESH_INTERVAL_MS: u64 = 30_000;
pub const RETRY_INTERVAL_MS: u64 = 5_000;
pub use game_data::steam::FRIEND_FLAG_IMMEDIATE;

const NEVER: u64 = u64::MAX;

pub trait FriendsApi {
    /// Negative when Steam has no answer, such as while it is offline.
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
    first_empty_ms: AtomicU64,
}

impl FriendsCache {
    pub const fn new() -> Self {
        Self {
            set: RwLock::new(None),
            next_refresh_ms: AtomicU64::new(0),
            first_empty_ms: AtomicU64::new(NEVER),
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

    // STEAM-003: An out-of-date friends list.
    /// The first fill happens wherever it is first needed; later ones only at the menus.
    /// Steam is called with no lock held. A failed read keeps the list and is tried again soon.
    pub fn is_friend(&self, xuid: u64, env: &impl FriendsEnv) -> bool {
        let now = env.tick_ms();
        let due = now >= self.next_refresh_ms.load(Ordering::Relaxed);
        if !due || !(env.ui_level_running() || self.known().is_none()) {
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
        let failed = n < 0 || (n > 0 && refreshed.is_empty());
        let keep = self.empty_and_unconfirmed(!failed && refreshed.is_empty(), now) || failed;
        let wait = if keep {
            RETRY_INTERVAL_MS
        } else {
            REFRESH_INTERVAL_MS
        };
        self.next_refresh_ms
            .store(env.tick_ms().saturating_add(wait), Ordering::Relaxed);
        if keep {
            return self.contains(xuid);
        }

        let (found, old) = {
            let mut guard = self.set.write().unwrap_or_else(PoisonError::into_inner);
            let found = refreshed.contains(&xuid);
            (found, guard.replace(refreshed))
        };
        drop(old);
        found
    }

    /// An empty answer replaces a list with friends in it only when Steam repeats it a retry later,
    /// with no other answer in between.
    fn empty_and_unconfirmed(&self, empty: bool, now: u64) -> bool {
        let had_some = self.known().is_some_and(|n| n > 0);
        if !(empty && had_some) {
            self.first_empty_ms.store(NEVER, Ordering::Relaxed);
            return false;
        }
        let first = self
            .first_empty_ms
            .compare_exchange(NEVER, now, Ordering::Relaxed, Ordering::Relaxed)
            .map_or_else(|first| first, |_| now);
        now < first.saturating_add(RETRY_INTERVAL_MS)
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
    fn a_failed_read_keeps_the_friends_and_is_tried_again_soon() {
        for broken in [List(vec![], -1), List(vec![0, 0], 2)] {
            let c = FriendsCache::new();
            let env = Env::new(&[A]);
            assert!(c.is_friend(A, &env));
            env.now.set(40_000);
            *env.list.borrow_mut() = Some(broken);
            assert!(c.is_friend(A, &env));
            assert!(!c.is_friend(B, &env), "a failed read admits nobody new");
            assert_eq!(c.next_refresh(), 40_000 + RETRY_INTERVAL_MS);
            env.now.set(45_000);
            env.set_list(&[B]);
            assert!(c.is_friend(B, &env));
            assert!(!c.is_friend(A, &env));
        }
    }

    #[test]
    fn a_failed_first_read_leaves_the_first_fill_owed() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        env.ui.set(false);
        *env.list.borrow_mut() = Some(List(vec![], -1));
        assert!(!c.is_friend(A, &env));
        env.set_list(&[A]);
        assert!(!c.is_friend(A, &env), "not before the retry is due");
        env.now.set(RETRY_INTERVAL_MS);
        assert!(c.is_friend(A, &env));
    }

    #[test]
    fn the_last_friend_removed_is_dropped_on_the_second_empty_answer() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        assert!(c.is_friend(A, &env));
        env.set_list(&[]);
        env.now.set(30_000);
        assert!(c.is_friend(A, &env));
        env.now.set(35_000);
        assert!(!c.is_friend(A, &env));
        assert_eq!(c.next_refresh(), 35_000 + REFRESH_INTERVAL_MS);
    }

    #[test]
    fn a_failed_read_between_two_empty_answers_starts_the_count_again() {
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        assert!(c.is_friend(A, &env));
        for (now, count, kept) in [
            (30_000, 0, true),
            (35_000, -1, true),
            (40_000, 0, true),
            (45_000, 0, false),
        ] {
            env.now.set(now);
            *env.list.borrow_mut() = Some(List(vec![], count));
            assert_eq!(c.is_friend(A, &env), kept, "{now}");
        }
    }

    #[test]
    fn two_threads_given_one_empty_answer_keep_the_friends() {
        struct Both<'a> {
            cache: &'a FriendsCache,
            env: &'a Env,
        }
        impl FriendsEnv for Both<'_> {
            type Api = List;
            fn tick_ms(&self) -> u64 {
                self.env.tick_ms()
            }
            fn ui_level_running(&self) -> bool {
                true
            }
            fn api(&self) -> Option<List> {
                assert!(self.cache.is_friend(A, self.env));
                self.env.api()
            }
        }
        let c = FriendsCache::new();
        let env = Env::new(&[A]);
        assert!(c.is_friend(A, &env));
        env.set_list(&[]);
        env.now.set(30_000);
        let both = Both {
            cache: &c,
            env: &env,
        };
        assert!(c.is_friend(A, &both));
        assert_eq!(env.api_calls.get(), 3, "both asked Steam");
        env.now.set(35_000);
        assert!(!c.is_friend(A, &env));
    }

    #[test]
    fn a_player_with_no_friends_gets_a_filled_empty_list() {
        let c = FriendsCache::new();
        let env = Env::new(&[]);
        assert!(!c.is_friend(A, &env));
        assert!(c.known().is_some());
        assert_eq!(c.next_refresh(), REFRESH_INTERVAL_MS);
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
