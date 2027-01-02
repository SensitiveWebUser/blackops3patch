// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;
use core::fmt;
use std::thread::LocalKey;

use logging::Level;

use super::{Telemetry, activity};

#[derive(Clone, Copy)]
struct Mark {
    added: bool,
    held: bool,
}

const CLEAR: Mark = Mark {
    added: false,
    held: false,
};

std::thread_local! {
    static MESSAGE: Cell<Mark> = const { Cell::new(CLEAR) };
    static REQUIRED: Cell<Mark> = const { Cell::new(CLEAR) };
    static VOICE: Cell<Mark> = const { Cell::new(CLEAR) };
}

pub struct Input(&'static LocalKey<Cell<Mark>>);

pub static LOBBY_MESSAGE: Input = Input(&MESSAGE);
pub static REQUIRE: Input = Input(&REQUIRED);
pub static VOICE_PACKET: Input = Input(&VOICE);

impl Input {
    /// The next input starts, unless this read belongs to one that [`Self::hold`] holds.
    pub fn next(&self) {
        if !self.mark().held {
            self.end();
        }
    }

    /// The next input starts, and every read until the drop belongs to it.
    pub fn hold(&'static self) -> Hold {
        self.set(Mark {
            held: true,
            ..CLEAR
        });
        Hold(self)
    }

    /// Ends the input, also one whose [`Hold`] was never dropped.
    pub fn end(&self) {
        self.set(CLEAR);
    }

    /// Only the first check that acts on the input this thread is handling adds to the total.
    pub fn of<'a, T: Telemetry>(&'static self, t: &'a T) -> Once<'a, T> {
        Once { input: self, t }
    }

    fn mark(&self) -> Mark {
        self.0.try_with(Cell::get).unwrap_or(CLEAR)
    }

    fn set(&self, mark: Mark) {
        let _ = self.0.try_with(|m| m.set(mark));
    }
}

pub struct Hold(&'static Input);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.end();
    }
}

pub struct Once<'a, T> {
    input: &'static Input,
    t: &'a T,
}

impl<T: Telemetry> Telemetry for Once<'_, T> {
    fn now_ms(&self) -> u64 {
        self.t.now_ms()
    }
    fn log(&self, level: Level, args: fmt::Arguments<'_>) {
        self.t.log(level, args);
    }
    fn may_log(&self) -> bool {
        self.t.may_log()
    }
    fn may_remember(&self) -> bool {
        self.t.may_remember()
    }
    fn verdict(&self, tag: &'static str, guards: &'static str, args: fmt::Arguments<'_>) {
        self.t.verdict(tag, guards, args);
    }
    fn event(&self, tag: &'static str, args: fmt::Arguments<'_>) {
        self.t.event(tag, args);
    }
    fn line_budget(&self) -> &activity::LineBudget {
        self.t.line_budget()
    }
    fn add_to_total(&self) {
        let mark = self.input.mark();
        if !mark.added {
            self.t.add_to_total();
            self.input.set(Mark {
                added: true,
                ..mark
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::recording::Recording;

    #[test]
    fn one_input_adds_one_and_the_next_adds_again() {
        let t = Recording::new();
        let act = || LOBBY_MESSAGE.of(&t).add_to_total();
        LOBBY_MESSAGE.next();
        act();
        act();
        assert_eq!(t.total(), 1);
        REQUIRE.next();
        REQUIRE.of(&t).add_to_total();
        assert_eq!(t.total(), 2, "another kind of input");
        LOBBY_MESSAGE.next();
        act();
        assert_eq!(t.total(), 3);
    }

    #[test]
    fn a_held_input_is_read_more_than_once() {
        let t = Recording::new();
        let act = || LOBBY_MESSAGE.of(&t).add_to_total();
        {
            let _held = LOBBY_MESSAGE.hold();
            for _ in 0..2 {
                LOBBY_MESSAGE.next();
                act();
            }
            assert_eq!(t.total(), 1);
        }
        act();
        assert_eq!(t.total(), 2, "the drop ended it");
        core::mem::forget(LOBBY_MESSAGE.hold());
        act();
        LOBBY_MESSAGE.end();
        LOBBY_MESSAGE.next();
        act();
        assert_eq!(t.total(), 4, "a skipped drop is cleared");
    }
}
