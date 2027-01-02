// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use core::fmt;
use std::ffi::CString;

use crate::hooks::Hook;
use crate::lua::consent::{RequirePlan, Verdict};
use crate::lua::origin::{CappedField, ModOrigin};
use crate::paths::file_name;

pub type HksPackageLoadlibFn =
    unsafe extern "system" fn(*mut c_void, *const c_char, *const c_char) -> i32;

pub static HKS_PACKAGE_LOADLIB: Hook<HksPackageLoadlibFn> =
    Hook::new("hkHks_PackageLoadlib", game_data::addr::HKS_PACKAGE_LOADLIB).protective();

pub const LOAD_FAILED: i32 = 0;

pub const FILE_NAME_CAP: usize = 64;

pub const LINES_PER_PERIOD: u32 = 8;

pub const PERIOD_MS: u64 = crate::protections::LOG_PERIOD_MS;

pub struct LoadlibLine<'a> {
    id: CappedField<'a>,
    file: CappedField<'a>,
}

pub fn loadlib_record<'a>(origin: ModOrigin<'a>, path: &'a [u8]) -> LoadlibLine<'a> {
    LoadlibLine {
        id: CappedField::new(origin.id(), FILE_NAME_CAP),
        file: CappedField::new(file_name(path), FILE_NAME_CAP),
    }
}

impl fmt::Display for LoadlibLine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mods: loadlib {} {}", self.id, self.file)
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

#[derive(Debug, PartialEq, Eq)]
pub enum Pin {
    Refuse,
    Unchanged,
    To(CString),
}

impl Pin {
    fn to(checked: Vec<u8>) -> Self {
        CString::new(checked).map_or(Pin::Refuse, Pin::To)
    }

    /// The path may point into `self`: keep it until the original loader returns.
    pub fn library_path(&self, path: *const c_char) -> Option<*const c_char> {
        match self {
            Pin::Refuse => None,
            Pin::Unchanged => Some(path),
            Pin::To(checked) => Some(checked.as_ptr()),
        }
    }

    /// The `root` and `cpath` that make `require` try only the checked files. They may point into
    /// `self`: keep it until the original loader returns.
    pub fn search_path(
        &self,
        root: *const c_char,
        cpath: *const c_char,
    ) -> Option<(*const c_char, *const c_char)> {
        match self {
            Pin::Refuse => None,
            Pin::Unchanged => Some((root, cpath)),
            Pin::To(checked) => Some((c"".as_ptr(), checked.as_ptr())),
        }
    }
}

impl From<Verdict> for Pin {
    fn from(verdict: Verdict) -> Self {
        match verdict {
            Verdict::Refuse => Pin::Refuse,
            Verdict::Pass | Verdict::Load { at: None } => Pin::Unchanged,
            Verdict::Load { at: Some(at) } => Pin::to(at),
        }
    }
}

impl From<RequirePlan> for Pin {
    fn from(plan: RequirePlan) -> Self {
        match plan {
            RequirePlan::Refuse => Pin::Refuse,
            RequirePlan::Original => Pin::Unchanged,
            RequirePlan::Rewrite(cpath) => Pin::to(cpath),
        }
    }
}

#[cfg(windows)]
pub use sys::{hk_hks_package_loadlib, hk_hks_require_c_loader};

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::CStr;
    use core::mem::ManuallyDrop;
    use std::sync::Mutex;

    use crate::lua::consent::{Missing, live::Live, screen};
    use crate::lua::origin::{classify_origin, origin_names};
    use crate::lua::require_loaders::require_c_loader_plan;
    use crate::protections::LiveTelemetry;

    static LIMITER: Mutex<Limiter> = Mutex::new(Limiter::new());

    // STEAM-027: Mods and maps loading a DLL without asking.
    /// Nothing here may need a drop while the original runs.
    pub unsafe extern "system" fn hk_hks_package_loadlib(
        state: *mut c_void,
        path: *const c_char,
        symbol: *const c_char,
    ) -> i32 {
        let Some(original) = HKS_PACKAGE_LOADLIB.original() else {
            return LOAD_FAILED;
        };
        let mut held = Vec::new();
        let mut pin = Pin::Unchanged;
        if !path.is_null() {
            // SAFETY: the NUL-terminated Lua string `package.loadlib` passes on.
            let bytes = unsafe { CStr::from_ptr(path) }.to_bytes();
            if logging::enabled() {
                log_load(bytes);
            }
            pin = screen(bytes, Missing::Unanswered, &Live, &mut held).into();
        }
        let kept = ManuallyDrop::new((pin, held));
        let loaded = match kept.0.library_path(path) {
            // SAFETY: trampoline call; `path` is the game's, or a C string that outlives the call.
            Some(path) => unsafe { original(state, path, symbol) },
            None => LOAD_FAILED,
        };
        drop(ManuallyDrop::into_inner(kept));
        loaded
    }

    // STEAM-027: Mods and maps loading a DLL without asking.
    // STEAM-031: Over-long script module names and paths.
    /// Lets the original load only the checked files. Nothing here may need a drop while it runs.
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
        let mut pin = Pin::Unchanged;
        if !root.is_null() && !cpath.is_null() {
            // SAFETY: NUL-terminated strings built by the loader's callers.
            let (r, c) = unsafe { (CStr::from_ptr(root), CStr::from_ptr(cpath)) };
            pin =
                require_c_loader_plan(c.to_bytes(), r.to_bytes(), &Live, &mut held, &LiveTelemetry)
                    .into();
        }
        let kept = ManuallyDrop::new((pin, held));
        let loaded = match kept.0.search_path(root, cpath) {
            // SAFETY: trampoline call; replaced strings are NUL-terminated and outlive the call.
            Some((root, cpath)) => unsafe { original(state, name, root, cpath) },
            None => LOAD_FAILED,
        };
        drop(ManuallyDrop::into_inner(kept));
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
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::protections::steam::require_path::REQUIRE_PATH_BUF;
        use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        fn at(n: usize) -> *mut c_void {
            core::ptr::without_provenance_mut(n)
        }

        #[test]
        fn the_loadlib_detour_forwards_the_call_and_its_result() {
            unsafe extern "system" fn echo(
                state: *mut c_void,
                path: *const c_char,
                symbol: *const c_char,
            ) -> i32 {
                // SAFETY: the test passes a static string.
                let path = unsafe { CStr::from_ptr(path) };
                i32::from(state == at(11) && path == c"mods\\x.dll" && symbol == at(13).cast()) * 7
            }
            // SAFETY: the path is a static string; nothing reads the other two.
            let call = || unsafe {
                hk_hks_package_loadlib(at(11), c"mods\\x.dll".as_ptr(), at(13).cast())
            };
            assert_eq!(call(), LOAD_FAILED, "no original to run");
            let _original = HKS_PACKAGE_LOADLIB.stand_in(echo);
            assert_eq!(call(), 7);
        }

        #[test]
        fn the_require_detour_forwards_what_fits_and_refuses_what_does_not() {
            static CALLS: AtomicUsize = AtomicUsize::new(0);
            unsafe extern "system" fn echo(
                state: *mut c_void,
                name: *const c_char,
                root: *const c_char,
                cpath: *const c_char,
            ) -> i32 {
                CALLS.fetch_add(1, Relaxed);
                // SAFETY: the test passes NUL-terminated strings.
                let (root, cpath) = unsafe { (CStr::from_ptr(root), CStr::from_ptr(cpath)) };
                let same = state == at(11)
                    && name == at(12).cast()
                    && root == c"m"
                    && cpath.to_bytes().starts_with(b"?");
                i32::from(same) * 7
            }
            let call = |len: usize| {
                let mut cpath = vec![b'a'; len];
                cpath[0] = b'?';
                let cpath = CString::new(cpath).unwrap();
                // SAFETY: both paths are NUL-terminated; nothing reads the other two.
                unsafe {
                    hk_hks_require_c_loader(at(11), at(12).cast(), c"m".as_ptr(), cpath.as_ptr())
                }
            };
            assert_eq!(call(8), LOAD_FAILED, "no original to run");
            let _original = HKS_REQUIRE_C_LOADER.stand_in(echo);
            assert_eq!(call(REQUIRE_PATH_BUF - 1), 7);
            assert_eq!(CALLS.load(Relaxed), 1);
            assert_eq!(call(REQUIRE_PATH_BUF), LOAD_FAILED);
            assert_eq!(CALLS.load(Relaxed), 1, "the original never ran");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::ffi::CStr;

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
        assert_eq!(
            loadlib_record(ModOrigin::Mod(b"zm_x"), path).to_string(),
            "mods: loadlib zm_x x.dll"
        );
        assert_eq!(
            loadlib_record(ModOrigin::Unknown, b"\\\\host\\share\\x.dll").to_string(),
            "mods: loadlib - x.dll"
        );
    }

    #[test]
    fn an_over_long_file_name_is_cut_and_marked() {
        let long = format!("C:\\d\\{}.dll", "n".repeat(300));
        assert_eq!(
            loadlib_record(ModOrigin::Unknown, long.as_bytes()).to_string(),
            format!("mods: loadlib - {}...", "n".repeat(FILE_NAME_CAP))
        );
        let exact = "e".repeat(FILE_NAME_CAP);
        assert_eq!(
            loadlib_record(ModOrigin::Unknown, exact.as_bytes()).to_string(),
            format!("mods: loadlib - {exact}")
        );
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
    fn a_checked_library_replaces_the_script_s_path() {
        let script = c"mods\\x.dll".as_ptr();
        let given = |v: Verdict| {
            let pin = Pin::from(v);
            // SAFETY: the script's static string, or the one `pin` still holds.
            pin.library_path(script)
                .map(|p| unsafe { CStr::from_ptr(p) }.to_owned())
        };
        let load = |at: Option<&[u8]>| Verdict::Load {
            at: at.map(<[u8]>::to_vec),
        };
        assert_eq!(given(Verdict::Refuse), None);
        assert_eq!(given(Verdict::Pass).as_deref(), Some(c"mods\\x.dll"));
        assert_eq!(given(load(None)).as_deref(), Some(c"mods\\x.dll"));
        assert_eq!(
            given(load(Some(b"C:\\x.dll"))).as_deref(),
            Some(c"C:\\x.dll")
        );
        assert_eq!(given(load(Some(b"C:\\x\0.dll"))), None);
    }

    #[test]
    fn checked_files_replace_the_root_and_search_path() {
        let given = |plan: RequirePlan| {
            let pin = Pin::from(plan);
            let (root, cpath) = pin.search_path(c"m".as_ptr(), c"?.dll".as_ptr())?;
            // SAFETY: static strings, or the one `pin` still holds.
            let (root, cpath) = unsafe { (CStr::from_ptr(root), CStr::from_ptr(cpath)) };
            Some((root.to_owned(), cpath.to_owned()))
        };
        let own = |root: &CStr, cpath: &CStr| Some((root.to_owned(), cpath.to_owned()));
        let rewrite = |cpath: &[u8]| RequirePlan::Rewrite(cpath.to_vec());
        assert_eq!(given(RequirePlan::Refuse), None);
        assert_eq!(given(RequirePlan::Original), own(c"m", c"?.dll"));
        assert_eq!(given(rewrite(b"C:\\x.dll")), own(c"", c"C:\\x.dll"));
        assert_eq!(given(rewrite(b"C:\\x\0.dll")), None);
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
        }
    }
}
