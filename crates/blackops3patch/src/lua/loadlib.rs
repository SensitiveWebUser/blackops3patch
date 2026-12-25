// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use core::fmt;

use crate::hooks::Hook;
use crate::lua::origin::{ModOrigin, capped, file_name, write_field};

pub type HksPackageLoadlibFn =
    unsafe extern "system" fn(*mut c_void, *const c_char, *const c_char) -> i32;

pub static HKS_PACKAGE_LOADLIB: Hook<HksPackageLoadlibFn> =
    Hook::new("hkHks_PackageLoadlib", game_data::addr::HKS_PACKAGE_LOADLIB).protective();

pub const LOAD_FAILED: i32 = 0;

pub const FILE_NAME_CAP: usize = 64;

pub const PATH_CAP: usize = 260;

pub const LINES_PER_PERIOD: u32 = 8;

pub const PERIOD_MS: u64 = crate::protections::LOG_PERIOD_MS;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadlibLine {
    mod_id: Vec<u8>,
    file: Vec<u8>,
    truncated: bool,
}

pub fn loadlib_record(origin: ModOrigin<'_>, path: &[u8]) -> LoadlibLine {
    let (file, truncated) = capped(file_name(path), FILE_NAME_CAP);
    LoadlibLine {
        mod_id: origin.id().to_vec(),
        file: file.to_vec(),
        truncated,
    }
}

impl fmt::Display for LoadlibLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("mods: loadlib ")?;
        write_field(f, &self.mod_id, false)?;
        f.write_str(" ")?;
        write_field(f, &self.file, self.truncated)
    }
}

pub struct PathLine<'a> {
    pub origin: ModOrigin<'a>,
    pub path: &'a [u8],
}

impl fmt::Display for PathLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (path, cut) = capped(self.path, PATH_CAP);
        write!(f, "mods: loadlib path origin={} path=", self.origin.word())?;
        write_field(f, path, cut)
    }
}

pub struct Suppressed(pub u32);

impl fmt::Display for Suppressed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => Ok(()),
            n => write!(f, " ({n} suppressed)"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admit {
    Log { suppressed: u32 },
    Drop,
}

#[derive(Debug)]
pub struct Limiter {
    window_start: Option<u64>,
    in_window: u32,
    suppressed: u32,
}

impl Limiter {
    pub const fn new() -> Self {
        Limiter {
            window_start: None,
            in_window: 0,
            suppressed: 0,
        }
    }

    pub fn admit(&mut self, now_ms: u64) -> Admit {
        let fresh = match self.window_start {
            Some(start) => now_ms < start || now_ms - start >= PERIOD_MS,
            None => true,
        };
        if fresh {
            self.window_start = Some(now_ms);
            self.in_window = 1;
            return Admit::Log {
                suppressed: core::mem::take(&mut self.suppressed),
            };
        }
        if self.in_window < LINES_PER_PERIOD {
            self.in_window += 1;
            Admit::Log { suppressed: 0 }
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
            Admit::Drop
        }
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

pub type HksRequireCLoaderFn =
    unsafe extern "system" fn(*mut c_void, *const c_char, *const c_char, *const c_char) -> i32;

pub static HKS_REQUIRE_C_LOADER: Hook<HksRequireCLoaderFn> = Hook::new(
    "hkHks_RequireCLoader",
    game_data::addr::HKS_REQUIRE_C_LOADER,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_hks_package_loadlib, hk_hks_require_c_loader};

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::CStr;
    use std::sync::Mutex;

    use crate::lua::consent::{Missing, RequirePlan, Verdict, live::Live, screen};
    use crate::lua::origin::{classify_origin, origin_names};
    use crate::lua::require_loaders::require_c_loader_plan;
    use crate::protections::LiveTelemetry;
    use std::ffi::CString;

    static LIMITER: Mutex<Limiter> = Mutex::new(Limiter::new());

    // STEAM-027: Mods and maps loading a DLL without asking.
    pub unsafe extern "system" fn hk_hks_package_loadlib(
        state: *mut c_void,
        path: *const c_char,
        symbol: *const c_char,
    ) -> i32 {
        let Some(original) = HKS_PACKAGE_LOADLIB.original() else {
            return LOAD_FAILED;
        };
        let mut held = Vec::new();
        let mut pinned: Option<CString> = None;
        if !path.is_null() {
            // SAFETY: the NUL-terminated Lua string `package.loadlib` passes on.
            let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
            if logging::enabled() {
                log_load(bytes);
            }
            match screen(bytes, Missing::Unanswered, &Live, &mut held) {
                Verdict::Refuse => return LOAD_FAILED,
                Verdict::Pass | Verdict::Load { at: None } => {}
                Verdict::Load { at: Some(at) } => match CString::new(at) {
                    Ok(c) => pinned = Some(c),
                    Err(_) => return LOAD_FAILED,
                },
            }
        }
        let path = pinned.as_ref().map_or(path, |c| c.as_ptr());
        // SAFETY: trampoline call; `path` is the game's, or a C string that outlives the call.
        let loaded = unsafe { original(state, path, symbol) };
        drop(held);
        drop(pinned);
        loaded
    }

    // STEAM-027: Mods and maps loading a DLL without asking.
    // STEAM-031: Over-long script module names and paths.
    /// Bound every candidate, screen them all with consent, then let the original load only the
    /// pinned files through a rewritten `cpath` and an empty `root`.
    pub unsafe extern "system" fn hk_hks_require_c_loader(
        state: *mut c_void,
        name: *const c_char,
        root: *const c_char,
        cpath: *const c_char,
    ) -> i32 {
        let Some(original) = HKS_REQUIRE_C_LOADER.original() else {
            return LOAD_FAILED;
        };
        let mut held = Vec::new();
        let mut rewritten: Option<CString> = None;
        if !root.is_null() && !cpath.is_null() {
            // SAFETY: NUL-terminated strings built by the loader's callers.
            let (r, c) = unsafe { (CStr::from_ptr(root), CStr::from_ptr(cpath)) };
            match require_c_loader_plan(
                c.to_bytes(),
                r.to_bytes(),
                &Live,
                &mut held,
                &LiveTelemetry,
            ) {
                RequirePlan::Original => {}
                RequirePlan::Refuse => return LOAD_FAILED,
                RequirePlan::Rewrite(bytes) => match CString::new(bytes) {
                    Ok(s) => rewritten = Some(s),
                    Err(_) => return LOAD_FAILED,
                },
            }
        }
        let (root, cpath) = match &rewritten {
            Some(c) => (c"".as_ptr(), c.as_ptr()),
            None => (root, cpath),
        };
        // SAFETY: trampoline call; any replaced strings are NUL-terminated and outlive the call.
        let loaded = unsafe { original(state, name, root, cpath) };
        drop(held);
        drop(rewritten);
        loaded
    }

    fn log_load(path: &[u8]) {
        let admit = match LIMITER.try_lock() {
            Ok(mut l) => l.admit(crate::net::live::now_ms()),
            Err(_) => return,
        };
        let Admit::Log { suppressed } = admit else {
            return;
        };
        let (mod_name, usermap) = origin_names();
        let origin = classify_origin(&mod_name, &usermap);
        let line = loadlib_record(origin, path);
        logging::info!("{line}{}", Suppressed(suppressed));
        logging::debug!("{}", PathLine { origin, path });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loadlib_record_renders_each_origin() {
        let path = b"C:\\Steam\\steamapps\\workshop\\content\\311210\\123\\T7Overcharged.dll";
        let cases: &[(ModOrigin<'_>, &str)] = &[
            (
                ModOrigin::Mod(b"zm_x"),
                "mods: loadlib zm_x T7Overcharged.dll",
            ),
            (
                ModOrigin::Usermap(b"1128166280"),
                "mods: loadlib 1128166280 T7Overcharged.dll",
            ),
            (ModOrigin::Unknown, "mods: loadlib - T7Overcharged.dll"),
        ];
        for (origin, want) in cases {
            assert_eq!(loadlib_record(*origin, path).to_string(), *want);
        }
    }

    #[test]
    fn loadlib_record_carries_no_bytes_beyond_the_file_name() {
        let path = b"C:\\Users\\SomeUser\\Steam\\workshop\\content\\311210\\123\\x.dll";
        let r = loadlib_record(ModOrigin::Mod(b"zm_x"), path);
        assert_eq!(r.file, b"x.dll");
        assert_eq!(r.mod_id, b"zm_x");
        assert!(!r.truncated);
        assert!(!r.to_string().contains("SomeUser"));
        let unc = loadlib_record(ModOrigin::Unknown, b"\\\\host\\share\\x.dll");
        assert_eq!(unc.file, b"x.dll");
        assert!(!unc.to_string().contains("host"));
    }

    #[test]
    fn an_over_long_file_name_is_cut_and_marked() {
        let mut path = b"C:\\d\\".to_vec();
        path.extend(core::iter::repeat_n(b'n', 300));
        path.extend_from_slice(b".dll");
        let r = loadlib_record(ModOrigin::Unknown, &path);
        assert_eq!(r.file.len(), FILE_NAME_CAP);
        assert!(r.truncated);
        let s = r.to_string();
        assert!(s.ends_with("..."));
        assert_eq!(
            s.len(),
            "mods: loadlib - ".len() + FILE_NAME_CAP + "...".len()
        );
        let exact = [b'e'; FILE_NAME_CAP];
        let r = loadlib_record(ModOrigin::Unknown, &exact);
        assert_eq!(r.file, &exact[..]);
        assert!(!r.truncated);
    }

    #[test]
    fn unprintable_bytes_are_escaped() {
        let r = loadlib_record(ModOrigin::Unknown, b"dir/a\r\nprotect: x\x7f\xff.dll");
        assert_eq!(
            r.to_string(),
            "mods: loadlib - a\\x0D\\x0Aprotect: x\\x7F\\xFF.dll"
        );
        assert!(!r.to_string().contains('\n'));
    }

    #[test]
    fn an_empty_file_name_shows_as_a_dash() {
        assert_eq!(
            loadlib_record(ModOrigin::Mod(b"m"), b"dir\\").to_string(),
            "mods: loadlib m -"
        );
    }

    #[test]
    fn path_line_names_the_origin_and_bounds_the_path() {
        let l = PathLine {
            origin: ModOrigin::Usermap(b"123"),
            path: b"C:\\w\\123\\x.dll",
        };
        assert_eq!(
            l.to_string(),
            "mods: loadlib path origin=usermap path=C:\\w\\123\\x.dll"
        );
        let long = [b'p'; 1000];
        let s = PathLine {
            origin: ModOrigin::Unknown,
            path: &long,
        }
        .to_string();
        assert_eq!(
            s.len(),
            "mods: loadlib path origin=unknown path=".len() + PATH_CAP + "...".len()
        );
        let s = PathLine {
            origin: ModOrigin::Unknown,
            path: b"a\nb",
        }
        .to_string();
        assert_eq!(s, "mods: loadlib path origin=unknown path=a\\x0Ab");
    }

    #[test]
    fn suppressed_renders_only_a_non_zero_count() {
        assert_eq!(Suppressed(0).to_string(), "");
        assert_eq!(Suppressed(3).to_string(), " (3 suppressed)");
    }

    #[test]
    fn limiter_admits_a_period_s_worth_then_drops() {
        let mut l = Limiter::new();
        for _ in 0..LINES_PER_PERIOD {
            assert_eq!(l.admit(1_000), Admit::Log { suppressed: 0 });
        }
        assert_eq!(l.admit(1_000), Admit::Drop);
        assert_eq!(l.admit(1_000 + PERIOD_MS - 1), Admit::Drop);
        assert_eq!(l.admit(1_000 + PERIOD_MS), Admit::Log { suppressed: 2 });
        assert_eq!(l.admit(1_000 + PERIOD_MS), Admit::Log { suppressed: 0 });
    }

    #[test]
    fn limiter_starts_a_new_window_when_the_clock_goes_backwards() {
        let mut l = Limiter::new();
        for _ in 0..=LINES_PER_PERIOD {
            let _ = l.admit(50_000);
        }
        assert_eq!(l.admit(10), Admit::Log { suppressed: 1 });
    }

    #[test]
    fn limiter_counts_saturate() {
        let mut l = Limiter {
            window_start: Some(0),
            in_window: LINES_PER_PERIOD,
            suppressed: u32::MAX,
        };
        assert_eq!(l.admit(1), Admit::Drop);
        assert_eq!(
            l.admit(PERIOD_MS),
            Admit::Log {
                suppressed: u32::MAX
            }
        );
    }

    #[test]
    fn helpers_never_panic_on_any_bytes() {
        let bytes: Vec<u8> = (0..=255u8).cycle().take(2_000).collect();
        for n in [0, 1, 2, 63, 64, 65, 259, 260, 261, 2_000] {
            let p = bytes.get(..n).unwrap_or(&bytes);
            let _ = file_name(p);
            let _ = loadlib_record(ModOrigin::Mod(p), p).to_string();
            let _ = PathLine {
                origin: ModOrigin::Unknown,
                path: p,
            }
            .to_string();
        }
    }
}
