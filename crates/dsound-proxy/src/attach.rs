// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::files::PATCH_DLL;

pub trait AttachOs {
    fn create_data_dir(&mut self);
    fn log_size(&mut self) -> Option<u64>;
    fn truncate_log(&mut self);
    fn log(&mut self, line: &str);
    fn process_id(&mut self) -> u32;
    fn tick_count(&mut self) -> u32;
    fn pin_self(&mut self) -> bool;
    fn module_path(&mut self) -> Vec<u16>;
    fn load_library(&mut self, path: &[u16]) -> Result<(), u32>;
    fn load_library_app_dir(&mut self, name: &[u16]) -> Result<(), u32>;
    fn output_debug_string(&mut self, text: &str);
    fn spawn_activation(&mut self) -> Result<(), u32>;
    fn spawn_warning(&mut self) -> Result<(), u32>;
}

const PIN_WARNING: &str = "warning: could not pin this module against unload.\r\n";

fn loaded_line() -> String {
    format!("{PATCH_DLL} loaded successfully.\r\n")
}

fn load_failed_prefix() -> String {
    format!("{PATCH_DLL} failed to load - Win32 error code ")
}

const CREATE_THREAD_FAILED_PREFIX: &str = "activation: CreateThread failed - Win32 error code ";

fn debug_string(loaded: bool) -> String {
    if loaded {
        format!("blackops3patch: dsound proxy loaded {PATCH_DLL} successfully.")
    } else {
        format!("blackops3patch: dsound proxy could not load {PATCH_DLL}.")
    }
}

pub fn attach(os: &mut impl AttachOs) {
    os.create_data_dir();
    if os.log_size().is_some_and(crate::should_truncate_log) {
        os.truncate_log();
    }
    let (pid, tick) = (os.process_id(), os.tick_count());
    os.log(&crate::launch_line(pid, tick));

    if !os.pin_self() {
        os.log(PIN_WARNING);
    }

    let loaded = load_patch(os);
    match loaded {
        Ok(()) => os.log(&loaded_line()),
        Err(code) => os.log(&crate::win32_error_line(&load_failed_prefix(), code)),
    }
    os.output_debug_string(&debug_string(loaded.is_ok()));

    let spawned = match loaded {
        Ok(()) => os.spawn_activation(),
        Err(_) => os.spawn_warning(),
    };
    if let Err(code) = spawned {
        os.log(&crate::win32_error_line(CREATE_THREAD_FAILED_PREFIX, code));
    }
}

/// Sibling path first, then the application directory only (the default search order would try
/// the working directory and `PATH`). When both fail the fallback's error is logged.
fn load_patch(os: &mut impl AttachOs) -> Result<(), u32> {
    if let Some(path) = crate::sibling_path(&os.module_path(), PATCH_DLL)
        && os.load_library(&path).is_ok()
    {
        return Ok(());
    }
    let bare: Vec<u16> = PATCH_DLL.encode_utf16().collect();
    os.load_library_app_dir(&bare)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[derive(Debug, PartialEq, Eq, Clone)]
    enum Ev {
        CreateDir,
        Truncate,
        Log(String),
        Pin,
        Load(String),
        LoadAppDir(String),
        Ods(String),
        Spawn,
        SpawnWarning,
    }

    struct Fake {
        ev: Vec<Ev>,
        log_size: Option<u64>,
        pin_ok: bool,
        module_path: String,
        loads: VecDeque<Result<(), u32>>,
        spawn: Result<(), u32>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                ev: Vec::new(),
                log_size: None,
                pin_ok: true,
                module_path: r"C:\Games\BO3\dsound.dll".into(),
                loads: VecDeque::from([Ok(())]),
                spawn: Ok(()),
            }
        }
    }

    impl AttachOs for Fake {
        fn create_data_dir(&mut self) {
            self.ev.push(Ev::CreateDir);
        }
        fn log_size(&mut self) -> Option<u64> {
            self.log_size
        }
        fn truncate_log(&mut self) {
            self.ev.push(Ev::Truncate);
        }
        fn log(&mut self, line: &str) {
            self.ev.push(Ev::Log(line.into()));
        }
        fn process_id(&mut self) -> u32 {
            1234
        }
        fn tick_count(&mut self) -> u32 {
            5678
        }
        fn pin_self(&mut self) -> bool {
            self.ev.push(Ev::Pin);
            self.pin_ok
        }
        fn module_path(&mut self) -> Vec<u16> {
            self.module_path.encode_utf16().collect()
        }
        fn load_library(&mut self, path: &[u16]) -> Result<(), u32> {
            self.ev.push(Ev::Load(String::from_utf16(path).unwrap()));
            self.loads.pop_front().expect("unexpected load")
        }
        fn load_library_app_dir(&mut self, name: &[u16]) -> Result<(), u32> {
            self.ev
                .push(Ev::LoadAppDir(String::from_utf16(name).unwrap()));
            self.loads.pop_front().expect("unexpected load")
        }
        fn output_debug_string(&mut self, text: &str) {
            self.ev.push(Ev::Ods(text.into()));
        }
        fn spawn_activation(&mut self) -> Result<(), u32> {
            self.ev.push(Ev::Spawn);
            self.spawn
        }
        fn spawn_warning(&mut self) -> Result<(), u32> {
            self.ev.push(Ev::SpawnWarning);
            self.spawn
        }
    }

    const LAUNCH: &str = "--- launch: pid 1234, tick 5678 ---\r\n";
    const ABS: &str = r"C:\Games\BO3\blackops3patch.dll";
    const OK_LINE: &str = "blackops3patch.dll loaded successfully.\r\n";
    const OK_ODS: &str = "blackops3patch: dsound proxy loaded blackops3patch.dll successfully.";
    const FAIL_ODS: &str = "blackops3patch: dsound proxy could not load blackops3patch.dll.";

    fn log(s: &str) -> Ev {
        Ev::Log(s.into())
    }

    #[test]
    fn happy_path_order() {
        let mut f = Fake::default();
        attach(&mut f);
        assert_eq!(
            f.ev,
            vec![
                Ev::CreateDir,
                log(LAUNCH),
                Ev::Pin,
                Ev::Load(ABS.into()),
                log(OK_LINE),
                Ev::Ods(OK_ODS.into()),
                Ev::Spawn,
            ]
        );
    }

    #[test]
    fn bare_name_fallback_success_logs_no_error() {
        let mut f = Fake {
            loads: VecDeque::from([Err(126), Ok(())]),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(
            f.ev,
            vec![
                Ev::CreateDir,
                log(LAUNCH),
                Ev::Pin,
                Ev::Load(ABS.into()),
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log(OK_LINE),
                Ev::Ods(OK_ODS.into()),
                Ev::Spawn,
            ]
        );
    }

    #[test]
    fn both_loads_fail_logs_fallback_error_and_starts_only_the_warning() {
        let mut f = Fake {
            loads: VecDeque::from([Err(5), Err(126)]),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(
            f.ev,
            vec![
                Ev::CreateDir,
                log(LAUNCH),
                Ev::Pin,
                Ev::Load(ABS.into()),
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log("blackops3patch.dll failed to load - Win32 error code 126.\r\n"),
                Ev::Ods(FAIL_ODS.into()),
                Ev::SpawnWarning,
            ]
        );
    }

    #[test]
    fn no_sibling_path_tries_only_the_bare_name() {
        let mut f = Fake {
            module_path: "dsound.dll".into(),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(
            f.ev,
            vec![
                Ev::CreateDir,
                log(LAUNCH),
                Ev::Pin,
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log(OK_LINE),
                Ev::Ods(OK_ODS.into()),
                Ev::Spawn,
            ]
        );
    }

    #[test]
    fn create_thread_failure_is_logged() {
        let mut f = Fake {
            spawn: Err(8),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(
            f.ev.last(),
            Some(&log(
                "activation: CreateThread failed - Win32 error code 8.\r\n"
            ))
        );
    }

    #[test]
    fn pin_failure_warning_precedes_the_load() {
        let mut f = Fake {
            pin_ok: false,
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(
            &f.ev[1..5],
            &[log(LAUNCH), Ev::Pin, log(PIN_WARNING), Ev::Load(ABS.into())]
        );
    }

    #[test]
    fn oversized_log_truncated_before_launch_line() {
        let mut f = Fake {
            log_size: Some(65_537),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(&f.ev[..3], &[Ev::CreateDir, Ev::Truncate, log(LAUNCH)]);

        let mut f = Fake {
            log_size: Some(65_536),
            ..Fake::default()
        };
        attach(&mut f);
        assert_eq!(&f.ev[..2], &[Ev::CreateDir, log(LAUNCH)]);
    }

    #[test]
    fn data_dir_is_created_before_the_first_log_access() {
        for log_size in [None, Some(0), Some(65_537)] {
            let mut f = Fake {
                log_size,
                ..Fake::default()
            };
            attach(&mut f);
            assert_eq!(f.ev.first(), Some(&Ev::CreateDir));
            assert_eq!(f.ev.iter().filter(|e| **e == Ev::CreateDir).count(), 1);
        }
    }
}
