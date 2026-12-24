// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use contracts::files::MODS_ANSWERS_FILE;
use contracts::mods_answers::{read_file, write_file};

use crate::protections::registry::STEAM_027;
use crate::protections::sites::{NativeLoadInput, native_load};

const TMP_SUFFIX: &str = ".dll.tmp";

static STORE: Mutex<HeldAnswers> = Mutex::new(HeldAnswers::new());
static SESSION: Mutex<SessionAnswers> = Mutex::new(SessionAnswers::new());
static PROMPT: OnePrompt = OnePrompt::new();
static WATCH: Mutex<ChangeDetector> = Mutex::new(ChangeDetector::new());

fn watch() -> MutexGuard<'static, ChangeDetector> {
    WATCH.lock().unwrap_or_else(PoisonError::into_inner)
}

fn store() -> MutexGuard<'static, HeldAnswers> {
    STORE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn session() -> MutexGuard<'static, SessionAnswers> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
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
        let Some(path) = sys::ansi_to_string(path) else {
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
                if is_rooted(p) {
                    sys::string_to_ansi(p)
                } else {
                    None
                }
            },
        )
    }

    fn lookup(&self, sha256: &[u8; 32]) -> Option<Answer> {
        store().lookup(sha256)
    }

    fn session_get(&self, key: &[u8]) -> Option<Answer> {
        session().get(key)
    }

    fn session_set(&self, key: &[u8], answer: Answer, only_if_absent: bool) {
        session().set(key, answer, only_if_absent);
    }

    fn ask(&self, file: &[u8], sha256: Option<[u8; 32]>, key: &[u8]) -> Prompted {
        let (mod_name, usermap) = crate::lua::origin::origin_names();
        let origin = crate::lua::origin::classify_origin(&mod_name, &usermap);
        let text = prompt_text(file, origin, sha256.is_some());
        let name = file.to_vec();
        let key_owned = key.to_vec();
        PROMPT.ask(
            Duration::from_millis(PROMPT_TIMEOUT_MS),
            || match sha256 {
                Some(h) => store().lookup(&h),
                None => session().get(key),
            },
            move || {
                let answer = sys::yes_no(&text);
                match (answer, sha256) {
                    (Some(a), Some(h)) => {
                        remember(h, a, &name);
                        session().remove(&key_owned);
                    }
                    (Some(a), None) => session().set(&key_owned, a, false),
                    (None, _) => {}
                }
                answer
            },
            || session().set_not_asked(key),
            || session().clear_not_asked(),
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
        use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static NEXT_MS: AtomicU64 = AtomicU64::new(0);
        let now = crate::net::live::now_ms();
        let next = NEXT_MS.load(Relaxed);
        if now >= next
            && NEXT_MS
                .compare_exchange(
                    next,
                    now.saturating_add(crate::protections::LOG_PERIOD_MS),
                    Relaxed,
                    Relaxed,
                )
                .is_ok()
        {
            logging::warn!(
                "mods: allowed library refused: its path has no exact ANSI form, so the load could not be pinned to the file that was checked"
            );
        }
    }
}

/// Re-reads the file before writing, so installer edits since the last tick survive.
fn remember(sha256: [u8; 32], answer: Answer, name: &[u8]) {
    let _watch = watch();
    let path = answers_path();
    let held = store().clone();
    let (next, saved) = save_answer(
        held,
        || read_file(&path),
        |a| a.set(sha256, answer, name),
        |a| write_file(&path, a, TMP_SUFFIX),
    );
    *store() = next;
    match saved {
        Ok(()) => logging::info!("mods: answer saved ({})", answer.as_str()),
        Err(e) => logging::warn!("mods: answer not saved, kept for this session ({e})"),
    }
}

pub fn reload() {
    let path = answers_path();
    let stat = crate::config_watch::stat_path(&path);
    let mut det = watch();
    match reload_tick(&mut det, stat, || read_file(&path)) {
        None => {}
        Some(FileAnswers::TooLarge) => {
            logging::warn!(
                "mods: the answers file is too large: it is ignored, and new answers are not saved"
            );
            store().file_too_large();
        }
        Some(FileAnswers::Read(next)) => {
            logging::debug!(
                "mods: answers loaded: {} answer(s), {} bad line(s)",
                next.entries().len(),
                next.bad_lines()
            );
            store().reloaded(next);
        }
    }
}

pub(crate) mod sys {
    use contracts::mods_answers::Answer;
    use windows_sys::Win32::Globalization::{
        CP_ACP, GetACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar, WideCharToMultiByte,
    };

    const _: () = assert!(super::super::CP_UTF8 == windows_sys::Win32::Globalization::CP_UTF8);
    const _: () = assert!(
        super::super::WC_ERR_INVALID_CHARS
            == windows_sys::Win32::Globalization::WC_ERR_INVALID_CHARS
    );
    const _: () = assert!(
        super::super::WC_NO_BEST_FIT_CHARS
            == windows_sys::Win32::Globalization::WC_NO_BEST_FIT_CHARS
    );
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IDNO, IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
        MessageBoxW,
    };

    pub fn ansi_to_string(bytes: &[u8]) -> Option<String> {
        let len = i32::try_from(bytes.len()).ok().filter(|&n| n > 0)?;
        // SAFETY: `bytes` is readable for `len` bytes; a null output asks for the size.
        let need = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                bytes.as_ptr(),
                len,
                core::ptr::null_mut(),
                0,
            )
        };
        let mut wide = vec![0u16; usize::try_from(need).ok().filter(|&n| n > 0)?];
        // SAFETY: `wide` is writable for `need` units.
        let got = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                bytes.as_ptr(),
                len,
                wide.as_mut_ptr(),
                need,
            )
        };
        wide.truncate(usize::try_from(got).ok()?);
        String::from_utf16(&wide).ok()
    }

    pub fn string_to_ansi(s: &str) -> Option<Vec<u8>> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() || wide.contains(&0) {
            return None;
        }
        let len = i32::try_from(wide.len()).ok()?;
        // SAFETY: no arguments.
        let mode = super::super::narrow_flags(unsafe { GetACP() });
        let mut lossy = 0i32;
        let used: *mut i32 = if mode.check_default {
            &mut lossy
        } else {
            core::ptr::null_mut()
        };
        // SAFETY: `wide` is readable for `len` units; `used` is null or `lossy`.
        let need = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                mode.flags,
                wide.as_ptr(),
                len,
                core::ptr::null_mut(),
                0,
                core::ptr::null(),
                used,
            )
        };
        if lossy != 0 {
            return None;
        }
        let mut out = vec![0u8; usize::try_from(need).ok().filter(|&n| n > 0)?];
        // SAFETY: `out` is writable for `need` bytes.
        let got = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                mode.flags,
                wide.as_ptr(),
                len,
                out.as_mut_ptr(),
                need,
                core::ptr::null(),
                used,
            )
        };
        if lossy != 0 {
            return None;
        }
        out.truncate(usize::try_from(got).ok()?);
        super::super::round_trips(s, ansi_to_string(&out).as_deref()).then_some(out)
    }

    const FLAGS: u32 = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;

    pub(crate) fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    pub fn yes_no(text: &str) -> Option<Answer> {
        let text = wide(text);
        let caption = wide(crate::report::CAPTION);
        // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the call.
        let r = unsafe {
            MessageBoxW(
                core::ptr::null_mut(),
                text.as_ptr(),
                caption.as_ptr(),
                FLAGS,
            )
        };
        match r {
            IDYES => Some(Answer::Allow),
            IDNO => Some(Answer::Deny),
            _ => None,
        }
    }
}
