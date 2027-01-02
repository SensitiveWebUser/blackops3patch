// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::state::locked;

pub const DOWNLOAD_PROGRESS_TTL_MS: u64 = 5 * 60 * 1000;
pub const NOT_OWNED_TTL_MS: u64 = 10_000;

pub use game_data::steam::mode_content::{
    CAMPAIGN as CP_APPID, MULTIPLAYER as MP_APPID, ZOMBIES as ZM_APPID,
};

pub fn content_file(appid: i32) -> Option<&'static str> {
    match appid {
        CP_APPID => Some("cp_common.xpak"),
        MP_APPID => Some("mp_common.xpak"),
        ZM_APPID => Some("zm_common.xpak"),
        _ => None,
    }
}

pub trait ContentFs {
    fn exe_dir(&self) -> Option<PathBuf>;
    fn is_regular_file(&self, path: &Path) -> bool;
}

pub fn mode_content_file_present(appid: i32, fs: &impl ContentFs) -> bool {
    let Some(file) = content_file(appid) else {
        return true;
    };
    let Some(mut path) = fs.exe_dir() else {
        return false;
    };
    path.push("zone");
    path.push(file);
    fs.is_regular_file(&path)
}

#[derive(Clone, Copy, Debug)]
struct Answer<T> {
    value: T,
    next_ms: u64,
}

type Answers<T> = BTreeMap<i32, Answer<T>>;

#[derive(Debug, Default)]
pub struct DlcCaches {
    installed: Answers<bool>,
    subscribed: Answers<bool>,
    progress: Answers<Option<(u64, u64)>>,
}

impl DlcCaches {
    pub const fn new() -> Self {
        Self {
            installed: BTreeMap::new(),
            subscribed: BTreeMap::new(),
            progress: BTreeMap::new(),
        }
    }
}

/// A yes is kept for the session; a no is asked again later.
fn owned(
    lock: &Mutex<DlcCaches>,
    answers: fn(&mut DlcCaches) -> &mut Answers<bool>,
    appid: i32,
    tick_ms: impl Fn() -> u64,
    ask: impl FnOnce() -> bool,
) -> bool {
    let now = tick_ms();
    let hit = {
        let mut g = locked(lock);
        answers(&mut g).get(&appid).copied()
    };
    if let Some(a) = hit.filter(|a| a.value || now < a.next_ms) {
        return a.value;
    }
    let new = Answer {
        value: ask(),
        next_ms: tick_ms().saturating_add(NOT_OWNED_TTL_MS),
    };
    let mut g = locked(lock);
    let kept = answers(&mut g).entry(appid).or_insert(new);
    if !kept.value {
        *kept = new;
    }
    kept.value
}

/// Steam's answer AND the mode file on disk; the file alone never decides.
pub fn dlc_installed(
    lock: &Mutex<DlcCaches>,
    appid: i32,
    tick_ms: impl Fn() -> u64,
    steam: impl FnOnce() -> bool,
    fs: &impl ContentFs,
) -> bool {
    let ask = || steam() && mode_content_file_present(appid, fs);
    owned(lock, |c| &mut c.installed, appid, tick_ms, ask)
}

pub fn subscribed_app(
    lock: &Mutex<DlcCaches>,
    appid: i32,
    tick_ms: impl Fn() -> u64,
    steam: impl FnOnce() -> bool,
) -> bool {
    owned(lock, |c| &mut c.subscribed, appid, tick_ms, steam)
}

/// A hit always writes the outputs, zeros for a cached false answer.
pub fn download_progress(
    lock: &Mutex<DlcCaches>,
    appid: i32,
    tick_ms: impl Fn() -> u64,
    write_out: impl FnOnce(u64, u64),
    steam: impl FnOnce() -> Option<(u64, u64)>,
) -> bool {
    let now = tick_ms();
    let hit = {
        let g = locked(lock);
        g.progress.get(&appid).copied().filter(|p| now < p.next_ms)
    };
    if let Some(p) = hit {
        let (downloaded, total) = p.value.unwrap_or((0, 0));
        write_out(downloaded, total);
        return p.value.is_some();
    }
    let value = steam();
    let entry = Answer {
        value,
        next_ms: tick_ms().saturating_add(DOWNLOAD_PROGRESS_TTL_MS),
    };
    let mut g = locked(lock);
    g.progress.insert(appid, entry);
    value.is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    struct Fs {
        dir: Option<PathBuf>,
        present: bool,
        asked: RefCell<Vec<PathBuf>>,
    }

    impl Fs {
        fn new(present: bool) -> Self {
            Self {
                dir: Some(PathBuf::from("/games/bo3")),
                present,
                asked: RefCell::new(Vec::new()),
            }
        }
    }

    impl ContentFs for Fs {
        fn exe_dir(&self) -> Option<PathBuf> {
            self.dir.clone()
        }
        fn is_regular_file(&self, path: &Path) -> bool {
            self.asked.borrow_mut().push(path.to_path_buf());
            self.present
        }
    }

    fn steam(answer: bool, calls: &Cell<u32>) -> impl FnOnce() -> bool + '_ {
        move || {
            calls.set(calls.get() + 1);
            answer
        }
    }

    fn installed(
        lock: &Mutex<DlcCaches>,
        appid: i32,
        steam: impl FnOnce() -> bool,
        fs: &Fs,
    ) -> bool {
        dlc_installed(lock, appid, || 0, steam, fs)
    }

    #[test]
    fn content_file_table() {
        assert_eq!(content_file(366_840), Some("cp_common.xpak"));
        assert_eq!(content_file(366_841), Some("mp_common.xpak"));
        assert_eq!(content_file(366_842), Some("zm_common.xpak"));
        assert_eq!(content_file(311_210), None);
    }

    #[test]
    fn mode_file_path_is_exe_dir_zone_file() {
        let fs = Fs::new(true);
        assert!(mode_content_file_present(ZM_APPID, &fs));
        assert_eq!(
            fs.asked.borrow()[0],
            PathBuf::from("/games/bo3/zone/zm_common.xpak")
        );
        let mut fs = Fs::new(true);
        fs.dir = None;
        assert!(!mode_content_file_present(ZM_APPID, &fs));
        assert!(mode_content_file_present(311_210, &fs));
    }

    #[test]
    fn installed_steam_true_file_present_is_cached() {
        let lock = Mutex::new(DlcCaches::new());
        let calls = Cell::new(0);
        let fs = Fs::new(true);
        assert!(installed(&lock, ZM_APPID, steam(true, &calls), &fs));
        assert!(installed(&lock, ZM_APPID, steam(false, &calls), &fs));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn installed_steam_true_file_absent_is_false_and_cached() {
        let lock = Mutex::new(DlcCaches::new());
        let calls = Cell::new(0);
        let fs = Fs::new(false);
        assert!(!installed(&lock, ZM_APPID, steam(true, &calls), &fs));
        assert!(!installed(&lock, ZM_APPID, steam(true, &calls), &fs));
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn installed_steam_false_never_checks_the_file() {
        let lock = Mutex::new(DlcCaches::new());
        let calls = Cell::new(0);
        let fs = Fs::new(true);
        assert!(!installed(&lock, ZM_APPID, steam(false, &calls), &fs));
        assert!(fs.asked.borrow().is_empty());
    }

    #[test]
    fn installed_other_appid_needs_no_file() {
        let lock = Mutex::new(DlcCaches::new());
        let calls = Cell::new(0);
        let fs = Fs::new(false);
        assert!(installed(&lock, 311_210, steam(true, &calls), &fs));
        assert!(fs.asked.borrow().is_empty());
    }

    #[test]
    fn subscribed_is_the_raw_steam_answer() {
        let lock = Mutex::new(DlcCaches::new());
        let calls = Cell::new(0);
        assert!(subscribed_app(&lock, ZM_APPID, || 0, steam(true, &calls)));
        assert!(subscribed_app(&lock, ZM_APPID, || 0, steam(false, &calls)));
        assert_eq!(calls.get(), 1);
        let fs = Fs::new(false);
        assert!(!installed(&lock, ZM_APPID, steam(true, &calls), &fs));
    }

    #[test]
    fn a_no_is_asked_again_later_and_a_yes_is_kept() {
        let clock = Cell::new(1_000);
        let tick = || clock.get();
        let calls = Cell::new(0);
        let lock = Mutex::new(DlcCaches::new());
        let installed = |fs: &Fs| dlc_installed(&lock, ZM_APPID, tick, steam(true, &calls), fs);
        let subscribed = |answer| subscribed_app(&lock, ZM_APPID, tick, steam(answer, &calls));
        assert!(!installed(&Fs::new(false)));
        assert!(!subscribed(false));
        clock.set(1_000 + NOT_OWNED_TTL_MS - 1);
        assert!(!installed(&Fs::new(true)));
        assert!(!subscribed(true));
        assert_eq!(calls.get(), 2);
        clock.set(1_000 + NOT_OWNED_TTL_MS);
        assert!(installed(&Fs::new(true)));
        assert!(subscribed(true));
        assert_eq!(calls.get(), 4);
        clock.set(u64::MAX);
        assert!(installed(&Fs::new(false)));
        assert!(subscribed(false));
        assert_eq!(calls.get(), 4);
    }

    #[test]
    fn a_yes_found_meanwhile_beats_a_late_no() {
        for (meanwhile, late) in [(true, false), (false, true)] {
            let lock = Mutex::new(DlcCaches::new());
            let racing = || {
                subscribed_app(&lock, ZM_APPID, || 0, || meanwhile);
                late
            };
            assert!(subscribed_app(&lock, ZM_APPID, || 0, racing));
            assert!(subscribed_app(&lock, ZM_APPID, || 0, || unreachable!()));
        }
    }

    struct Outputs {
        downloaded: Cell<u64>,
        total: Cell<u64>,
    }

    impl Outputs {
        fn new(downloaded: u64, total: u64) -> Self {
            Self {
                downloaded: Cell::new(downloaded),
                total: Cell::new(total),
            }
        }
        fn write(&self, d: u64, t: u64) {
            self.downloaded.set(d);
            self.total.set(t);
        }
        fn get(&self) -> (u64, u64) {
            (self.downloaded.get(), self.total.get())
        }
        fn steam(&self, write: Option<(u64, u64)>) -> Option<(u64, u64)> {
            let (d, t) = write?;
            self.write(d, t);
            Some(self.get())
        }
    }

    #[test]
    fn download_progress_ttl() {
        let lock = Mutex::new(DlcCaches::new());
        let clock = Cell::new(1000u64);
        let calls = Cell::new(0);
        let tick = || clock.get();
        let out = Outputs::new(0, 0);

        let ret = download_progress(
            &lock,
            ZM_APPID,
            tick,
            |d, t| out.write(d, t),
            || {
                calls.set(calls.get() + 1);
                clock.set(1002);
                out.steam(Some((5, 10)))
            },
        );
        assert!(ret);
        assert_eq!(out.get(), (5, 10));

        clock.set(301_001);
        let out = Outputs::new(0, 0);
        let ret = download_progress(
            &lock,
            ZM_APPID,
            tick,
            |d, t| out.write(d, t),
            || unreachable!(),
        );
        assert!(ret);
        assert_eq!(out.get(), (5, 10));
        assert_eq!(calls.get(), 1);

        clock.set(301_002);
        let out = Outputs::new(0, 0);
        let ret = download_progress(
            &lock,
            ZM_APPID,
            tick,
            |_, _| unreachable!("a miss must not write the outputs before Steam does"),
            || {
                calls.set(calls.get() + 1);
                out.steam(Some((7, 10)))
            },
        );
        assert!(ret);
        assert_eq!(out.get(), (7, 10));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn download_progress_cached_false_writes_zeros() {
        let lock = Mutex::new(DlcCaches::new());
        let first = Outputs::new(33, 44);
        assert!(!download_progress(
            &lock,
            1,
            || 0,
            |_, _| unreachable!(),
            || first.steam(None),
        ));
        assert_eq!(first.get(), (33, 44));

        let later = Outputs::new(33, 44);
        assert!(!download_progress(
            &lock,
            1,
            || 1,
            |d, t| later.write(d, t),
            || unreachable!("the false answer is cached"),
        ));
        assert_eq!(
            later.get(),
            (0, 0),
            "the game reads the outputs without checking the answer"
        );
    }
}
