// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{MAX_PATH, real_proc_missing_line};
use core::ffi::CStr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub trait RealOs {
    fn system_directory(&mut self) -> ([u16; MAX_PATH], u32);
    fn load_library(&mut self, path: &[u16]) -> Option<usize>;
    fn get_proc(&mut self, module: usize, name: &CStr) -> Option<usize>;
    fn log(&mut self, line: &str);
}

#[derive(Debug, Default)]
pub struct RealState {
    pub module: Option<usize>,
    pub failure_logged: bool,
}

pub const REAL_MODULE_FAILED_LINE: &str = "forwarder: could not load the system dsound.dll.\r\n";

pub fn system_dsound_path(dir: &[u16], len: u32) -> Option<Vec<u16>> {
    const LEAF: &str = "\\dsound.dll";
    let len = usize::try_from(len).ok()?;
    if len == 0 || len >= MAX_PATH.checked_sub(LEAF.len().checked_add(1)?)? {
        return None;
    }
    let mut path = dir.get(..len)?.to_vec();
    path.extend(LEAF.encode_utf16());
    Some(path)
}

pub fn real_module(state: &mut RealState, os: &mut impl RealOs) -> Option<usize> {
    if state.module.is_none() {
        let (dir, len) = os.system_directory();
        if let Some(path) = system_dsound_path(&dir, len) {
            state.module = os.load_library(&path);
        }
        if state.module.is_none() && !state.failure_logged {
            state.failure_logged = true;
            os.log(REAL_MODULE_FAILED_LINE);
        }
    }
    state.module
}

#[derive(Debug, Default)]
pub struct Resolver {
    state: Mutex<RealState>,
    proc_failure_logged: AtomicBool,
}

impl Resolver {
    pub const fn new() -> Self {
        Resolver {
            state: Mutex::new(RealState {
                module: None,
                failure_logged: false,
            }),
            proc_failure_logged: AtomicBool::new(false),
        }
    }

    pub fn real_proc(&self, os: &mut impl RealOs, name: &CStr) -> Option<usize> {
        let module = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            real_module(&mut state, os)
        }?;
        let proc = os.get_proc(module, name);
        if proc.is_none() && !self.proc_failure_logged.swap(true, Ordering::Relaxed) {
            os.log(&real_proc_missing_line(&name.to_string_lossy()));
        }
        proc
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Eq, Clone)]
    enum Ev {
        Load(String),
        Proc(String),
        Log(String),
    }

    struct Fake {
        ev: Vec<Ev>,
        sys_dir: String,
        sys_len: Option<u32>,
        load_ok: bool,
        procs: Vec<&'static str>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                ev: Vec::new(),
                sys_dir: r"C:\Windows\system32".into(),
                sys_len: None,
                load_ok: true,
                procs: Vec::new(),
            }
        }
    }

    impl RealOs for Fake {
        fn system_directory(&mut self) -> ([u16; MAX_PATH], u32) {
            let mut buf = [0u16; MAX_PATH];
            let mut n = 0;
            for (slot, unit) in buf.iter_mut().zip(self.sys_dir.encode_utf16()) {
                *slot = unit;
                n += 1;
            }
            (buf, self.sys_len.unwrap_or(n))
        }
        fn load_library(&mut self, path: &[u16]) -> Option<usize> {
            self.ev.push(Ev::Load(String::from_utf16(path).unwrap()));
            self.load_ok.then_some(0x1000)
        }
        fn get_proc(&mut self, module: usize, name: &CStr) -> Option<usize> {
            assert_eq!(module, 0x1000);
            let n = name.to_str().unwrap();
            self.ev.push(Ev::Proc(n.into()));
            self.procs.contains(&n).then_some(0x2000)
        }
        fn log(&mut self, line: &str) {
            self.ev.push(Ev::Log(line.into()));
        }
    }

    const SYS: &str = r"C:\Windows\system32\dsound.dll";

    #[test]
    fn system_path_bound() {
        let dir: Vec<u16> = "a".repeat(260).encode_utf16().collect();
        let p = system_dsound_path(&dir, 247).unwrap();
        assert_eq!(p.len(), 247 + 11);
        assert!(String::from_utf16(&p).unwrap().ends_with("\\dsound.dll"));
        assert_eq!(system_dsound_path(&dir, 248), None);
        assert_eq!(system_dsound_path(&dir, 0), None);
        assert_eq!(system_dsound_path(&dir, 300), None);
        let d: Vec<u16> = r"C:\Windows\system32".encode_utf16().collect();
        assert_eq!(
            String::from_utf16(&system_dsound_path(&d, d.len() as u32).unwrap()).unwrap(),
            SYS
        );
    }

    #[test]
    fn resolves_and_forwards() {
        let r = Resolver::new();
        let mut f = Fake {
            procs: vec!["DirectSoundCreate"],
            ..Fake::default()
        };
        assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate"), Some(0x2000));
        assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate"), Some(0x2000));
        assert_eq!(
            f.ev,
            vec![
                Ev::Load(SYS.into()),
                Ev::Proc("DirectSoundCreate".into()),
                Ev::Proc("DirectSoundCreate".into()),
            ]
        );
    }

    #[test]
    fn failed_load_is_retried_but_logged_once() {
        let r = Resolver::new();
        let mut f = Fake {
            load_ok: false,
            ..Fake::default()
        };
        for _ in 0..3 {
            assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate"), None);
        }
        assert_eq!(
            f.ev,
            vec![
                Ev::Load(SYS.into()),
                Ev::Log(REAL_MODULE_FAILED_LINE.into()),
                Ev::Load(SYS.into()),
                Ev::Load(SYS.into()),
            ]
        );
    }

    #[test]
    fn overlong_system_dir_never_loads() {
        let r = Resolver::new();
        let mut f = Fake {
            sys_len: Some(248),
            ..Fake::default()
        };
        assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate"), None);
        assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate"), None);
        assert_eq!(f.ev, vec![Ev::Log(REAL_MODULE_FAILED_LINE.into())]);
    }

    #[test]
    fn missing_export_logged_once_across_names() {
        let r = Resolver::new();
        let mut f = Fake::default();
        assert_eq!(r.real_proc(&mut f, c"DirectSoundCreate8"), None);
        assert_eq!(r.real_proc(&mut f, c"GetDeviceID"), None);
        let logs: Vec<_> =
            f.ev.iter()
                .filter(|e| matches!(e, Ev::Log(_)))
                .cloned()
                .collect();
        assert_eq!(
            logs,
            vec![Ev::Log(
                "forwarder: export not found in system dsound.dll: DirectSoundCreate8\r\n".into()
            )]
        );
    }
}
