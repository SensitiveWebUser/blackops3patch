// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use std::path::Path;

use logging::Level;

use crate::lifecycle::checklist::InstallResults;
use crate::protections::Mode;

pub const PATCH_NAME: &str = "image-load-policy";

pub const DRIVE_UNKNOWN: u32 = 0;
pub const DRIVE_NO_ROOT_DIR: u32 = 1;
pub const DRIVE_REMOTE: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Local,
    Unc,
    RemoteDrive(u8),
    UntypedDrive(u8),
    Unrecognised,
    Unavailable,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Location::Local => f.write_str("local"),
            Location::Unc => f.write_str("a UNC path"),
            Location::RemoteDrive(d) => write!(f, "on network drive {}:", char::from(d)),
            Location::UntypedDrive(d) => write!(f, "on drive {}: of unknown type", char::from(d)),
            Location::Unrecognised => f.write_str("a path of an unrecognised form"),
            Location::Unavailable => f.write_str("unknown (its path could not be read)"),
        }
    }
}

fn is_sep(b: u8) -> bool {
    b == b'\\' || b == b'/'
}

// CFG-017: DLLs loaded from a network share or drive.
/// Anything not provably local reads as not local.
pub fn classify(path: &str, drive_type: &impl Fn(u8) -> u32) -> Location {
    let b = path.as_bytes();
    let rest = match b {
        [s0, s1, rest @ ..] if is_sep(*s0) && is_sep(*s1) => match rest {
            [q, s3, inner @ ..] if (*q == b'?' || *q == b'.') && is_sep(*s3) => match inner {
                [u, n, c, ..]
                    if u.eq_ignore_ascii_case(&b'U')
                        && n.eq_ignore_ascii_case(&b'N')
                        && c.eq_ignore_ascii_case(&b'C')
                        && inner.get(3).is_none_or(|s| is_sep(*s)) =>
                {
                    return Location::Unc;
                }
                _ => inner,
            },
            _ => return Location::Unc,
        },
        _ => b,
    };
    match rest {
        [d, b':', tail @ ..]
            if d.is_ascii_alphabetic() && tail.first().is_none_or(|s| is_sep(*s)) =>
        {
            let d = d.to_ascii_uppercase();
            match drive_type(d) {
                DRIVE_REMOTE => Location::RemoteDrive(d),
                DRIVE_UNKNOWN | DRIVE_NO_ROOT_DIR => Location::UntypedDrive(d),
                _ => Location::Local,
            }
        }
        _ => Location::Unrecognised,
    }
}

/// The directory with every link followed.
pub fn resolved(dir: Option<&Path>) -> Option<String> {
    let real = std::fs::canonicalize(dir?).ok()?;
    Some(real.to_string_lossy().into_owned())
}

pub trait Env {
    fn exe_dir(&self) -> Option<String>;
    fn dll_dir(&self) -> Option<String>;
    fn drive_type(&self, letter: u8) -> u32;
    fn set_no_remote_images(&self) -> Result<(), u32>;
    fn no_remote_images_set(&self) -> Option<bool>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Off,
    Skipped,
    WouldApply,
    Applied { verified: bool },
    NoEffect,
    Failed(u32),
}

impl Outcome {
    pub fn record(self, results: &InstallResults) {
        match self {
            Outcome::Off => {}
            Outcome::Skipped => results.record_image_policy_skipped(),
            Outcome::WouldApply | Outcome::Applied { .. } => results.record(PATCH_NAME, true),
            Outcome::NoEffect | Outcome::Failed(_) => results.record(PATCH_NAME, false),
        }
    }
}

pub fn run(mode: Mode, env: &impl Env, log: &mut impl FnMut(Level, fmt::Arguments<'_>)) -> Outcome {
    if mode == Mode::Off {
        return Outcome::Off;
    }
    let dt = |d| env.drive_type(d);
    let at = |p: Option<String>| p.map_or(Location::Unavailable, |p| classify(&p, &dt));
    let m = mode.as_str();
    let (exe, dll) = (at(env.exe_dir()), at(env.dll_dir()));
    if exe != Location::Local || dll != Location::Local {
        log(
            Level::Info,
            format_args!(
                "protect: CFG-017 {m} skipped: game directory {exe}, patch directory {dll}; \
                 images from remote devices stay allowed"
            ),
        );
        return Outcome::Skipped;
    }
    if mode == Mode::Observe {
        log(
            Level::Info,
            format_args!(
                "protect: CFG-017 observe: would refuse images from remote devices \
                 (NoRemoteImages); game and patch directories are local"
            ),
        );
        return Outcome::WouldApply;
    }
    match env.set_no_remote_images() {
        Err(e) if env.no_remote_images_set() == Some(true) => {
            log(
                Level::Info,
                format_args!(
                    "protect: CFG-017 enforce: images from remote devices are refused already \
                     (NoRemoteImages set; SetProcessMitigationPolicy failed, error {e})"
                ),
            );
            Outcome::Applied { verified: true }
        }
        Err(e) => {
            log(
                Level::Warn,
                format_args!(
                    "protect: CFG-017 enforce: SetProcessMitigationPolicy failed (error {e}); \
                     images from remote devices stay allowed"
                ),
            );
            Outcome::Failed(e)
        }
        Ok(()) => match env.no_remote_images_set() {
            Some(true) => {
                log(
                    Level::Info,
                    format_args!(
                        "protect: CFG-017 enforce: images from remote devices are refused \
                         (NoRemoteImages set)"
                    ),
                );
                Outcome::Applied { verified: true }
            }
            Some(false) => {
                log(
                    Level::Warn,
                    format_args!(
                        "protect: CFG-017 enforce: NoRemoteImages accepted but reads back \
                         unset; images from remote devices stay allowed"
                    ),
                );
                Outcome::NoEffect
            }
            None => {
                log(
                    Level::Info,
                    format_args!(
                        "protect: CFG-017 enforce: NoRemoteImages set (read-back unavailable)"
                    ),
                );
                Outcome::Applied { verified: false }
            }
        },
    }
}

#[cfg(any(windows, test))]
const NO_REMOTE_IMAGES: u32 = 1;

/// The image-load flags to ask for: those already on stay on. Audit and reserved bits are left out.
#[cfg(any(windows, test))]
fn flags_to_set(current: Option<u32>) -> u32 {
    const RESTRICTIONS: u32 = 0b111;
    current.unwrap_or(0) & RESTRICTIONS | NO_REMOTE_IMAGES
}

#[cfg(windows)]
pub mod live {
    use super::{Mode, NO_REMOTE_IMAGES};
    use core::sync::atomic::{AtomicU8, Ordering};
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    use windows_sys::Win32::System::SystemServices::{
        PROCESS_MITIGATION_IMAGE_LOAD_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY_0,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessMitigationPolicy, ProcessImageLoadPolicy,
        SetProcessMitigationPolicy,
    };

    const POLICY_SIZE: usize = core::mem::size_of::<PROCESS_MITIGATION_IMAGE_LOAD_POLICY>();

    pub(super) struct LiveEnv;

    fn flags() -> Option<u32> {
        let mut policy = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
        // SAFETY: a writable policy struct of the exact size, for our own pseudo-handle.
        let ok = unsafe {
            GetProcessMitigationPolicy(
                GetCurrentProcess(),
                ProcessImageLoadPolicy,
                (&raw mut policy).cast(),
                POLICY_SIZE,
            )
        };
        // SAFETY: every field of the union is a plain u32.
        (ok != 0).then_some(unsafe { policy.Anonymous.Flags })
    }

    impl super::Env for LiveEnv {
        fn exe_dir(&self) -> Option<String> {
            super::resolved(crate::paths::exe_dir())
        }
        fn dll_dir(&self) -> Option<String> {
            super::resolved(crate::paths::dll_dir())
        }
        fn drive_type(&self, letter: u8) -> u32 {
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // SAFETY: `root` is a NUL-terminated wide string that outlives the call.
            unsafe { GetDriveTypeW(root.as_ptr()) }
        }
        fn set_no_remote_images(&self) -> Result<(), u32> {
            let policy = PROCESS_MITIGATION_IMAGE_LOAD_POLICY {
                Anonymous: PROCESS_MITIGATION_IMAGE_LOAD_POLICY_0 {
                    Flags: super::flags_to_set(flags()),
                },
            };
            // SAFETY: the image-load policy struct, its exact size, for our own process.
            let ok = unsafe {
                SetProcessMitigationPolicy(
                    ProcessImageLoadPolicy,
                    (&raw const policy).cast(),
                    POLICY_SIZE,
                )
            };
            if ok != 0 {
                Ok(())
            } else {
                // SAFETY: no preconditions; read right after the failing call.
                Err(unsafe { GetLastError() })
            }
        }
        fn no_remote_images_set(&self) -> Option<bool> {
            flags().map(|f| f & NO_REMOTE_IMAGES != 0)
        }
    }

    static AT_START: AtomicU8 = AtomicU8::new(Mode::Off as u8);

    /// The mode the policy was applied with. A later change counts only from the next game start.
    pub fn mode_at_start() -> Mode {
        Mode::from_u8(AT_START.load(Ordering::Relaxed))
    }

    pub fn apply() {
        let mode = crate::protections::registry::CFG_017.mode();
        AT_START.store(mode as u8, Ordering::Relaxed);
        let outcome = super::run(mode, &LiveEnv, &mut |level, line| {
            logging::log!(level, "{line}");
        });
        outcome.record(&crate::lifecycle::checklist::INSTALL_RESULTS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::{Cell, RefCell};

    /// Whether the checklist reads the policy as applied, and as skipped.
    fn recorded(o: Outcome) -> (bool, bool) {
        let r = InstallResults::new();
        o.record(&r);
        (r.applied(PATCH_NAME), r.image_policy_skipped())
    }

    fn types(remote: &'static [u8], untyped: &'static [u8]) -> impl Fn(u8) -> u32 {
        move |d| {
            if remote.contains(&d) {
                DRIVE_REMOTE
            } else if untyped.contains(&d) {
                DRIVE_NO_ROOT_DIR
            } else {
                3
            }
        }
    }

    #[test]
    fn classify_table() {
        let typed = types(b"N", b"Q");
        let dt = |d| if d == b'U' { DRIVE_UNKNOWN } else { typed(d) };
        let cases: &[(&str, Location)] = &[
            (r"C:\Games\BO3", Location::Local),
            ("c:/games/bo3", Location::Local),
            (r"C:", Location::Local),
            (r"Z:\home\user\.steam", Location::Local),
            (r"N:\BO3", Location::RemoteDrive(b'N')),
            (r"n:\BO3", Location::RemoteDrive(b'N')),
            (r"Q:\BO3", Location::UntypedDrive(b'Q')),
            (r"U:\BO3", Location::UntypedDrive(b'U')),
            (r"\\server\share\BO3", Location::Unc),
            ("//server/share/BO3", Location::Unc),
            (r"\\?\UNC\server\share\BO3", Location::Unc),
            (r"\\?\unc\server\share", Location::Unc),
            (r"\\.\UNC\server\share", Location::Unc),
            (r"\\?\UNC", Location::Unc),
            (r"\\?\C:\Games\BO3", Location::Local),
            (r"\\?\N:\BO3", Location::RemoteDrive(b'N')),
            (r"\\.\C:\Games", Location::Local),
            (r"\\?\UNCX\foo", Location::Unrecognised),
            (r"\\?\Volume{0000}\BO3", Location::Unrecognised),
            (r"\\?\GLOBALROOT\Device\Mup\x", Location::Unrecognised),
            (r"BO3", Location::Unrecognised),
            (r"CD:\x", Location::Unrecognised),
            (r"C:x", Location::Unrecognised),
            ("", Location::Unrecognised),
        ];
        for (path, want) in cases {
            assert_eq!(classify(path, &dt), *want, "{path}");
        }
    }

    struct FakeEnv {
        exe: Option<&'static str>,
        dll: Option<&'static str>,
        remote: &'static [u8],
        untyped: &'static [u8],
        set: Result<(), u32>,
        read_back: Option<bool>,
        sets: Cell<u32>,
        queried: Cell<bool>,
    }

    impl FakeEnv {
        fn local() -> Self {
            Self {
                exe: Some(r"C:\Games\BO3"),
                dll: Some(r"C:\Games\BO3"),
                remote: b"N",
                untyped: b"Q",
                set: Ok(()),
                read_back: Some(true),
                sets: Cell::new(0),
                queried: Cell::new(false),
            }
        }
    }

    impl Env for FakeEnv {
        fn exe_dir(&self) -> Option<String> {
            self.queried.set(true);
            self.exe.map(String::from)
        }
        fn dll_dir(&self) -> Option<String> {
            self.queried.set(true);
            self.dll.map(String::from)
        }
        fn drive_type(&self, letter: u8) -> u32 {
            types(self.remote, self.untyped)(letter)
        }
        fn set_no_remote_images(&self) -> Result<(), u32> {
            self.sets.set(self.sets.get().saturating_add(1));
            self.set
        }
        fn no_remote_images_set(&self) -> Option<bool> {
            self.read_back
        }
    }

    fn go(mode: Mode, env: &FakeEnv) -> (Outcome, Vec<(Level, String)>) {
        let lines = RefCell::new(Vec::new());
        let o = run(mode, env, &mut |l, a| {
            lines.borrow_mut().push((l, a.to_string()))
        });
        (o, lines.into_inner())
    }

    #[test]
    fn off_does_nothing_and_reads_nothing() {
        let env = FakeEnv::local();
        assert_eq!(go(Mode::Off, &env), (Outcome::Off, vec![]));
        assert!(!env.queried.get());
        assert_eq!(env.sets.get(), 0);
        assert_eq!(recorded(Outcome::Off), (false, false));
    }

    #[test]
    fn observe_never_sets_the_policy() {
        let env = FakeEnv::local();
        let (o, lines) = go(Mode::Observe, &env);
        assert_eq!(o, Outcome::WouldApply);
        assert_eq!(recorded(o), (true, false));
        assert_eq!(
            lines,
            [(
                Level::Info,
                String::from(
                    "protect: CFG-017 observe: would refuse images from remote devices \
                     (NoRemoteImages); game and patch directories are local"
                )
            )]
        );
        assert_eq!(env.sets.get(), 0);
    }

    #[test]
    fn a_remote_install_is_skipped_in_every_active_mode() {
        for mode in [Mode::Observe, Mode::Enforce] {
            let env = FakeEnv {
                dll: Some(r"\\nas\games\BO3"),
                ..FakeEnv::local()
            };
            let (o, lines) = go(mode, &env);
            assert_eq!(o, Outcome::Skipped);
            assert_eq!(recorded(o), (false, true));
            assert_eq!(
                lines,
                [(
                    Level::Info,
                    format!(
                        "protect: CFG-017 {} skipped: game directory local, patch directory a \
                         UNC path; images from remote devices stay allowed",
                        mode.as_str()
                    )
                )]
            );
            assert_eq!(env.sets.get(), 0);

            let env = FakeEnv {
                exe: Some(r"N:\BO3"),
                dll: None,
                ..FakeEnv::local()
            };
            let (o, lines) = go(mode, &env);
            assert_eq!(o, Outcome::Skipped);
            assert!(lines[0].1.contains(
                "game directory on network drive N:, patch directory unknown (its path could not be read)"
            ));
            assert_eq!(env.sets.get(), 0);
        }
    }

    #[test]
    fn every_location_not_provably_local_is_skipped() {
        for mode in [Mode::Observe, Mode::Enforce] {
            for (dir, shown) in [
                (Some(r"\\nas\BO3"), "a UNC path"),
                (Some(r"N:\BO3"), "on network drive N:"),
                (Some(r"Q:\BO3"), "on drive Q: of unknown type"),
                (Some("BO3"), "a path of an unrecognised form"),
                (None, "unknown (its path could not be read)"),
            ] {
                let local = Some(r"C:\Games\BO3");
                for (exe, dll, dirs) in [
                    (
                        dir,
                        local,
                        format!("game directory {shown}, patch directory local;"),
                    ),
                    (
                        local,
                        dir,
                        format!("game directory local, patch directory {shown};"),
                    ),
                ] {
                    let env = FakeEnv {
                        exe,
                        dll,
                        ..FakeEnv::local()
                    };
                    let (o, lines) = go(mode, &env);
                    assert_eq!(o, Outcome::Skipped, "{dirs}");
                    assert!(lines[0].1.contains(&dirs), "{dirs}: {}", lines[0].1);
                    assert_eq!(env.sets.get(), 0, "{dirs}");
                }
            }
        }
    }

    #[test]
    fn enforce_sets_once_and_reports_each_result() {
        let env = FakeEnv::local();
        let (o, lines) = go(Mode::Enforce, &env);
        assert_eq!(o, Outcome::Applied { verified: true });
        assert_eq!(env.sets.get(), 1);
        assert_eq!(lines[0].0, Level::Info);
        assert!(lines[0].1.ends_with("(NoRemoteImages set)"));

        for read_back in [Some(false), None] {
            let env = FakeEnv {
                set: Err(87),
                read_back,
                ..FakeEnv::local()
            };
            let (o, lines) = go(Mode::Enforce, &env);
            assert_eq!(o, Outcome::Failed(87));
            assert_eq!(recorded(o), (false, false));
            assert_eq!(
                lines,
                [(
                    Level::Warn,
                    String::from(
                        "protect: CFG-017 enforce: SetProcessMitigationPolicy failed (error 87); \
                         images from remote devices stay allowed"
                    )
                )]
            );
        }

        let env = FakeEnv {
            read_back: Some(false),
            ..FakeEnv::local()
        };
        let (o, lines) = go(Mode::Enforce, &env);
        assert_eq!(o, Outcome::NoEffect);
        assert_eq!(recorded(o), (false, false));
        assert_eq!(lines[0].0, Level::Warn);

        let env = FakeEnv {
            read_back: None,
            ..FakeEnv::local()
        };
        let (o, _) = go(Mode::Enforce, &env);
        assert_eq!(o, Outcome::Applied { verified: false });
        assert_eq!(recorded(o), (true, false));
    }

    #[test]
    fn a_policy_that_is_already_on_counts_as_applied_when_setting_it_fails() {
        let env = FakeEnv {
            set: Err(5),
            ..FakeEnv::local()
        };
        let (o, lines) = go(Mode::Enforce, &env);
        assert_eq!(o, Outcome::Applied { verified: true });
        assert_eq!(
            lines,
            [(
                Level::Info,
                String::from(
                    "protect: CFG-017 enforce: images from remote devices are refused already \
                     (NoRemoteImages set; SetProcessMitigationPolicy failed, error 5)"
                )
            )]
        );
    }

    #[test]
    fn restrictions_already_on_are_kept() {
        for (current, want) in [(None, 1), (Some(0), 1), (Some(0b110), 0b111), (Some(!7), 1)] {
            assert_eq!(flags_to_set(current), want, "{current:?}");
        }
    }

    #[test]
    fn a_directory_that_cannot_be_resolved_is_unavailable() {
        assert_eq!(resolved(None), None);
        let dir = crate::test_dir::TempDir::new("unresolved");
        let missing = dir.join("missing");
        assert_eq!(resolved(Some(&missing)), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_directory_reads_as_its_target() {
        let root = crate::test_dir::TempDir::new("link");
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (got, want) = (resolved(Some(&link)), resolved(Some(&real)));
        assert!(want.as_deref().is_some_and(|p| p.ends_with("real")));
        assert_eq!(got, want);
    }

    #[cfg(windows)]
    #[test]
    fn the_checklist_shows_the_mode_the_policy_was_applied_with() {
        use crate::lifecycle::{Protect as _, live::Live};
        let switch = &crate::protections::registry::CFG_017;
        assert_eq!(switch.mode(), Mode::Observe);
        live::apply();
        switch.set(Mode::Enforce);
        let shown = Live.protection_mode(switch.id());
        switch.set(Mode::Observe);
        assert_eq!(shown, Some(Mode::Observe));
    }

    #[cfg(windows)]
    #[test]
    fn the_live_directories_are_resolved_and_still_local() {
        let env = live::LiveEnv;
        let dt = |d| env.drive_type(d);
        for dir in [env.exe_dir(), env.dll_dir()] {
            let dir = dir.unwrap();
            assert!(dir.starts_with(r"\\?\"), "{dir}");
            assert_eq!(classify(&dir, &dt), Location::Local, "{dir}");
        }
    }
}
