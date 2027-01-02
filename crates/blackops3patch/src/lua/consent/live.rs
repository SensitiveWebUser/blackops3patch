// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use contracts::files::MODS_ANSWERS_FILE;
use contracts::mods_answers::{read_file, write_file};

use crate::lua::ansi::{ansi_to_string, string_to_ansi};
use crate::protections::registry::STEAM_027;
use crate::protections::sites::{NativeLoadInput, native_load};
use crate::report::yes_then_ok;
use crate::state::locked;

static STORE: Mutex<HeldAnswers> = Mutex::new(HeldAnswers::new());
static SESSION: Mutex<SessionAnswers> = Mutex::new(SessionAnswers::new());
static PROMPT: OnePrompt = OnePrompt::new();
static WATCH: Mutex<Watch> = Mutex::new(Watch {
    det: ChangeDetector::new(),
    retry: SaveRetry::new(),
});

struct Watch {
    det: ChangeDetector,
    retry: SaveRetry,
}

fn answers_path() -> PathBuf {
    crate::paths::data_dir().join(MODS_ANSWERS_FILE)
}

pub struct Live;

impl ConsentEnv for Live {
    fn mode(&self) -> Mode {
        STEAM_027.mode()
    }

    fn locate(&self, path: &[u8]) -> Located {
        use std::os::windows::fs::OpenOptionsExt;
        const SHARE_READ_ONLY: u32 = 0x1;
        let Some(path) = ansi_to_string(path) else {
            return Located::Unreadable;
        };
        let exe = crate::paths::exe_dir().and_then(|d| d.to_str());
        let cwd = std::env::current_dir().ok();
        let cwd = cwd.as_deref().and_then(|d| d.to_str());
        locate_in(
            library_paths(&path, exe, cwd),
            |p| {
                std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(SHARE_READ_ONLY)
                    .open(p)
            },
            |p| {
                if Path::new(p).is_absolute() {
                    string_to_ansi(p)
                } else {
                    None
                }
            },
        )
    }

    fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer> {
        locked(&STORE).lookup(sha256)
    }

    fn session_get(&self, key: &[u8]) -> Option<Answer> {
        locked(&SESSION).get(key)
    }

    fn session_set(&self, key: &[u8], answer: Answer, only_if_absent: bool) {
        locked(&SESSION).set(key, answer, only_if_absent);
    }

    fn ask(&self, file: &[u8], sha256: Option<[u8; 32]>, key: &[u8]) -> Prompted {
        let (mod_name, usermap) = crate::lua::origin::origin_names();
        let origin = crate::lua::origin::classify_origin(&mod_name, &usermap);
        let text = prompt_text(file, origin, sha256.is_some());
        let confirm = confirm_text(file, origin);
        let name = file.to_vec();
        let key_owned = key.to_vec();
        PROMPT.ask(
            Duration::from_millis(PROMPT_TIMEOUT_MS),
            || match sha256 {
                Some(h) => locked(&STORE).lookup(&h),
                None => locked(&SESSION).get(key),
            },
            move || {
                let answer = yes_then_ok(&text, &confirm);
                match (answer, sha256) {
                    (Some(a), Some(h)) => {
                        remember(h, a, &name);
                        locked(&SESSION).remove(&key_owned);
                    }
                    (Some(a), None) => locked(&SESSION).set(&key_owned, a, false),
                    (None, _) => {}
                }
                answer
            },
            || locked(&SESSION).set_not_asked(key),
            || locked(&SESSION).clear_not_asked(),
        )
    }

    fn gate(&self, answer: Option<Answer>) -> Decision {
        native_load(
            &NativeLoadInput { answer },
            &crate::protections::LiveTelemetry,
        )
    }

    fn unidentified(&self) -> Decision {
        crate::protections::steam::native_load::unidentified(
            &STEAM_027,
            &crate::protections::LiveTelemetry,
        )
    }

    fn unnameable(&self) {
        use crate::protections::{LOG_PERIOD_MS, claim_period};
        use core::sync::atomic::AtomicU64;
        static NEXT_MS: AtomicU64 = AtomicU64::new(0);
        if claim_period(&NEXT_MS, crate::net::live::now_ms(), LOG_PERIOD_MS) {
            logging::warn!(
                "mods: allowed library refused: its path is not absolute or has no exact ANSI form, so the load could not be pinned to the file that was checked"
            );
        }
    }
}

/// Must share the library question's slot: only one of the two boxes may be open at a time.
pub fn start_link_question(
    ready: impl FnOnce() -> bool,
    job: impl FnOnce() + Send + 'static,
) -> bool {
    PROMPT.start(ready, job, || locked(&SESSION).clear_not_asked())
}

/// `retry` is the one in `WATCH`, which must stay held. Must read the file again before writing, and
/// keep what the installer changed in it.
fn save(retry: &mut SaveRetry, add: impl FnOnce(&mut Answers)) -> std::io::Result<()> {
    let path = answers_path();
    let held = locked(&STORE).clone();
    let (next, saved) = save_answer(held, || read_file(&path), add, |a| write_file(&path, a));
    *locked(&STORE) = next;
    match saved {
        Ok(()) => retry.restart(),
        Err(_) => retry.failed(crate::net::live::now_ms()),
    }
    saved
}

fn remember(sha256: [u8; 32], answer: Answer, name: &[u8]) {
    let mut watch = locked(&WATCH);
    watch.retry.restart();
    match save(&mut watch.retry, |a| a.set(sha256, answer, name)) {
        Ok(()) => logging::info!("mods: answer saved ({})", answer.as_str()),
        Err(e) => logging::warn!("mods: answer not saved, kept for this session ({e})"),
    }
}

/// Loads the answers when their file has changed, then tries again to save any that could not be,
/// less often each time.
pub fn reload() {
    let path = answers_path();
    let stat = crate::config_watch::stat_path(&path);
    let mut watch = locked(&WATCH);
    match reload_tick(&mut watch.det, stat, || read_file(&path)) {
        None => {}
        Some(FileAnswers::TooLarge) => {
            logging::warn!(
                "mods: the answers file is too large: it is ignored, and new answers are not saved"
            );
            locked(&STORE).file_too_large();
        }
        Some(FileAnswers::Read(next)) => {
            logging::debug!(
                "mods: answers loaded: {} answer(s), {} bad line(s)",
                next.entries().len(),
                next.bad_lines()
            );
            locked(&STORE).reloaded(next);
        }
    }
    let owes_save = locked(&STORE).owes_save();
    let due = watch.retry.due(stat, crate::net::live::now_ms());
    if owes_save && due && save(&mut watch.retry, |_| {}).is_ok() {
        logging::info!("mods: the answers file is up to date again");
    }
}
