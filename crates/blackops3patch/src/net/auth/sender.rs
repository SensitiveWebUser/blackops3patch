// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sender {
    Local,
    Peer(u64),
    #[default]
    Unknown,
}

std::thread_local! {
    static SENDER: Cell<Sender> = const { Cell::new(Sender::Unknown) };
}

/// Who sent the assembled message this thread is handling.
pub fn current() -> Sender {
    SENDER.try_with(Cell::get).unwrap_or_default()
}

pub fn set(sender: Sender) {
    let _ = SENDER.try_with(|s| s.set(sender));
}

pub struct SenderScope(Sender);

impl SenderScope {
    pub fn new(sender: Sender) -> Self {
        let outer = current();
        set(sender);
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
    fn a_thread_starts_without_a_known_sender() {
        set(Sender::Peer(5));
        let other = std::thread::spawn(current).join().unwrap();
        assert_eq!(other, Sender::Unknown);
        assert_eq!(current(), Sender::Peer(5));
    }

    #[test]
    fn a_scope_restores_the_sender_it_replaced() {
        set(Sender::Local);
        {
            let _a = SenderScope::new(Sender::Peer(5));
            assert_eq!(current(), Sender::Peer(5));
            {
                let _b = SenderScope::new(Sender::Unknown);
                assert_eq!(current(), Sender::Unknown);
            }
            assert_eq!(current(), Sender::Peer(5));
        }
        assert_eq!(current(), Sender::Local);
    }
}
