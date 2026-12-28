// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::exports::ACTIVATE;
use contracts::files::PATCH_DLL;

pub const POLL_INTERVAL_MS: u32 = 250;
pub const MAX_WAIT_MS: u32 = 120_000;
pub const ACTIVATION_DELAY_MS: u32 = 3_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitOutcome {
    Found,
    GaveUp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WaitStep {
    Probe,
    Sleep(u32),
}

pub fn wait_steps(mut step: impl FnMut(WaitStep) -> bool) -> WaitOutcome {
    let mut waited: u32 = 0;
    loop {
        if step(WaitStep::Probe) {
            return WaitOutcome::Found;
        }
        if waited >= MAX_WAIT_MS {
            return WaitOutcome::GaveUp;
        }
        step(WaitStep::Sleep(POLL_INTERVAL_MS));
        waited = waited.saturating_add(POLL_INTERVAL_MS);
    }
}

pub trait ActivationOs {
    type Proc: Copy;
    fn patch_loaded(&mut self) -> bool;
    fn has_visible_window(&mut self) -> bool;
    fn sleep(&mut self, ms: u32);
    fn log(&mut self, line: &str);
    fn resolve(&mut self, name: &str) -> Option<Self::Proc>;
    fn call_activate(&mut self, proc: Self::Proc);
    fn show_not_protected(&mut self, code: Option<u32>);
}

pub const NOT_PROTECTED_CAPTION: &str = "BlackOps3Patch";
pub const NOT_PROTECTED_TEXT: &str = "BlackOps3Patch is NOT protecting this game.\n\nIts main file, blackops3patch.dll, is missing or could not be loaded. Antivirus software may have removed or blocked it.\n\nClose the game, open the BlackOps3Patch installer and choose Repair. If this comes back, allow blackops3patch.dll in your antivirus and choose Repair again. Until then, do not play online.\n\nTo play without BlackOps3Patch, uninstall it with the installer.";

/// What the box says. The code tells a blocked file from a missing one.
pub fn not_protected_text(code: Option<u32>) -> String {
    match code {
        Some(code) => format!("{NOT_PROTECTED_TEXT}\n\nWindows error code: {code}"),
        None => NOT_PROTECTED_TEXT.to_owned(),
    }
}

fn module_missing_line() -> String {
    format!("activation: {PATCH_DLL} module handle not found; aborting activation.\r\n")
}
const WINDOW_FOUND_LINE: &str = "activation: main window detected, arming patch.\r\n";
const GAVE_UP_LINE: &str = "activation: gave up waiting for main window, arming patch anyway.\r\n";
fn export_missing_line(name: &str) -> String {
    format!("activation: {name} not found in {PATCH_DLL}.\r\n")
}

fn wait_for_window(os: &mut impl ActivationOs) -> WaitOutcome {
    wait_steps(|step| match step {
        WaitStep::Probe => os.has_visible_window(),
        WaitStep::Sleep(ms) => {
            os.sleep(ms);
            false
        }
    })
}

pub fn warn_not_protected(os: &mut impl ActivationOs, code: Option<u32>) {
    wait_for_window(os);
    os.sleep(ACTIVATION_DELAY_MS);
    os.show_not_protected(code);
}

pub fn activate(os: &mut impl ActivationOs) {
    if !os.patch_loaded() {
        os.log(&module_missing_line());
        warn_not_protected(os, None);
        return;
    }
    let outcome = wait_for_window(os);
    os.log(match outcome {
        WaitOutcome::Found => WINDOW_FOUND_LINE,
        WaitOutcome::GaveUp => GAVE_UP_LINE,
    });
    os.sleep(ACTIVATION_DELAY_MS);

    match os.resolve(ACTIVATE) {
        Some(p) => os.call_activate(p),
        None => {
            os.log(&export_missing_line(ACTIVATE));
            os.show_not_protected(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROBES: u32 = MAX_WAIT_MS / POLL_INTERVAL_MS + 1;

    #[derive(Debug, PartialEq, Eq, Clone)]
    enum Ev {
        Probe,
        Sleep(u32),
        Log(String),
        Resolve(String),
        Activate,
        NotProtected(Option<u32>),
    }

    struct Fake {
        ev: Vec<Ev>,
        loaded: bool,
        window_on_probe: Option<u32>,
        probes: u32,
        has_activate: bool,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                ev: Vec::new(),
                loaded: true,
                window_on_probe: Some(1),
                probes: 0,
                has_activate: true,
            }
        }
    }

    impl ActivationOs for Fake {
        type Proc = u8;
        fn patch_loaded(&mut self) -> bool {
            self.loaded
        }
        fn has_visible_window(&mut self) -> bool {
            self.probes += 1;
            self.ev.push(Ev::Probe);
            self.window_on_probe == Some(self.probes)
        }
        fn sleep(&mut self, ms: u32) {
            self.ev.push(Ev::Sleep(ms));
        }
        fn log(&mut self, line: &str) {
            self.ev.push(Ev::Log(line.into()));
        }
        fn resolve(&mut self, name: &str) -> Option<u8> {
            self.ev.push(Ev::Resolve(name.into()));
            match name {
                "blackops3patch_activate" if self.has_activate => Some(1),
                _ => None,
            }
        }
        fn call_activate(&mut self, proc: u8) {
            assert_eq!(proc, 1);
            self.ev.push(Ev::Activate);
        }
        fn show_not_protected(&mut self, code: Option<u32>) {
            self.ev.push(Ev::NotProtected(code));
        }
    }

    const FOUND: &str = "activation: main window detected, arming patch.\r\n";
    const GAVE_UP: &str = "activation: gave up waiting for main window, arming patch anyway.\r\n";

    fn log(s: &str) -> Ev {
        Ev::Log(s.into())
    }
    fn tail() -> Vec<Ev> {
        vec![
            Ev::Sleep(ACTIVATION_DELAY_MS),
            Ev::Resolve("blackops3patch_activate".into()),
            Ev::Activate,
        ]
    }

    #[test]
    fn window_on_first_probe_then_delay_then_activate() {
        let mut f = Fake::default();
        activate(&mut f);
        let mut want = vec![Ev::Probe, log(FOUND)];
        want.extend(tail());
        assert_eq!(f.ev, want);
    }

    #[test]
    fn window_never_appears() {
        let mut f = Fake {
            window_on_probe: None,
            ..Fake::default()
        };
        activate(&mut f);
        let mut want = Vec::new();
        for _ in 1..PROBES {
            want.push(Ev::Probe);
            want.push(Ev::Sleep(POLL_INTERVAL_MS));
        }
        want.push(Ev::Probe);
        want.push(log(GAVE_UP));
        want.extend(tail());
        assert_eq!(f.ev, want);
    }

    #[test]
    fn window_on_final_probe_is_found() {
        let mut f = Fake {
            window_on_probe: Some(PROBES),
            ..Fake::default()
        };
        activate(&mut f);
        assert!(f.ev.contains(&log(FOUND)));
        assert!(!f.ev.contains(&log(GAVE_UP)));
    }

    #[test]
    fn window_on_fifth_probe() {
        let mut f = Fake {
            window_on_probe: Some(5),
            ..Fake::default()
        };
        activate(&mut f);
        let sleeps: Vec<_> =
            f.ev.iter()
                .filter_map(|e| match e {
                    Ev::Sleep(ms) => Some(*ms),
                    _ => None,
                })
                .collect();
        let p = POLL_INTERVAL_MS;
        assert_eq!(sleeps, vec![p, p, p, p, ACTIVATION_DELAY_MS]);
    }

    #[test]
    fn missing_export_is_logged_and_nothing_is_called() {
        let mut f = Fake {
            has_activate: false,
            ..Fake::default()
        };
        activate(&mut f);
        assert_eq!(
            &f.ev[2..],
            &[
                Ev::Sleep(ACTIVATION_DELAY_MS),
                Ev::Resolve("blackops3patch_activate".into()),
                log("activation: blackops3patch_activate not found in blackops3patch.dll.\r\n"),
                Ev::NotProtected(None),
            ]
        );
    }

    #[test]
    fn module_gone_aborts() {
        let mut f = Fake {
            loaded: false,
            ..Fake::default()
        };
        activate(&mut f);
        assert_eq!(
            f.ev,
            vec![
                log(
                    "activation: blackops3patch.dll module handle not found; aborting activation.\r\n"
                ),
                Ev::Probe,
                Ev::Sleep(ACTIVATION_DELAY_MS),
                Ev::NotProtected(None),
            ]
        );
    }

    #[test]
    fn warning_waits_for_the_window_and_shows_once() {
        let mut f = Fake {
            window_on_probe: Some(3),
            ..Fake::default()
        };
        warn_not_protected(&mut f, Some(126));
        let p = Ev::Sleep(POLL_INTERVAL_MS);
        let want = [
            Ev::Probe,
            p.clone(),
            Ev::Probe,
            p,
            Ev::Probe,
            Ev::Sleep(ACTIVATION_DELAY_MS),
            Ev::NotProtected(Some(126)),
        ];
        assert_eq!(f.ev, want);
        let mut f = Fake {
            window_on_probe: None,
            ..Fake::default()
        };
        warn_not_protected(&mut f, Some(126));
        assert_eq!(
            f.ev.iter()
                .filter(|e| **e == Ev::NotProtected(Some(126)))
                .count(),
            1
        );
    }

    #[test]
    fn the_warning_names_the_file_and_what_to_do() {
        for part in [PATCH_DLL, "Antivirus", "Repair", "do not play online"] {
            assert!(not_protected_text(None).contains(part), "{part}");
        }
        assert!(not_protected_text(Some(126)).ends_with("Windows error code: 126"));
        assert!(!not_protected_text(None).contains("error code"));
    }
}
