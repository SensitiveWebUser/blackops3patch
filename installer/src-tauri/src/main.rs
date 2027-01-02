// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(all(not(debug_assertions), not(feature = "custom-protocol")))]
compile_error!(
    "a release build needs the `custom-protocol` feature, or Tauri embeds no frontend at all and \
     the binary tries to reach a dev server that is not running. It is on by default; you have \
     disabled default features."
);

use installer_core as core;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError, TryLockError};
use std::time::{Duration, Instant};

fn io_code(e: std::io::Error) -> core::ErrorCode {
    core::ErrorCode::from_io(&e)
}

fn refuse_elevated() -> Result<(), core::ErrorCode> {
    core::launch::refuse_elevated(core::running_elevated())
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn locate_games() -> Vec<String> {
    core::find_games()
        .into_iter()
        .filter_map(|p| p.into_os_string().into_string().ok())
        .collect()
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn steam_starts(dir: PathBuf) -> bool {
    core::steam_starts(&dir)
}

#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn app_info() -> core::AppInfo {
    core::app_info()
}

#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn licence_texts() -> core::LicenceTexts {
    core::licence_texts()
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn load_config(dir: PathBuf) -> Result<core::PatchConfig, core::ErrorCode> {
    core::PatchConfig::load(&dir).map_err(io_code)
}

struct ConfLock(Mutex<()>);

impl ConfLock {
    fn hold(&self) -> MutexGuard<'_, ()> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For the exit: lets a running write finish, and keeps a later one from starting. `false` when
    /// one still runs after `limit`.
    fn close(&self, limit: Duration) -> bool {
        let start = Instant::now();
        loop {
            let held = match self.0.try_lock() {
                Ok(held) => held,
                Err(TryLockError::Poisoned(e)) => e.into_inner(),
                Err(TryLockError::WouldBlock) if start.elapsed() < limit => {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                Err(TryLockError::WouldBlock) => return false,
            };
            std::mem::forget(held);
            return true;
        }
    }
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn save_config(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
    cfg: core::PatchConfig,
) -> Result<(), core::ErrorCode> {
    let _held = lock.hold();
    cfg.save(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn beta_states(dir: PathBuf) -> Result<Vec<core::BetaState>, core::ErrorCode> {
    core::read_beta_states(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn set_beta_choice(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
    id: core::BetaId,
    choice: core::BetaChoice,
) -> Result<bool, core::ErrorCode> {
    let _held = lock.hold();
    core::set_beta_choice(&dir, id, choice).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn last_session(dir: PathBuf) -> Result<core::LastSessionReport, core::ErrorCode> {
    core::last_session::read(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn crash_log(dir: PathBuf) -> Result<core::CrashLogReport, core::ErrorCode> {
    core::crash_log::read(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn list_mod_answers(dir: PathBuf) -> Result<Vec<core::ModAnswer>, core::ErrorCode> {
    core::list_mod_answers(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn clear_mod_answer(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
    sha256: String,
) -> Result<bool, core::ErrorCode> {
    let _held = lock.hold();
    core::clear_mod_answer(&dir, &sha256).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn clear_mod_answers(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
) -> Result<(), core::ErrorCode> {
    let _held = lock.hold();
    core::clear_mod_answers(&dir).map_err(io_code)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn install(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
) -> Result<core::InstallReport, core::ErrorCode> {
    let _held = lock.hold();
    core::install(&dir, core::embedded_payload())
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn uninstall(
    lock: tauri::State<'_, ConfLock>,
    dir: PathBuf,
) -> Result<core::UninstallReport, core::ErrorCode> {
    let _held = lock.hold();
    core::uninstall_hijack(&dir).map_err(|e| core::ErrorCode::from_install_io(&e))
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn install_state(dir: PathBuf) -> core::InstallState {
    core::install_state(&dir)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn launch_game(app: tauri::AppHandle, dir: PathBuf) -> Result<(), core::ErrorCode> {
    use tauri_plugin_opener::OpenerExt;
    refuse_elevated()?;
    core::launch::check_game_version(&dir)?;
    app.opener()
        .open_url(core::steam_run_url(), None::<&str>)
        .map_err(|_| core::ErrorCode::LaunchFailed)
}

/// Opens the release page of `tag`. The webview may send only a tag, never a URL.
#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn open_release_page(app: tauri::AppHandle, tag: String) -> Result<(), core::ErrorCode> {
    use tauri_plugin_opener::OpenerExt;
    refuse_elevated()?;
    let url = core::release_page(core::UPDATE_REPO, &tag)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| core::ErrorCode::OpenFailed)
}

fn exe_dir() -> Result<PathBuf, core::ErrorCode> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
        .ok_or(core::ErrorCode::NotFound)
}

#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn open_target(
    app: tauri::AppHandle,
    dir: Option<PathBuf>,
    target: core::OpenTarget,
) -> Result<(), core::ErrorCode> {
    use tauri_plugin_opener::OpenerExt;
    refuse_elevated()?;
    let path = core::resolve(target, dir.as_deref(), &exe_dir()?).map_err(io_code)?;
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|_| core::ErrorCode::OpenFailed)?;
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|_| core::ErrorCode::OpenFailed)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn read_log_tail(
    dir: Option<PathBuf>,
    target: core::OpenTarget,
) -> Result<String, core::ErrorCode> {
    core::diagnostics::read_log(target, dir.as_deref(), &exe_dir()?)
}

#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn linux_launch_option() -> Option<&'static str> {
    if cfg!(windows) {
        None
    } else {
        Some(core::LINUX_LAUNCH_OPTION)
    }
}

fn prefs_path(app: &tauri::AppHandle) -> Result<PathBuf, core::ErrorCode> {
    use tauri::Manager;
    app.path()
        .app_config_dir()
        .map(|d| d.join(core::prefs::PREFS_FILE))
        .map_err(|_| core::ErrorCode::PrefsDirUnavailable)
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn load_prefs(app: tauri::AppHandle) -> Result<core::Prefs, core::ErrorCode> {
    core::prefs::load_as(&prefs_path(&app)?, core::running_elevated())
        .map_err(|e| core::ErrorCode::from_prefs_io(&e))
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn save_prefs(
    lock: tauri::State<'_, ConfLock>,
    app: tauri::AppHandle,
    prefs: core::Prefs,
) -> Result<(), core::ErrorCode> {
    let _held = lock.hold();
    core::prefs::save_as(&prefs_path(&app)?, &prefs, core::running_elevated())
        .map_err(|e| core::ErrorCode::from_prefs_io(&e))
}

fn read_startup_args() -> core::StartupArgs {
    core::parse_startup_args(
        std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned()),
    )
}

#[tauri::command(async)]
#[cfg_attr(test, specta::specta)]
fn startup_args() -> core::StartupArgs {
    core::startup::checked(read_startup_args())
}

#[tauri::command]
#[cfg_attr(test, specta::specta)]
fn elevate(
    dir: String,
    resume: core::ResumeAction,
    settings_unsaved: bool,
) -> Result<bool, core::ErrorCode> {
    core::relaunch_elevated(&dir, resume, settings_unsaved).map_err(io_code)
}

/// The one list of commands: the invoke handler and the TypeScript bindings both expand it.
macro_rules! commands {
    ($($m:ident)::+) => {
        $($m)::+![
            locate_games,
            steam_starts,
            app_info,
            licence_texts,
            load_config,
            save_config,
            install,
            uninstall,
            install_state,
            launch_game,
            open_release_page,
            open_target,
            read_log_tail,
            linux_launch_option,
            elevate,
            startup_args,
            list_mod_answers,
            last_session,
            crash_log,
            clear_mod_answer,
            clear_mod_answers,
            beta_states,
            set_beta_choice,
            load_prefs,
            save_prefs
        ]
    };
}

fn report(what: &str, detail: &str) {
    let line = format!("blackops3patch installer: {what}: {detail}\n");
    let _ = std::io::Write::write_all(&mut std::io::stderr(), line.as_bytes());
    if core::running_elevated() {
        return;
    }
    if let Ok(dir) = exe_dir() {
        let log = dir.join(core::diagnostics::INSTALLER_ERROR_LOG);
        if core::safe_write::refuse_link(&log).is_ok() {
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log)
                .map(|mut f| std::io::Write::write_all(&mut f, line.as_bytes()));
        }
    }
}

const PAGE_CLOSE_WAIT: Duration = Duration::from_secs(5);

/// Closes the window if the page has not. The wait must stay longer than the page's own limit.
fn close_without_the_page(window: tauri::Window) {
    std::thread::spawn(move || {
        std::thread::sleep(PAGE_CLOSE_WAIT);
        let _ = window.destroy();
    });
}

const EXIT_WAIT: Duration = Duration::from_secs(8);

const ELEVATED_WAIT: Duration = Duration::from_secs(10);
const _: () = assert!(EXIT_WAIT.as_millis() < ELEVATED_WAIT.as_millis());

#[derive(Default)]
struct Closing {
    begun: AtomicBool,
    done: AtomicBool,
    reopen: AtomicBool,
}

/// Waits for a running action to end. Must run before the process exits.
fn finish_actions(app: &tauri::AppHandle) {
    use tauri::Manager;
    if !app.state::<ConfLock>().close(EXIT_WAIT) {
        report("closed", "an action was still running and may be half done");
    }
    app.state::<Closing>().done.store(true, Ordering::SeqCst);
}

/// Waits for a running action on a thread of its own, then exits. Must never wait on this thread.
fn exit_requested(app: &tauri::AppHandle, api: &tauri::ExitRequestApi) {
    use tauri::Manager;
    let closing = app.state::<Closing>();
    if closing.done.load(Ordering::SeqCst) {
        return;
    }
    api.prevent_exit();
    if !closing.begun.swap(true, Ordering::SeqCst) {
        let app = app.clone();
        std::thread::spawn(move || {
            finish_actions(&app);
            app.exit(0);
        });
    }
}

fn before_exit(app: &tauri::AppHandle) {
    use tauri::Manager;
    let closing = app.state::<Closing>();
    if !closing.done.load(Ordering::SeqCst) {
        finish_actions(app);
    }
    if closing.reopen.load(Ordering::SeqCst) {
        let mut env = app.env();
        env.args_os.truncate(1);
        app.cleanup_before_exit();
        tauri::process::restart(&env);
    }
}

fn main() {
    #[cfg(windows)]
    core::load_dlls_from_system_only();

    std::panic::set_hook(Box::new(|info| {
        report("panicked", &info.to_string());
    }));

    #[cfg(target_os = "linux")]
    {
        for (key, value) in [
            ("WEBKIT_DISABLE_DMABUF_RENDERER", "1"),
            ("WEBKIT_DISABLE_COMPOSITING_MODE", "1"),
        ] {
            if std::env::var_os(key).is_none() {
                // SAFETY: no other thread has been started yet.
                unsafe { std::env::set_var(key, value) };
            }
        }
    }

    #[cfg(windows)]
    {
        if let Some(pid) = read_startup_args().wait_pid {
            core::wait_for_exit(pid, ELEVATED_WAIT.as_millis() as u32);
        }
    }

    let mut builder =
        tauri::Builder::default().plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            use tauri::Manager;
            let closing = app.state::<Closing>();
            if closing.begun.load(Ordering::SeqCst) {
                closing.reopen.store(true, Ordering::SeqCst);
            } else if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    if !core::running_elevated() {
        builder = builder.plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION)
                .build(),
        );
    }
    let result = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_opener::init())
        .manage(ConfLock(Mutex::new(())))
        .manage(Closing::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                close_without_the_page(window.clone());
            }
        })
        .invoke_handler(commands!(tauri::generate_handler))
        .build(tauri::generate_context!());

    match result {
        Ok(app) => app.run(|app, event| match event {
            tauri::RunEvent::ExitRequested { api, .. } => exit_requested(app, &api),
            tauri::RunEvent::Exit => before_exit(app),
            _ => {}
        }),
        Err(e) => {
            report("could not start", &e.to_string());
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, mpsc};

    #[test]
    fn closing_waits_for_a_running_action_and_lets_no_other_start() {
        let lock = Arc::new(ConfLock(Mutex::new(())));
        let done = Arc::new(AtomicBool::new(false));
        let (started, running) = mpsc::channel();
        std::thread::spawn({
            let (lock, done) = (Arc::clone(&lock), Arc::clone(&done));
            move || {
                let _held = lock.hold();
                started.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(300));
                done.store(true, Ordering::SeqCst);
            }
        });
        running.recv().unwrap();
        assert!(!lock.close(Duration::from_millis(20)), "still running");
        assert!(lock.close(Duration::from_secs(30)));
        assert!(done.load(Ordering::SeqCst), "the action was cut short");
        assert!(lock.0.try_lock().is_err(), "a later action could start");
    }

    #[test]
    fn a_report_is_logged_when_nothing_reads_the_terminal() {
        const CHILD: &str = "BO3P_TEST_REPORT";
        if std::env::var_os(CHILD).is_some() {
            return report("test", "kept");
        }
        let exe = std::env::current_exe().unwrap();
        let log = exe.with_file_name(core::diagnostics::INSTALLER_ERROR_LOG);
        let _ = std::fs::remove_file(&log);
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let name = "tests::a_report_is_logged_when_nothing_reads_the_terminal";
        let child = std::process::Command::new(&exe)
            .args(["--exact", name, "--nocapture"])
            .env(CHILD, "1")
            .stderr(writer)
            .output()
            .unwrap();
        let logged = std::fs::read_to_string(&log).unwrap_or_default();
        let _ = std::fs::remove_file(&log);
        assert!(child.status.success(), "{child:?}");
        assert!(core::running_elevated() || logged.contains("test: kept"));
    }

    #[test]
    fn export_bindings() {
        let out = std::env::var_os("BO3P_BINDINGS_OUT").map_or_else(
            || {
                std::env::current_exe()
                    .unwrap()
                    .with_file_name("bindings.ts")
            },
            PathBuf::from,
        );
        tauri_specta::Builder::<tauri::Wry>::new()
            .commands(commands!(tauri_specta::collect_commands))
            .error_handling(tauri_specta::ErrorHandlingMode::Throw)
            .typ::<core::ErrorCode>()
            .disable_serde_phases()
            .export(specta_typescript::Typescript::default(), &out)
            .unwrap();
    }
}
