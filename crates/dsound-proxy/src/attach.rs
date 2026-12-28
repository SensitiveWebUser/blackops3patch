// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::files::PATCH_DLL;

pub trait AttachOs {
    fn log(&mut self, line: &str);
    fn pin_self(&mut self) -> bool;
    fn module_path(&mut self) -> Vec<u16>;
    fn load_library(&mut self, path: &[u16]) -> Result<(), u32>;
    fn load_library_app_dir(&mut self, name: &[u16]) -> Result<(), u32>;
    fn spawn_activation(&mut self) -> Result<(), u32>;
    /// `code` is why Windows did not load the patch.
    fn spawn_warning(&mut self, code: u32) -> Result<(), u32>;
}

const PIN_WARNING: &str = "warning: could not pin this module against unload.\r\n";

fn loaded_line() -> String {
    format!("{PATCH_DLL} loaded successfully.\r\n")
}

fn load_failed_prefix() -> String {
    format!("{PATCH_DLL} failed to load - Win32 error code ")
}

const CREATE_THREAD_FAILED_PREFIX: &str = "activation: CreateThread failed - Win32 error code ";

pub fn attach(os: &mut impl AttachOs) {
    if !os.pin_self() {
        os.log(PIN_WARNING);
    }
    let spawned = match load_patch(os) {
        Ok(()) => {
            os.log(&loaded_line());
            os.spawn_activation()
        }
        Err(code) => {
            os.log(&crate::win32_error_line(&load_failed_prefix(), code));
            os.spawn_warning(code)
        }
    };
    if let Err(code) = spawned {
        os.log(&crate::win32_error_line(CREATE_THREAD_FAILED_PREFIX, code));
    }
}

/// Sibling path first, then the application directory only (the default search order would try
/// the working directory and `PATH`). When both fail the fallback's error is
/// reported.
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
        Log(String),
        Pin,
        Load(String),
        LoadAppDir(String),
        Spawn,
        SpawnWarning(u32),
    }

    struct Fake {
        ev: Vec<Ev>,
        pin_ok: bool,
        module_path: String,
        loads: VecDeque<Result<(), u32>>,
        spawn: Result<(), u32>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                ev: Vec::new(),
                pin_ok: true,
                module_path: r"C:\Games\BO3\dsound.dll".into(),
                loads: VecDeque::from([Ok(())]),
                spawn: Ok(()),
            }
        }
    }

    impl AttachOs for Fake {
        fn log(&mut self, line: &str) {
            self.ev.push(Ev::Log(line.into()));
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
        fn spawn_activation(&mut self) -> Result<(), u32> {
            self.ev.push(Ev::Spawn);
            self.spawn
        }
        fn spawn_warning(&mut self, code: u32) -> Result<(), u32> {
            self.ev.push(Ev::SpawnWarning(code));
            self.spawn
        }
    }

    const ABS: &str = r"C:\Games\BO3\blackops3patch.dll";
    const OK_LINE: &str = "blackops3patch.dll loaded successfully.\r\n";

    fn log(s: &str) -> Ev {
        Ev::Log(s.into())
    }

    #[test]
    fn happy_path_order() {
        let mut f = Fake::default();
        attach(&mut f);
        assert_eq!(
            f.ev,
            vec![Ev::Pin, Ev::Load(ABS.into()), log(OK_LINE), Ev::Spawn,]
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
                Ev::Pin,
                Ev::Load(ABS.into()),
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log(OK_LINE),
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
                Ev::Pin,
                Ev::Load(ABS.into()),
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log("blackops3patch.dll failed to load - Win32 error code 126.\r\n"),
                Ev::SpawnWarning(126),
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
                Ev::Pin,
                Ev::LoadAppDir("blackops3patch.dll".into()),
                log(OK_LINE),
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
            &f.ev[..3],
            &[Ev::Pin, log(PIN_WARNING), Ev::Load(ABS.into())]
        );
    }
}
