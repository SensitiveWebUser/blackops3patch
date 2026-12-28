// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::{Mutex, MutexGuard, PoisonError};

use game_data::layout::LOBBY_CLIENT_SLOTS;

pub const CHECK_MS: u64 = 10_000;

#[derive(Clone, Copy)]
struct Row {
    peer: u64,
    checked_ms: u64,
    relayed: Option<bool>,
}

/// Which peers' routes were looked at lately, and what was last logged for each.
pub struct Routes(Mutex<[Option<Row>; LOBBY_CLIENT_SLOTS]>);

impl Routes {
    pub const fn new() -> Self {
        Self(Mutex::new([None; LOBBY_CLIENT_SLOTS]))
    }

    fn rows(&self) -> MutexGuard<'_, [Option<Row>; LOBBY_CLIENT_SLOTS]> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// True once per `CHECK_MS` and peer; a new peer takes the row checked longest ago.
    pub fn due(&self, peer: u64, now_ms: u64) -> bool {
        if peer == 0 {
            return false;
        }
        let mut rows = self.rows();
        if let Some(r) = rows.iter_mut().flatten().find(|r| r.peer == peer) {
            let due = now_ms.saturating_sub(r.checked_ms) >= CHECK_MS;
            if due {
                r.checked_ms = now_ms;
            }
            return due;
        }
        if let Some(slot) = rows.iter_mut().min_by_key(|r| r.map(|r| r.checked_ms)) {
            *slot = Some(Row {
                peer,
                checked_ms: now_ms,
                relayed: None,
            });
        }
        true
    }

    /// The word to log when the route of a checked peer is new or changed.
    pub fn changed(&self, peer: u64, relayed: bool) -> Option<&'static str> {
        let mut rows = self.rows();
        let r = rows.iter_mut().flatten().find(|r| r.peer == peer)?;
        let word = if relayed { "relayed" } else { "direct" };
        (r.relayed.replace(relayed) != Some(relayed)).then_some(word)
    }
}

impl Default for Routes {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peer_is_checked_once_per_period() {
        let r = Routes::new();
        assert!(!r.due(0, 0));
        assert!(r.due(1, 0));
        assert!(!r.due(1, CHECK_MS - 1));
        assert!(r.due(2, 1));
        assert!(r.due(1, CHECK_MS));
    }

    #[test]
    fn only_a_new_or_changed_route_is_named() {
        let r = Routes::new();
        assert_eq!(r.changed(1, true), None, "never checked");
        assert!(r.due(1, 0));
        assert_eq!(r.changed(1, false), Some("direct"));
        assert_eq!(r.changed(1, false), None);
        assert_eq!(r.changed(1, true), Some("relayed"));
    }

    #[test]
    fn a_full_table_reuses_the_oldest_row() {
        let r = Routes::new();
        for p in 1..=LOBBY_CLIENT_SLOTS as u64 {
            assert!(r.due(p, p));
        }
        assert!(r.due(100, 50));
        assert!(!r.due(2, 51));
        assert!(r.due(1, 52), "peer 1 lost its row");
    }
}
