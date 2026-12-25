// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use crate::state::{ARXAN, GAME, LIFECYCLE, SETTINGS};

pub struct Live;

static INCOMING_VOICE: AtomicBool = AtomicBool::new(false);

impl Activation for Live {
    fn install_logging_and_read_early_conf(&self) -> contracts::protect::Overrides {
        crate::paths::create_data_dir();
        crate::log_target().set_banner(format_args!("{VERSION_FULL}"));
        logging::install(crate::log_target());
        let fs = crate::config_watch::StdConfFs::new(crate::paths::data_dir());
        use crate::config_watch::ConfFs;
        let bytes = fs.read();
        let early = super::early_conf(bytes.as_deref().map(|b| b.as_slice()));
        if let Some(on) = early.debuglog {
            logging::set_enabled(on);
        }
        INCOMING_VOICE.store(early.allow_incoming_voice, Ordering::Relaxed);
        early.overrides
    }
    fn seed_protection_modes(&self, conf: &contracts::protect::Overrides) {
        crate::protections::apply_overrides(
            crate::protections::registry::REGISTRY,
            conf,
            &crate::protections::LiveTelemetry,
        );
    }
    fn log(&self, level: Level, line: fmt::Arguments<'_>) {
        logging::log!(level, "{line}");
    }
    fn log_on(&self) -> bool {
        logging::enabled()
    }
    fn raise_priority(&self) {
        use windows_sys::Win32::System::Threading::{
            ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        // SAFETY: our own process pseudo-handle. A refusal leaves the usual priority.
        let _ = unsafe { SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS) };
    }
    fn minhook_init(&self) -> Result<(), MhStatus> {
        crate::hooks::mh::initialize()
    }
    fn resolve_game(&self) {
        GAME.get_or_init(|| {
            let exe = crate::paths::exe_base();
            game_data::Game {
                base: exe,
                build: game_data::build_detect::detect(&crate::mem::ProbedMemory, exe),
            }
        });
        let build = GAME
            .get()
            .and_then(|g| g.build)
            .map_or_else(|| String::from("unsupported"), |b| format!("{b:?}"));
        crate::log_target().set_banner(format_args!("{VERSION_FULL}, build {build}"));
    }
    fn arxan_install(&self) -> Result<&'static str, crate::arxan::InstallError> {
        let build = GAME.get().and_then(|g| g.build);
        ARXAN.install(build, &crate::arxan::live::LiveImage)
    }
    fn report_install_failure(&self, supported_build: bool, reason: &str) {
        crate::report::report_install_failure(supported_build, reason);
    }
    fn report_hooking_failure(&self) {
        crate::report::show_hooking_failure();
    }
    fn output_debug_string(&self, text: fmt::Arguments<'_>) {
        logging::os::output_debug_string(text);
    }
    fn record_start(&self, how: Start) {
        if how.failed() {
            crate::exceptions::open_log();
            crate::exceptions::write_log_line(format_args!(
                "patch: {VERSION_FULL} did not start, this game is NOT protected ({})",
                how.code()
            ));
        }
        let Some(dir) = crate::paths::known_data_dir() else {
            return;
        };
        if let Err(e) = std::fs::write(dir.join(contracts::files::START_FILE), how.render()) {
            logging::warn!("install: the start record was not written ({e})");
        }
    }
    fn show_degraded_notice_here(&self) {
        crate::report::show_degraded_notice_here();
    }
    fn default_name_if_empty(&self) {
        if SETTINGS.name.is_empty() {
            SETTINGS.name.store(contracts::conf::DEFAULT_PLAYERNAME);
        }
    }
    fn apply_image_load_policy(&self) {
        crate::image_load_policy::live::apply();
    }
    fn apply_vmt_hooks(&self) {
        let applied = crate::net::vmt::apply_vmt_hooks();
        checklist::INSTALL_RESULTS.record(checklist::PATCH_LOBBY_VMT, applied);
    }
    fn apply_hooks(&self) -> crate::hooks::Report {
        let Some(game) = GAME.get() else {
            return crate::hooks::Report::default();
        };
        // SAFETY: the detected build and `hooks::table` rows, each with its hook's signature.
        let mut report = unsafe {
            crate::hooks::install(
                &mut crate::hooks::mh::MinHook,
                game,
                &crate::hooks::table::all(),
            )
        };
        crate::net::gs_p2p::require_context(&mut report, crate::net::gs_p2p::context_resolves());
        report
    }
    fn apply_memory_patches(&self) {
        crate::game::misc_hooks::apply_memory_patches(|name, ok| {
            checklist::INSTALL_RESULTS.record(name, ok);
        });
    }
    fn install_exception_hook(&self) -> bool {
        crate::exceptions::install_hook()
    }
    fn protection_install(
        &self,
        exception_hook_installed: bool,
        hooks: &crate::hooks::Report,
    ) -> Checklist {
        super::protection_install(&LIFECYCLE, exception_hook_installed, hooks, self)
    }
}

impl Protect for Live {
    fn log(&self, level: Level, line: fmt::Arguments<'_>) {
        logging::log!(level, "{line}");
    }
    fn write_name_to_game(&self) {
        crate::settings::write_name(&SETTINGS, &crate::exports::LiveEffects);
    }
    fn install_iat_hook(&self) -> bool {
        GAME.get().is_some_and(crate::steam::install_iat)
    }
    fn install_steam(&self) -> bool {
        GAME.get().is_some_and(crate::steam::install)
    }
    fn write_crash_log(&self, line: fmt::Arguments<'_>) {
        crate::exceptions::write_log_line(line);
    }
    fn queue_degraded_notice(&self, summary: crate::report::DegradedSummary) {
        crate::report::queue_degraded_notice(summary);
    }
    fn set_idle_update_fn(&self) {
        crate::game::misc_hooks::set_idle_update_fn();
    }
    fn incoming_voice_allowed(&self) -> bool {
        INCOMING_VOICE.load(Ordering::Relaxed)
    }
    fn game_one_shots(&self, allow_incoming_voice: bool) {
        game_writes::one_shots(allow_incoming_voice);
    }
    fn start_peer_auth(&self) -> bool {
        match GAME.get() {
            Some(_) => crate::net::auth::start(),
            None => {
                logging::warn!("install: peer authentication not started: game not resolved");
                crate::net::auth::mark_unavailable();
                false
            }
        }
    }
    fn mark_peer_auth_unavailable(&self) {
        crate::net::auth::mark_unavailable();
    }
    fn install_dedicated(&self, hooks: &crate::hooks::Report) -> bool {
        crate::net::auth::dedicated::install(|n| hooks.is_live(n))
    }
    fn start_config_watcher(&self) -> bool {
        let started = crate::config_watch::live::start();
        #[cfg(feature = "devdump")]
        crate::hang::start();
        started
    }
    fn session(&self) -> Session {
        Session {
            name: SETTINGS.name.load(),
            friends_only: SETTINGS.friends_only.load(Ordering::Relaxed),
            privacy_mode: SETTINGS.privacy_mode.load(Ordering::Relaxed),
            auto_install_mods: SETTINGS.auto_install_mods.load(Ordering::Relaxed),
            password_set: SETTINGS.password.current().is_set(),
        }
    }
    fn modes_line(&self) -> String {
        let mut s = String::new();
        let _ = crate::protections::modes_line(crate::protections::registry::REGISTRY, &mut s);
        s
    }
    fn patch_applied(&self, name: &str) -> bool {
        checklist::INSTALL_RESULTS.applied(name)
    }
    fn image_policy_skipped(&self) -> bool {
        checklist::INSTALL_RESULTS.image_policy_skipped()
    }
    fn arxan_active(&self) -> bool {
        ARXAN.active()
    }
    fn arxan_maintenance_pending(&self) -> bool {
        ARXAN.maintenance_pending()
    }
    fn protection_mode(&self, id: &str) -> Option<crate::protections::Mode> {
        crate::protections::registry::REGISTRY
            .iter()
            .find(|s| s.id() == id)
            .map(|s| s.mode())
    }
}

pub(crate) mod game_writes {
    use core::ffi::c_char;

    use game_data::{MemoryExt, addr};

    use crate::hooks::game_fn;
    use crate::mem::ProbedMemory;
    use crate::state::GAME;

    pub fn name_to_game(name: &[u8]) {
        let Some(game) = GAME.get() else {
            return;
        };
        for site in game_data::layout::player::NAME_SITES {
            let fits = name.get(..site.capacity.saturating_sub(1)).unwrap_or(name);
            let at = game.addr(site.global).wrapping_add(site.offset);
            // SAFETY: `site.capacity` writable game bytes; `fits` and its NUL stay inside them.
            unsafe { crate::mem::write_c_string(at, fits) };
        }
        let slot = game.addr(addr::S_PLAYER_DATA_PTR);
        let Ok(player) = ProbedMemory.ptr(slot) else {
            return;
        };
        if player == 0 {
            return;
        }
        use game_data::layout::player::{NAME_CAPACITY, NAME_OFFSET};
        let at = player.wrapping_add(NAME_OFFSET);
        // SAFETY: the game's live player-data object; its name field is `NAME_CAPACITY` bytes.
        unsafe {
            core::ptr::write_bytes(at as *mut u8, 0, NAME_CAPACITY);
            crate::mem::write_c_string(at, name);
        }
    }

    type CreateLobbyFn = unsafe extern "system" fn(i64);
    type DvarSetFromStringByNameFn =
        unsafe extern "system" fn(*const c_char, *const c_char, u8) -> usize;

    fn clear_dvar_flags(game: &game_data::Game, rva: game_data::Rva) {
        let dvar = match ProbedMemory.ptr(game.addr(rva)) {
            Ok(p) if p != 0 => p,
            _ => crate::mem::raise_access_violation("install: dvar pointer"),
        };
        // SAFETY: the game's dvar object; its flags dword is at `layout::dvar::FLAGS`.
        unsafe {
            (dvar.wrapping_add(game_data::layout::dvar::FLAGS) as *mut u32).write_unaligned(0)
        };
    }

    fn set_dvar(f: DvarSetFromStringByNameFn, name: &core::ffi::CStr, value: &core::ffi::CStr) {
        // SAFETY: Dvar_SetFromStringByName with NUL-terminated static strings.
        let _ = unsafe { f(name.as_ptr(), value.as_ptr(), 1) };
    }

    pub fn one_shots(allow_incoming_voice: bool) {
        let Some(game) = GAME.get() else {
            return;
        };
        // SAFETY: the game's create-lobby function (lobby object -> nothing).
        if let Some(create) = unsafe { game_fn::<CreateLobbyFn>(addr::LOBBY_CREATE_AGAIN) } {
            // SAFETY: called with the game's own lobby object.
            unsafe { create(game.addr(addr::LOBBY_CREATE_AGAIN_ARG) as i64) };
        }
        // SAFETY: Dvar_SetFromStringByName's signature.
        let Some(set) =
            (unsafe { game_fn::<DvarSetFromStringByNameFn>(addr::DVAR_SET_FROM_STRING_BY_NAME) })
        else {
            return;
        };
        for w in crate::lifecycle::writes::planned(allow_incoming_voice) {
            if let Some(rva) = w.clear_flags_of {
                clear_dvar_flags(game, rva);
            }
            set_dvar(set, w.name, w.value);
            if let Ok(name) = w.name.to_str() {
                super::super::checklist::INSTALL_RESULTS.record(name, true);
            }
        }
    }
}
