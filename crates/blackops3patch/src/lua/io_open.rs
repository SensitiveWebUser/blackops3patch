// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};
use std::borrow::Cow;

use contracts::files::{DATA_DIR, PROXY_DLL};
use game_data::layout::lua;
use game_data::{Memory, MemoryExt, Unreadable};

use crate::hooks::Hook;
use crate::lua::own_files::HksLuaFn;
use crate::protections::steam::io_open::{Access, IoOpenInput, Place};

pub type HksIoFileOpenFn = unsafe extern "system" fn(
    *const c_char,
    *const c_char,
    *mut c_void,
    *mut c_void,
) -> *mut c_void;

pub static HKS_IO_FILE_OPEN_HOOK: Hook<HksIoFileOpenFn> =
    Hook::new("hkHks_IoFileOpen", game_data::addr::HKS_IO_FILE_OPEN).protective();

pub static HKS_IO_LINES_HOOK: Hook<HksLuaFn> =
    Hook::new("hkHks_IoLines", game_data::addr::HKS_IO_LINES).protective();

pub const PATH_CAP: usize = 1024;
pub const MODE_CAP: usize = 32;

const PAGE: usize = 0x1000;
const CHUNK: usize = 256;

/// The bytes before the NUL; `None` if null, unreadable, or without a NUL in the first `cap`.
/// No read crosses a page, so a string ending just before an unmapped one is still read.
pub fn read_c_string(mem: &impl Memory, addr: usize, cap: usize) -> Option<Vec<u8>> {
    if addr == 0 {
        return None;
    }
    let mut out = Vec::new();
    while out.len() < cap {
        let at = addr.checked_add(out.len())?;
        let to_page_end = PAGE - at % PAGE;
        let n = to_page_end.min(CHUNK).min(cap - out.len());
        let buf: [u8; CHUNK] = if n == CHUNK {
            mem.read_array(at).ok()?
        } else {
            let mut b = [0u8; CHUNK];
            mem.read(at, b.get_mut(..n)?).ok()?;
            b
        };
        let got = buf.get(..n)?;
        if let Some(end) = got.iter().position(|&b| b == 0) {
            out.extend_from_slice(got.get(..end)?);
            return Some(out);
        }
        out.extend_from_slice(got);
    }
    None
}

pub fn access_of(mode: &[u8]) -> Option<Access> {
    let (first, rest) = mode.trim_ascii_start().split_first()?;
    match first {
        b'r' if rest.iter().any(|b| matches!(b, b'+' | b'D')) => Some(Access::Update),
        b'r' => Some(Access::Read),
        b'w' => Some(Access::Write),
        b'a' => Some(Access::Append),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Dirs<'a> {
    pub game: &'a str,
    pub patch: &'a str,
    pub cwd: &'a str,
}

pub type Parts = Vec<String>;

fn push_parts(out: &mut Parts, rest: &str) {
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                if out.len() > 1 {
                    out.pop();
                }
            }
            _ => {
                let name = part.trim_end_matches(['.', ' ']);
                if !name.is_empty() {
                    out.push(name.to_lowercase());
                }
            }
        }
    }
}

fn drive_of(p: &str) -> Option<(&str, &str)> {
    let (drive, rest) = p.split_at_checked(2)?;
    let b = drive.as_bytes();
    (b.first().is_some_and(u8::is_ascii_alphabetic) && b.get(1) == Some(&b':'))
        .then_some((drive, rest))
}

fn share_parts(p: &str) -> Parts {
    let mut it = p.splitn(3, '\\');
    let mut next = || it.next().unwrap_or_default();
    let (server, share, rest) = (next(), next(), next());
    let mut out = vec![format!("\\\\{server}\\{share}").to_lowercase()];
    push_parts(&mut out, rest);
    out
}

pub fn verbatim(path: &str) -> Cow<'_, str> {
    path.strip_prefix(r"\??\")
        .map_or(Cow::Borrowed(path), |p| Cow::Owned([r"\\?\", p].concat()))
}

pub fn absolute(path: &str, cwd: Option<&Parts>) -> Option<Parts> {
    let p = verbatim(path).replace('/', "\\");
    let device = p.strip_prefix(r"\\?\").or_else(|| p.strip_prefix(r"\\.\"));
    let (p, is_device) = device.map_or((p.as_str(), false), |d| (d, true));
    if let Some((drive, rest)) = drive_of(p) {
        if !rest.starts_with('\\') {
            return None;
        }
        let mut out = vec![drive.to_lowercase()];
        push_parts(&mut out, rest);
        return Some(out);
    }
    if is_device {
        return Some(match p.split_at_checked(4) {
            Some((unc, rest)) if unc.eq_ignore_ascii_case(r"UNC\") => share_parts(rest),
            _ => vec![r"\\.".to_owned(), p.to_lowercase()],
        });
    }
    if let Some(share) = p.strip_prefix(r"\\") {
        return Some(share_parts(share));
    }
    let mut out = cwd?.clone();
    if p.starts_with('\\') {
        out.truncate(1);
    }
    push_parts(&mut out, p);
    Some(out)
}

pub fn is_patch_name(name: &str) -> bool {
    name.starts_with(DATA_DIR) || name.starts_with(PROXY_DLL)
}

pub fn parts_below(at: &Parts, dir: &Parts) -> Option<Parts> {
    Some(at.strip_prefix(dir.as_slice())?.to_vec())
}

pub fn place_of(path: &str, dirs: &Dirs<'_>) -> Option<Place> {
    if path.is_empty() {
        return None;
    }
    let cwd = absolute(dirs.cwd, None);
    let at = absolute(path, cwd.as_ref())?;
    let patch = absolute(dirs.patch, None)?;
    if let Some([name, ..]) = at.strip_prefix(patch.as_slice())
        && is_patch_name(name)
    {
        return Some(Place::Patch);
    }
    let game = absolute(dirs.game, None)?;
    Some(if at.starts_with(&game) {
        Place::Game
    } else {
        Place::Elsewhere
    })
}

pub fn describe(
    mem: &impl Memory,
    path: usize,
    mode: usize,
    decode: impl FnOnce(&[u8]) -> Option<String>,
    dirs: Option<Dirs<'_>>,
) -> IoOpenInput {
    let access = read_c_string(mem, mode, MODE_CAP).and_then(|m| access_of(&m));
    describe_as(mem, path, access, decode, dirs)
}

fn describe_as(
    mem: &impl Memory,
    path: usize,
    access: Option<Access>,
    decode: impl FnOnce(&[u8]) -> Option<String>,
    dirs: Option<Dirs<'_>>,
) -> IoOpenInput {
    let opened = || {
        let access = access?;
        let path = decode(&read_c_string(mem, path, PATH_CAP)?)?;
        Some((access, place_of(&path, &dirs?)?))
    };
    IoOpenInput { opened: opened() }
}

pub fn name_argument(mem: &impl Memory, state: usize) -> Result<Option<usize>, Unreadable> {
    let base = mem.ptr(state.wrapping_add(lua::STATE_BASE))?;
    if base >= mem.ptr(state.wrapping_add(lua::STATE_TOP))? {
        return Ok(None);
    }
    Ok(match mem.u32(base)? & lua::OBJECT_TYPE_MASK {
        lua::OBJECT_STRING => Some(
            mem.ptr(base.wrapping_add(lua::OBJECT_VALUE))?
                .wrapping_add(lua::STRING_BYTES),
        ),
        lua::OBJECT_NUMBER => Some(0),
        _ => None,
    })
}

pub fn describe_lines(
    mem: &impl Memory,
    state: usize,
    decode: impl FnOnce(&[u8]) -> Option<String>,
    dirs: Option<Dirs<'_>>,
) -> Option<IoOpenInput> {
    match name_argument(mem, state) {
        Ok(name) => name.map(|p| describe_as(mem, p, Some(Access::Read), decode, dirs)),
        Err(_) => Some(IoOpenInput { opened: None }),
    }
}

#[cfg(windows)]
pub use sys::{hk_hks_io_file_open, hk_hks_io_lines};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::lua::consent::live::sys::ansi_to_string;
    use crate::lua::own_files;
    use crate::mem::ProbedMemory;
    use crate::protections::{LiveTelemetry, steam};

    fn observe(describe: impl FnOnce(Option<Dirs<'_>>) -> Option<IoOpenInput>) {
        if !logging::enabled() {
            return;
        }
        let cwd = std::env::current_dir().ok();
        let dirs = || {
            Some(Dirs {
                game: crate::paths::exe_dir()?.to_str()?,
                patch: crate::paths::dll_dir()?.to_str()?,
                cwd: cwd.as_deref()?.to_str()?,
            })
        };
        if let Some(input) = describe(dirs()) {
            steam::io_open::io_open(&input, &LiveTelemetry);
        }
    }

    crate::hooks::tail_jump_detour! {
        // STEAM-035: Scripts opening files through Lua's `io` library.
        // STEAM-038: Scripts changing the patch's files or reading its settings.
        /// `io.lines` can raise a script error, which must not unwind through a Rust frame: jump.
        pub fn hk_hks_io_lines(state: *mut c_void) -> i32 => io_lines_gate
    }

    extern "system" fn io_lines_gate(state: usize) -> usize {
        observe(|dirs| describe_lines(&ProbedMemory, state, ansi_to_string, dirs));
        if own_files::refuses_argument(state, Access::Read) {
            return 0;
        }
        HKS_IO_LINES_HOOK
            .original()
            .map_or(0, |original| original as usize)
    }

    // STEAM-035: Scripts opening files through Lua's `io` library.
    // STEAM-038: Scripts changing the patch's files or reading its settings.
    pub unsafe extern "system" fn hk_hks_io_file_open(
        path: *const c_char,
        mode: *const c_char,
        allocator: *mut c_void,
        context: *mut c_void,
    ) -> *mut c_void {
        let Some(original) = HKS_IO_FILE_OPEN_HOOK.original() else {
            return core::ptr::null_mut();
        };
        observe(|dirs| {
            let (path, mode) = (path as usize, mode as usize);
            Some(describe(&ProbedMemory, path, mode, ansi_to_string, dirs))
        });
        let (path, mode) = if own_files::refuses_open(path as usize, mode as usize) {
            (c"".as_ptr(), c"r".as_ptr())
        } else {
            (path, mode)
        };
        // SAFETY: trampoline call with the game's own arguments, or two static strings.
        unsafe { original(path, mode, allocator, context) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn live_strings_and_folders_classify() {
            let cwd = std::env::current_dir().unwrap();
            let dirs = Dirs {
                game: cwd.to_str().unwrap(),
                patch: cwd.to_str().unwrap(),
                cwd: cwd.to_str().unwrap(),
            };
            let f = |path: &core::ffi::CStr, mode: &core::ffi::CStr| {
                let (p, m) = (path.as_ptr() as usize, mode.as_ptr() as usize);
                describe(&ProbedMemory, p, m, ansi_to_string, Some(dirs)).opened
            };
            assert_eq!(f(c"x.txt", c"r"), Some((Access::Read, Place::Game)));
            assert_eq!(
                f(c"blackops3patch\\x", c"wb"),
                Some((Access::Write, Place::Patch))
            );
            assert_eq!(
                f(c"..\\x.txt", c"a"),
                Some((Access::Append, Place::Elsewhere))
            );
        }

        static NO_ARGUMENTS: [u64; 64] = [0; 64];

        fn no_arguments() -> *mut c_void {
            NO_ARGUMENTS.as_ptr().cast_mut().cast()
        }

        unsafe extern "system" fn seven_for_no_arguments(state: *mut c_void) -> i32 {
            if state == no_arguments() { 7 } else { -1 }
        }

        #[test]
        fn the_lines_detour_jumps_to_the_original_with_its_argument() {
            use crate::hooks::Slot;
            // SAFETY: nothing writes to the state; the stand-in below reads no pointer.
            let call = || unsafe { hk_hks_io_lines(no_arguments()) };
            assert_eq!(call(), 0);
            // SAFETY: a function of the hook's own signature stands in for the trampoline.
            unsafe { HKS_IO_LINES_HOOK.publish(seven_for_no_arguments as *mut c_void) };
            assert_eq!(call(), 7);
            // SAFETY: an unreadable state is refused, so nothing reads it.
            assert_eq!(unsafe { hk_hks_io_lines(9 as *mut c_void) }, 0);
        }

        #[test]
        fn a_bad_pointer_is_unclassified_not_a_fault() {
            let bad = describe(&ProbedMemory, 8, 8, ansi_to_string, None);
            assert_eq!(bad.opened, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Slot;
    use core::cell::Cell;
    use game_data::Unreadable;
    use proptest::prelude::*;

    struct Mapped {
        base: usize,
        bytes: Vec<u8>,
        reads: Cell<usize>,
    }

    impl Mapped {
        fn new(base: usize, bytes: &[u8]) -> Self {
            Mapped {
                base,
                bytes: bytes.to_vec(),
                reads: Cell::new(0),
            }
        }
    }

    impl Memory for Mapped {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), Unreadable> {
            self.reads.set(self.reads.get() + out.len());
            let from = addr.checked_sub(self.base).ok_or(Unreadable { addr })?;
            let src = self
                .bytes
                .get(from..from + out.len())
                .ok_or(Unreadable { addr })?;
            out.copy_from_slice(src);
            Ok(())
        }
    }

    const DIRS: Dirs<'static> = Dirs {
        game: r"C:\Games\Call of Duty Black Ops III",
        patch: r"C:\Games\Call of Duty Black Ops III",
        cwd: r"C:\Games\Call of Duty Black Ops III",
    };

    #[test]
    fn access_table() {
        let table: [(&[u8], Option<Access>); 15] = [
            (b"r", Some(Access::Read)),
            (b"rb", Some(Access::Read)),
            (b" r", Some(Access::Read)),
            (b"r+", Some(Access::Update)),
            (b"rb+", Some(Access::Update)),
            (b"rD", Some(Access::Update)),
            (b"rbD", Some(Access::Update)),
            (b"w", Some(Access::Write)),
            (b"w+b", Some(Access::Write)),
            (b"wb", Some(Access::Write)),
            (b"a", Some(Access::Append)),
            (b"a+", Some(Access::Append)),
            (b"", None),
            (b"x", None),
            (b"+r", None),
        ];
        for (mode, want) in table {
            assert_eq!(
                access_of(mode),
                want,
                "{:?}",
                mode.escape_ascii().to_string()
            );
        }
    }

    #[test]
    fn place_table() {
        use Place::{Elsewhere, Game, Patch};
        let table = [
            ("save.txt", Some(Game)),
            (r"mods\zm_x\save.txt", Some(Game)),
            ("mods/zm_x/save.txt", Some(Game)),
            (r"c:\GAMES\call of duty black ops iii\x", Some(Game)),
            (r"\\?\C:\Games\Call of Duty Black Ops III\x", Some(Game)),
            (r"\\.\C:\Games\Call of Duty Black Ops III\x", Some(Game)),
            (r"\??\C:\Games\Call of Duty Black Ops III\x", Some(Game)),
            (r"\Games\Call of Duty Black Ops III\x", Some(Game)),
            (r"mods\..\x", Some(Game)),
            (r"blackops3patch\blackops3patch.conf", Some(Patch)),
            (r"BlackOps3Patch/x", Some(Patch)),
            (r".\mods\..\blackops3patch.dll", Some(Patch)),
            (r"dsound.dll", Some(Patch)),
            (r"DSOUND.DLL. .", Some(Patch)),
            (r"dsound.dll:stream", Some(Patch)),
            (r"dsound.dll.before-blackops3patch", Some(Patch)),
            (
                r"C:\Games\Call of Duty Black Ops III\dsound.dll",
                Some(Patch),
            ),
            (
                r"\??\C:\Games\Call of Duty Black Ops III\dsound.dll",
                Some(Patch),
            ),
            (r"mods\dsound.dll", Some(Game)),
            (r"..\x", Some(Elsewhere)),
            (r"..\..\..\..\..\x", Some(Elsewhere)),
            (r"\x", Some(Elsewhere)),
            (r"D:\x", Some(Elsewhere)),
            (r"C:\Games\Call of Duty Black Ops III 2\x", Some(Elsewhere)),
            (r"\\server\share\x", Some(Elsewhere)),
            (r"\\?\UNC\server\share\x", Some(Elsewhere)),
            (r"\\.\pipe\x", Some(Elsewhere)),
            ("C:x", None),
            ("", None),
        ];
        for (path, want) in table {
            assert_eq!(place_of(path, &DIRS), want, "{path:?}");
        }
    }

    #[test]
    fn a_relative_path_follows_the_working_directory_not_the_game_folder() {
        let dirs = Dirs {
            cwd: r"D:\other",
            ..DIRS
        };
        assert_eq!(place_of("dsound.dll", &dirs), Some(Place::Elsewhere));
        assert_eq!(place_of("x", &dirs), Some(Place::Elsewhere));
    }

    #[test]
    fn a_game_on_a_share_is_recognised_in_both_spellings() {
        let share = r"\\nas\games\bo3";
        let dirs = Dirs {
            game: share,
            patch: share,
            cwd: share,
        };
        for (path, want) in [
            ("x", Place::Game),
            (r"\\NAS\games\bo3\x", Place::Game),
            (r"\\?\UNC\nas\games\bo3\dsound.dll", Place::Patch),
            (r"\\nas\games\x", Place::Elsewhere),
            (r"..\..\..\x", Place::Elsewhere),
        ] {
            assert_eq!(place_of(path, &dirs), Some(want), "{path:?}");
        }
    }

    #[test]
    fn a_string_ending_at_an_unmapped_page_is_read() {
        let m = Mapped::new(0x1_0FFA, b"hello\0");
        assert_eq!(
            read_c_string(&m, 0x1_0FFA, PATH_CAP),
            Some(b"hello".to_vec())
        );
    }

    #[test]
    fn a_string_across_a_page_is_read_whole() {
        let mut bytes = vec![b'a'; 700];
        bytes.extend([0; 600]);
        let m = Mapped::new(0x1_0F80, &bytes);
        assert_eq!(read_c_string(&m, 0x1_0F80, PATH_CAP), Some(vec![b'a'; 700]));
    }

    #[test]
    fn null_unmapped_and_unterminated_strings_are_refused_within_the_cap() {
        let m = Mapped::new(0x1_0000, &[b'a'; 0x4000]);
        assert_eq!(read_c_string(&m, 0, PATH_CAP), None);
        assert_eq!(read_c_string(&m, 0x9_0000, PATH_CAP), None);
        assert_eq!(read_c_string(&m, usize::MAX, PATH_CAP), None);
        m.reads.set(0);
        assert_eq!(read_c_string(&m, 0x1_0001, PATH_CAP), None);
        assert_eq!(m.reads.get(), PATH_CAP);
    }

    #[test]
    fn describe_names_the_open_or_leaves_it_unclassified() {
        let mut bytes = b"w\0".to_vec();
        bytes.resize(16, 0);
        bytes.extend_from_slice(b"blackops3patch\\x\0");
        bytes.resize(1024, 0);
        let m = Mapped::new(0x1_0000, &bytes);
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let (mode, path) = (0x1_0000, 0x1_0010);
        assert_eq!(
            describe(&m, path, mode, text, Some(DIRS)).opened,
            Some((Access::Write, Place::Patch))
        );
        assert_eq!(describe(&m, path, 0, text, Some(DIRS)).opened, None);
        assert_eq!(describe(&m, 0, mode, text, Some(DIRS)).opened, None);
        assert_eq!(describe(&m, path, mode, |_| None, Some(DIRS)).opened, None);
        assert_eq!(describe(&m, path, mode, text, None).opened, None);
    }

    fn lua_call(args: usize, kind: u32, name: &[u8]) -> Mapped {
        const AT: usize = 0x1_0000;
        let (stack, string) = (AT + 0x100, AT + 0x200);
        let mut bytes = vec![0u8; 0x1000];
        let mut put = |at: usize, b: &[u8]| bytes[at - AT..][..b.len()].copy_from_slice(b);
        put(AT + lua::STATE_BASE, &stack.to_le_bytes());
        put(AT + lua::STATE_TOP, &(stack + 16 * args).to_le_bytes());
        put(stack, &kind.to_le_bytes());
        put(stack + lua::OBJECT_VALUE, &string.to_le_bytes());
        put(string + lua::STRING_BYTES, name);
        Mapped::new(AT, &bytes)
    }

    #[test]
    fn io_lines_is_recorded_as_a_read_of_the_file_it_names() {
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        for kind in [lua::OBJECT_STRING, 0x10 | lua::OBJECT_STRING] {
            for (name, place) in [
                (&b"mods\\x.txt"[..], Place::Game),
                (b"blackops3patch\\blackops3patch.conf", Place::Patch),
                (b"D:\\x", Place::Elsewhere),
            ] {
                let m = lua_call(1, kind, name);
                assert_eq!(
                    describe_lines(&m, m.base, text, Some(DIRS)),
                    Some(IoOpenInput {
                        opened: Some((Access::Read, place))
                    })
                );
            }
        }
    }

    #[test]
    fn io_lines_that_opens_no_file_is_not_recorded() {
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let none = lua_call(0, lua::OBJECT_STRING, b"x");
        assert_eq!(describe_lines(&none, none.base, text, Some(DIRS)), None);
        for kind in [0, 1, 5] {
            let m = lua_call(1, kind, b"x");
            assert_eq!(describe_lines(&m, m.base, text, Some(DIRS)), None);
        }
    }

    #[test]
    fn io_lines_with_a_number_or_an_unreadable_state_is_unclassified() {
        let text = |b: &[u8]| String::from_utf8(b.to_vec()).ok();
        let unclassified = Some(IoOpenInput { opened: None });
        let m = lua_call(1, lua::OBJECT_NUMBER, b"x");
        assert_eq!(describe_lines(&m, m.base, text, Some(DIRS)), unclassified);
        for state in [0, usize::MAX] {
            assert_eq!(describe_lines(&m, state, text, Some(DIRS)), unclassified);
        }
    }

    #[test]
    fn the_lines_hook_targets_io_lines_and_is_protective() {
        assert_eq!(HKS_IO_LINES_HOOK.target(), game_data::addr::HKS_IO_LINES);
        assert!(Slot::protective(&HKS_IO_LINES_HOOK));
    }

    #[test]
    fn the_hook_targets_the_opener_and_is_protective() {
        assert_eq!(
            HKS_IO_FILE_OPEN_HOOK.target(),
            game_data::addr::HKS_IO_FILE_OPEN
        );
        assert!(Slot::protective(&HKS_IO_FILE_OPEN_HOOK));
    }

    proptest! {
        #[test]
        fn place_of_never_panics(path in any::<String>(), cwd in any::<String>()) {
            let _ = place_of(&path, &Dirs { cwd: &cwd, ..DIRS });
        }

        #[test]
        fn climbing_out_is_never_the_game_or_the_patch(
            up in 1usize..8,
            tail in "[a-z]{1,8}(\\\\[a-z]{1,8}){0,3}",
        ) {
            let path = format!("{}{tail}", r"..\".repeat(up));
            prop_assert_eq!(place_of(&path, &DIRS), Some(Place::Elsewhere));
        }

        #[test]
        fn case_and_slashes_never_change_the_place(
            path in r"([a-zA-Z.]{1,6}[\\/]){0,4}(dsound\.dll|blackops3patch|[a-z]{1,8})",
        ) {
            let want = place_of(&path, &DIRS);
            prop_assert_eq!(place_of(&path.to_ascii_uppercase(), &DIRS), want);
            prop_assert_eq!(place_of(&path.replace('\\', "/"), &DIRS), want);
        }

        #[test]
        fn access_of_never_panics_and_reads_only_plain_r(
            mode in proptest::collection::vec(any::<u8>(), 0..40),
        ) {
            if access_of(&mode) == Some(Access::Read) {
                prop_assert!(!mode.iter().any(|b| matches!(b, b'+' | b'D')));
                prop_assert_eq!(mode.trim_ascii_start().first(), Some(&b'r'));
            }
        }

        #[test]
        fn read_c_string_returns_the_bytes_before_the_nul(
            body in proptest::collection::vec(1u8..=255, 0..1500),
            offset in 0usize..0x1000,
        ) {
            let mut bytes = body.clone();
            bytes.push(0);
            let end = offset + bytes.len();
            bytes.resize(bytes.len() + (0x1000 - end % 0x1000) % 0x1000, 0xCC);
            let m = Mapped::new(0x1_0000 + offset, &bytes);
            let got = read_c_string(&m, 0x1_0000 + offset, PATH_CAP);
            prop_assert_eq!(got, (body.len() < PATH_CAP).then_some(body));
            prop_assert!(m.reads.get() <= PATH_CAP);
        }
    }
}
