// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};

use contracts::start::Start;
use contracts::version::VERSION_FULL;
use logging::Level;

use crate::hooks::MhStatus;

pub mod checklist;
mod session;
pub mod writes;

pub use game_data::layout::player::NAME_SITES;
pub use session::{HookCounts, Session};
pub use writes::{DVAR_WRITES, DvarWrite};

pub struct Lifecycle {
    pub(crate) lock: Mutex<()>,
    pub patched: AtomicBool,
    pub installed: AtomicBool,
    exception_hook: AtomicU8,
    unwritten: Mutex<Checklist>,
    unwatched: AtomicBool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ExcHookState {
    Pending,
    Installed,
    Failed,
}

impl Lifecycle {
    pub fn exception_hook_state(&self) -> ExcHookState {
        match self.exception_hook.load(Ordering::Acquire) {
            x if x == ExcHookState::Installed as u8 => ExcHookState::Installed,
            x if x == ExcHookState::Failed as u8 => ExcHookState::Failed,
            _ => ExcHookState::Pending,
        }
    }

    pub fn set_exception_hook(&self, hooked: bool) {
        let state = if hooked {
            ExcHookState::Installed
        } else {
            ExcHookState::Failed
        };
        self.exception_hook.store(state as u8, Ordering::Release);
    }

    pub const fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            patched: AtomicBool::new(false),
            installed: AtomicBool::new(false),
            exception_hook: AtomicU8::new(ExcHookState::Pending as u8),
            unwritten: Mutex::new(Checklist::new()),
            unwatched: AtomicBool::new(false),
        }
    }

    fn unwritten(&self) -> MutexGuard<'_, Checklist> {
        self.unwritten
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the startup checklist once, when the log is first on: the installer reads each one
    /// as a new session. Call without the lifecycle lock.
    pub fn write_checklist(&self, act: &impl Activation) {
        if !act.log_on() {
            return;
        }
        let lines = core::mem::take(&mut *self.unwritten());
        for (level, line) in &lines {
            act.log(*level, format_args!("{line}"));
        }
    }

    fn guard(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn try_guard(&self) -> Option<MutexGuard<'_, ()>> {
        match self.lock.try_lock() {
            Ok(g) => Some(g),
            Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

pub const MSG_REFUSE_REINSTALL: &str =
    "patch: already installed, refusing to reinstall (reload is not supported)";
pub const ODS_MINHOOK_FAILED: &str =
    "BlackOps3Patch: MinHook could not be initialised, patch not applied\n";
pub const MSG_INCOMING_VOICE_ALLOWED: &str =
    "install: incoming voice allowed by conf (maxvoicepacketsperframe not written)";
pub const MSG_LATE_CHECKLIST: &str =
    "install: the log was off at startup; the checklist below is from then";
pub const MSG_IAT_HOOK_SKIPPED: &str = "install: exception hook not installed, IsProcessorFeaturePresent fast-fail hook left uninstalled";

pub trait Activation {
    fn install_logging_and_read_early_conf(&self) -> contracts::protect::Overrides;
    /// Before any hook is created, so install can tell which gated hooks to skip.
    fn seed_protection_modes(&self, conf: &contracts::protect::Overrides);
    fn log(&self, level: Level, line: fmt::Arguments<'_>);
    /// As `log`, but written even while the log is off.
    fn log_always(&self, level: Level, line: fmt::Arguments<'_>);
    fn log_on(&self) -> bool;
    fn raise_priority(&self);
    fn minhook_init(&self) -> Result<(), MhStatus>;
    fn resolve_game(&self);
    fn arxan_install(&self) -> Result<&'static str, crate::arxan::InstallError>;
    fn report_install_failure(&self, supported_build: bool, reason: &str);
    fn report_hooking_failure(&self);
    fn output_debug_string(&self, text: fmt::Arguments<'_>);
    fn record_start(&self, how: Start);
    fn show_degraded_notice_here(&self);
    fn default_name_if_empty(&self);
    fn apply_image_load_policy(&self);
    fn apply_vmt_hooks(&self);
    fn apply_hooks(&self) -> crate::hooks::Report;
    fn apply_memory_patches(&self);
    fn install_exception_hook(&self) -> bool;
    // EXC-031: Protections installed twice or out of order.
    fn protection_install(
        &self,
        exception_hook_installed: bool,
        hooks: &crate::hooks::Report,
    ) -> Checklist;
}

// EXC-028: The patch starting twice or only in part.
pub fn run_patching(lc: &Lifecycle, act: &impl Activation) {
    if lc.patched.load(Ordering::Acquire) {
        act.log(Level::Warn, format_args!("{MSG_REFUSE_REINSTALL}"));
        return;
    }
    let guard = lc.guard();
    if lc.patched.load(Ordering::Acquire) {
        return;
    }

    let overrides = act.install_logging_and_read_early_conf();
    act.seed_protection_modes(&overrides);
    act.log(
        Level::Info,
        format_args!("patch: activating {VERSION_FULL}"),
    );
    act.record_start(Start::Unfinished);
    act.raise_priority();

    if let Err(status) = act.minhook_init() {
        act.log(
            Level::Warn,
            format_args!(
                "hook: MH_Initialize FAILED (MH_STATUS={}) - not installing",
                status.0
            ),
        );
        act.output_debug_string(format_args!("{ODS_MINHOOK_FAILED}"));
        act.record_start(Start::HookingFailed);
        act.report_hooking_failure();
        return;
    }

    act.resolve_game();
    match act.arxan_install() {
        Ok(message) => act.log(Level::Info, format_args!("arxan: {message}")),
        Err(e) => {
            act.log(
                Level::Warn,
                format_args!("arxan: install FAILED: {}", e.message),
            );
            act.output_debug_string(format_args!("BlackOps3Patch: {}\n", e.message));
            act.record_start(if e.supported_build {
                Start::IntegrityFailed
            } else {
                Start::UnsupportedBuild
            });
            act.report_install_failure(e.supported_build, &e.message);
            return;
        }
    }

    lc.patched.store(true, Ordering::Release);
    act.apply_image_load_policy();
    act.default_name_if_empty();
    act.apply_vmt_hooks();
    let hooks = act.apply_hooks();
    act.apply_memory_patches();
    let hooked = act.install_exception_hook();
    lc.set_exception_hook(hooked);
    let mut checklist = act.protection_install(hooked, &hooks);
    drop(guard);
    let whole = hooks.protective_not_live() == 0
        && checklist.iter().all(|(level, _)| *level != Level::Warn);
    act.record_start(if whole {
        Start::Active
    } else {
        Start::Degraded
    });
    if !act.log_on() {
        for (level, line) in checklist
            .iter()
            .filter(|(_, l)| !checklist::is_active_row(l))
        {
            act.log_always(*level, format_args!("{line}"));
        }
        checklist.insert(0, (Level::Info, MSG_LATE_CHECKLIST.to_owned()));
    }
    *lc.unwritten() = checklist;
    lc.write_checklist(act);
    if lc.unwatched.load(Ordering::Acquire) {
        act.show_degraded_notice_here();
    }
}

pub type Checklist = Vec<(Level, String)>;

#[derive(Debug, Default)]
pub struct EarlyConf {
    pub debuglog: Option<bool>,
    pub overrides: contracts::protect::Overrides,
    pub allow_incoming_voice: bool,
}

// CFG-008: Settings reaching the game before its build is known.
pub fn early_conf(bytes: Option<&[u8]>) -> EarlyConf {
    let bytes = bytes.unwrap_or_default();
    EarlyConf {
        debuglog: contracts::conf::early_debuglog(bytes),
        overrides: contracts::protect::parse_overrides(bytes),
        allow_incoming_voice: contracts::conf::early_allow_incoming_voice(bytes),
    }
}

pub trait Protect {
    fn log(&self, level: Level, line: fmt::Arguments<'_>);
    fn write_name_to_game(&self);
    fn install_iat_hook(&self) -> bool;
    fn install_steam(&self) -> bool;
    fn log_always(&self, level: Level, line: fmt::Arguments<'_>);
    /// A line the player should see whatever the log setting.
    fn note(&self, line: fmt::Arguments<'_>);
    fn queue_degraded_notice(&self, summary: crate::report::DegradedSummary);
    fn set_idle_update_fn(&self);
    fn incoming_voice_allowed(&self) -> bool;
    fn game_one_shots(&self, allow_incoming_voice: bool);
    fn start_peer_auth(&self) -> bool;
    fn mark_peer_auth_unavailable(&self);
    fn install_dedicated(&self, hooks: &crate::hooks::Report) -> bool;
    fn start_config_watcher(&self) -> bool;
    fn session(&self) -> Session;
    fn modes_line(&self) -> String;
    fn patch_applied(&self, name: &str) -> bool;
    fn image_policy_skipped(&self) -> bool;
    fn arxan_active(&self) -> bool;
    fn arxan_maintenance_pending(&self) -> bool;
    fn protection_mode(&self, id: &str) -> Option<crate::protections::Mode>;
}

pub fn protection_install(
    lc: &Lifecycle,
    exception_hook_installed: bool,
    hooks: &crate::hooks::Report,
    p: &impl Protect,
) -> Checklist {
    if lc.installed.load(Ordering::Acquire) {
        return Checklist::new();
    }
    p.write_name_to_game();
    let iat = if exception_hook_installed {
        p.install_iat_hook()
    } else {
        p.log(Level::Warn, format_args!("{MSG_IAT_HOOK_SKIPPED}"));
        false
    };
    let steam_ok = p.install_steam();
    p.set_idle_update_fn();
    let voice = p.incoming_voice_allowed();
    if voice {
        p.log(Level::Info, format_args!("{MSG_INCOMING_VOICE_ALLOWED}"));
    }
    p.game_one_shots(voice);
    let auth = gate_peer_auth(p, hooks, steam_ok);
    let dedicated = p.install_dedicated(hooks);
    if auth.is_ok() && !dedicated {
        p.log(
            Level::Info,
            format_args!("{}", crate::net::auth::dedicated::MSG_UNAVAILABLE),
        );
    }
    let patch_ok = |n: &str| match n {
        checklist::PATCH_STEAM_SWAPS => steam_ok,
        checklist::PATCH_EXCEPTION_HOOK => exception_hook_installed,
        checklist::PATCH_IAT_HOOK => iat,
        n if voice && writes::VOICE_LIMIT.to_bytes() == n.as_bytes() => true,
        _ => p.patch_applied(n),
    };
    let mut degraded = crate::report::DegradedSummary::with_patches_missing(
        crate::report::degraded_summary(hooks, steam_ok, iat, exception_hook_installed),
        checklist::patches_missing(&patch_ok),
    );
    if let Err(m) = auth {
        degraded = Some(crate::report::DegradedSummary::with_peer_auth_unavailable(
            degraded, m,
        ));
    }
    if let Some(d) = &degraded {
        p.queue_degraded_notice(d.clone());
    }
    let watcher_ok = p.start_config_watcher();
    if !watcher_ok {
        degraded = crate::report::DegradedSummary::with_patches_missing(
            degraded,
            vec![crate::report::WATCHER_NAME],
        );
        if let Some(d) = &degraded {
            p.queue_degraded_notice(d.clone());
        }
        lc.unwatched.store(true, Ordering::Release);
    }
    let session = p.session();
    p.log_always(Level::Info, format_args!("{session}"));
    let counts = HookCounts::of(hooks);
    p.log_always(Level::Info, format_args!("{counts}"));
    let world = checklist::World {
        hook_live: &|n| hooks.runs(n),
        hook_status: &|n| hooks.status(n).map(|s| s.0),
        patch_ok: &patch_ok,
        image_policy_skipped: p.image_policy_skipped(),
        arxan_ok: p.arxan_active(),
        arxan_pending: p.arxan_maintenance_pending(),
        auth: auth.as_ref().map(|_| ()),
        watcher_ok,
        mode: &|id| p.protection_mode(id),
    };
    let mut lines = Checklist::new();
    checklist::render(&world, &mut |level, line| {
        lines.push((level, line.to_string()));
    });
    if let Some(d) = degraded
        .as_ref()
        .filter(|d| !d.protective_names().is_empty())
    {
        p.note(format_args!("{d}"));
    }
    if let Err(m) = auth {
        let line = crate::report::PeerAuthUnavailableLine(m);
        p.note(format_args!("{line}"));
    }
    p.log(Level::Info, format_args!("{}", p.modes_line()));
    lc.installed.store(true, Ordering::Release);
    lines
}

/// All or nothing: partial auth breaks every online game, and with auth off every receive hook
/// refuses remote traffic, so a degraded install never plays online unguarded.
fn gate_peer_auth(
    p: &impl Protect,
    hooks: &crate::hooks::Report,
    steam_ok: bool,
) -> Result<(), crate::report::AuthDown> {
    match crate::hooks::auth_set_complete(|n| hooks.is_live(n)) {
        Ok(()) => match crate::hooks::online_extras_missing(|n| hooks.is_live(n)) {
            0 if !steam_ok => {
                p.mark_peer_auth_unavailable();
                Err(crate::report::AuthDown::Steam)
            }
            0 if p.start_peer_auth() => Ok(()),
            0 => Err(crate::report::AuthDown::Worker),
            n => {
                p.mark_peer_auth_unavailable();
                Err(crate::report::AuthDown::Filters(n))
            }
        },
        Err(m) => {
            p.mark_peer_auth_unavailable();
            Err(m.into())
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(windows)]
pub mod live;
