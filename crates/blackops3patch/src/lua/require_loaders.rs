// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_char;
use std::fs::File;

use crate::hooks::Hook;
use crate::lua::LuaCFn;
use crate::lua::consent::{ConsentEnv, RequirePlan, require_candidates, screen_require};
use crate::protections::sites::{self, RequirePathInput};
use crate::protections::{Decision, Telemetry};

pub type HksExpandPathTemplateFn =
    unsafe extern "system" fn(*const c_char, *mut c_char, *const c_char, u64) -> i64;

pub type ObjectToStringFn = unsafe extern "system" fn(*mut i64, i64, *mut usize) -> *const c_char;

pub const NOTHING_FOUND: i32 = 0;

pub const END_OF_TEMPLATE: i64 = -1;

pub static LOADER_LUA: Hook<LuaCFn> =
    Hook::new("hkHks_PackageLuaLoader", game_data::addr::HKS_LOADER_LUA).protective();

pub static LOADER_C: Hook<LuaCFn> =
    Hook::new("hkHks_PackageCLoader", game_data::addr::HKS_LOADER_C).protective();

pub static LOADER_C_ROOT: Hook<LuaCFn> = Hook::new(
    "hkHks_PackageCRootLoader",
    game_data::addr::HKS_LOADER_C_ROOT,
)
.protective();

pub static EXPAND_PATH_TEMPLATE: Hook<HksExpandPathTemplateFn> = Hook::new(
    "hkHks_ExpandPathTemplate",
    game_data::addr::HKS_EXPAND_PATH_TEMPLATE,
)
.protective();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameCopy {
    Whole,
    Root,
}

pub fn copied_len(name: &[u8], copy: NameCopy) -> usize {
    match copy {
        NameCopy::Whole => name.len(),
        NameCopy::Root => name.iter().position(|&b| b == b'.').unwrap_or(name.len()),
    }
}

pub fn longest_candidate(template: &[u8], name: &[u8]) -> usize {
    require_candidates(template, name)
        .map(|c| c.len())
        .max()
        .unwrap_or(0)
}

pub fn candidate_len_at(template: &[u8], name: &[u8], index: u64) -> Option<usize> {
    let index = usize::try_from(index).ok()?;
    crate::lua::consent::require_candidates_at(template, name, index)
        .next()
        .map(|c| c.len())
}

fn blocked(len: usize, t: &impl Telemetry) -> bool {
    sites::require_path(&RequirePathInput { len }, t) == Decision::Block
}

pub fn name_refused(name: &[u8], copy: NameCopy, t: &impl Telemetry) -> bool {
    blocked(copied_len(name, copy), t)
}

pub fn candidate_refused(template: &[u8], name: &[u8], index: u64, t: &impl Telemetry) -> bool {
    candidate_len_at(template, name, index).is_some_and(|len| blocked(len, t))
}

/// Bounds the paths before and after the consent screen, whatever the consent mode.
pub fn require_c_loader_plan(
    cpath: &[u8],
    root: &[u8],
    env: &impl ConsentEnv,
    held: &mut Vec<File>,
    t: &impl Telemetry,
) -> RequirePlan {
    if blocked(longest_candidate(cpath, root), t) {
        return RequirePlan::Refuse;
    }
    bound_rewrite(screen_require(cpath, root, env, held), t)
}

pub fn bound_rewrite(plan: RequirePlan, t: &impl Telemetry) -> RequirePlan {
    match plan {
        RequirePlan::Rewrite(cpath) if blocked(longest_candidate(&cpath, b""), t) => {
            RequirePlan::Refuse
        }
        plan => plan,
    }
}

#[cfg(windows)]
pub(crate) use sys::first_argument;
#[cfg(windows)]
pub use sys::{
    hk_hks_expand_path_template, hk_hks_package_c_loader, hk_hks_package_c_root_loader,
    hk_hks_package_lua_loader,
};

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::{CStr, c_void};

    use crate::hooks::game_fn;
    use crate::protections::LiveTelemetry;
    use crate::protections::once::REQUIRE;
    use game_data::addr;
    use game_data::layout::lua;

    /// # Safety
    /// `state` is the `lua_State` the game passed to the hooked function.
    pub(crate) unsafe fn first_argument<'a>(state: *mut c_void) -> Option<&'a CStr> {
        if state.is_null() {
            return None;
        }
        let s = state.cast::<u8>();
        // SAFETY: the caller passes the game's live `lua_State`, which holds both pointer fields.
        let (base, top) = unsafe {
            (
                s.add(lua::STATE_BASE).cast::<usize>().read_unaligned(),
                s.add(lua::STATE_TOP).cast::<usize>().read_unaligned(),
            )
        };
        if base >= top {
            return None;
        }
        // SAFETY: HKS_OBJECT_TO_STRING is `const char*(lua_State*, i64, size_t*)`.
        let f = unsafe { game_fn::<ObjectToStringFn>(addr::HKS_OBJECT_TO_STRING) }?;
        // SAFETY: a live `lua_State` and its first argument, which exists because `base < top`.
        let p = unsafe { f(state.cast::<i64>(), base as i64, core::ptr::null_mut()) };
        if p.is_null() {
            return None;
        }
        // SAFETY: a NUL-terminated Lua string held by argument 1 for the whole call.
        Some(unsafe { CStr::from_ptr(p) })
    }

    struct Loader {
        hook: &'static Hook<LuaCFn>,
        copy: NameCopy,
    }

    static LUA: Loader = Loader {
        hook: &LOADER_LUA,
        copy: NameCopy::Whole,
    };
    static C: Loader = Loader {
        hook: &LOADER_C,
        copy: NameCopy::Whole,
    };
    static C_ROOT: Loader = Loader {
        hook: &LOADER_C_ROOT,
        copy: NameCopy::Root,
    };

    /// # Safety
    /// `state` is the `lua_State` the game passed to the hooked function, and `name` its argument.
    unsafe fn load(loader: &Loader, name: Option<&CStr>, state: *mut c_void) -> i32 {
        let Some(original) = loader.hook.original() else {
            return NOTHING_FOUND;
        };
        if name.is_some_and(|n| name_refused(n.to_bytes(), loader.copy, &LiveTelemetry)) {
            return NOTHING_FOUND;
        }
        // SAFETY: trampoline call with the game's own argument.
        unsafe { original(state) }
    }

    // STEAM-031: Over-long script module names and paths.
    /// The first loader `require` asks.
    pub unsafe extern "system" fn hk_hks_package_lua_loader(state: *mut c_void) -> i32 {
        REQUIRE.next();
        // SAFETY: the game calls this hook with its own live `lua_State`.
        unsafe { load(&LUA, first_argument(state), state) }
    }

    // STEAM-031: Over-long script module names and paths.
    pub unsafe extern "system" fn hk_hks_package_c_loader(state: *mut c_void) -> i32 {
        // SAFETY: the game calls this hook with its own live `lua_State`.
        unsafe { load(&C, first_argument(state), state) }
    }

    // STEAM-031: Over-long script module names and paths.
    pub unsafe extern "system" fn hk_hks_package_c_root_loader(state: *mut c_void) -> i32 {
        // SAFETY: the game calls this hook with its own live `lua_State`.
        unsafe { load(&C_ROOT, first_argument(state), state) }
    }

    // STEAM-031: Over-long script module names and paths.
    pub unsafe extern "system" fn hk_hks_expand_path_template(
        template: *const c_char,
        out: *mut c_char,
        name: *const c_char,
        index: u64,
    ) -> i64 {
        let Some(original) = EXPAND_PATH_TEMPLATE.original() else {
            return END_OF_TEMPLATE;
        };
        if !template.is_null() && !name.is_null() {
            // SAFETY: both are NUL-terminated strings the game passes, checked non-null.
            let (t, n) = unsafe { (CStr::from_ptr(template), CStr::from_ptr(name)) };
            if candidate_refused(t.to_bytes(), n.to_bytes(), index, &LiveTelemetry) {
                return END_OF_TEMPLATE;
            }
        }
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(template, out, name, index) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::protections::recording::Recording;
        use core::ptr::null_mut;
        use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        use std::ffi::CString;

        static LOADS: AtomicUsize = AtomicUsize::new(0);

        unsafe extern "system" fn found<const N: i32>(_: *mut c_void) -> i32 {
            LOADS.fetch_add(1, Relaxed);
            N
        }

        #[test]
        fn each_loader_hook_bounds_the_part_its_loader_copies() {
            let long = |lead: &str| CString::new(format!("{lead}{}", "m".repeat(0x100))).unwrap();
            let (long_whole, long_tail) = (long(""), long("m."));
            let detours: [LuaCFn; 3] = [
                hk_hks_package_lua_loader,
                hk_hks_package_c_loader,
                hk_hks_package_c_root_loader,
            ];
            let originals: [LuaCFn; 3] = [found::<1>, found::<2>, found::<3>];
            let t = Recording::new();
            let acted = || {
                REQUIRE.of(&t).add_to_total();
                t.total()
            };
            let before = acted();
            for (i, loader) in [&LUA, &C, &C_ROOT].into_iter().enumerate() {
                let own = i as i32 + 1;
                let _original = loader.hook.stand_in(originals[i]);
                // SAFETY: the stand-ins never read the state, and a null one has no argument.
                let run = |name| unsafe { load(loader, name, null_mut()) };
                // SAFETY: a null state has no argument, and the stand-ins never read it.
                assert_eq!(unsafe { detours[i](null_mut()) }, own, "its own original");
                assert_eq!(acted(), before + 1, "only the first starts a new `require`");
                assert_eq!(run(Some(c"m.sub")), own);
                let before = LOADS.load(Relaxed);
                assert_eq!(run(Some(&long_whole)), NOTHING_FOUND);
                assert_eq!(LOADS.load(Relaxed), before, "a refused name was loaded");
                let tail = if own == 3 { own } else { NOTHING_FOUND };
                assert_eq!(run(Some(&long_tail)), tail);
            }
        }

        static EXPANDED: [AtomicUsize; 4] = [const { AtomicUsize::new(0) }; 4];

        unsafe extern "system" fn expand(
            template: *const c_char,
            out: *mut c_char,
            name: *const c_char,
            index: u64,
        ) -> i64 {
            let args = [
                template as usize,
                out as usize,
                name as usize,
                index as usize,
            ];
            for (seen, arg) in EXPANDED.iter().zip(args) {
                seen.store(arg, Relaxed);
            }
            7
        }

        #[test]
        fn the_expander_hook_ends_the_walk_at_a_path_that_does_not_fit() {
            let _original = EXPAND_PATH_TEMPLATE.stand_in(expand);
            let template = c"a;?.dll";
            let mut out = [0; 4];
            let mut run = |len: usize| {
                let name = CString::new("n".repeat(len - 4)).unwrap();
                let args = [
                    template.as_ptr() as usize,
                    out.as_mut_ptr() as usize,
                    name.as_ptr() as usize,
                    2,
                ];
                EXPANDED.iter().for_each(|seen| seen.store(0, Relaxed));
                // SAFETY: both strings outlive the call, and the stand-in reads and writes nothing.
                let end = unsafe {
                    hk_hks_expand_path_template(
                        template.as_ptr(),
                        out.as_mut_ptr(),
                        name.as_ptr(),
                        2,
                    )
                };
                let seen: Vec<_> = EXPANDED.iter().map(|seen| seen.load(Relaxed)).collect();
                (end, seen == args, seen == [0; 4])
            };
            assert_eq!(run(0xFF), (7, true, false));
            assert_eq!(run(0x100), (END_OF_TEMPLATE, false, true));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lua::consent::{Located, Prompted};
    use crate::protections::{CountOnly, Mode};
    use contracts::mods_answers::Answer;
    use core::cell::Cell;

    struct Env {
        mode: Mode,
        calls: Cell<u32>,
    }

    impl Env {
        fn new(mode: Mode) -> Self {
            Env {
                mode,
                calls: Cell::new(0),
            }
        }
        fn touch(&self) {
            self.calls.set(self.calls.get() + 1);
        }
    }

    impl ConsentEnv for Env {
        fn mode(&self) -> Mode {
            self.mode
        }
        fn locate(&self, _: &[u8]) -> Located {
            self.touch();
            Located::NotFound
        }
        fn lookup(&self, _: &[u8; 32]) -> Option<Answer> {
            self.touch();
            None
        }
        fn session_get(&self, _: &[u8]) -> Option<Answer> {
            self.touch();
            None
        }
        fn session_set(&self, _: &[u8], _: Answer, _: bool) {
            self.touch();
        }
        fn ask(&self, _: &[u8], _: Option<[u8; 32]>, _: &[u8]) -> Prompted {
            self.touch();
            Prompted::NoAnswer
        }
        fn gate(&self, _: Option<Answer>) -> Decision {
            self.touch();
            Decision::Continue
        }
        fn unidentified(&self) -> Decision {
            self.touch();
            Decision::Block
        }
        fn unnameable(&self) {
            self.touch();
        }
    }

    fn bytes(n: usize, b: u8) -> Vec<u8> {
        vec![b; n]
    }

    fn plan(cpath: &[u8], root: &[u8], mode: Mode) -> RequirePlan {
        require_c_loader_plan(cpath, root, &Env::new(mode), &mut Vec::new(), &CountOnly)
    }

    #[test]
    fn name_copy_boundary_table() {
        let t = &CountOnly;
        for (len, refused) in [(0xFE, false), (0xFF, false), (0x100, true)] {
            let whole = bytes(len, b'm');
            assert_eq!(
                name_refused(&whole, NameCopy::Whole, t),
                refused,
                "{len:#x}"
            );
            assert_eq!(name_refused(&whole, NameCopy::Root, t), refused, "{len:#x}");
            let mut dotted = whole.clone();
            dotted.extend_from_slice(b".sub");
            assert_eq!(
                name_refused(&dotted, NameCopy::Root, t),
                refused,
                "{len:#x}"
            );
            assert!(name_refused(&dotted, NameCopy::Whole, t));
        }
        let mut long = b"short.".to_vec();
        long.extend(bytes(0x200, b'x'));
        assert!(!name_refused(&long, NameCopy::Root, t));
        assert!(name_refused(&long, NameCopy::Whole, t));
    }

    #[test]
    fn one_require_adds_one_to_the_total() {
        use crate::protections::once::REQUIRE;
        use crate::protections::recording::{Recording, serial};
        let _serial = serial();
        let t = Recording::new();
        for (calls, len) in [(1, 0x100), (2, 0xFC), (3, 0x100)] {
            REQUIRE.next();
            let name = bytes(len, b'm');
            for copy in [NameCopy::Whole, NameCopy::Whole, NameCopy::Root] {
                assert_eq!(name_refused(&name, copy, &t), len > 0xFF);
                assert!(candidate_refused(b"?.dll", &name, 0, &t));
            }
            assert_eq!(t.total(), calls, "{len:#x}");
        }
    }

    #[test]
    fn copied_len_table() {
        let cases: &[(&[u8], usize, usize)] = &[
            (b"", 0, 0),
            (b"mod", 3, 3),
            (b"a.b.c", 5, 1),
            (b".lead", 5, 0),
            (b"trail.", 6, 5),
        ];
        for &(name, whole, root) in cases {
            assert_eq!(copied_len(name, NameCopy::Whole), whole);
            assert_eq!(copied_len(name, NameCopy::Root), root);
        }
    }

    #[test]
    fn candidate_boundary_table() {
        let t = &CountOnly;
        for (len, refused) in [(0xFE, false), (0xFF, false), (0x100, true)] {
            let name = bytes(len - 4, b'n');
            assert_eq!(candidate_len_at(b"?.dll", &name, 0), Some(len));
            assert_eq!(
                candidate_refused(b"?.dll", &name, 0, t),
                refused,
                "{len:#x}"
            );
            assert_eq!(longest_candidate(b"?.dll", &name), len);
            let want = if refused {
                RequirePlan::Refuse
            } else {
                RequirePlan::Original
            };
            assert_eq!(plan(b"?.dll", &name, Mode::Off), want, "{len:#x}");
        }
    }

    #[test]
    fn candidate_len_at_follows_the_walk() {
        let template = b"a/?.dll; b/?.so ;c";
        let name = b"mod";
        let table: [(u64, Option<usize>); 5] = [
            (0, Some(9)),
            (7, Some(9)),
            (16, Some(4)),
            (18, None),
            (u64::MAX, None),
        ];
        for (index, want) in table {
            assert_eq!(candidate_len_at(template, name, index), want, "{index}");
        }
        let all: Vec<usize> = require_candidates(template, name)
            .map(|c| c.len())
            .collect();
        assert_eq!(all, [9, 9, 4]);
        assert!(!candidate_refused(template, name, u64::MAX, &CountOnly));
    }

    #[test]
    fn a_later_overlong_template_refuses_the_whole_call() {
        let mut cpath = b"?.dll;".to_vec();
        cpath.extend(bytes(0x100, b'd'));
        cpath.extend_from_slice(b"/?.dll");
        for mode in [Mode::Off, Mode::Observe, Mode::Enforce] {
            let env = Env::new(mode);
            assert_eq!(
                require_c_loader_plan(&cpath, b"m", &env, &mut Vec::new(), &CountOnly),
                RequirePlan::Refuse,
                "{mode:?}"
            );
            assert_eq!(env.calls.get(), 0, "{mode:?}");
        }
    }

    #[test]
    fn steam_027_off_still_bounds_and_otherwise_calls_the_original() {
        let long_root = bytes(0x100, b'r');
        assert_eq!(plan(b"?", &long_root, Mode::Off), RequirePlan::Refuse);
        let env = Env::new(Mode::Off);
        for (cpath, root) in [
            (&b"?.dll;sub/?.dll"[..], &b"m"[..]),
            (b"", b"m"),
            (b";;", b""),
            (b"noq;?", b"m"),
        ] {
            assert_eq!(
                require_c_loader_plan(cpath, root, &env, &mut Vec::new(), &CountOnly),
                RequirePlan::Original
            );
        }
        assert_eq!(env.calls.get(), 0);
    }

    #[test]
    fn an_empty_root_is_bounded_by_the_templates_alone() {
        let mut cpath = bytes(0xFF, b'f');
        assert_eq!(plan(&cpath, b"", Mode::Off), RequirePlan::Original);
        cpath.push(b'f');
        assert_eq!(plan(&cpath, b"", Mode::Off), RequirePlan::Refuse);
    }

    #[test]
    fn a_rewritten_cpath_is_bounded() {
        let t = &CountOnly;
        let fits = bytes(0xFF, b'f');
        let mut over = fits.clone();
        over.push(b'f');
        let mut two = fits.clone();
        two.push(b';');
        two.extend_from_slice(&over);
        assert_eq!(
            bound_rewrite(RequirePlan::Rewrite(fits.clone()), t),
            RequirePlan::Rewrite(fits)
        );
        assert_eq!(
            bound_rewrite(RequirePlan::Rewrite(over), t),
            RequirePlan::Refuse
        );
        assert_eq!(
            bound_rewrite(RequirePlan::Rewrite(two), t),
            RequirePlan::Refuse
        );
        assert_eq!(
            bound_rewrite(RequirePlan::Original, t),
            RequirePlan::Original
        );
        assert_eq!(bound_rewrite(RequirePlan::Refuse, t), RequirePlan::Refuse);
    }

    #[test]
    fn helpers_never_panic_on_any_bytes() {
        let raw: Vec<u8> = b"?;; \t\r\n.ab\\/\xff"
            .iter()
            .copied()
            .cycle()
            .take(700)
            .collect();
        for n in [0, 1, 2, 0xFF, 0x100, 0x101, 700] {
            let s = raw.get(..n).unwrap_or(&raw);
            let _ = copied_len(s, NameCopy::Root);
            let _ = longest_candidate(s, s);
            for i in [0, 1, n as u64, u64::MAX] {
                let _ = candidate_len_at(s, s, i);
            }
        }
    }

    #[test]
    fn failure_values_are_the_routines_own() {
        assert_eq!(NOTHING_FOUND, 0);
        assert_eq!(END_OF_TEMPLATE, -1);
        assert_eq!(crate::lua::loadlib::LOAD_FAILED, 0);
    }
}
