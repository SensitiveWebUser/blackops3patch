// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;

std::thread_local! {
    static SENDER: Cell<u64> = const { Cell::new(0) };
}

/// The authenticated player whose lobby message this thread is handling; 0 for none.
pub fn current() -> u64 {
    SENDER.try_with(Cell::get).unwrap_or(0)
}

pub fn set(xuid: u64) {
    let _ = SENDER.try_with(|s| s.set(xuid));
}

/// Ends with the sender it replaced.
pub struct SenderScope(u64);

impl SenderScope {
    pub fn new(xuid: u64) -> Self {
        let outer = current();
        set(xuid);
        Self(outer)
    }
}

impl Drop for SenderScope {
    fn drop(&mut self) {
        set(self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_restores_the_sender_it_replaced() {
        set(0);
        {
            let _a = SenderScope::new(5);
            assert_eq!(current(), 5);
            {
                let _b = SenderScope::new(0);
                assert_eq!(current(), 0);
            }
            assert_eq!(current(), 5);
        }
        assert_eq!(current(), 0);
    }
}
