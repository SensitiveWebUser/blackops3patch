// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{MAX_PATH, real_proc_missing_line};
use core::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub trait RealOs {
    fn system_directory(&mut self) -> ([u16; MAX_PATH], u32);
    fn load_library(&mut self, path: &[u16]) -> Option<usize>;
    fn get_proc(&mut self, module: usize, name: &CStr) -> Option<usize>;
    fn log(&mut self, line: &str);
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

#[derive(Debug, Default)]
pub struct Resolver {
    module: AtomicUsize,
    load_failure_logged: AtomicBool,
    proc_failure_logged: AtomicBool,
}

impl Resolver {
    pub const fn new() -> Self {
        Resolver {
            module: AtomicUsize::new(0),
            load_failure_logged: AtomicBool::new(false),
            proc_failure_logged: AtomicBool::new(false),
        }
    }

    /// The system DLL, loaded on first use. Never holds a lock across the load.
    fn real_module(&self, os: &mut impl RealOs) -> Option<usize> {
        let loaded = self.module.load(Ordering::Acquire);
        if loaded != 0 {
            return Some(loaded);
        }
        let (dir, len) = os.system_directory();
        let module = system_dsound_path(&dir, len).and_then(|path| os.load_library(&path));
        if let Some(module) = module {
            self.module.store(module, Ordering::Release);
        } else if !self.load_failure_logged.swap(true, Ordering::Relaxed) {
            os.log(REAL_MODULE_FAILED_LINE);
        }
        module
    }

    pub fn real_proc(&self, os: &mut impl RealOs, name: &CStr) -> Option<usize> {
        let module = self.real_module(os)?;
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
        during_load: Option<fn()>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                ev: Vec::new(),
                sys_dir: r"C:\Windows\system32".into(),
                sys_len: None,
                load_ok: true,
                procs: Vec::new(),
                during_load: None,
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
            if let Some(f) = self.during_load {
                f();
            }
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
    fn another_thread_gets_its_export_while_the_load_waits() {
        static R: Resolver = Resolver::new();
        fn other_thread() {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || tx.send(R.real_proc(&mut fake(None), c"GetDeviceID")));
            let got = rx.recv_timeout(std::time::Duration::from_secs(10));
            assert_eq!(got, Ok(Some(0x2000)));
        }
        fn fake(during_load: Option<fn()>) -> Fake {
            Fake {
                procs: vec!["GetDeviceID"],
                during_load,
                ..Fake::default()
            }
        }
        let mut f = fake(Some(other_thread));
        assert_eq!(R.real_proc(&mut f, c"GetDeviceID"), Some(0x2000));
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
