// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::{Mutex, MutexGuard};

use game_data::layout::LOBBY_CLIENT_SLOTS;
use netauth_engine::event::Nick;

use crate::slots::row_for;

pub const CHECK_MS: u64 = 10_000;

#[derive(Clone, Copy)]
struct Row {
    peer: u64,
    checked_ms: u64,
    logged: Option<(Nick, bool)>,
}

pub struct Routes(Mutex<[Option<Row>; LOBBY_CLIENT_SLOTS]>);

impl Routes {
    pub const fn new() -> Self {
        Self(Mutex::new([None; LOBBY_CLIENT_SLOTS]))
    }

    fn rows(&self) -> MutexGuard<'_, [Option<Row>; LOBBY_CLIENT_SLOTS]> {
        crate::state::locked(&self.0)
    }

    /// True once per `CHECK_MS` and peer; a new peer takes the row checked longest ago.
    pub fn due(&self, peer: u64, now_ms: u64) -> bool {
        if peer == 0 {
            return false;
        }
        let mut rows = self.rows();
        let Some(slot) = row_for(&mut *rows, &peer, |r| (r.peer, r.checked_ms)) else {
            return false;
        };
        if let Some(r) = slot.as_mut().filter(|r| r.peer == peer) {
            let due = now_ms.saturating_sub(r.checked_ms) >= CHECK_MS;
            if due {
                r.checked_ms = now_ms;
            }
            return due;
        }
        *slot = Some(Row {
            peer,
            checked_ms: now_ms,
            logged: None,
        });
        true
    }

    /// The word to log when the route of a checked peer, or the name the log gives the peer, is new
    /// or changed. `None` while the peer has no name.
    pub fn changed(&self, peer: u64, nick: Nick, relayed: bool) -> Option<&'static str> {
        if nick == Nick::UNKNOWN {
            return None;
        }
        let mut rows = self.rows();
        let r = rows.iter_mut().flatten().find(|r| r.peer == peer)?;
        let word = if relayed { "relayed" } else { "direct" };
        (r.logged.replace((nick, relayed)) != Some((nick, relayed))).then_some(word)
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
        let n = Nick::from_label(3);
        assert_eq!(r.changed(1, n, true), None, "never checked");
        assert!(r.due(1, 0));
        assert_eq!(r.changed(1, n, false), Some("direct"));
        assert!(r.due(1, CHECK_MS));
        assert_eq!(r.changed(1, n, false), None, "checked again");
        assert_eq!(r.changed(1, n, true), Some("relayed"));
    }

    #[test]
    fn a_peer_under_a_new_name_gets_its_route_named_again() {
        let r = Routes::new();
        let (before, after) = (Nick::from_label(3), Nick::from_label(7));
        assert!(r.due(1, 0));
        assert_eq!(r.changed(1, before, true), Some("relayed"));
        assert_eq!(r.changed(1, Nick::UNKNOWN, true), None, "no name now");
        assert_eq!(r.changed(1, after, true), Some("relayed"));
        assert_eq!(r.changed(1, after, true), None);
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
