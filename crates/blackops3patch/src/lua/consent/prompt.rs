// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::mpsc;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use contracts::mods_answers::Answer;

use super::Prompted;
use crate::lua::loadlib::FILE_NAME_CAP;
use crate::lua::origin::{CappedField, ModOrigin};

pub const PROMPT_TIMEOUT_MS: u64 = 60_000;

pub struct OnePrompt {
    busy: Mutex<bool>,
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
            busy: Mutex::new(false),
            idle: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn release(&self, on_close: impl FnOnce()) {
        let mut busy = self.lock();
        on_close();
        *busy = false;
        drop(busy);
        self.idle.notify_all();
    }

    /// Waits for any open box, rechecks, then runs `show` on its own thread; both waits share one
    /// `timeout`. `on_give_up` runs under the lock that orders it against the box's `on_close`.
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
        let mut busy = self.lock();
        while *busy {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                on_give_up();
                return Prompted::NotAsked;
            }
            busy = self
                .idle
                .wait_timeout(busy, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        if let Some(a) = recheck() {
            return Prompted::Answered(a);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Prompted::NotAsked;
        }
        *busy = true;
        drop(busy);
        let (tx, rx) = mpsc::sync_channel(1);
        let closer = Closer {
            prompt: self,
            on_close: Some(on_close),
        };
        let spawned = std::thread::Builder::new()
            .name(String::from("blackops3patch-prompt"))
            .spawn(move || {
                let _closer = closer;
                let answer = show();
                let _ = tx.send(answer);
            });
        if spawned.is_err() {
            return Prompted::NoAnswer;
        }
        match rx.recv_timeout(left) {
            Ok(Some(a)) => Prompted::Answered(a),
            Ok(None) | Err(_) => Prompted::NoAnswer,
        }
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

pub fn prompt_text(file: &[u8], origin: ModOrigin<'_>, rememberable: bool) -> String {
    fn shown(b: &[u8]) -> CappedField<'_> {
        CappedField::new(b, FILE_NAME_CAP)
    }
    let content = match origin {
        ModOrigin::Mod(id) => format!("mod {}", shown(id)),
        ModOrigin::Usermap(id) => format!("custom map {}", shown(id)),
        ModOrigin::Unknown => String::from("unknown"),
    };
    let after = if rememberable {
        "Your answer is remembered for this file. You can clear it in the BlackOps3Patch installer."
    } else {
        "This file could not be identified, so your answer only lasts until the game is closed."
    };
    format!(
        "A mod or custom map wants to load a native library (a DLL). Native code can do anything \
         your Windows account can, and neither Black Ops III nor BlackOps3Patch checks what it \
         does.\n\nFile: {}\nLoaded content: {content}\n\nLoad it? Choose Yes only if you trust \
         where this content came from. No refuses it, and the mod may not work.\n\n{after}\n\nNo \
         answer within {} seconds refuses it until you answer this box.",
        shown(file),
        PROMPT_TIMEOUT_MS / 1000
    )
}
