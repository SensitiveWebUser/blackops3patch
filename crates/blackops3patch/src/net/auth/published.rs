// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;

use super::resolve::{DgGame, TableSnapshot};

std::thread_local! {
    static CURRENT: RefCell<Option<TableSnapshot>> = const { RefCell::new(None) };
}

fn replace(snap: Option<TableSnapshot>) -> Option<TableSnapshot> {
    CURRENT
        .try_with(|c| {
            c.try_borrow_mut()
                .ok()
                .and_then(|mut c| core::mem::replace(&mut *c, snap))
        })
        .ok()
        .flatten()
}

/// The lobby tables the running hook judges by; `None` when it ends.
pub fn set(snap: Option<TableSnapshot>) {
    let _ = replace(snap);
}

/// Runs `game` with no snapshot published. Use it for every game call that may not return.
pub fn without<R>(game: impl FnOnce() -> R) -> R {
    let outer = replace(None);
    let r = game();
    set(outer);
    r
}

/// `None` without a snapshot.
pub fn is_member_or_host(xuid: u64) -> Option<bool> {
    CURRENT
        .try_with(|c| {
            c.try_borrow()
                .ok()
                .and_then(|s| s.as_ref().map(|s| s.is_member_or_host(xuid)))
        })
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_call_sees_no_snapshot_and_a_nested_hook_keeps_the_outer_one() {
        let snap = |x| Some(TableSnapshot::from_rows(&[(x, None)]));
        set(snap(5));
        assert_eq!(is_member_or_host(5), Some(true));
        without(|| {
            assert_eq!(is_member_or_host(5), None);
            set(snap(6));
            assert_eq!(is_member_or_host(5), Some(false));
            set(None);
        });
        assert_eq!(is_member_or_host(5), Some(true));
        set(None);
        assert_eq!(is_member_or_host(5), None);
    }
}
