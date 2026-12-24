// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::exceptions::{ROW_NAMES, ROWS, recovery_delta};
use crate::net::vmt::Recheck;
use contracts::conf::{ChangeDetector, Conf, Eol, FileStamp, Stat};
use core::fmt;
use std::path::PathBuf;
use zeroize::Zeroizing;

pub const PERIOD_MS: u32 = 1000;

const START_TRIES: u32 = 5;
const START_RETRY_MS: u32 = 100;

pub trait ConfFs {
    fn stat(&self) -> Stat;
    fn read(&self) -> Option<Zeroizing<Vec<u8>>>;
    fn write_new(&self, bytes: &[u8]) -> bool;
}

pub trait WatchEnv {
    fn check_log_file(&self);
    fn emit_activity(&self);
    fn sleep_ms(&self, ms: u32);
    fn keep_running(&self) -> bool;
    fn arxan_maintain(&self);
    fn arxan_maintenance_pending(&self) -> bool;
    fn apply(&self, conf: &Conf);
    fn retry_password(&self);
    fn write_seed(&self, value: i32);
    fn time_seed(&self) -> u32;
    fn show_degraded_notice(&self);
    fn show_conf_unreadable(&self);
    fn recovery_counts(&self) -> [u32; ROWS];
    fn log_recovery(&self, line: fmt::Arguments<'_>);
    fn write_crash_log(&self, line: fmt::Arguments<'_>);
    fn recheck_lobby_vmt(&self) -> Option<Recheck>;
    fn reload_mod_answers(&self);
    #[cfg(feature = "devdump")]
    fn devdump_requested(&self) -> bool;
    #[cfg(feature = "devdump")]
    fn devdump_run(&self) -> Option<bool>;
}

#[derive(Debug, Default)]
pub struct ConfWatch {
    det: ChangeDetector,
    told: bool,
    unfinished: Option<Stat>,
}

impl ConfWatch {
    fn reload(
        &mut self,
        seen: Stat,
        conf: &mut Conf,
        fs: &impl ConfFs,
        env: &impl WatchEnv,
        starting: bool,
    ) -> bool {
        if seen == Stat::Missing {
            return true;
        }
        let bytes = fs.read();
        let after = fs.stat();
        let Some(bytes) = bytes else {
            if after != Stat::Missing && !core::mem::replace(&mut self.told, true) {
                env.log_recovery(format_args!(
                    "conf: {} cannot be read, trying again every second",
                    contracts::files::CONF_FILE
                ));
            }
            self.det.forget();
            return false;
        };
        self.told = false;
        let waited = core::mem::take(&mut self.unfinished) == Some(seen);
        if after != seen {
            self.det.forget();
            return false;
        }
        if !bytes.ends_with(b"\n") && !waited {
            self.unfinished = Some(seen);
            self.det.forget();
            if !starting {
                return false;
            }
        }
        conf.load_into(&bytes);
        true
    }
}

/// Observe before reading (else a write during the read is missed), and again after our own
/// default write so the watcher does not reload (and re-rotate the password for) it.
pub fn load_initial(conf: &mut Conf, watch: &mut ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    let stat = fs.stat();
    watch.det.observe(stat);
    if stat == Stat::Missing {
        if fs.write_new(&conf.to_bytes(Eol::CrLf)) {
            watch.det.observe(fs.stat());
        }
    } else {
        watch.reload(stat, conf, fs, env, true);
        for _ in 1..START_TRIES {
            if !watch.told {
                break;
            }
            env.sleep_ms(START_RETRY_MS);
            let seen = fs.stat();
            watch.det.observe(seen);
            watch.reload(seen, conf, fs, env, true);
        }
    }
    env.apply(conf);
}

// CFG-007: Settings changes that are missed or read half-written.
// CFG-016: A predictable value in game memory.
pub fn run(mut conf: Conf, mut watch: ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    env.write_seed(msvc_rand_first(env.time_seed()));
    env.show_degraded_notice();
    if watch.told {
        env.write_crash_log(format_args!(
            "conf: {} could not be read at start, default settings used",
            contracts::files::CONF_FILE
        ));
        env.show_conf_unreadable();
    }
    let mut recoveries = [0u32; ROWS];
    let mut elsewhere = SeenTables::default();
    #[cfg(feature = "devdump")]
    let mut dump = crate::devdump::Once::default();
    loop {
        env.check_log_file();
        env.emit_activity();
        env.arxan_maintain();
        if !env.keep_running() {
            break;
        }
        let seen = fs.stat();
        let changed = watch.det.observe(seen) && watch.reload(seen, &mut conf, fs, env, false);
        if changed {
            env.apply(&conf);
        }
        env.retry_password();
        env.reload_mod_answers();
        recoveries = report_recoveries(&recoveries, env);
        if let Some(found) = env.recheck_lobby_vmt() {
            report_vmt(found, &mut elsewhere, env);
        }
        #[cfg(feature = "devdump")]
        dump.tick(
            changed,
            || env.devdump_requested(),
            || {
                if env.arxan_maintenance_pending() {
                    return None;
                }
                env.devdump_run()
            },
        );
        env.sleep_ms(PERIOD_MS);
    }
}

fn report_recoveries(prev: &[u32; ROWS], env: &impl WatchEnv) -> [u32; ROWS] {
    let now = env.recovery_counts();
    for (row, added) in recovery_delta(prev, &now) {
        let (Some(name), Some(&total), Some(&before)) =
            (ROW_NAMES.get(row), now.get(row), prev.get(row))
        else {
            continue;
        };
        env.log_recovery(format_args!(
            "exceptions: recovered {name} {added} time(s) (total {total})"
        ));
        if before == 0 {
            env.write_crash_log(format_args!("recovery: {name} first recovered"));
        }
    }
    now
}

#[derive(Default)]
struct SeenTables {
    vals: [Option<usize>; Self::N],
    next: usize,
}

impl SeenTables {
    const N: usize = 4;

    fn first_sight(&mut self, v: usize) -> bool {
        if self.vals.contains(&Some(v)) {
            return false;
        }
        if let Some(slot) = self.vals.get_mut(self.next) {
            *slot = Some(v);
        }
        self.next = (self.next + 1) % Self::N;
        true
    }
}

fn report_vmt(found: Recheck, seen: &mut SeenTables, env: &impl WatchEnv) {
    match found {
        Recheck::Reapplied => env.log_recovery(format_args!(
            "net: lobby object was rebuilt, instant-message block re-applied"
        )),
        Recheck::Elsewhere(v) => {
            if seen.first_sight(v) {
                env.log_recovery(format_args!(
                    "net: lobby object points at an unrecognised table {v:#x}, instant-message block not re-applied"
                ));
            }
        }
        Recheck::Unchanged | Recheck::Pending | Recheck::Unreadable => {}
    }
}

const MSVC_RAND_MUL: u32 = 214_013;
const MSVC_RAND_ADD: u32 = 2_531_011;

pub fn msvc_rand_first(seed: u32) -> i32 {
    let state = seed.wrapping_mul(MSVC_RAND_MUL).wrapping_add(MSVC_RAND_ADD);
    ((state >> 16) & 0x7FFF) as i32
}

pub struct StdConfFs {
    pub path: PathBuf,
}

impl StdConfFs {
    pub fn new(dir: &std::path::Path) -> Self {
        Self {
            path: dir.join(contracts::files::CONF_FILE),
        }
    }
}

impl ConfFs for StdConfFs {
    fn stat(&self) -> Stat {
        stat_path(&self.path)
    }

    fn read(&self) -> Option<Zeroizing<Vec<u8>>> {
        std::fs::read(&self.path).ok().map(Zeroizing::new)
    }

    fn write_new(&self, bytes: &[u8]) -> bool {
        use std::io::Write as _;
        std::fs::File::create_new(&self.path).is_ok_and(|mut f| f.write_all(bytes).is_ok())
    }
}

pub(crate) fn stat_path(path: &std::path::Path) -> Stat {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Stat::Missing,
        Err(_) => Stat::Error,
        Ok(m) => m.modified().map_or(Stat::Error, |t| {
            Stat::Present(FileStamp::new(nanos(t), m.len()))
        }),
    }
}

fn nanos(t: std::time::SystemTime) -> u128 {
    match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_nanos(),
        Err(e) => e.duration().as_nanos() | (1u128 << 127),
    }
}

#[cfg(windows)]
pub mod live {
    use super::*;
    use crate::state::{ARXAN, SETTINGS};

    pub struct LiveEnv;

    impl WatchEnv for LiveEnv {
        fn check_log_file(&self) {
            logging::reopen_if_missing();
        }
        fn emit_activity(&self) {
            crate::state::LIFECYCLE.write_checklist(&crate::lifecycle::live::Live);
            let t = crate::protections::LiveTelemetry;
            crate::protections::activity::emit_all(&t, crate::protections::Telemetry::now_ms(&t));
            crate::net::auth::story::emit(&t);
        }
        fn sleep_ms(&self, ms: u32) {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
        }
        fn keep_running(&self) -> bool {
            true
        }
        fn arxan_maintain(&self) {
            ARXAN.maintain(&crate::arxan::live::LiveImage);
        }
        fn arxan_maintenance_pending(&self) -> bool {
            ARXAN.maintenance_pending()
        }
        fn apply(&self, conf: &Conf) {
            crate::settings::apply(conf, &SETTINGS, &crate::exports::LiveEffects);
        }
        fn retry_password(&self) {
            crate::settings::retry_pending_password(&SETTINGS, &crate::exports::LiveEffects);
        }
        fn write_seed(&self, value: i32) {
            let Some(game) = crate::state::GAME.get() else {
                return;
            };
            let at = game.addr(game_data::addr::MAIN_THREAD_RAND_TARGET) as *mut i32;
            // SAFETY: a dword global of the game; the watcher starts once Arxan accepted it.
            unsafe { at.write_unaligned(value) };
        }
        fn time_seed(&self) -> u32 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as u32)
        }
        fn show_degraded_notice(&self) {
            crate::report::show_degraded_notice();
        }
        fn show_conf_unreadable(&self) {
            crate::report::show_conf_unreadable();
        }
        fn recovery_counts(&self) -> [u32; ROWS] {
            crate::exceptions::recovery_snapshot(&crate::exceptions::RECOVERY_COUNTERS)
        }
        fn log_recovery(&self, line: fmt::Arguments<'_>) {
            logging::warn!("{line}");
        }
        fn write_crash_log(&self, line: fmt::Arguments<'_>) {
            crate::exceptions::write_log_line(line);
        }
        fn recheck_lobby_vmt(&self) -> Option<Recheck> {
            crate::net::vmt::recheck_vmt()
        }
        fn reload_mod_answers(&self) {
            crate::lua::consent::live::reload();
        }
        #[cfg(feature = "devdump")]
        fn devdump_requested(&self) -> bool {
            StdConfFs::new(crate::paths::data_dir())
                .read()
                .is_some_and(|b| crate::devdump::requested(&b))
        }
        #[cfg(feature = "devdump")]
        fn devdump_run(&self) -> Option<bool> {
            let game = crate::state::GAME.get()?;
            crate::devdump::guarded(&crate::state::LIFECYCLE, || {
                let dir = crate::paths::known_data_dir();
                crate::devdump::live::dump(game.base, dir)
            })
        }
    }

    pub fn start() -> bool {
        let fs = StdConfFs::new(crate::paths::data_dir());
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &LiveEnv);
        let spawned = std::thread::Builder::new()
            .name(String::from("blackops3patch-conf"))
            .spawn(move || run(conf, watch, &fs, &LiveEnv));
        match spawned {
            Ok(_) => true,
            Err(e) => {
                logging::warn!("install: config watcher thread not started ({e})");
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::conf::{Eol, FileStamp};
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Ev {
        Stat,
        Read,
        Write(Vec<u8>),
        Maintain,
        Apply,
        Sleep(u32),
        Seed(i32),
    }

    struct FakeFs<'a> {
        stats: RefCell<VecDeque<Stat>>,
        last: Cell<Stat>,
        contents: Option<Vec<u8>>,
        first_reads: RefCell<VecDeque<Option<Vec<u8>>>>,
        taken: Cell<bool>,
        log: &'a RefCell<Vec<Ev>>,
    }

    impl<'a> FakeFs<'a> {
        fn new(stats: &[Stat], contents: Option<&[u8]>, log: &'a RefCell<Vec<Ev>>) -> Self {
            Self {
                stats: RefCell::new(stats.iter().copied().collect()),
                last: Cell::new(Stat::Missing),
                contents: contents.map(<[u8]>::to_vec),
                first_reads: RefCell::new(VecDeque::new()),
                taken: Cell::new(false),
                log,
            }
        }
    }

    impl ConfFs for FakeFs<'_> {
        fn stat(&self) -> Stat {
            self.log.borrow_mut().push(Ev::Stat);
            if let Some(s) = self.stats.borrow_mut().pop_front() {
                self.last.set(s);
            }
            self.last.get()
        }
        fn read(&self) -> Option<Zeroizing<Vec<u8>>> {
            self.log.borrow_mut().push(Ev::Read);
            let first = self.first_reads.borrow_mut().pop_front();
            first
                .unwrap_or_else(|| self.contents.clone())
                .map(Zeroizing::new)
        }
        fn write_new(&self, bytes: &[u8]) -> bool {
            self.log.borrow_mut().push(Ev::Write(bytes.to_vec()));
            !self.taken.get()
        }
    }

    struct FakeEnv<'a> {
        log: &'a RefCell<Vec<Ev>>,
        sleeps: Cell<u32>,
        stop_after_sleeps: u32,
        pending: Cell<u32>,
        seed: u32,
        notices: RefCell<Vec<usize>>,
        counts: RefCell<VecDeque<[u32; ROWS]>>,
        last_counts: Cell<[u32; ROWS]>,
        calls: RefCell<Vec<&'static str>>,
        applied: RefCell<Vec<(String, String)>>,
        trace: RefCell<Vec<String>>,
        crash_log: RefCell<Vec<String>>,
        vmt: RefCell<VecDeque<Recheck>>,
        vmt_calls: Cell<u32>,
        mod_answer_reloads: Cell<u32>,
        password_retries: Cell<u32>,
        #[cfg(feature = "devdump")]
        devdump_wanted: Cell<bool>,
        #[cfg(feature = "devdump")]
        devdump_answers: RefCell<VecDeque<Option<bool>>>,
        #[cfg(feature = "devdump")]
        devdump_runs: Cell<u32>,
        #[cfg(feature = "devdump")]
        devdump_ticks: RefCell<Vec<u32>>,
    }

    impl<'a> FakeEnv<'a> {
        fn new(log: &'a RefCell<Vec<Ev>>, stop_after_sleeps: u32, pending: u32) -> Self {
            Self {
                log,
                sleeps: Cell::new(0),
                stop_after_sleeps,
                pending: Cell::new(pending),
                seed: 1,
                notices: RefCell::new(Vec::new()),
                counts: RefCell::new(VecDeque::new()),
                last_counts: Cell::new([0; ROWS]),
                calls: RefCell::new(Vec::new()),
                applied: RefCell::new(Vec::new()),
                trace: RefCell::new(Vec::new()),
                crash_log: RefCell::new(Vec::new()),
                vmt: RefCell::new(VecDeque::new()),
                vmt_calls: Cell::new(0),
                mod_answer_reloads: Cell::new(0),
                password_retries: Cell::new(0),
                #[cfg(feature = "devdump")]
                devdump_wanted: Cell::new(false),
                #[cfg(feature = "devdump")]
                devdump_answers: RefCell::new(VecDeque::new()),
                #[cfg(feature = "devdump")]
                devdump_runs: Cell::new(0),
                #[cfg(feature = "devdump")]
                devdump_ticks: RefCell::new(Vec::new()),
            }
        }
    }

    impl WatchEnv for FakeEnv<'_> {
        fn check_log_file(&self) {
            self.calls.borrow_mut().push("log file");
        }
        fn emit_activity(&self) {
            self.calls.borrow_mut().push("emit");
        }
        fn sleep_ms(&self, ms: u32) {
            self.log.borrow_mut().push(Ev::Sleep(ms));
            self.sleeps.set(self.sleeps.get() + 1);
            assert!(self.sleeps.get() < 100, "watcher loop did not terminate");
        }
        fn keep_running(&self) -> bool {
            self.calls.borrow_mut().push("running");
            self.sleeps.get() < self.stop_after_sleeps
        }
        fn arxan_maintain(&self) {
            self.log.borrow_mut().push(Ev::Maintain);
        }
        fn arxan_maintenance_pending(&self) -> bool {
            let p = self.pending.get();
            if p == 0 {
                return false;
            }
            self.pending.set(p - 1);
            true
        }
        fn apply(&self, conf: &Conf) {
            let file = String::from_utf8(conf.to_bytes(Eol::Lf)).unwrap();
            let value = |key: &str| {
                let line = file.lines().find_map(|l| l.strip_prefix(key));
                line.unwrap().to_string()
            };
            self.applied
                .borrow_mut()
                .push((value("playername="), value("networkpassword=")));
            self.log.borrow_mut().push(Ev::Apply);
        }
        fn retry_password(&self) {
            self.password_retries.set(self.password_retries.get() + 1);
        }
        fn write_seed(&self, value: i32) {
            self.log.borrow_mut().push(Ev::Seed(value));
        }
        fn time_seed(&self) -> u32 {
            self.seed
        }
        fn show_conf_unreadable(&self) {
            self.calls.borrow_mut().push("conf unreadable");
        }
        fn show_degraded_notice(&self) {
            let at = self.log.borrow().len();
            self.notices.borrow_mut().push(at);
        }
        fn recovery_counts(&self) -> [u32; ROWS] {
            if let Some(c) = self.counts.borrow_mut().pop_front() {
                self.last_counts.set(c);
            }
            self.last_counts.get()
        }
        fn log_recovery(&self, line: fmt::Arguments<'_>) {
            self.trace.borrow_mut().push(line.to_string());
        }
        fn write_crash_log(&self, line: fmt::Arguments<'_>) {
            self.crash_log.borrow_mut().push(line.to_string());
        }
        fn recheck_lobby_vmt(&self) -> Option<Recheck> {
            self.vmt_calls.set(self.vmt_calls.get() + 1);
            self.vmt.borrow_mut().pop_front()
        }
        fn reload_mod_answers(&self) {
            self.mod_answer_reloads
                .set(self.mod_answer_reloads.get() + 1);
        }
        #[cfg(feature = "devdump")]
        fn devdump_requested(&self) -> bool {
            self.devdump_wanted.get()
        }
        #[cfg(feature = "devdump")]
        fn devdump_run(&self) -> Option<bool> {
            self.devdump_runs.set(self.devdump_runs.get() + 1);
            self.devdump_ticks.borrow_mut().push(self.sleeps.get());
            self.devdump_answers.borrow_mut().pop_front().flatten()
        }
    }

    fn conf_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bo3p-confwatch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn std_conf_fs_reports_missing_then_present_and_round_trips() {
        let dir = conf_dir("rt");
        let fs = StdConfFs::new(&dir);
        assert_eq!(fs.path, dir.join("blackops3patch.conf"));
        assert_eq!(fs.stat(), Stat::Missing);
        assert_eq!(fs.read(), None);
        assert!(fs.write_new(b"debuglog=1\r\n"));
        assert!(!fs.write_new(b"never over a file already there"));
        assert!(matches!(fs.stat(), Stat::Present(_)));
        assert_eq!(
            fs.read().as_deref().map(Vec::as_slice),
            Some(&b"debuglog=1\r\n"[..])
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn file_times_before_and_after_1970_stay_distinct() {
        let e = std::time::UNIX_EPOCH;
        let d = std::time::Duration::from_secs(5);
        assert_ne!(nanos(e + d), nanos(e - d));
        assert_eq!(nanos(e + d), nanos(e + d));
    }

    const T1: Stat = Stat::Present(FileStamp::new(1, 9));
    const T2: Stat = Stat::Present(FileStamp::new(2, 9));

    fn run_ticks<'a>(
        log: &'a RefCell<Vec<Ev>>,
        stat: Stat,
        file: Option<&[u8]>,
        sleeps: u32,
        setup: impl FnOnce(&FakeEnv<'a>),
    ) -> FakeEnv<'a> {
        let fs = FakeFs::new(&[stat], file, log);
        let env = FakeEnv::new(log, sleeps, 0);
        setup(&env);
        let mut watch = ConfWatch::default();
        assert!(watch.det.observe(T1));
        run(Conf::default(), watch, &fs, &env);
        env
    }

    #[test]
    fn msvc_rand_first_matches_the_spec_vectors() {
        assert_eq!(msvc_rand_first(0), 38);
        assert_eq!(msvc_rand_first(1), 41);
        assert_eq!(msvc_rand_first(1_731_572_160), 8956);
        assert_eq!(msvc_rand_first(1_763_078_400), 3559);
    }

    #[test]
    fn msvc_rand_first_stays_in_0_to_32767() {
        for seed in [u32::MAX, u32::MAX / 2, 12345, 0xDEAD_BEEF] {
            assert!((0..=32767).contains(&msvc_rand_first(seed)));
        }
    }

    #[test]
    fn initial_load_writes_crlf_defaults_when_the_file_is_missing_then_applies() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[Stat::Missing, T1], None, &log);
        let env = FakeEnv::new(&log, 0, 0);
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &env);
        let defaults = Conf::default().to_bytes(Eol::CrLf);
        assert_eq!(
            *log.borrow(),
            vec![Ev::Stat, Ev::Write(defaults), Ev::Stat, Ev::Apply]
        );
        assert!(!watch.det.observe(T1));
    }

    #[test]
    fn initial_load_reads_an_existing_file_and_applies() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[T1], Some(b"isfriendsonly=1\n"), &log);
        let env = FakeEnv::new(&log, 0, 0);
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &env);
        assert_eq!(*log.borrow(), vec![Ev::Stat, Ev::Read, Ev::Stat, Ev::Apply]);
        assert!(!watch.det.observe(T1));
    }

    #[test]
    fn initial_load_applies_even_when_the_file_cannot_be_opened() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[T1], None, &log);
        let env = FakeEnv::new(&log, 0, 0);
        load_initial(&mut Conf::default(), &mut ConfWatch::default(), &fs, &env);
        let mut want = vec![Ev::Stat, Ev::Read, Ev::Stat];
        for _ in 1..START_TRIES {
            want.extend([Ev::Sleep(START_RETRY_MS), Ev::Stat, Ev::Read, Ev::Stat]);
        }
        want.push(Ev::Apply);
        assert_eq!(*log.borrow(), want);
    }

    #[test]
    fn watcher_seeds_once_then_maintains_first_on_every_iteration() {
        let log = RefCell::new(Vec::new());
        let _env = run_ticks(&log, T1, Some(b""), 2, |_| {});
        assert_eq!(
            *log.borrow(),
            vec![
                Ev::Seed(41),
                Ev::Maintain,
                Ev::Stat,
                Ev::Sleep(1000),
                Ev::Maintain,
                Ev::Stat,
                Ev::Sleep(1000),
                Ev::Maintain,
            ]
        );
    }

    #[test]
    fn the_log_file_is_checked_then_activity_emitted_first_every_tick() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 3, |_| {});
        let calls = env.calls.borrow();
        assert_eq!(calls.len(), 12, "four ticks, three calls each: {calls:?}");
        for tick in calls.chunks(3) {
            assert_eq!(tick, ["log file", "emit", "running"]);
        }
    }

    #[test]
    fn watcher_asks_for_the_degraded_notice_once_before_the_loop() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 3, |_| {});
        assert_eq!(*env.notices.borrow(), [1]);
        assert_eq!(log.borrow()[0], Ev::Seed(41));
    }

    #[test]
    fn watcher_reapplies_when_the_file_changes_or_is_deleted() {
        let read = vec![Ev::Stat, Ev::Read, Ev::Stat, Ev::Apply];
        let deleted = vec![Ev::Stat, Ev::Apply];
        for (stat, tick) in [(T2, read), (Stat::Missing, deleted)] {
            let log = RefCell::new(Vec::new());
            let env = run_ticks(&log, stat, Some(b"playername=A\n"), 1, |_| {});
            let mut want = vec![Ev::Seed(41), Ev::Maintain];
            want.extend(tick);
            want.extend([Ev::Sleep(1000), Ev::Maintain]);
            assert_eq!(*log.borrow(), want, "{stat:?}");
            assert!(env.trace.borrow().is_empty(), "{stat:?}");
        }
    }

    const REAL: &[u8] = b"playername=Al\nnetworkpassword=pw\n";

    fn real() -> (String, String) {
        ("Al".into(), "pw".into())
    }

    fn start_and_run<'a>(
        log: &'a RefCell<Vec<Ev>>,
        stats: &[Stat],
        first_reads: &[Option<&[u8]>],
        ticks: u32,
    ) -> FakeEnv<'a> {
        let fs = FakeFs::new(stats, Some(REAL), log);
        *fs.first_reads.borrow_mut() = first_reads.iter().map(|r| r.map(<[u8]>::to_vec)).collect();
        let env = FakeEnv::new(log, ticks, 0);
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &env);
        run(conf, watch, &fs, &env);
        env
    }

    #[test]
    fn a_conf_unreadable_at_start_is_applied_once_it_can_be_read() {
        let log = RefCell::new(Vec::new());
        let env = start_and_run(&log, &[T1], &[None; 7], START_TRIES + 6);
        let applied = env.applied.borrow();
        assert_eq!(
            applied.len(),
            2,
            "defaults once, then the file: {applied:?}"
        );
        assert_eq!(applied[0].1, "");
        assert_eq!(applied[1], real());
        assert_eq!(
            *env.trace.borrow(),
            ["conf: blackops3patch.conf cannot be read, trying again every second"]
        );
        let told = |c: &&&str| **c == "conf unreadable";
        assert_eq!(env.calls.borrow().iter().filter(told).count(), 1);
        assert_eq!(
            *env.crash_log.borrow(),
            ["conf: blackops3patch.conf could not be read at start, default settings used"]
        );
    }

    #[test]
    fn a_conf_held_briefly_at_start_is_read_before_the_defaults_are_used() {
        let log = RefCell::new(Vec::new());
        let env = start_and_run(&log, &[T1], &[None, None], START_TRIES);
        assert_eq!(*env.applied.borrow(), [real()]);
        assert!(!env.calls.borrow().contains(&"conf unreadable"));
        assert!(env.crash_log.borrow().is_empty());
    }

    #[test]
    fn an_unreadable_change_keeps_the_settings_and_is_retried() {
        let log = RefCell::new(Vec::new());
        let first = [Some(&b"playername=Old\n"[..]), None, None];
        let env = start_and_run(&log, &[T1, T1, T2], &first, 5);
        let applied = env.applied.borrow();
        assert_eq!(applied.len(), 2, "{applied:?}");
        assert_eq!(applied[0].0, "Old");
        assert_eq!(applied[1], real());
        assert_eq!(env.trace.borrow().len(), 1);
    }

    #[test]
    fn a_second_unreadable_spell_is_logged_again() {
        let log = RefCell::new(Vec::new());
        let stats = [T1, T1, T1, T1, T2];
        let env = start_and_run(&log, &stats, &[None, Some(REAL), None], 5);
        assert_eq!(env.trace.borrow().len(), 2);
        assert_eq!(env.applied.borrow().last(), Some(&real()));
    }

    #[test]
    fn a_conf_that_changes_during_the_read_is_not_applied_until_it_settles() {
        let grown = Stat::Present(FileStamp::new(2, 40));
        for during in [T2, grown, Stat::Error] {
            let log = RefCell::new(Vec::new());
            let half = [Some(&b"playername=Al\n"[..]), Some(&b"playername=Ha"[..])];
            let stats = [T1, T1, Stat::Present(FileStamp::new(2, 5)), during, T2];
            let env = start_and_run(&log, &stats, &half, 4);
            assert_eq!(
                *env.applied.borrow(),
                [("Al".into(), String::new()), real()],
                "{during:?}"
            );
            assert!(env.trace.borrow().is_empty());
        }
    }

    #[test]
    fn an_emptied_conf_waits_a_tick_for_the_editor_to_write_it() {
        let empty = Stat::Present(FileStamp::new(2, 0));
        let log = RefCell::new(Vec::new());
        let stats = [T1, T1, empty, empty, T2];
        let env = start_and_run(&log, &stats, &[Some(REAL), Some(b"")], 4);
        assert_eq!(*env.applied.borrow(), [real(), real()]);
        assert_eq!(
            log.borrow().iter().filter(|e| **e == Ev::Read).count(),
            3,
            "read empty, then read whole"
        );

        let log = RefCell::new(Vec::new());
        let reads = [Some(REAL), Some(&b""[..]), Some(&b""[..])];
        let env = start_and_run(&log, &[T1, T1, empty], &reads, 5);
        assert_eq!(env.applied.borrow().len(), 2, "left empty: applied once");
    }

    #[test]
    fn a_conf_made_while_ours_was_being_written_is_read_on_the_next_tick() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[Stat::Missing, T1], Some(REAL), &log);
        fs.taken.set(true);
        let env = FakeEnv::new(&log, 3, 0);
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &env);
        run(conf, watch, &fs, &env);
        assert_eq!(env.applied.borrow().len(), 2);
        assert_eq!(env.applied.borrow().last(), Some(&real()));
    }

    #[test]
    fn a_conf_cut_mid_line_waits_a_tick_for_the_rest() {
        let half = Stat::Present(FileStamp::new(2, 5));
        let log = RefCell::new(Vec::new());
        let reads = [Some(REAL), Some(&b"playername=Al\nnetwork"[..])];
        let env = start_and_run(&log, &[T1, T1, half, half, T2], &reads, 4);
        assert_eq!(*env.applied.borrow(), [real(), real()], "never the half");

        let log = RefCell::new(Vec::new());
        let whole = &b"playername=New"[..];
        let reads = [Some(REAL), Some(whole), Some(whole)];
        let env = start_and_run(&log, &[T1, T1, half], &reads, 5);
        let applied = env.applied.borrow();
        assert_eq!(applied.len(), 2, "no last line break: a tick late, once");
        assert_eq!(applied[1].0, "New");
    }

    #[test]
    fn at_start_a_conf_without_a_last_line_break_applies_at_once() {
        let log = RefCell::new(Vec::new());
        let text = &b"playername=Al\nnetworkpassword=pw"[..];
        let env = start_and_run(&log, &[T1], &[Some(text), Some(text)], 4);
        assert_eq!(
            *env.applied.borrow(),
            [real(), real()],
            "and once more when it has settled"
        );
    }

    #[test]
    fn watcher_ignores_a_filesystem_error() {
        let log = RefCell::new(Vec::new());
        let _env = run_ticks(&log, Stat::Error, Some(b""), 1, |_| {});
        assert!(!log.borrow().contains(&Ev::Apply));
    }

    #[test]
    fn watcher_logs_row_name_and_count_once_per_change() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 4, |env| {
            let at = |pairs: &[(usize, u32)]| {
                let mut c = [0u32; ROWS];
                for &(i, n) in pairs {
                    c[i] = n;
                }
                c
            };
            *env.counts.borrow_mut() = VecDeque::from([
                at(&[(4, 1)]),
                at(&[(4, 1)]),
                at(&[(4, 3), (16, 1)]),
                at(&[(4, 3), (16, 1)]),
            ]);
        });
        assert_eq!(
            *env.trace.borrow(),
            [
                "exceptions: recovered EXC-005 character-index 1 time(s) (total 1)",
                "exceptions: recovered EXC-005 character-index 2 time(s) (total 3)",
                "exceptions: recovered EXC-017 entity-impact-type 1 time(s) (total 1)",
            ]
        );
        assert_eq!(
            *env.crash_log.borrow(),
            [
                "recovery: EXC-005 character-index first recovered",
                "recovery: EXC-017 entity-impact-type first recovered",
            ]
        );
        assert_eq!(
            log.borrow()
                .iter()
                .filter(|e| **e == Ev::Sleep(1000))
                .count(),
            4
        );
    }

    #[test]
    fn watcher_logs_vmt_reapply_and_a_foreign_table_once() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 8, |env| {
            *env.vmt.borrow_mut() = VecDeque::from([
                Recheck::Reapplied,
                Recheck::Elsewhere(0x10),
                Recheck::Elsewhere(0x10),
                Recheck::Unreadable,
                Recheck::Elsewhere(0x10),
                Recheck::Elsewhere(0x20),
                Recheck::Unchanged,
                Recheck::Elsewhere(0x20),
            ]);
        });
        let trace: Vec<String> = env
            .trace
            .borrow()
            .iter()
            .filter(|l| l.starts_with("net:"))
            .cloned()
            .collect();
        assert_eq!(trace.len(), 3, "{trace:?}");
        assert!(trace[0].contains("re-applied"));
        assert!(trace[1].contains("0x10") && trace[2].contains("0x20"));
    }

    #[test]
    fn seen_tables_remember_the_last_four_and_evict_the_oldest() {
        let mut s = SeenTables::default();
        assert!(s.first_sight(1) && !s.first_sight(1));
        for v in 2..=4 {
            assert!(s.first_sight(v));
        }
        assert!(!s.first_sight(1) && !s.first_sight(4));
        assert!(s.first_sight(5));
        assert!(s.first_sight(1));
    }

    #[test]
    fn vmt_recheck_runs_every_tick_and_a_skip_logs_nothing() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 2, |env| {
            *env.vmt.borrow_mut() = VecDeque::from([Recheck::Unchanged; 10]);
        });
        assert_eq!(env.vmt_calls.get(), 2);
        assert!(env.trace.borrow().iter().all(|l| !l.starts_with("net:")));
    }

    #[test]
    fn mod_answers_and_password_are_checked_every_tick() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 3, |_| {});
        assert_eq!(env.mod_answer_reloads.get(), 3);
        assert_eq!(env.password_retries.get(), 3);
    }

    #[cfg(not(feature = "devdump"))]
    #[test]
    fn devdump_key_ignored_without_feature() {
        let sequence = |file: &[u8]| {
            let log = RefCell::new(Vec::new());
            let fs = FakeFs::new(&[T2], Some(file), &log);
            let env = FakeEnv::new(&log, 2, 0);
            let mut conf = Conf::default();
            conf.load_into(file);
            let bytes = conf.to_bytes(Eol::CrLf);
            let mut watch = ConfWatch::default();
            assert!(watch.det.observe(T1));
            run(conf, watch, &fs, &env);
            let trace = env.trace.borrow().clone();
            (bytes, log.into_inner(), trace)
        };
        assert_eq!(
            sequence(b"playername=A\ndevdump=1\n"),
            sequence(b"playername=A\n")
        );
    }

    #[cfg(feature = "devdump")]
    #[test]
    fn devdump_runs_once_after_activation() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 6, |env| {
            env.devdump_wanted.set(true);
            *env.devdump_answers.borrow_mut() =
                VecDeque::from([None, None, Some(true), Some(true)]);
        });
        assert_eq!(env.devdump_runs.get(), 3);
    }

    #[cfg(feature = "devdump")]
    #[test]
    fn devdump_never_runs_unrequested() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 3, |env| {
            *env.devdump_answers.borrow_mut() = VecDeque::from([Some(true); 5]);
        });
        assert_eq!(env.devdump_runs.get(), 0, "not requested");
    }

    #[cfg(feature = "devdump")]
    #[test]
    fn devdump_waits_for_arxan_post_ready_reapply() {
        let log = RefCell::new(Vec::new());
        let env = run_ticks(&log, T1, Some(b""), 5, |env| {
            env.pending.set(2);
            env.devdump_wanted.set(true);
            *env.devdump_answers.borrow_mut() = VecDeque::from([Some(true)]);
        });
        assert_eq!(*env.devdump_ticks.borrow(), [2]);
    }
}
