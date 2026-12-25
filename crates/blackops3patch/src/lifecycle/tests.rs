// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use crate::arxan::InstallError;
use contracts::version::VERSION_COMMIT;
use std::cell::{Cell, RefCell};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ev {
    Log(Level, String),
    Ods(String),
    HookingFailure,
    EarlyConf,
    SeedModes(contracts::protect::Overrides),
    Priority,
    MinHookInit,
    ResolveGame,
    Arxan,
    Report(bool, String),
    ImageLoadPolicy,
    DefaultName,
    Vmt,
    Hooks,
    MemPatches,
    ExcHook,
    Install(bool),
    NameToGame,
    Steam,
    IatHook,
    IdleFn,
    OneShots(bool),
    Watcher,
    CrashLog(String),
    Notice(Vec<&'static str>),
    StartAuth,
    AuthUnavailable,
    Start(Start),
    NoticeHere,
}

static FAKE_BETA: crate::protections::Switch = crate::protections::Switch::new(
    "TST-001",
    crate::protections::Stage::Beta,
    contracts::protect::Mode::Observe,
    crate::protections::Lock::Free,
);

struct Fake {
    ev: RefCell<Vec<Ev>>,
    minhook: Cell<Result<(), MhStatus>>,
    arxan: RefCell<Result<&'static str, InstallError>>,
    exc_hook: Cell<bool>,
    hooks: RefCell<crate::hooks::Report>,
    installed_with: RefCell<Option<crate::hooks::Report>>,
    steam: Cell<bool>,
    iat: Cell<bool>,
    auth: crate::net::auth::AuthState,
    auth_start_fails: Cell<bool>,
    notice: RefCell<Option<crate::report::DegradedSummary>>,
    checklist: RefCell<Vec<(Level, String)>>,
    canned_checklist: RefCell<Checklist>,
    lock_probe: Cell<Option<&'static Lifecycle>>,
    logged_locked: RefCell<Vec<(String, bool)>>,
    watcher_starts: Cell<bool>,
    arxan_pending: Cell<bool>,
    patches_failed: RefCell<Vec<&'static str>>,
    policy_skipped: Cell<bool>,
    modes: RefCell<Vec<(&'static str, contracts::protect::Mode)>>,
    voice: Cell<bool>,
    log_on: Cell<bool>,
}

impl Fake {
    fn new() -> Self {
        Self {
            ev: RefCell::new(Vec::new()),
            minhook: Cell::new(Ok(())),
            arxan: RefCell::new(Ok(game_data::arxan::messages::APPLIED)),
            exc_hook: Cell::new(true),
            hooks: RefCell::new(healthy_hooks()),
            installed_with: RefCell::new(None),
            steam: Cell::new(true),
            iat: Cell::new(true),
            auth: crate::net::auth::AuthState::new(),
            auth_start_fails: Cell::new(false),
            notice: RefCell::new(None),
            checklist: RefCell::new(Vec::new()),
            canned_checklist: RefCell::new(Vec::new()),
            lock_probe: Cell::new(None),
            logged_locked: RefCell::new(Vec::new()),
            watcher_starts: Cell::new(true),
            arxan_pending: Cell::new(true),
            patches_failed: RefCell::new(Vec::new()),
            policy_skipped: Cell::new(false),
            modes: RefCell::new(Vec::new()),
            voice: Cell::new(false),
            log_on: Cell::new(true),
        }
    }
    fn push(&self, e: Ev) {
        self.ev.borrow_mut().push(e);
    }
    fn take(&self) -> Vec<Ev> {
        core::mem::take(&mut *self.ev.borrow_mut())
    }
    fn checklist(&self) -> Vec<String> {
        self.checklist
            .borrow()
            .iter()
            .map(|(_, s)| s.clone())
            .collect()
    }
    fn logs(&self) -> Vec<String> {
        self.ev
            .borrow()
            .iter()
            .filter_map(|e| match e {
                Ev::Log(_, s) => Some(s.clone()),
                _ => None,
            })
            .collect()
    }
}

fn log(l: Level, s: &str) -> Ev {
    Ev::Log(l, s.to_owned())
}

fn hooks_with(
    created: usize,
    failed: usize,
    protective: &[(&'static str, bool)],
) -> crate::hooks::Report {
    let live: Vec<(&'static str, bool)> = protective
        .iter()
        .copied()
        .chain(crate::hooks::online_set().map(|name| (name, true)))
        .collect();
    crate::hooks::Report::with_protective(created, failed, &live)
}

fn hooks_without_auth(
    created: usize,
    failed: usize,
    protective: &[(&'static str, bool)],
) -> crate::hooks::Report {
    crate::hooks::Report::with_protective(created, failed, protective)
}

fn every_hook_live() -> crate::hooks::Report {
    let mut r = hooks_with(64, 0, &[]);
    r.attempted = crate::hooks::table::all()
        .iter()
        .map(|e| crate::hooks::Attempt {
            name: e.name(),
            protective: e.protective(),
            works: true,
            failed: None,
        })
        .collect();
    r
}

fn healthy_hooks() -> crate::hooks::Report {
    hooks_with(45, 0, &[("hkNetA", true), ("hkNetB", true)])
}

const BOB_SESSION: &str =
    "| name=\"Bob\" | friendsOnly=1 | privacyMode=0 | autoInstallMods=0 | password=set";

fn bob_session() -> String {
    format!("session: {VERSION_COMMIT} {BOB_SESSION}")
}

fn bob_session_without_name() -> String {
    format!(
        "session: {VERSION_COMMIT} | friendsOnly=1 | privacyMode=0 | autoInstallMods=0 | password=set"
    )
}

impl Activation for Fake {
    fn install_logging_and_read_early_conf(&self) -> contracts::protect::Overrides {
        self.push(Ev::EarlyConf);
        fake_overrides()
    }
    fn seed_protection_modes(&self, conf: &contracts::protect::Overrides) {
        self.push(Ev::SeedModes(conf.clone()));
    }
    fn log(&self, level: Level, line: fmt::Arguments<'_>) {
        if !self.log_on.get() {
            return;
        }
        if let Some(lc) = self.lock_probe.get() {
            let held = lc.lock.try_lock().is_err();
            self.logged_locked
                .borrow_mut()
                .push((line.to_string(), held));
        }
        self.push(Ev::Log(level, line.to_string()));
    }
    fn log_on(&self) -> bool {
        self.log_on.get()
    }
    fn raise_priority(&self) {
        self.push(Ev::Priority);
    }
    fn minhook_init(&self) -> Result<(), MhStatus> {
        self.push(Ev::MinHookInit);
        self.minhook.get()
    }
    fn resolve_game(&self) {
        self.push(Ev::ResolveGame);
    }
    fn arxan_install(&self) -> Result<&'static str, InstallError> {
        self.push(Ev::Arxan);
        self.arxan.borrow().clone()
    }
    fn report_install_failure(&self, supported_build: bool, reason: &str) {
        self.push(Ev::Report(supported_build, reason.to_owned()));
    }
    fn report_hooking_failure(&self) {
        self.push(Ev::HookingFailure);
    }
    fn record_start(&self, how: Start) {
        if let Some(lc) = self.lock_probe.get() {
            let held = lc.lock.try_lock().is_err();
            self.logged_locked
                .borrow_mut()
                .push((format!("start {}", how.code()), held));
        }
        self.push(Ev::Start(how));
    }
    fn show_degraded_notice_here(&self) {
        self.push(Ev::NoticeHere);
    }
    fn output_debug_string(&self, text: fmt::Arguments<'_>) {
        self.push(Ev::Ods(text.to_string()));
    }
    fn default_name_if_empty(&self) {
        self.push(Ev::DefaultName);
    }
    fn apply_image_load_policy(&self) {
        self.push(Ev::ImageLoadPolicy);
    }
    fn apply_vmt_hooks(&self) {
        self.push(Ev::Vmt);
    }
    fn apply_hooks(&self) -> crate::hooks::Report {
        self.push(Ev::Hooks);
        self.hooks.borrow().clone()
    }
    fn apply_memory_patches(&self) {
        self.push(Ev::MemPatches);
    }
    fn install_exception_hook(&self) -> bool {
        self.push(Ev::ExcHook);
        self.exc_hook.get()
    }
    fn protection_install(
        &self,
        exception_hook_installed: bool,
        hooks: &crate::hooks::Report,
    ) -> Checklist {
        self.push(Ev::Install(exception_hook_installed));
        *self.installed_with.borrow_mut() = Some(hooks.clone());
        self.canned_checklist.borrow().clone()
    }
}

impl Protect for Fake {
    fn log(&self, level: Level, line: fmt::Arguments<'_>) {
        self.push(Ev::Log(level, line.to_string()));
    }
    fn patch_applied(&self, name: &str) -> bool {
        !self.patches_failed.borrow().contains(&name)
    }
    fn image_policy_skipped(&self) -> bool {
        self.policy_skipped.get()
    }
    fn arxan_active(&self) -> bool {
        true
    }
    fn arxan_maintenance_pending(&self) -> bool {
        self.arxan_pending.get()
    }
    fn protection_mode(&self, id: &str) -> Option<contracts::protect::Mode> {
        self.modes
            .borrow()
            .iter()
            .find(|(i, _)| *i == id)
            .map(|&(_, m)| m)
    }
    fn write_name_to_game(&self) {
        self.push(Ev::NameToGame);
    }
    fn install_iat_hook(&self) -> bool {
        self.push(Ev::IatHook);
        self.iat.get()
    }
    fn install_steam(&self) -> bool {
        self.push(Ev::Steam);
        self.steam.get()
    }
    fn write_crash_log(&self, line: fmt::Arguments<'_>) {
        self.push(Ev::CrashLog(line.to_string()));
    }
    fn queue_degraded_notice(&self, summary: crate::report::DegradedSummary) {
        self.push(Ev::Notice(summary.protective_names().to_vec()));
        *self.notice.borrow_mut() = Some(summary);
    }
    fn start_peer_auth(&self) -> bool {
        self.push(Ev::StartAuth);
        if self.auth_start_fails.get() {
            self.auth.mark_unavailable();
            return false;
        }
        let _ = self.auth.mark_ready();
        true
    }
    fn mark_peer_auth_unavailable(&self) {
        self.push(Ev::AuthUnavailable);
        self.auth.mark_unavailable();
    }
    fn install_dedicated(&self, hooks: &crate::hooks::Report) -> bool {
        hooks.is_live(crate::net::auth::dedicated::CONNECT_HOOK_NAME)
    }
    fn set_idle_update_fn(&self) {
        self.push(Ev::IdleFn);
    }
    fn incoming_voice_allowed(&self) -> bool {
        self.voice.get()
    }
    fn game_one_shots(&self, allow_incoming_voice: bool) {
        self.push(Ev::OneShots(allow_incoming_voice));
    }
    fn start_config_watcher(&self) -> bool {
        self.push(Ev::Watcher);
        self.watcher_starts.get()
    }
    fn session(&self) -> Session {
        let mut name = [0u8; 16];
        name[..3].copy_from_slice(b"Bob");
        Session {
            name,
            friends_only: true,
            privacy_mode: false,
            auto_install_mods: false,
            password_set: true,
        }
    }
    fn modes_line(&self) -> String {
        let mut s = String::new();
        let _ = crate::protections::modes_line(&[&FAKE_BETA], &mut s);
        s
    }
}

fn fake_overrides() -> contracts::protect::Overrides {
    contracts::protect::parse_overrides(b"protection.TST-001=enforce\n")
}

fn run_ok_prefix() -> Vec<Ev> {
    vec![
        Ev::EarlyConf,
        Ev::SeedModes(fake_overrides()),
        log(Level::Info, &format!("patch: activating {VERSION_FULL}")),
        Ev::Start(Start::Unfinished),
        Ev::Priority,
        Ev::MinHookInit,
        Ev::ResolveGame,
        Ev::Arxan,
    ]
}

fn unsupported() -> InstallError {
    InstallError {
        message: String::from(game_data::arxan::messages::UNSUPPORTED),
        supported_build: false,
    }
}

#[test]
fn run_patching_success_runs_every_step_in_order_and_latches() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    run_patching(&lc, &f);
    let mut want = run_ok_prefix();
    want.extend([
        log(
            Level::Info,
            "arxan: Arxan integrity code-patch bypass is active",
        ),
        Ev::ImageLoadPolicy,
        Ev::DefaultName,
        Ev::Vmt,
        Ev::Hooks,
        Ev::MemPatches,
        Ev::ExcHook,
        Ev::Install(true),
        Ev::Start(Start::Active),
    ]);
    assert_eq!(f.take(), want);
    assert!(lc.patched.load(Ordering::Relaxed));
    assert_eq!(lc.exception_hook_state(), ExcHookState::Installed);
}

#[test]
fn minhook_failure_logs_and_tells_the_player_without_latching() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.minhook.set(Err(MhStatus(9)));
    run_patching(&lc, &f);
    assert_eq!(
        f.take(),
        vec![
            Ev::EarlyConf,
            Ev::SeedModes(fake_overrides()),
            log(Level::Info, &format!("patch: activating {VERSION_FULL}")),
            Ev::Start(Start::Unfinished),
            Ev::Priority,
            Ev::MinHookInit,
            log(
                Level::Warn,
                "hook: MH_Initialize FAILED (MH_STATUS=9) - not installing"
            ),
            Ev::Ods(String::from(
                "BlackOps3Patch: MinHook could not be initialised, patch not applied\n"
            )),
            Ev::Start(Start::HookingFailed),
            Ev::HookingFailure,
        ]
    );
    assert!(!lc.patched.load(Ordering::Relaxed));
}

#[test]
fn arxan_failure_reports_once_and_installs_nothing() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    *f.arxan.borrow_mut() = Err(unsupported());
    run_patching(&lc, &f);
    let mut want = run_ok_prefix();
    want.extend([
        log(
            Level::Warn,
            "arxan: install FAILED: This BO3 executable does not match a build BlackOps3Patch supports",
        ),
        Ev::Ods(String::from(
            "BlackOps3Patch: This BO3 executable does not match a build BlackOps3Patch supports\n",
        )),
        Ev::Start(Start::UnsupportedBuild),
        Ev::Report(false, String::from(game_data::arxan::messages::UNSUPPORTED)),
    ]);
    assert_eq!(f.take(), want);
    assert!(!lc.patched.load(Ordering::Relaxed));
    assert!(!lc.installed.load(Ordering::Relaxed));
}

#[test]
fn a_supported_build_failure_reports_supported_with_its_reason() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    *f.arxan.borrow_mut() = Err(InstallError {
        message: String::from(game_data::arxan::messages::INCOMPLETE),
        supported_build: true,
    });
    run_patching(&lc, &f);
    let mut want = run_ok_prefix();
    want.extend([
        log(
            Level::Warn,
            "arxan: install FAILED: Could not apply the complete Arxan integrity bypass",
        ),
        Ev::Ods(String::from(
            "BlackOps3Patch: Could not apply the complete Arxan integrity bypass\n",
        )),
        Ev::Start(Start::IntegrityFailed),
        Ev::Report(true, String::from(game_data::arxan::messages::INCOMPLETE)),
    ]);
    assert_eq!(f.take(), want);
    assert!(!lc.patched.load(Ordering::Relaxed));
    assert!(!lc.installed.load(Ordering::Relaxed));
}

#[test]
fn a_failed_attempt_can_be_retried_and_then_installs() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    *f.arxan.borrow_mut() = Err(unsupported());
    run_patching(&lc, &f);
    run_patching(&lc, &f);
    let reports = f
        .take()
        .into_iter()
        .filter(|e| matches!(e, Ev::Report(..)))
        .count();
    assert_eq!(reports, 2);
    *f.arxan.borrow_mut() = Ok(game_data::arxan::messages::ACTIVE);
    run_patching(&lc, &f);
    assert!(lc.patched.load(Ordering::Relaxed));
    let ev = f.take();
    assert!(ev.contains(&Ev::Install(true)));
    assert_eq!(ev.iter().filter(|e| **e == Ev::ImageLoadPolicy).count(), 1);
}

#[test]
fn a_second_call_is_refused_before_the_lock() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    run_patching(&lc, &f);
    f.take();
    let held = lc.lock.lock().unwrap();
    run_patching(&lc, &f);
    drop(held);
    assert_eq!(
        f.take(),
        vec![log(
            Level::Warn,
            "patch: already installed, refusing to reinstall (reload is not supported)"
        )]
    );
}

#[test]
fn a_call_that_waited_for_the_lock_installs_nothing() {
    let lc = Lifecycle::new();
    let held = lc.lock.lock().unwrap();
    let ev = std::thread::scope(|s| {
        let waiting = s.spawn(|| {
            let f = Fake::new();
            run_patching(&lc, &f);
            f.take()
        });
        std::thread::sleep(std::time::Duration::from_millis(200));
        lc.patched.store(true, Ordering::Release);
        drop(held);
        waiting.join().unwrap()
    });
    let refused = log(Level::Warn, MSG_REFUSE_REINSTALL);
    assert!(ev.iter().all(|e| *e == refused), "{ev:?}");
}

#[test]
fn exception_hook_failure_is_recorded_and_install_continues() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.exc_hook.set(false);
    run_patching(&lc, &f);
    assert!(f.take().contains(&Ev::Install(false)));
    assert_eq!(lc.exception_hook_state(), ExcHookState::Failed);
    assert!(lc.patched.load(Ordering::Relaxed));
}

#[test]
fn protection_install_runs_in_order_then_sets_installed() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, true, &healthy_hooks(), &f);
    assert_eq!(
        f.take(),
        vec![
            Ev::NameToGame,
            Ev::IatHook,
            Ev::Steam,
            Ev::IdleFn,
            Ev::OneShots(false),
            Ev::StartAuth,
            log(Level::Info, crate::net::auth::dedicated::MSG_UNAVAILABLE),
            Ev::Watcher,
            log(Level::Info, &bob_session()),
            Ev::CrashLog(bob_session_without_name()),
            log(
                Level::Info,
                "session: hooks created=45 failed=0 protective_failed=0"
            ),
            Ev::CrashLog(String::from(
                "session: hooks created=45 failed=0 protective_failed=0"
            )),
            log(Level::Info, "protect: modes TST-001=observe(beta)"),
        ]
    );
    assert!(lc.installed.load(Ordering::Relaxed));
}

#[test]
fn incoming_voice_logs_one_line_and_changes_nothing_else_in_the_order() {
    let off = Fake::new();
    protection_install(&Lifecycle::new(), true, &healthy_hooks(), &off);
    let on = Fake::new();
    on.voice.set(true);
    protection_install(&Lifecycle::new(), true, &healthy_hooks(), &on);
    let mut want = off.take();
    assert!(!want.contains(&log(Level::Info, MSG_INCOMING_VOICE_ALLOWED)));
    let at = want.iter().position(|e| *e == Ev::OneShots(false)).unwrap();
    want[at] = Ev::OneShots(true);
    want.insert(at, log(Level::Info, MSG_INCOMING_VOICE_ALLOWED));
    assert_eq!(on.take(), want);
}

#[test]
fn session_line_carries_hook_counts() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    let hooks = hooks_with(43, 2, &[("hkNetA", false), ("hkNetB", true)]);
    protection_install(&lc, true, &hooks, &f);
    let logs = f.logs();
    let at = logs.iter().position(|l| *l == bob_session()).unwrap();
    assert_eq!(
        logs[at..],
        [
            bob_session(),
            String::from("session: hooks created=43 failed=2 protective_failed=1"),
            String::from("install: running without protections: hkNetA"),
            String::from("protect: modes TST-001=observe(beta)"),
        ]
    );
    let crash: Vec<String> = f
        .take()
        .into_iter()
        .filter_map(|e| match e {
            Ev::CrashLog(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(
        crash,
        [
            bob_session_without_name(),
            logs[at + 1].clone(),
            logs[at + 2].clone(),
        ]
    );
    assert!(
        crash
            .iter()
            .all(|l| !l.contains("Bob") && !l.contains("name="))
    );
}

#[test]
fn a_degraded_install_queues_one_notice_before_the_watcher_starts() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.steam.set(false);
    f.iat.set(false);
    protection_install(&lc, true, &hooks_with(45, 0, &[("hkNetA", true)]), &f);
    let ev = f.take();
    let notices: Vec<&Ev> = ev.iter().filter(|e| matches!(e, Ev::Notice(_))).collect();
    assert_eq!(
        notices,
        [&Ev::Notice(vec![
            crate::report::STEAM_SWAPS_NAME,
            crate::report::IAT_HOOK_NAME,
        ])]
    );
    let notice = ev.iter().position(|e| matches!(e, Ev::Notice(_))).unwrap();
    let watcher = ev.iter().position(|e| *e == Ev::Watcher).unwrap();
    assert!(notice < watcher);
    assert!(
        lc.installed.load(Ordering::Relaxed),
        "a degraded install still finishes"
    );
}

#[test]
fn a_start_with_a_protection_not_active_is_recorded_as_degraded() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    *f.canned_checklist.borrow_mut() = vec![
        (Level::Info, String::from("one")),
        (Level::Warn, String::from("two")),
    ];
    run_patching(&lc, &f);
    let starts: Vec<Ev> = f
        .take()
        .into_iter()
        .filter(|e| matches!(e, Ev::Start(_) | Ev::NoticeHere))
        .collect();
    assert_eq!(
        starts,
        [Ev::Start(Start::Unfinished), Ev::Start(Start::Degraded)]
    );
}

fn last_start(f: &Fake) -> Option<Start> {
    f.take().into_iter().rev().find_map(|e| match e {
        Ev::Start(s) => Some(s),
        _ => None,
    })
}

#[test]
fn a_protective_hook_that_is_not_live_is_recorded_as_degraded() {
    for works in [true, false] {
        let f = Fake::new();
        let mut hooks = every_hook_live();
        let name = crate::net::auth::dedicated::CONNECT_HOOK_NAME;
        let hook = hooks.attempted.iter_mut().find(|a| a.name == name);
        hook.unwrap().works = works;
        *f.canned_checklist.borrow_mut() =
            protection_install(&Lifecycle::new(), true, &hooks, &Fake::new());
        *f.hooks.borrow_mut() = hooks;
        run_patching(&Lifecycle::new(), &f);
        let want = if works {
            Start::Active
        } else {
            Start::Degraded
        };
        assert_eq!(last_start(&f), Some(want));
    }
}

#[test]
fn a_skipped_image_policy_is_not_a_degraded_start() {
    let policy = crate::image_load_policy::PATCH_NAME;
    for (skipped, want) in [(true, Start::Active), (false, Start::Degraded)] {
        let f = Fake::new();
        f.policy_skipped.set(skipped);
        f.patches_failed.borrow_mut().push(policy);
        f.modes
            .borrow_mut()
            .push(("CFG-017", contracts::protect::Mode::Observe));
        install(&Lifecycle::new(), true, &every_hook_live(), &f);
        let row = "protect: CFG-017 observe skipped: game or patch folder is not local";
        assert_eq!(f.checklist().iter().any(|l| l == row), skipped);
        let n = checklist::NEEDS.len();
        let end = if skipped {
            format!("all {} protections active (0 off by conf)", n - 1)
        } else {
            format!("1 of {n} NOT ACTIVE; online play unaffected")
        };
        assert_eq!(verdict(&f), format!("protect: checklist v1: {end}"));
        *f.hooks.borrow_mut() = every_hook_live();
        *f.canned_checklist.borrow_mut() = f.checklist.borrow().clone();
        run_patching(&Lifecycle::new(), &f);
        assert_eq!(last_start(&f), Some(want));
    }
}

#[test]
fn a_watcher_that_did_not_start_is_told_to_the_player() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.watcher_starts.set(false);
    f.steam.set(false);
    protection_install(&lc, true, &healthy_hooks(), &f);
    let last = f.notice.borrow().clone().unwrap();
    assert_eq!(
        last.protective_names(),
        [crate::report::STEAM_SWAPS_NAME, crate::report::WATCHER_NAME]
    );
    f.take();
    run_patching(&lc, &f);
    assert_eq!(f.take().last(), Some(&Ev::NoticeHere));
    assert!(lc.lock.try_lock().is_ok());
}

fn hooks_missing(missing: &str) -> crate::hooks::Report {
    let mut hooks = hooks_with(56, 1, &[("hkNetA", true)]);
    for h in &mut hooks.attempted {
        if h.name == missing {
            h.works = false;
        }
    }
    hooks
}

fn filters_line(n: usize) -> String {
    format!(
        "install: peer authentication unavailable ({n} of {} remote-input protections not running)",
        crate::hooks::ONLINE_EXTRA.len()
    )
}

fn assert_auth_down(
    f: &Fake,
    hooks: &crate::hooks::Report,
    down: crate::report::AuthDown,
    line: &str,
) -> crate::report::DegradedSummary {
    let lc = Lifecycle::new();
    protection_install(&lc, true, hooks, f);
    assert_eq!(f.auth.mode(), crate::net::auth::AuthMode::Unavailable);
    let ev = f.take();
    let worker = down == crate::report::AuthDown::Worker;
    assert_eq!(ev.contains(&Ev::StartAuth), worker);
    let marks = ev.iter().filter(|e| **e == Ev::AuthUnavailable).count();
    assert_eq!(marks, usize::from(!worker));
    let logged: Vec<&Ev> = ev
        .iter()
        .filter(|e| matches!(e, Ev::Log(_, l) if l.contains("peer authentication")))
        .collect();
    assert_eq!(logged, [&log(Level::Warn, line)]);
    assert!(ev.contains(&Ev::CrashLog(line.to_owned())));
    assert_eq!(ev.iter().filter(|e| matches!(e, Ev::Notice(_))).count(), 1);
    assert!(lc.installed.load(Ordering::Relaxed), "log-and-continue");
    let summary = f.notice.borrow_mut().take().expect("a notice was queued");
    assert_eq!(summary.peer_auth_unavailable(), Some(down));
    summary
}

#[test]
fn partial_install_is_unavailable() {
    let line = format!(
        "install: peer authentication unavailable (1 of {} auth hooks not running)",
        crate::hooks::AUTH_SET.len()
    );
    for (i, missing) in crate::hooks::AUTH_SET.iter().enumerate() {
        let hooks = hooks_missing(missing);
        let bit = crate::hooks::MissingHooks(1 << i);
        assert_eq!(
            crate::hooks::auth_set_complete(|n| hooks.is_live(n)),
            Err(bit),
            "{missing}"
        );
        let summary = assert_auth_down(&Fake::new(), &hooks, bit.into(), &line);
        assert_eq!(summary.protective_names(), [*missing], "{missing}");
        let text = crate::report::degraded_text(&summary);
        assert!(
            text.starts_with(crate::report::PEER_AUTH_UNAVAILABLE_TEXT),
            "{missing}"
        );
        assert!(text.contains(missing), "{missing}");
    }
}

#[test]
fn missing_non_auth_protective_hook_marks_unavailable() {
    for missing in crate::hooks::ONLINE_EXTRA {
        let hooks = hooks_missing(missing);
        assert_eq!(
            crate::hooks::auth_set_complete(|n| hooks.is_live(n)),
            Ok(()),
            "{missing}"
        );
        let down = crate::report::AuthDown::Filters(1);
        let summary = assert_auth_down(&Fake::new(), &hooks, down, &filters_line(1));
        assert_eq!(summary.protective_names(), [missing], "{missing}");
        assert!(
            crate::report::degraded_text(&summary)
                .starts_with(crate::report::PEER_AUTH_UNAVAILABLE_TEXT),
            "{missing}"
        );
    }
}

#[test]
fn a_gs_pump_without_context_marks_unavailable() {
    let name = "hkLiveSteam_GsP2pPump";
    let mut hooks = healthy_hooks();
    crate::net::gs_p2p::require_context(&mut hooks, true);
    assert!(hooks.is_live(name));
    crate::net::gs_p2p::require_context(&mut hooks, false);
    assert!(!hooks.is_live(name));
    let down = crate::report::AuthDown::Filters(1);
    let summary = assert_auth_down(&Fake::new(), &hooks, down, &filters_line(1));
    assert_eq!(summary.protective_names(), [name]);
}

#[test]
fn a_code_fix_that_did_not_stick_is_told_to_the_player() {
    for name in [
        "sl-com-error-1",
        "sl-com-error-2",
        "readglob-movzx",
        "cmd-tokenize",
        "movzx-1",
        "movzx-2",
        "g_allowvote",
        "maxvoicepacketsperframe",
        "lobby-vmt",
    ] {
        let lc = Lifecycle::new();
        let f = Fake::new();
        f.patches_failed.borrow_mut().push(name);
        protection_install(&lc, true, &healthy_hooks(), &f);
        assert_eq!(f.auth.mode(), crate::net::auth::AuthMode::Ready, "{name}");
        let line = format!("install: running without protections: {name}");
        assert!(f.take().contains(&Ev::CrashLog(line)), "{name}");
        let summary = f.notice.borrow_mut().take().expect("a notice was queued");
        assert_eq!(summary.protective_names(), [name]);
    }
}

#[test]
fn a_patch_that_guards_nothing_or_was_the_users_choice_gives_no_notice() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.voice.set(true);
    f.patches_failed.borrow_mut().extend([
        "process-priority-1",
        "ui_error_callstack_ship",
        "maxvoicepacketsperframe",
        crate::image_load_policy::PATCH_NAME,
    ]);
    protection_install(&lc, true, &healthy_hooks(), &f);
    assert_eq!(*f.notice.borrow(), None);
}

#[test]
fn a_missing_steam_swap_marks_unavailable() {
    let f = Fake::new();
    f.steam.set(false);
    assert_auth_down(
        &f,
        &healthy_hooks(),
        crate::report::AuthDown::Steam,
        "install: peer authentication unavailable (steam interface replacements not installed)",
    );
}

#[test]
fn missing_local_input_protective_hook_keeps_online_play() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, true, &hooks_with(56, 1, &[("hkNetA", false)]), &f);
    assert_eq!(f.auth.mode(), crate::net::auth::AuthMode::Ready);
    let summary = f.notice.borrow_mut().take().expect("a notice was queued");
    assert_eq!(summary.peer_auth_unavailable(), None);
}

#[test]
fn enable_all_failure_makes_peer_auth_unavailable() {
    let mut hooks = hooks_with(56, 0, &[]);
    hooks.enable = Some(Err(MhStatus(10)));
    let n = crate::hooks::AUTH_SET.len();
    assert_auth_down(
        &Fake::new(),
        &hooks,
        crate::hooks::MissingHooks((1 << n) - 1).into(),
        &format!("install: peer authentication unavailable ({n} of {n} auth hooks not running)"),
    );
}

#[test]
fn a_failed_auth_start_is_reported_like_a_missing_hook() {
    let f = Fake::new();
    f.auth_start_fails.set(true);
    let notice = assert_auth_down(
        &f,
        &healthy_hooks(),
        crate::report::AuthDown::Worker,
        "install: peer authentication unavailable (handshake worker not started)",
    );
    let text = crate::report::degraded_text(&notice);
    assert!(text.starts_with(crate::report::PEER_AUTH_WORKER_TEXT));
    assert!(!text.contains("could not be installed"));
}

#[test]
fn a_complete_auth_set_starts_peer_auth() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, true, &healthy_hooks(), &f);
    assert_eq!(f.auth.mode(), crate::net::auth::AuthMode::Ready);
    let ev = f.take();
    assert!(ev.contains(&Ev::StartAuth));
    assert!(!ev.contains(&Ev::AuthUnavailable));
    assert!(!f.logs().iter().any(|l| l.contains("peer authentication")));
}

#[test]
fn an_auth_hook_the_report_never_saw_is_missing() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(
        &lc,
        true,
        &hooks_without_auth(45, 0, &[("hkNetA", true)]),
        &f,
    );
    assert_eq!(f.auth.mode(), crate::net::auth::AuthMode::Unavailable);
}

#[test]
fn a_healthy_install_queues_no_notice() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, true, &healthy_hooks(), &f);
    assert!(!f.take().iter().any(|e| matches!(e, Ev::Notice(_))));
}

#[test]
fn run_patching_hands_the_hook_report_to_protection_install() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    let hooks = hooks_with(44, 1, &[("hkNetA", false)]);
    *f.hooks.borrow_mut() = hooks.clone();
    run_patching(&lc, &f);
    assert_eq!(*f.installed_with.borrow(), Some(hooks));
}

#[test]
fn early_conf_keeps_debuglog_and_overrides_but_no_secret() {
    let bytes = b"networkpassword=hunter2\r\ndebuglog=1\r\nprotection.TST-123=observe\r\n";
    let e = early_conf(Some(bytes));
    assert_eq!(e.debuglog, Some(true));
    assert_eq!(e.overrides, contracts::protect::parse_overrides(bytes));
    assert_eq!(e.overrides.by_id.len(), 1);
    assert!(!format!("{e:?}").contains("hunter2"));
    let none = early_conf(None);
    assert_eq!(none.debuglog, None);
    assert_eq!(none.overrides, contracts::protect::Overrides::default());
}

#[test]
fn protection_install_without_exception_hook_skips_iat_and_warns() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, false, &healthy_hooks(), &f);
    let ev = f.take();
    assert!(!ev.contains(&Ev::IatHook));
    assert!(ev.contains(&Ev::Steam), "the Steam swaps are not gated");
    assert!(ev.contains(&log(Level::Warn, MSG_IAT_HOOK_SKIPPED)));
}

#[test]
fn exception_hook_state_distinguishes_pending_from_failed() {
    let lc = Lifecycle::new();
    assert_eq!(lc.exception_hook_state(), ExcHookState::Pending);
    lc.set_exception_hook(false);
    assert_eq!(lc.exception_hook_state(), ExcHookState::Failed);
    lc.set_exception_hook(true);
    assert_eq!(lc.exception_hook_state(), ExcHookState::Installed);
}

#[test]
fn protection_install_with_exception_hook_installs_iat() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    protection_install(&lc, true, &healthy_hooks(), &f);
    let ev = f.take();
    assert!(ev.contains(&Ev::IatHook));
    assert!(!ev.contains(&log(Level::Warn, MSG_IAT_HOOK_SKIPPED)));
}

#[test]
fn protection_install_is_guarded_by_installed() {
    let lc = Lifecycle::new();
    lc.installed.store(true, Ordering::Relaxed);
    let f = Fake::new();
    protection_install(&lc, true, &healthy_hooks(), &f);
    assert!(f.take().is_empty());
}

#[test]
fn install_dvar_writes_are_pinned_and_in_order() {
    let got: Vec<(Option<u32>, &str, &str)> = DVAR_WRITES
        .iter()
        .map(|w| {
            (
                w.clear_flags_of.map(|r| r.0),
                w.name.to_str().unwrap(),
                w.value.to_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (Some(0x1686ED20), "ui_error_callstack_ship", "1"),
            (Some(0xA0378B8), "g_allowvote", "0"),
            (None, "maxvoicepacketsperframe", "0"),
        ]
    );
}

#[test]
fn incoming_voice_off_writes_all_three_and_on_skips_only_the_voice_limit() {
    let names = |voice| -> Vec<&str> {
        writes::planned(voice)
            .map(|w| w.name.to_str().unwrap())
            .collect()
    };
    assert!(writes::planned(false).eq(DVAR_WRITES.iter()));
    assert_eq!(
        names(false),
        [
            "ui_error_callstack_ship",
            "g_allowvote",
            "maxvoicepacketsperframe"
        ]
    );
    assert_eq!(names(true), ["ui_error_callstack_ship", "g_allowvote"]);
    assert!(writes::planned(true).eq(DVAR_WRITES.iter().filter(|w| w.name != writes::VOICE_LIMIT)));
    assert_eq!(
        writes::VOICE_LIMIT.to_str().unwrap(),
        checklist::DVAR_PATCH_NAMES[2]
    );
}

#[test]
fn early_conf_reads_allow_incoming_voice_as_exactly_1() {
    assert!(!early_conf(None).allow_incoming_voice);
    assert!(!early_conf(Some(b"debuglog=1\r\n")).allow_incoming_voice);
    assert!(!early_conf(Some(b"allowincomingvoice=yes\r\n")).allow_incoming_voice);
    assert!(early_conf(Some(b"allowincomingvoice=1\r\n")).allow_incoming_voice);
}

#[test]
fn name_sites_cover_every_fixed_copy_once() {
    use game_data::addr;
    use game_data::layout::player::{NAME_CAPACITY, NAME_OFFSET};
    let mut at: Vec<(u32, usize)> = NAME_SITES.iter().map(|s| (s.global.0, s.offset)).collect();
    at.sort_unstable();
    at.dedup();
    assert_eq!(at.len(), NAME_SITES.len());
    for rva in [
        addr::USER_DATA,
        addr::NAME_BUFFER,
        addr::NAME_0,
        addr::NAME_1,
        addr::NAME_2,
    ] {
        assert!(NAME_SITES.iter().any(|s| s.global == rva), "{rva:?}");
    }
    assert!(
        NAME_SITES
            .iter()
            .any(|s| (s.global, s.offset) == (addr::USER_DATA, NAME_OFFSET))
    );
    assert!(
        NAME_SITES
            .iter()
            .all(|s| s.capacity >= crate::settings::NAME_CAP)
    );
    assert_eq!(crate::settings::NAME_CAP, NAME_CAPACITY);
}

#[test]
fn session_line_reports_none_and_escapes_non_utf8_name_bytes() {
    let mut name = [0u8; 16];
    name[..4].copy_from_slice(b"A\xFFB\0");
    let s = Session {
        name,
        friends_only: false,
        privacy_mode: true,
        auto_install_mods: true,
        password_set: false,
    };
    assert_eq!(
        s.to_string(),
        format!(
            "session: {VERSION_COMMIT} | name=\"A\\xFFB\" | friendsOnly=0 | privacyMode=1 | autoInstallMods=1 | password=none"
        )
    );
}

#[test]
fn a_full_16_byte_name_without_nul_is_printed_whole() {
    let s = Session {
        name: *b"ABCDEFGHIJKLMNOP",
        friends_only: false,
        privacy_mode: false,
        auto_install_mods: false,
        password_set: false,
    };
    assert!(s.to_string().contains("name=\"ABCDEFGHIJKLMNOP\""));
}

fn verdict(f: &Fake) -> String {
    f.checklist().last().cloned().unwrap_or_default()
}

fn install(lc: &Lifecycle, exc: bool, hooks: &crate::hooks::Report, f: &Fake) {
    *f.checklist.borrow_mut() = protection_install(lc, exc, hooks, f);
}

#[test]
fn protection_install_returns_the_checklist_unwritten() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    install(&lc, true, &every_hook_live(), &f);
    assert_eq!(f.checklist().len(), checklist::NEEDS.len() + 1);
    assert!(
        f.logs()
            .iter()
            .all(|l| !l.starts_with("protect: ") || l.starts_with("protect: modes"))
    );
}

#[test]
fn a_checklist_made_with_the_log_off_is_written_once_when_it_comes_on() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    let verdict = "protect: checklist v1: all 1 protections active (0 off by conf)";
    *f.canned_checklist.borrow_mut() = vec![(Level::Info, String::from(verdict))];
    let verdicts = || f.logs().iter().filter(|l| *l == verdict).count();
    f.log_on.set(false);
    run_patching(&lc, &f);
    lc.write_checklist(&f);
    f.log_on.set(true);
    assert_eq!(verdicts(), 0);
    lc.write_checklist(&f);
    assert_eq!(verdicts(), 1);
    assert_eq!(f.logs(), [MSG_LATE_CHECKLIST, verdict]);
    f.log_on.set(false);
    lc.write_checklist(&f);
    f.log_on.set(true);
    lc.write_checklist(&f);
    assert_eq!(verdicts(), 1);
}

#[test]
fn checklist_is_written_after_the_lifecycle_lock_is_released() {
    static LC: Lifecycle = Lifecycle::new();
    let f = Fake::new();
    f.lock_probe.set(Some(&LC));
    *f.canned_checklist.borrow_mut() = vec![
        (Level::Info, String::from("protect: TST-001 enforce active")),
        (
            Level::Info,
            String::from("protect: checklist v1: all 1 protections active (0 off by conf)"),
        ),
    ];
    run_patching(&LC, &f);
    let seen = f.logged_locked.borrow().clone();
    let checklist: Vec<&(String, bool)> = seen
        .iter()
        .filter(|(l, _)| l.starts_with("protect: "))
        .collect();
    assert_eq!(checklist.len(), 2, "{seen:?}");
    assert!(checklist.iter().all(|(_, held)| !held), "{seen:?}");
    assert!(
        seen.iter()
            .any(|(l, held)| l.starts_with("patch: activating") && *held)
    );
    let start = format!("start {}", Start::Active.code());
    assert!(seen.contains(&(start, false)), "{seen:?}");
    assert!(
        matches!(f.take().last(), Some(Ev::Log(_, l)) if l.starts_with("protect: checklist v1:"))
    );
}

#[test]
fn checklist_reads_all_active_for_a_complete_install() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    install(&lc, true, &every_hook_live(), &f);
    let lines = f.checklist();
    assert_eq!(
        verdict(&f),
        format!(
            "protect: checklist v1: all {} protections active (0 off by conf)",
            checklist::NEEDS.len()
        ),
        "{lines:?}"
    );
    assert!(lines.contains(&String::from("protect: NET-045 enforce active")));
    assert!(lines.contains(&String::from("protect: STEAM-012 enforce active")));
    let unavailable = crate::net::auth::dedicated::MSG_UNAVAILABLE;
    assert!(!f.logs().iter().any(|l| l == unavailable));
}

#[test]
fn checklist_names_a_failed_hook_with_its_status() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    let mut hooks = every_hook_live();
    for a in hooks.attempted.iter_mut().filter(|a| a.name == "hkqmemcpy") {
        a.works = false;
        a.failed = Some(MhStatus(8));
    }
    install(&lc, true, &hooks, &f);
    assert!(f.checklist().contains(&String::from(
        "protect: STEAM-012 enforce NOT ACTIVE: hook hkqmemcpy not installed (MH_STATUS=8)"
    )));
    assert_eq!(
        verdict(&f),
        format!(
            "protect: checklist v1: 1 of {} NOT ACTIVE; online play unaffected",
            checklist::NEEDS.len()
        )
    );
}

#[test]
fn checklist_says_why_peer_auth_is_down() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.auth_start_fails.set(true);
    install(&lc, true, &every_hook_live(), &f);
    assert!(f.checklist().contains(&String::from(
        "protect: NET-045 enforce NOT ACTIVE: peer authentication not running (handshake worker not started)"
    )));
    assert!(verdict(&f).ends_with("NOT ACTIVE; online play refused"));
}

#[test]
fn checklist_names_install_writes_that_did_not_happen() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.iat.set(false);
    f.patches_failed.borrow_mut().push("g_allowvote");
    install(&lc, true, &every_hook_live(), &f);
    let lines = f.checklist();
    assert!(lines.contains(&String::from(
        "protect: STEAM-006 enforce NOT ACTIVE: patch fast-fail-iat-hook not applied"
    )));
    assert!(lines.contains(&String::from(
        "protect: EXC-033 enforce NOT ACTIVE: patch g_allowvote not applied"
    )));
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.steam.set(false);
    install(&lc, false, &every_hook_live(), &f);
    let lines = f.checklist();
    assert!(lines.contains(&String::from(
        "protect: EXC-001 enforce NOT ACTIVE: patch exception-hook not applied"
    )));
    assert!(lines.contains(&String::from(
        "protect: STEAM-001 enforce NOT ACTIVE: patch steam-interface-swaps not applied"
    )));
}

#[test]
fn checklist_counts_the_skipped_voice_write_as_the_users_choice() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.patches_failed
        .borrow_mut()
        .push("maxvoicepacketsperframe");
    install(&lc, true, &every_hook_live(), &f);
    assert!(f.checklist().contains(&String::from(
        "protect: EXC-033 enforce NOT ACTIVE: patch maxvoicepacketsperframe not applied"
    )));
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.voice.set(true);
    f.patches_failed
        .borrow_mut()
        .extend(["maxvoicepacketsperframe"]);
    install(&lc, true, &every_hook_live(), &f);
    assert!(
        f.checklist()
            .contains(&String::from("protect: EXC-033 enforce active"))
    );
    assert!(
        verdict(&f).contains(" protections active ("),
        "{}",
        verdict(&f)
    );
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.voice.set(true);
    f.patches_failed
        .borrow_mut()
        .extend(["maxvoicepacketsperframe", "g_allowvote"]);
    install(&lc, true, &every_hook_live(), &f);
    assert!(f.checklist().contains(&String::from(
        "protect: EXC-033 enforce NOT ACTIVE: patch g_allowvote not applied"
    )));
}

#[test]
fn checklist_lists_off_and_observe_modes() {
    use contracts::protect::Mode;
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.modes
        .borrow_mut()
        .extend([("STEAM-019", Mode::Off), ("NET-042", Mode::Observe)]);
    install(&lc, true, &every_hook_live(), &f);
    let lines = f.checklist();
    assert!(lines.contains(&String::from("protect: STEAM-019 off")));
    assert!(lines.contains(&String::from("protect: NET-042 observe active")));
    assert_eq!(
        verdict(&f),
        format!(
            "protect: checklist v1: all {} protections active (1 off by conf)",
            checklist::NEEDS.len() - 1
        )
    );
}

#[test]
fn checklist_names_a_watcher_that_did_not_start() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.watcher_starts.set(false);
    install(&lc, true, &every_hook_live(), &f);
    let lines = f.checklist();
    for id in ["CFG-007", "CFG-016", "EXC-040", "NET-019"] {
        assert!(
            lines.contains(&format!(
                "protect: {id} enforce NOT ACTIVE: config watcher not running"
            )),
            "{id}: {lines:?}"
        );
    }
    assert_eq!(
        verdict(&f),
        format!(
            "protect: checklist v1: 4 of {} NOT ACTIVE; online play unaffected",
            checklist::NEEDS.len()
        )
    );
}

#[test]
fn checklist_needs_no_watcher_for_an_arxan_bypass_that_is_not_ours() {
    let lc = Lifecycle::new();
    let f = Fake::new();
    f.watcher_starts.set(false);
    f.arxan_pending.set(false);
    install(&lc, true, &every_hook_live(), &f);
    assert!(
        f.checklist()
            .contains(&String::from("protect: EXC-040 enforce active"))
    );
}
