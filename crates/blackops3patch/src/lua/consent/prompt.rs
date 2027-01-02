// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::mpsc;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use contracts::mods_answers::Answer;

use super::Prompted;
use crate::lua::loadlib::FILE_NAME_CAP;
use crate::lua::origin::{CappedField, ModOrigin};
use crate::state::locked;

pub const PROMPT_TIMEOUT_MS: u64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Open {
    Library,
    Link,
}

pub struct OnePrompt {
    open: Mutex<Option<Open>>,
    idle: Condvar,
}

impl Default for OnePrompt {
    fn default() -> Self {
        Self::new()
    }
}

impl OnePrompt {
    pub const fn new() -> Self {
        Self {
            open: Mutex::new(None),
            idle: Condvar::new(),
        }
    }

    fn release(&self, on_close: impl FnOnce()) {
        let mut open = locked(&self.open);
        on_close();
        *open = None;
        drop(open);
        self.idle.notify_all();
    }

    /// Waits for an open library box but never for a link box, rechecks, then runs `show` on its own
    /// thread; both waits share one `timeout`. `on_give_up` runs under the lock that orders it
    /// against the box's `on_close`.
    pub fn ask(
        &'static self,
        timeout: Duration,
        recheck: impl FnOnce() -> Option<Answer>,
        show: impl FnOnce() -> Option<Answer> + Send + 'static,
        on_give_up: impl FnOnce(),
        on_close: impl FnOnce() + Send + 'static,
    ) -> Prompted {
        let Some(deadline) = Instant::now().checked_add(timeout) else {
            return Prompted::NoAnswer;
        };
        let mut open = locked(&self.open);
        while *open == Some(Open::Library) {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                on_give_up();
                return Prompted::NotAsked;
            }
            open = self
                .idle
                .wait_timeout(open, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if let Some(a) = recheck() {
            return Prompted::Answered(a);
        }
        if open.is_some() {
            on_give_up();
            return Prompted::NotAsked;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Prompted::NotAsked;
        }
        *open = Some(Open::Library);
        drop(open);
        let (tx, rx) = mpsc::sync_channel(1);
        let started = self.spawn(on_close, move |closer| {
            let answer = show();
            drop(closer);
            let _ = tx.send(answer);
        });
        if !started {
            return Prompted::NoAnswer;
        }
        match rx.recv_timeout(left) {
            Ok(Some(a)) => Prompted::Answered(a),
            Ok(None) | Err(_) => Prompted::NoAnswer,
        }
    }

    /// Runs a link box's `job` on its own thread and returns at once. False if a box is open, `ready`
    /// says no or the thread did not start. `ready` runs under the lock, after the last box's job
    /// ended.
    pub fn start(
        &'static self,
        ready: impl FnOnce() -> bool,
        job: impl FnOnce() + Send + 'static,
        on_close: impl FnOnce() + Send + 'static,
    ) -> bool {
        let mut open = locked(&self.open);
        if open.is_some() || !ready() {
            return false;
        }
        *open = Some(Open::Link);
        drop(open);
        self.spawn(on_close, move |closer| {
            job();
            drop(closer);
        })
    }

    /// The slot must be taken. `closer` frees it when dropped, also if the thread does not start.
    fn spawn<F: FnOnce() + Send + 'static>(
        &'static self,
        on_close: F,
        run: impl FnOnce(Closer<F>) + Send + 'static,
    ) -> bool {
        let closer = Closer {
            prompt: self,
            on_close: Some(on_close),
        };
        std::thread::Builder::new()
            .name(String::from("blackops3patch-prompt"))
            .spawn(move || run(closer))
            .is_ok()
    }
}

struct Closer<F: FnOnce()> {
    prompt: &'static OnePrompt,
    on_close: Option<F>,
}

impl<F: FnOnce()> Drop for Closer<F> {
    fn drop(&mut self) {
        if let Some(f) = self.on_close.take() {
            self.prompt.release(f);
        }
    }
}

/// A Yes counts only once `confirm` agrees. Otherwise there is no answer to remember.
pub fn confirmed(first: Option<Answer>, confirm: impl FnOnce() -> bool) -> Option<Answer> {
    first.filter(|&a| a == Answer::Deny || confirm())
}

fn shown(b: &[u8]) -> CappedField<'_> {
    CappedField::new(b, FILE_NAME_CAP)
}

fn content(origin: ModOrigin<'_>) -> String {
    match origin {
        ModOrigin::Mod(id) => format!("mod {}", shown(id)),
        ModOrigin::Usermap(id) => format!("custom map {}", shown(id)),
        ModOrigin::Unknown => String::from("unknown"),
    }
}

pub fn prompt_text(file: &[u8], origin: ModOrigin<'_>, rememberable: bool) -> String {
    let after = if rememberable {
        "Your answer is remembered for this file. You can clear it in the BlackOps3Patch installer."
    } else {
        "This file could not be identified, so your answer only lasts until the game is closed."
    };
    format!(
        "A mod or custom map wants to load a native library (a DLL). Native code can do anything \
         your Windows account can, and neither Black Ops III nor BlackOps3Patch checks what it \
         does.\n\nFile: {}\nLoaded content: {}\n\nLoad it? Choose Yes only if you trust where this \
         content came from: you are then asked to confirm. No refuses it, and the mod may not \
         work.\n\n{after}\n\nNo answer within {} seconds refuses it until you answer this box.",
        shown(file),
        content(origin),
        PROMPT_TIMEOUT_MS / 1000
    )
}

pub fn confirm_text(file: &[u8], origin: ModOrigin<'_>) -> String {
    format!(
        "You chose Yes. Let this native library run?\n\nFile: {}\nLoaded content: {}\n\nOK: allow \
         it.\nCancel, or closing this box: refuse it until the game is closed.",
        shown(file),
        content(origin)
    )
}
