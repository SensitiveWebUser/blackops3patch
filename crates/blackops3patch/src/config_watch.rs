// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::exceptions::{ROW_NAMES, ROWS, recovery_delta};
use crate::net::vmt::Recheck;
use contracts::conf::{ChangeDetector, Conf, Eol, FileStamp, Stat};
use core::fmt;
use std::path::PathBuf;
use std::time::Duration;
use zeroize::Zeroizing;

pub const PERIOD_MS: u32 = 1000;

const START_WAIT: Duration = Duration::from_secs(5);
const START_RETRY_MS: u32 = 100;
const GONE_WAIT: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartOnly {
    pub incoming_voice: bool,
    pub no_network_dlls: bool,
}

impl StartOnly {
    /// The settings file's names for what differs in `other`.
    fn differing(self, other: Self) -> Vec<&'static str> {
        [
            (
                self.incoming_voice != other.incoming_voice,
                "allowincomingvoice",
            ),
            (
                self.no_network_dlls != other.no_network_dlls,
                "protection.CFG-017",
            ),
        ]
        .into_iter()
        .filter_map(|(differs, name)| differs.then_some(name))
        .collect()
    }
}

pub trait ConfFs {
    fn stat(&self) -> Stat;
    fn read(&self) -> Option<Zeroizing<Vec<u8>>>;
    fn write_new(&self, bytes: &[u8]) -> bool;
}

pub trait WatchEnv {
    fn check_log_file(&self);
    fn emit_activity(&self);
    fn sleep_ms(&self, ms: u32);
    fn now_ms(&self) -> u64;
    fn keep_running(&self) -> bool;
    fn arxan_maintain(&self);
    fn apply(&self, conf: &Conf);
    /// The settings that only count when the game starts, as they were then.
    fn started_with(&self) -> StartOnly;
    /// The same settings as `conf`, now applied, asks for them.
    fn start_only(&self, conf: &Conf) -> StartOnly;
    fn retry_password(&self);
    fn write_seed(&self, value: i32);
    fn time_seed(&self) -> u32;
    fn show_degraded_notice(&self);
    fn show_conf_unreadable(&self, online_waits: bool);
    /// Whether the unread settings are all that keeps online play off.
    fn online_waits(&self) -> bool;
    fn open_online(&self);
    fn log_session(&self);
    fn recovery_counts(&self) -> [u32; ROWS];
    fn log_recovery(&self, line: fmt::Arguments<'_>);
    fn note(&self, line: fmt::Arguments<'_>);
    fn recheck_lobby_vmt(&self) -> Option<Recheck>;
    fn reload_mod_answers(&self);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FirstRead {
    #[default]
    Done,
    Waiting {
        since_ms: u64,
    },
    Overdue {
        since_ms: u64,
    },
}

#[derive(Debug, Default)]
pub struct ConfWatch {
    det: ChangeDetector,
    told: bool,
    unfinished: Option<(Stat, u64)>,
    first: FirstRead,
    missing_ms: Option<u64>,
}

impl ConfWatch {
    /// Whether the file has been missing for long enough to count as deleted, not as being saved.
    fn is_gone(&mut self, seen: Stat, now_ms: u64) -> bool {
        if seen != Stat::Missing {
            self.missing_ms = None;
            return false;
        }
        let since_ms = *self.missing_ms.get_or_insert(now_ms);
        Duration::from_millis(now_ms.saturating_sub(since_ms)) >= GONE_WAIT
    }

    /// Whether there is a settings file that was not read yet. Online play must stay off until it is.
    pub fn waits(&self) -> bool {
        self.first != FirstRead::Done
    }

    #[cfg(test)]
    pub(crate) fn waiting_for_test() -> Self {
        Self {
            first: FirstRead::Waiting { since_ms: 0 },
            ..Self::default()
        }
    }

    /// Whether the file was read into `conf`. One that is being written is left for a later look.
    fn reload(
        &mut self,
        seen: Stat,
        conf: &mut Conf,
        fs: &impl ConfFs,
        env: &impl WatchEnv,
    ) -> bool {
        if seen == Stat::Missing {
            return true;
        }
        let bytes = fs.read();
        let after = fs.stat();
        let Some(bytes) = bytes else {
            if after != Stat::Missing && !core::mem::replace(&mut self.told, true) {
                env.log_recovery(format_args!(
                    "conf: {} cannot be read, trying again",
                    contracts::files::CONF_FILE
                ));
            }
            self.det.forget();
            return false;
        };
        self.told = false;
        let unfinished = self.unfinished.take().filter(|(stat, _)| *stat == seen);
        if after != seen {
            self.det.forget();
            return false;
        }
        if !bytes.ends_with(b"\n") {
            let now_ms = env.now_ms();
            let (_, since_ms) = unfinished.unwrap_or((seen, now_ms));
            if now_ms.saturating_sub(since_ms) < u64::from(START_RETRY_MS) {
                self.unfinished = Some((seen, since_ms));
                self.det.forget();
                return false;
            }
        }
        conf.load_into(&bytes);
        true
    }
}

/// Reads the settings once, or writes the defaults when there is no file. A file that is there but
/// could not be read is left to [`run`], which must then open online play. Never waits.
pub fn load_initial(conf: &mut Conf, watch: &mut ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    let since_ms = env.now_ms();
    let stat = fs.stat();
    watch.det.observe(stat);
    let read = if stat == Stat::Missing {
        let written = fs.write_new(&conf.to_bytes(Eol::CrLf));
        let now = fs.stat();
        watch.det.observe(now);
        written || now == Stat::Missing
    } else {
        watch.reload(stat, conf, fs, env)
    };
    if read {
        env.apply(conf);
        note_restart(conf, env);
    } else {
        watch.first = FirstRead::Waiting { since_ms };
    }
}

/// Names the settings of `conf`, now applied, that count only from the next game start.
fn note_restart(conf: &Conf, env: &impl WatchEnv) {
    let late = env.started_with().differing(env.start_only(conf));
    if !late.is_empty() {
        env.note(format_args!(
            "conf: restart the game to use {}",
            late.join(" and ")
        ));
    }
}

fn look(conf: &mut Conf, watch: &mut ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    let seen = fs.stat();
    let changed = watch.det.observe(seen);
    let since_ms = match watch.first {
        FirstRead::Done => {
            if changed && watch.reload(seen, conf, fs, env) {
                env.apply(conf);
            }
            return;
        }
        FirstRead::Waiting { since_ms } | FirstRead::Overdue { since_ms } => since_ms,
    };
    let file = contracts::files::CONF_FILE;
    let now_ms = env.now_ms();
    let waited = Duration::from_millis(now_ms.saturating_sub(since_ms));
    let over = waited >= START_WAIT;
    let secs = waited.as_secs_f32();
    let missing = seen == Stat::Missing;
    let gone = watch.is_gone(seen, now_ms);
    let online = env.online_waits();
    if (gone && over) || (!missing && watch.reload(seen, conf, fs, env)) {
        watch.first = FirstRead::Done;
        env.apply(conf);
        env.open_online();
        let how = if gone {
            "is gone, default settings used"
        } else {
            "was read"
        };
        let held = if online {
            ", online play waited for it"
        } else {
            ""
        };
        env.note(format_args!("conf: {file} {how} after {secs:.1} s{held}"));
        note_restart(conf, env);
        env.log_session();
    } else if over && !missing && matches!(watch.first, FirstRead::Waiting { .. }) {
        watch.first = FirstRead::Overdue { since_ms };
        env.apply(conf);
        let held = if online {
            ", online play is off until it can be"
        } else {
            ""
        };
        env.note(format_args!(
            "conf: {file} could not be read for {secs:.1} s, default settings used{held}"
        ));
        env.log_session();
        env.show_conf_unreadable(online);
    }
}

/// Sleeps until the next tick. While the first read is outstanding it looks at the file meanwhile.
fn rest(conf: &mut Conf, watch: &mut ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    let mut left = PERIOD_MS;
    while matches!(watch.first, FirstRead::Waiting { .. }) && left > START_RETRY_MS {
        env.sleep_ms(START_RETRY_MS);
        left -= START_RETRY_MS;
        look(conf, watch, fs, env);
    }
    env.sleep_ms(left);
}

// CFG-007: Settings changes that are missed or read half-written.
// CFG-016: A predictable value in game memory.
pub fn run(mut conf: Conf, mut watch: ConfWatch, fs: &impl ConfFs, env: &impl WatchEnv) {
    env.write_seed(msvc_rand_first(env.time_seed()));
    env.show_degraded_notice();
    let mut recoveries = [0u32; ROWS];
    let mut elsewhere = SeenTables::default();
    loop {
        env.check_log_file();
        env.emit_activity();
        env.arxan_maintain();
        if !env.keep_running() {
            break;
        }
        look(&mut conf, &mut watch, fs, env);
        env.retry_password();
        env.reload_mod_answers();
        recoveries = report_recoveries(&recoveries, env);
        if let Some(found) = env.recheck_lobby_vmt() {
            report_vmt(found, &mut elsewhere, env);
        }
        rest(&mut conf, &mut watch, fs, env);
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
            env.note(format_args!("recovery: {name} first recovered"));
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
            logging::rest();
            logging::reopen_if_missing();
        }
        fn emit_activity(&self) {
            crate::state::LIFECYCLE.write_checklist(&crate::lifecycle::live::Live);
            let t = crate::protections::LiveTelemetry;
            crate::protections::activity::emit_all(&t, crate::protections::Telemetry::now_ms(&t));
            crate::net::auth::story::emit(&t);
            crate::journal::live::tick();
        }
        fn sleep_ms(&self, ms: u32) {
            std::thread::sleep(std::time::Duration::from_millis(u64::from(ms)));
        }
        fn now_ms(&self) -> u64 {
            crate::net::live::now_ms()
        }
        fn keep_running(&self) -> bool {
            true
        }
        fn arxan_maintain(&self) {
            ARXAN.maintain(&crate::arxan::live::LiveImage);
        }
        fn apply(&self, conf: &Conf) {
            crate::settings::apply(conf, &SETTINGS, &crate::settings::live::LiveEffects);
        }
        fn started_with(&self) -> StartOnly {
            use crate::lifecycle::{Protect as _, live::Live};
            StartOnly {
                incoming_voice: Live.incoming_voice_allowed(),
                no_network_dlls: crate::image_load_policy::live::mode_at_start()
                    == crate::protections::Mode::Enforce,
            }
        }
        fn start_only(&self, conf: &Conf) -> StartOnly {
            let images = crate::protections::registry::CFG_017.mode();
            StartOnly {
                incoming_voice: conf.allowincomingvoice,
                no_network_dlls: images == crate::protections::Mode::Enforce,
            }
        }
        fn retry_password(&self) {
            crate::settings::retry_pending_password(&SETTINGS, &crate::settings::live::LiveEffects);
        }
        fn write_seed(&self, value: i32) {
            let Some(game) = crate::state::GAME.get() else {
                return;
            };
            let at = game.addr(game_data::addr::MAIN_THREAD_RAND_TARGET) as *mut i32;
            // SAFETY: a dword global of the game; the watcher starts only on a supported build.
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
        fn show_conf_unreadable(&self, online_waits: bool) {
            crate::report::show_conf_unreadable(online_waits);
        }
        fn online_waits(&self) -> bool {
            crate::net::auth::mode() == crate::net::auth::AuthMode::Starting
        }
        fn open_online(&self) {
            crate::net::auth::open();
        }
        fn log_session(&self) {
            use crate::lifecycle::{Protect as _, live::Live};
            logging::always!(logging::Level::Info, "{}", Live.session());
        }
        fn recovery_counts(&self) -> [u32; ROWS] {
            crate::exceptions::recovery_snapshot(&crate::exceptions::RECOVERY_COUNTERS)
        }
        fn log_recovery(&self, line: fmt::Arguments<'_>) {
            logging::warn!("{line}");
        }
        fn note(&self, line: fmt::Arguments<'_>) {
            logging::event(crate::journal::NOTE, line);
        }
        fn recheck_lobby_vmt(&self) -> Option<Recheck> {
            crate::net::vmt::recheck_vmt()
        }
        fn reload_mod_answers(&self) {
            crate::lua::consent::live::reload();
        }
    }

    pub fn load() -> (Conf, ConfWatch) {
        let fs = StdConfFs::new(crate::paths::data_dir());
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, &fs, &LiveEnv);
        (conf, watch)
    }

    pub fn start((conf, watch): (Conf, ConfWatch)) -> bool {
        let fs = StdConfFs::new(crate::paths::data_dir());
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
    use crate::net::auth::{AuthMode, AuthState};
    use crate::settings::{Settings, SettingsEffects};
    use contracts::conf::{Eol, FileStamp};
    use netauth_engine::prs::{Configure, PrsState};
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Ev {
        Stat,
        Read,
        Write(Vec<u8>),
        Maintain,
        Apply,
        Open,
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

    struct SavedOver<'a> {
        now_ms: &'a Cell<u64>,
        gone: core::ops::Range<u64>,
    }

    impl ConfFs for SavedOver<'_> {
        fn stat(&self) -> Stat {
            if self.gone.contains(&self.now_ms.get()) {
                Stat::Missing
            } else if self.now_ms.get() < self.gone.start {
                T1
            } else {
                T2
            }
        }
        fn read(&self) -> Option<Zeroizing<Vec<u8>>> {
            (self.now_ms.get() >= self.gone.end).then(|| Zeroizing::new(REAL.to_vec()))
        }
        fn write_new(&self, _bytes: &[u8]) -> bool {
            panic!("there is a file at start")
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Packet {
        at_ms: u64,
        let_in: bool,
        password: bool,
        friends_only: bool,
    }

    struct Online {
        auth: AuthState,
        prs: PrsState,
        settings: Settings,
        now_ms: Cell<u64>,
        packets: RefCell<Vec<Packet>>,
    }

    impl Online {
        fn new() -> Self {
            Self {
                auth: AuthState::new(),
                prs: PrsState::new(),
                settings: Settings::new(),
                now_ms: Cell::new(0),
                packets: RefCell::new(Vec::new()),
            }
        }
        /// A remote packet arrives: notes whether it is let in, and the settings in force.
        fn packet(&self) {
            self.packets.borrow_mut().push(Packet {
                at_ms: self.now_ms.get(),
                let_in: !self.auth.mode().refuses_remote(),
                password: self.prs.has_password(),
                friends_only: self.settings.friends_gate(),
            });
        }
        fn first_let_in(&self) -> Option<Packet> {
            self.packets.borrow().iter().copied().find(|p| p.let_in)
        }
    }

    impl SettingsEffects for Online {
        fn set_trace(&self, _on: bool) {
            self.packet();
        }
        fn arxan_active(&self) -> bool {
            true
        }
        fn write_name_to_game(&self, _name: &[u8]) {
            self.packet();
        }
        fn now_ms(&self) -> u64 {
            self.now_ms.get()
        }
        fn log(&self, _level: logging::Level, _line: fmt::Arguments<'_>) {
            self.packet();
        }
        fn apply_protections(&self, _o: &contracts::protect::Overrides) {
            self.packet();
        }
        fn configure_prs(&self, pass: &[u8], now_ms: u64) -> Configure {
            self.packet();
            self.prs.configure(pass, now_ms)
        }
        fn set_dedicated_allowed(&self, _on: bool) {
            self.packet();
        }
    }

    struct FakeEnv<'a> {
        log: &'a RefCell<Vec<Ev>>,
        sleeps: Cell<u32>,
        stop_after_sleeps: u32,
        seed: u32,
        notices: RefCell<Vec<usize>>,
        counts: RefCell<VecDeque<[u32; ROWS]>>,
        last_counts: Cell<[u32; ROWS]>,
        calls: RefCell<Vec<&'static str>>,
        applied: RefCell<Vec<(String, String)>>,
        trace: RefCell<Vec<String>>,
        notes: RefCell<Vec<String>>,
        vmt: RefCell<VecDeque<Recheck>>,
        vmt_calls: Cell<u32>,
        mod_answer_reloads: Cell<u32>,
        password_retries: Cell<u32>,
        online: Online,
        boxes: RefCell<Vec<(u64, bool)>>,
        sessions: Cell<u32>,
        held_for_a_second: RefCell<Option<std::fs::File>>,
        started_with: Cell<StartOnly>,
    }

    impl<'a> FakeEnv<'a> {
        fn new(log: &'a RefCell<Vec<Ev>>, stop_after_sleeps: u32) -> Self {
            Self {
                log,
                sleeps: Cell::new(0),
                stop_after_sleeps,
                seed: 1,
                notices: RefCell::new(Vec::new()),
                counts: RefCell::new(VecDeque::new()),
                last_counts: Cell::new([0; ROWS]),
                calls: RefCell::new(Vec::new()),
                applied: RefCell::new(Vec::new()),
                trace: RefCell::new(Vec::new()),
                notes: RefCell::new(Vec::new()),
                vmt: RefCell::new(VecDeque::new()),
                vmt_calls: Cell::new(0),
                mod_answer_reloads: Cell::new(0),
                password_retries: Cell::new(0),
                online: Online::new(),
                boxes: RefCell::new(Vec::new()),
                sessions: Cell::new(0),
                held_for_a_second: RefCell::new(None),
                started_with: Cell::new(StartOnly::default()),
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
            self.online.packet();
            let now = self.online.now_ms.get() + u64::from(ms);
            self.online.now_ms.set(now);
            if now >= 1000 {
                drop(self.held_for_a_second.take());
            }
        }
        fn now_ms(&self) -> u64 {
            self.online.now_ms.get()
        }
        fn keep_running(&self) -> bool {
            self.calls.borrow_mut().push("running");
            self.sleeps.get() < self.stop_after_sleeps
        }
        fn arxan_maintain(&self) {
            self.log.borrow_mut().push(Ev::Maintain);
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
            crate::settings::apply(conf, &self.online.settings, &self.online);
        }
        fn started_with(&self) -> StartOnly {
            self.started_with.get()
        }
        fn start_only(&self, conf: &Conf) -> StartOnly {
            let images = conf.protections.mode_of("CFG-017");
            StartOnly {
                incoming_voice: conf.allowincomingvoice,
                no_network_dlls: images == Some(contracts::protect::Mode::Enforce),
            }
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
        fn show_conf_unreadable(&self, online_waits: bool) {
            self.calls.borrow_mut().push("conf unreadable");
            self.boxes
                .borrow_mut()
                .push((self.online.now_ms.get(), online_waits));
        }
        fn online_waits(&self) -> bool {
            self.online.auth.mode() == AuthMode::Starting
        }
        fn open_online(&self) {
            self.log.borrow_mut().push(Ev::Open);
            let _ = self.online.auth.mark_ready();
        }
        fn log_session(&self) {
            self.sessions.set(self.sessions.get() + 1);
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
        fn note(&self, line: fmt::Arguments<'_>) {
            self.notes.borrow_mut().push(line.to_string());
        }
        fn recheck_lobby_vmt(&self) -> Option<Recheck> {
            self.vmt_calls.set(self.vmt_calls.get() + 1);
            self.vmt.borrow_mut().pop_front()
        }
        fn reload_mod_answers(&self) {
            self.mod_answer_reloads
                .set(self.mod_answer_reloads.get() + 1);
        }
    }

    #[test]
    fn std_conf_fs_reports_missing_then_present_and_round_trips() {
        let dir = crate::test_dir::TempDir::new("confwatch");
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
        let env = FakeEnv::new(log, sleeps);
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
        let env = FakeEnv::new(&log, 0);
        let (_, mut watch) = load(&fs, &env);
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
        let env = FakeEnv::new(&log, 0);
        let (_, mut watch) = load(&fs, &env);
        assert_eq!(*log.borrow(), vec![Ev::Stat, Ev::Read, Ev::Stat, Ev::Apply]);
        assert!(!watch.det.observe(T1));
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_tried_once_without_a_wait_at_install() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[T1], None, &log);
        let env = FakeEnv::new(&log, 0);
        let (_, watch) = load(&fs, &env);
        assert_eq!(*log.borrow(), [Ev::Stat, Ev::Read, Ev::Stat]);
        assert!(watch.waits());
    }

    #[test]
    fn a_missing_conf_does_not_wait_even_if_the_defaults_cannot_be_saved() {
        for taken in [false, true] {
            let log = RefCell::new(Vec::new());
            let fs = FakeFs::new(&[Stat::Missing], None, &log);
            fs.taken.set(taken);
            let env = FakeEnv::new(&log, 2);
            let (conf, watch) = load(&fs, &env);
            assert!(!watch.waits());
            assert_eq!(env.applied.borrow().len(), 1);
            run(conf, watch, &fs, &env);
            assert!(!log.borrow().contains(&Ev::Sleep(START_RETRY_MS)));
            assert!(env.notes.borrow().is_empty() && env.boxes.borrow().is_empty());
        }
    }

    #[test]
    fn the_defaults_are_applied_when_the_file_cannot_be_opened_for_five_seconds() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[T1], None, &log);
        let env = FakeEnv::new(&log, LOOKS + 1);
        let (conf, watch) = load(&fs, &env);
        run(conf, watch, &fs, &env);
        let log = log.borrow();
        let applied = log.iter().position(|e| *e == Ev::Apply).unwrap();
        let tried = |e: &&Ev| **e == Ev::Read;
        assert_eq!(
            log[..applied].iter().filter(tried).count(),
            LOOKS as usize + 2,
            "at install, when the watcher starts, then every 100 ms"
        );
        assert!(!log.contains(&Ev::Open));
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

    const WAIT_MS: u64 = START_WAIT.as_millis() as u64;
    const LOOKS: u32 = WAIT_MS as u32 / START_RETRY_MS;

    const REAL: &[u8] = b"playername=Al\nnetworkpassword=pw\n";

    fn real() -> (String, String) {
        ("Al".into(), "pw".into())
    }

    fn load(fs: &impl ConfFs, env: &FakeEnv<'_>) -> (Conf, ConfWatch) {
        let mut conf = Conf::default();
        let mut watch = ConfWatch::default();
        load_initial(&mut conf, &mut watch, fs, env);
        (conf, watch)
    }

    fn start_and_run<'a>(
        log: &'a RefCell<Vec<Ev>>,
        stats: &[Stat],
        first_reads: &[Option<&[u8]>],
        ticks: u32,
    ) -> FakeEnv<'a> {
        let fs = FakeFs::new(stats, Some(REAL), log);
        *fs.first_reads.borrow_mut() = first_reads.iter().map(|r| r.map(<[u8]>::to_vec)).collect();
        let env = FakeEnv::new(log, ticks);
        let (conf, watch) = load(&fs, &env);
        if !watch.waits() {
            env.open_online();
        }
        run(conf, watch, &fs, &env);
        env
    }

    #[test]
    fn a_conf_unreadable_at_start_is_applied_once_it_can_be_read() {
        let log = RefCell::new(Vec::new());
        let reads = [None; LOOKS as usize + 3];
        let env = start_and_run(&log, &[T1], &reads, LOOKS + 6);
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
            ["conf: blackops3patch.conf cannot be read, trying again"]
        );
        let told = |c: &&&str| **c == "conf unreadable";
        assert_eq!(env.calls.borrow().iter().filter(told).count(), 1);
        assert_eq!(
            *env.notes.borrow(),
            [
                "conf: blackops3patch.conf could not be read for 5.0 s, default settings used, online play is off until it can be",
                "conf: blackops3patch.conf was read after 7.0 s, online play waited for it",
            ]
        );
        assert_eq!(*env.boxes.borrow(), [(WAIT_MS, true)]);
        assert_eq!(env.sessions.get(), 2);
        let first = env.online.first_let_in().unwrap();
        assert!(first.at_ms >= 7000 && first.password, "{first:?}");
    }

    #[test]
    fn a_conf_freed_after_a_second_opens_online_play_with_no_message() {
        let log = RefCell::new(Vec::new());
        let reads = [None; 11];
        let env = start_and_run(&log, &[T1], &reads, 14);
        assert_eq!(*env.applied.borrow(), [real()]);
        assert!(env.boxes.borrow().is_empty());
        assert_eq!(
            *env.notes.borrow(),
            ["conf: blackops3patch.conf was read after 1.0 s, online play waited for it"]
        );
        assert_eq!(env.sessions.get(), 1);
        let first = env.online.first_let_in().unwrap();
        assert_eq!(first.at_ms, 1000);
        assert_eq!(env.online.auth.mode(), AuthMode::Ready);
    }

    #[test]
    fn a_conf_that_is_never_freed_keeps_online_play_off_and_says_so_once() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[T1], None, &log);
        let env = FakeEnv::new(&log, LOOKS + 30);
        let (conf, watch) = load(&fs, &env);
        run(conf, watch, &fs, &env);
        assert_eq!(*env.boxes.borrow(), [(WAIT_MS, true)]);
        assert_eq!(env.notes.borrow().len(), 1);
        assert_eq!(env.applied.borrow().len(), 1);
        assert_eq!(env.online.auth.mode(), AuthMode::Starting);
        assert_eq!(env.online.first_let_in(), None);
        let maintained = log.borrow().iter().filter(|e| **e == Ev::Maintain).count();
        assert!(maintained >= 30, "every second all the while: {maintained}");
    }

    #[test]
    fn the_password_and_the_gates_are_in_force_before_the_first_remote_packet() {
        for freed_after in [0, 1, 10, LOOKS as usize, LOOKS as usize + 5] {
            let log = RefCell::new(Vec::new());
            let file = &b"isfriendsonly=0\nprivacymode=1\nnetworkpassword=pw\n"[..];
            let fs = FakeFs::new(&[T1], Some(file), &log);
            *fs.first_reads.borrow_mut() = (0..=freed_after).map(|_| None).collect();
            let env = FakeEnv::new(&log, LOOKS + 10);
            let (conf, watch) = load(&fs, &env);
            assert!(watch.waits());
            run(conf, watch, &fs, &env);
            let packets = env.online.packets.borrow();
            assert!(packets.iter().any(|p| p.let_in), "{freed_after}");
            assert!(packets.iter().any(|p| !p.let_in), "{freed_after}");
            for p in packets.iter().filter(|p| p.let_in) {
                assert!(p.password && p.friends_only, "{freed_after}: {p:?}");
            }
        }
    }

    #[test]
    fn a_late_conf_never_opens_online_play_that_is_blocked_for_another_reason() {
        for held in [3, LOOKS as usize + 3] {
            let log = RefCell::new(Vec::new());
            let fs = FakeFs::new(&[T1], Some(REAL), &log);
            *fs.first_reads.borrow_mut() = (0..held).map(|_| None).collect();
            let env = FakeEnv::new(&log, LOOKS + 6);
            env.online.auth.mark_unavailable();
            let (conf, watch) = load(&fs, &env);
            run(conf, watch, &fs, &env);
            assert_eq!(env.applied.borrow().last(), Some(&real()));
            assert_eq!(env.online.auth.mode(), AuthMode::Unavailable);
            assert_eq!(env.online.first_let_in(), None);
            assert!(env.boxes.borrow().iter().all(|(_, online)| !online));
            let notes = env.notes.borrow();
            assert!(!notes.is_empty() && notes.iter().all(|n| !n.contains("online")));
        }
    }

    #[test]
    fn a_conf_cut_short_while_it_is_waited_for_gets_a_second_look() {
        let log = RefCell::new(Vec::new());
        let half = &b"playername=Al\nnetwork"[..];
        let stats = [T1, T1, T1, T1, T2];
        let env = start_and_run(&log, &stats, &[None, Some(half)], 4);
        assert_eq!(*env.applied.borrow(), [real()], "never the half");
        assert!(env.online.first_let_in().unwrap().password);
    }

    #[cfg(windows)]
    #[test]
    fn windows_a_conf_held_by_another_program_is_read_once_it_is_closed() {
        use std::os::windows::fs::OpenOptionsExt as _;
        let dir = crate::test_dir::TempDir::new("confheld");
        let fs = StdConfFs::new(&dir);
        assert!(fs.write_new(REAL));
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&fs.path)
            .unwrap();
        let log = RefCell::new(Vec::new());
        let env = FakeEnv::new(&log, 14);
        env.held_for_a_second.replace(Some(holder));
        let (conf, watch) = load(&fs, &env);
        assert!(watch.waits());
        run(conf, watch, &fs, &env);
        assert_eq!(*env.applied.borrow(), [real()]);
        let first = env.online.first_let_in().unwrap();
        assert!(first.at_ms == 1000 && first.password, "{first:?}");
    }

    #[test]
    fn a_conf_held_briefly_at_start_is_read_before_the_defaults_are_used() {
        let log = RefCell::new(Vec::new());
        let env = start_and_run(&log, &[T1], &[None, None], 5);
        assert_eq!(*env.applied.borrow(), [real()]);
        assert!(!env.calls.borrow().contains(&"conf unreadable"));
        assert_eq!(
            *env.notes.borrow(),
            ["conf: blackops3patch.conf was read after 0.1 s, online play waited for it"]
        );
    }

    #[test]
    fn a_conf_saved_during_the_first_read_never_applies_the_defaults() {
        for during in [&[T2][..], &[Stat::Missing, Stat::Missing, T2]] {
            let log = RefCell::new(Vec::new());
            let stats = [&[T1], during].concat();
            let env = start_and_run(&log, &stats, &[Some(b"playername=Ha")], 5);
            assert_eq!(*env.applied.borrow(), [real()], "{during:?}");
            assert!(env.trace.borrow().is_empty() && env.boxes.borrow().is_empty());
            assert!(env.online.first_let_in().unwrap().password, "{during:?}");
        }
    }

    #[test]
    fn a_conf_that_is_unreadable_then_deleted_at_start_still_gets_every_try_then_counts_as_missing()
    {
        let log = RefCell::new(Vec::new());
        let stats = [T1, T1, Stat::Missing];
        let env = start_and_run(&log, &stats, &[None], LOOKS + 2);
        let retry = |e: &&Ev| **e == Ev::Sleep(START_RETRY_MS);
        assert_eq!(log.borrow().iter().filter(retry).count(), LOOKS as usize);
        assert!(env.boxes.borrow().is_empty());
        assert_eq!(
            *env.notes.borrow(),
            [
                "conf: blackops3patch.conf is gone, default settings used after 5.0 s, online play waited for it"
            ]
        );
        assert_eq!(env.applied.borrow().len(), 1);
        assert_eq!(env.online.first_let_in().unwrap().at_ms, WAIT_MS);
    }

    #[test]
    fn a_conf_missing_for_a_moment_never_opens_online_play_with_the_defaults() {
        for held_ms in [WAIT_MS - 100, WAIT_MS, WAIT_MS + 3000] {
            for gap_ms in [100, 1000, 1900] {
                let log = RefCell::new(Vec::new());
                let env = FakeEnv::new(&log, LOOKS + 30);
                let fs = SavedOver {
                    now_ms: &env.online.now_ms,
                    gone: held_ms..held_ms + gap_ms,
                };
                let (conf, watch) = load(&fs, &env);
                run(conf, watch, &fs, &env);
                let first = env.online.first_let_in().unwrap();
                let case = format!("{held_ms} {gap_ms}: {first:?}");
                assert!(first.password && first.at_ms >= held_ms + gap_ms, "{case}");
                assert_eq!(env.applied.borrow().last(), Some(&real()), "{case}");
                assert!(env.notes.borrow().iter().all(|n| !n.contains("is gone")));
            }
        }
    }

    #[test]
    fn a_conf_deleted_after_the_defaults_were_used_opens_online_play_two_seconds_later() {
        let log = RefCell::new(Vec::new());
        let env = FakeEnv::new(&log, LOOKS + 30);
        let gone_ms = WAIT_MS + 3000;
        let fs = SavedOver {
            now_ms: &env.online.now_ms,
            gone: gone_ms..u64::MAX,
        };
        let (conf, watch) = load(&fs, &env);
        run(conf, watch, &fs, &env);
        assert_eq!(env.online.first_let_in().unwrap().at_ms, gone_ms + 2000);
        assert_eq!(
            env.notes.borrow().last().unwrap(),
            "conf: blackops3patch.conf is gone, default settings used after 10.0 s, online play waited for it"
        );
    }

    #[test]
    fn the_settings_that_need_a_game_restart_are_named_however_late_the_conf_is_read() {
        const VOICE: StartOnly = StartOnly {
            incoming_voice: true,
            no_network_dlls: false,
        };
        const BOTH: StartOnly = StartOnly {
            no_network_dlls: true,
            ..VOICE
        };
        let none = StartOnly::default();
        let voice = &b"allowincomingvoice=1\n"[..];
        let both = &b"allowincomingvoice=1\nprotection.CFG-017=enforce\n"[..];
        for (file, started_with, want) in [
            (REAL, none, None),
            (voice, VOICE, None),
            (both, BOTH, None),
            (voice, none, Some("allowincomingvoice")),
            (both, VOICE, Some("protection.CFG-017")),
            (
                both,
                none,
                Some("allowincomingvoice and protection.CFG-017"),
            ),
        ] {
            for held in [0, 3, LOOKS as usize + 3] {
                let log = RefCell::new(Vec::new());
                let fs = FakeFs::new(&[T1], Some(file), &log);
                *fs.first_reads.borrow_mut() = (0..held).map(|_| None).collect();
                let env = FakeEnv::new(&log, LOOKS + 6);
                env.started_with.set(started_with);
                let (conf, watch) = load(&fs, &env);
                run(conf, watch, &fs, &env);
                let notes = env.notes.borrow();
                let restart = |n: &String| {
                    n.strip_prefix("conf: restart the game to use ")
                        .map(str::to_owned)
                };
                let told: Vec<String> = notes.iter().filter_map(restart).collect();
                assert_eq!(
                    told,
                    want.map(str::to_owned).into_iter().collect::<Vec<_>>()
                );
            }
        }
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
    fn a_conf_made_while_ours_was_being_written_is_read_before_online_play() {
        let log = RefCell::new(Vec::new());
        let fs = FakeFs::new(&[Stat::Missing, T1], Some(REAL), &log);
        fs.taken.set(true);
        let env = FakeEnv::new(&log, 3);
        let (conf, watch) = load(&fs, &env);
        assert!(watch.waits(), "it is there and was not read");
        run(conf, watch, &fs, &env);
        assert_eq!(*env.applied.borrow(), [real()]);
        assert!(env.online.first_let_in().unwrap().password);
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
    fn at_start_a_conf_without_a_last_line_break_applies_once_it_has_settled() {
        let log = RefCell::new(Vec::new());
        let text = Some(&b"playername=Al\nnetworkpassword=pw"[..]);
        let env = start_and_run(&log, &[T1], &[text; 3], 4);
        assert_eq!(*env.applied.borrow(), [real()]);
        assert!(env.boxes.borrow().is_empty());
        let first = env.online.first_let_in().unwrap();
        assert!(first.at_ms == 100 && first.password, "{first:?}");
    }

    #[test]
    fn a_conf_half_written_at_start_never_opens_online_play_without_the_password() {
        for half in [&b""[..], b"isfriendsonly=0\nnetwork"] {
            let log = RefCell::new(Vec::new());
            let stats = [T1, T1, T1, T1, T2];
            let env = start_and_run(&log, &stats, &[Some(half); 2], 4);
            assert_eq!(*env.applied.borrow(), [real()], "never the half");
            assert!(env.online.first_let_in().unwrap().password);
        }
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
            *env.notes.borrow(),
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
            let env = FakeEnv::new(&log, 2);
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
}
