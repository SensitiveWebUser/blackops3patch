// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use contracts::files::{CONF_FILE, DATA_DIR, PATCH_DLL, PROXY_BACKUP, PROXY_DLL};

use crate::hooks::Hook;
use crate::lua::io_open::{Parts, absolute, is_patch_name, parts_below, verbatim};
use crate::protections::steam::io_open::Access;
use crate::protections::steam::own_files::OwnFilesClass;

pub type HksLuaFn = unsafe extern "system" fn(*mut c_void) -> i32;

pub static HKS_PROFILE_MEMORY_STATS_HOOK: Hook<HksLuaFn> = Hook::new(
    "hkHks_ProfileMemoryStats",
    game_data::addr::HKS_PROFILE_MEMORY_STATS,
)
.protective();
pub static HKS_PROFILE_GRAPH_HEAP_HOOK: Hook<HksLuaFn> = Hook::new(
    "hkHks_ProfileGraphHeap",
    game_data::addr::HKS_PROFILE_GRAPH_HEAP,
)
.protective();

pub const PATH_CAP: usize = 32_768;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FileId {
    pub volume: u32,
    pub index: u64,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Found {
    pub id: FileId,
    pub links: u32,
    pub path: String,
}

pub trait Disk {
    fn find(&self, path: &str) -> Option<Found>;
    fn exists_unfollowed(&self, path: &str) -> bool;
    fn full(&self, path: &str) -> Option<String>;
    fn files_in(&self, dir: &str) -> Vec<String>;
}

fn root_len(path: &str) -> usize {
    let (skip, rest) = match path.get(..4) {
        Some(r"\\?\" | r"\\.\") => (4, path.get(4..).unwrap_or_default()),
        _ => (0, path),
    };
    let share = |from: usize| {
        let tail = path.get(from..).unwrap_or_default();
        let server = tail.find('\\').map_or(tail.len(), |i| i + 1);
        let name = tail.get(server..).unwrap_or_default();
        from + server + name.find('\\').unwrap_or(name.len())
    };
    if rest
        .get(..4)
        .is_some_and(|p| skip != 0 && p.eq_ignore_ascii_case(r"UNC\"))
    {
        share(skip + 4)
    } else if skip == 0 && rest.starts_with(r"\\") {
        share(2)
    } else {
        skip + rest.find('\\').unwrap_or(rest.len())
    }
}

fn split_last(path: &str) -> Option<(String, &str)> {
    let root = root_len(path);
    let at = path.rfind('\\').filter(|&i| i >= root)?;
    let name = path.get(at + 1..).filter(|n| !n.is_empty())?;
    let end = if at == root { at + 1 } else { at };
    Some((path.get(..end)?.to_owned(), name))
}

fn without_stream(path: &str) -> &str {
    let last = path.rfind('\\').map_or(0, |i| i + 1);
    match path.get(last..).and_then(|n| n.find(':')) {
        Some(i) if last != 0 => path.get(..last + i).unwrap_or(path),
        _ => path,
    }
}

fn plain_name(name: &str) -> String {
    let name = name.split(':').next().unwrap_or_default();
    name.trim_end_matches(['.', ' ']).to_lowercase()
}

/// A named pipe has instances, so even looking at one can take a script's connection away.
fn is_pipe(full: &str) -> bool {
    let p = full.replace('/', "\\").to_ascii_lowercase();
    let rest = p
        .strip_prefix(r"\\?\unc\")
        .or_else(|| p.strip_prefix(r"\\"))
        .unwrap_or_default();
    rest.split('\\').nth(1) == Some("pipe")
}

struct Own<'a, D> {
    disk: &'a D,
    patch: &'a str,
}

impl<D: Disk> Own<'_, D> {
    fn path(&self, name: &str) -> String {
        format!("{}\\{name}", self.patch.trim_end_matches('\\'))
    }

    fn data(&self) -> String {
        self.path(DATA_DIR)
    }

    fn id(&self, path: &str) -> Option<FileId> {
        self.disk.find(path).map(|f| f.id)
    }

    fn conf(&self) -> String {
        format!("{}\\{CONF_FILE}", self.data())
    }

    fn text_parts(&self, full: &str) -> Option<Parts> {
        let below = parts_below(&absolute(full, None)?, &absolute(self.patch, None)?)?;
        below
            .first()
            .is_some_and(|n| is_patch_name(n))
            .then_some(below)
    }

    fn holds(&self, folder: &Found, name: &str) -> bool {
        let data = self.id(&self.data());
        let patch = self.id(&format!("{}\\", self.patch.trim_end_matches('\\')));
        if [data, patch]
            .iter()
            .flatten()
            .all(|own| own.volume != folder.id.volume)
        {
            return false;
        }
        if Some(folder.id) == patch {
            return is_patch_name(&plain_name(name));
        }
        if Some(folder.id) == data {
            return true;
        }
        let mut at = folder.path.clone();
        while let Some((up, _)) = split_last(&at) {
            if data.is_some() && self.id(&up) == data {
                return true;
            }
            at = up;
        }
        false
    }

    /// A second name of one of the patch's files: only a file with several has one.
    fn is_hard_link(&self, f: &Found) -> bool {
        f.links > 1
            && self
                .disk
                .files_in(&self.data())
                .iter()
                .any(|p| self.id(p) == Some(f.id))
    }

    fn owns(&self, f: &Found) -> bool {
        [PATCH_DLL, PROXY_DLL, PROXY_BACKUP, DATA_DIR]
            .iter()
            .any(|n| self.id(&self.path(n)) == Some(f.id))
            || self.id(&self.conf()) == Some(f.id)
            || self.is_hard_link(f)
            || split_last(&f.path)
                .is_some_and(|(up, name)| self.disk.find(&up).is_some_and(|d| self.holds(&d, name)))
    }

    fn write(&self, path: &str, full: Option<&str>) -> Option<OwnFilesClass> {
        let Some(full) = full else {
            return Some(OwnFilesClass::Unresolved);
        };
        if self.text_parts(full).is_some() {
            return Some(OwnFilesClass::Write);
        }
        let found = self.disk.find(path).or_else(|| {
            let whole = without_stream(full);
            (whole != full).then(|| self.disk.find(whole)).flatten()
        });
        let own = match found {
            Some(f) => self.owns(&f),
            None if self.disk.exists_unfollowed(path) => return Some(OwnFilesClass::Unresolved),
            None => split_last(without_stream(full)).is_some_and(|(up, name)| {
                self.disk.find(&up).is_some_and(|d| self.holds(&d, name))
            }),
        };
        own.then_some(OwnFilesClass::Write)
    }

    fn read(&self, path: &str, full: Option<&str>) -> Option<OwnFilesClass> {
        let is_conf = |name: &str| name.starts_with(CONF_FILE);
        let by_text = full.and_then(|f| self.text_parts(f)).is_some_and(
            |p| matches!(p.as_slice(), [dir, name] if dir == DATA_DIR && is_conf(name)),
        );
        let reached = || {
            let f = self.disk.find(path)?;
            if self.id(&self.conf()) == Some(f.id) {
                return Some(true);
            }
            let (up, name) = split_last(&f.path)?;
            Some(is_conf(&plain_name(name)) && self.id(&up)? == self.id(&self.data())?)
        };
        (by_text || reached().unwrap_or(false)).then_some(OwnFilesClass::ConfRead)
    }
}

/// Why this open is refused. `access` is `None` for a mode that is not understood, judged as a
/// write; `patch` is the folder holding the patch's DLLs.
pub fn judge(
    disk: &impl Disk,
    patch: &str,
    path: Option<&str>,
    access: Option<Access>,
) -> Option<OwnFilesClass> {
    let Some(path) = path else {
        return Some(OwnFilesClass::Unresolved);
    };
    if path.is_empty() {
        return None;
    }
    let path = verbatim(path);
    let path = path.as_ref();
    let full = disk.full(path);
    if full.as_deref().is_some_and(is_pipe) {
        return None;
    }
    let own = Own { disk, patch };
    match access {
        Some(Access::Read) => own.read(path, full.as_deref()),
        _ => own.write(path, full.as_deref()),
    }
}

#[cfg(windows)]
pub use sys::{hk_hks_profile_graph_heap, hk_hks_profile_memory_stats};
#[cfg(windows)]
pub(super) use sys::{refuses_argument, refuses_open};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::lua::io_open::{MODE_CAP, access_of, name_argument, read_c_string};
    use crate::mem::ProbedMemory;
    use crate::protections::steam::own_files::{OwnFilesInput, own_files};
    use crate::protections::{Decision, LiveTelemetry};
    use std::ffi::OsString;
    use std::fs::{File, OpenOptions};
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Globalization::{CP_ACP, CP_OEMCP, MultiByteToWideChar};
    use windows_sys::Win32::Storage::FileSystem::{
        AreFileApisANSI, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType,
        GetFinalPathNameByHandleW,
    };

    pub(super) struct LiveDisk;

    fn open(path: &str, flags: u32) -> Option<File> {
        let f = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | flags)
            .open(path)
            .ok()?;
        // SAFETY: the handle is open for the life of `f`.
        (unsafe { GetFileType(f.as_raw_handle()) } == FILE_TYPE_DISK).then_some(f)
    }

    fn final_path(f: &File) -> Option<String> {
        let mut buf = vec![0u16; 512];
        for _ in 0..3 {
            let cap = u32::try_from(buf.len()).ok()?;
            // SAFETY: `buf` is writable for `cap` units; the handle is open for the life of `f`.
            let got =
                unsafe { GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), cap, 0) }
                    as usize;
            if got == 0 {
                return None;
            }
            if let Some(path) = buf.get(..got).filter(|_| got < buf.len()) {
                return Some(String::from_utf16_lossy(path));
            }
            buf.resize(got + 1, 0);
        }
        None
    }

    impl Disk for LiveDisk {
        fn find(&self, path: &str) -> Option<Found> {
            let f = open(path, 0)?;
            // SAFETY: an all-zero BY_HANDLE_FILE_INFORMATION is a valid plain C struct.
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { core::mem::zeroed() };
            // SAFETY: the handle is open for the life of `f`; `info` is writable.
            if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
                return None;
            }
            Some(Found {
                id: FileId {
                    volume: info.dwVolumeSerialNumber,
                    index: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
                },
                links: info.nNumberOfLinks,
                path: final_path(&f).or_else(|| self.full(path))?,
            })
        }

        fn exists_unfollowed(&self, path: &str) -> bool {
            open(path, FILE_FLAG_OPEN_REPARSE_POINT).is_some()
        }

        fn full(&self, path: &str) -> Option<String> {
            let full = std::path::absolute(path).ok()?;
            Some(full.to_string_lossy().into_owned())
        }

        fn files_in(&self, dir: &str) -> Vec<String> {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return Vec::new();
            };
            entries
                .flatten()
                .map(|e| e.path().to_string_lossy().into_owned())
                .collect()
        }
    }

    fn decode(bytes: &[u8]) -> Option<String> {
        if bytes.is_empty() {
            return Some(String::new());
        }
        let len = i32::try_from(bytes.len()).ok()?;
        // SAFETY: no arguments.
        let page = if unsafe { AreFileApisANSI() } != 0 {
            CP_ACP
        } else {
            CP_OEMCP
        };
        let mut wide = vec![0u16; bytes.len().checked_mul(2)?];
        let cap = i32::try_from(wide.len()).ok()?;
        // SAFETY: `bytes` is readable for `len` bytes and `wide` writable for `cap` units.
        let got =
            unsafe { MultiByteToWideChar(page, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), cap) };
        let got = usize::try_from(got).ok().filter(|&n| n > 0)?;
        Some(
            OsString::from_wide(wide.get(..got)?)
                .to_string_lossy()
                .into_owned(),
        )
    }

    fn refuses(path: usize, access: Option<Access>) -> bool {
        let path = read_c_string(&ProbedMemory, path, PATH_CAP).and_then(|p| decode(&p));
        let Some(patch) = crate::paths::dll_dir() else {
            return false;
        };
        let refused = judge(&LiveDisk, &patch.to_string_lossy(), path.as_deref(), access);
        own_files(&OwnFilesInput { refused }, &LiveTelemetry) == Decision::Block
    }

    pub(in crate::lua) fn refuses_open(path: usize, mode: usize) -> bool {
        let mode = read_c_string(&ProbedMemory, mode, MODE_CAP);
        refuses(path, mode.and_then(|m| access_of(&m)))
    }

    pub(in crate::lua) fn refuses_argument(state: usize, access: Access) -> bool {
        match name_argument(&ProbedMemory, state) {
            Ok(None | Some(0)) => false,
            Ok(Some(path)) => refuses(path, Some(access)),
            Err(_) => refuses(0, Some(access)),
        }
    }

    crate::hooks::tail_jump_detour! {
        // STEAM-038: Scripts changing the patch's files or reading its settings.
        pub fn hk_hks_profile_memory_stats(state: *mut c_void) -> i32 => memory_stats_gate
    }
    crate::hooks::tail_jump_detour! {
        // STEAM-038: Scripts changing the patch's files or reading its settings.
        pub fn hk_hks_profile_graph_heap(state: *mut c_void) -> i32 => graph_heap_gate
    }

    fn profile_gate(state: usize, hook: &Hook<HksLuaFn>) -> usize {
        if refuses_argument(state, Access::Write) {
            return 0;
        }
        hook.original().map_or(0, |original| original as usize)
    }

    extern "system" fn memory_stats_gate(state: usize) -> usize {
        profile_gate(state, &HKS_PROFILE_MEMORY_STATS_HOOK)
    }

    extern "system" fn graph_heap_gate(state: usize) -> usize {
        profile_gate(state, &HKS_PROFILE_GRAPH_HEAP_HOOK)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::hooks::Slot;
        use crate::lua::io_open::{HKS_IO_FILE_OPEN_HOOK, hk_hks_io_file_open};
        use core::ffi::{CStr, c_char};
        use std::path::PathBuf;

        struct Folder(PathBuf);

        impl Folder {
            fn new(name: &str) -> Self {
                let dir =
                    std::env::temp_dir().join(format!("bo3p-own-{name}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(dir.join(r"game\blackops3patch\old")).unwrap();
                std::fs::create_dir_all(dir.join(r"game\mods")).unwrap();
                std::fs::create_dir_all(dir.join("other")).unwrap();
                for f in [
                    r"game\dsound.dll",
                    r"game\blackops3patch.dll",
                    r"game\blackops3patch\blackops3patch.conf",
                    r"game\blackops3patch\crashes.log",
                    r"game\mods\save.txt",
                ] {
                    std::fs::write(dir.join(f), f).unwrap();
                }
                Folder(dir)
            }
            fn at(&self, p: &str) -> String {
                self.0.join(p).to_str().unwrap().to_owned()
            }
            fn judge(&self, path: &str, access: Access) -> Option<OwnFilesClass> {
                judge(&LiveDisk, &self.at("game"), Some(path), Some(access))
            }
        }

        impl Drop for Folder {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }

        const WRITE: Option<OwnFilesClass> = Some(OwnFilesClass::Write);

        #[test]
        fn real_files_are_judged_by_what_they_are() {
            let d = Folder::new("real");
            for p in [
                r"game\dsound.dll",
                r"game\DSOUND.DLL",
                r"game\mods\..\dsound.dll",
                r"game\blackops3patch\blackops3patch.conf",
                r"game\blackops3patch\old\new.log",
                r"game\blackops3patch.dll.new",
            ] {
                let p = d.at(p);
                assert_eq!(d.judge(&p, Access::Write), WRITE, "{p}");
                assert_eq!(d.judge(&p.replace('\\', "/"), Access::Append), WRITE, "{p}");
                assert_eq!(d.judge(&format!(r"\\?\{p}"), Access::Update), WRITE, "{p}");
                assert_eq!(d.judge(&format!(r"\\.\{p}"), Access::Update), WRITE, "{p}");
                assert_eq!(d.judge(&format!(r"\??\{p}"), Access::Update), WRITE, "{p}");
            }
            for p in [r"game\mods\save.txt", r"game\new.txt", r"other\dsound.dll"] {
                assert_eq!(d.judge(&d.at(p), Access::Write), None, "{p}");
            }
            let conf = d.at(r"game\blackops3patch\blackops3patch.conf");
            assert_eq!(d.judge(&conf, Access::Read), Some(OwnFilesClass::ConfRead));
            assert_eq!(d.judge(&d.at(r"game\dsound.dll"), Access::Read), None);
        }

        #[test]
        fn a_hard_link_is_the_file_it_names() {
            let d = Folder::new("hard");
            for (from, to) in [
                (r"game\blackops3patch\blackops3patch.conf", r"other\a"),
                (r"game\blackops3patch\crashes.log", r"other\b"),
                (r"game\mods\save.txt", r"other\c"),
            ] {
                std::fs::hard_link(d.at(from), d.at(to)).unwrap();
            }
            assert_eq!(d.judge(&d.at(r"other\a"), Access::Write), WRITE);
            assert_eq!(
                d.judge(&d.at(r"other\a"), Access::Read),
                Some(OwnFilesClass::ConfRead)
            );
            assert_eq!(d.judge(&d.at(r"other\b"), Access::Write), WRITE);
            assert_eq!(d.judge(&d.at(r"other\c"), Access::Write), None);
        }

        #[test]
        fn a_new_file_named_through_the_nt_prefix_is_judged_where_it_lands() {
            let d = Folder::new("nt");
            for (file, want) in [
                (r"game\blackops3patch\blackops3patch-mods.conf", WRITE),
                (
                    r"game\blackops3patch\dsound.dll.before-blackops3patch",
                    WRITE,
                ),
                (r"game\blackops3patch.dll.new", WRITE),
                (r"game\mods\new.txt", None),
            ] {
                let path = format!(r"\??\{}", d.at(file));
                assert_eq!(d.judge(&path, Access::Write), want, "{path}");
                std::fs::write(&path, b"x").unwrap();
                assert!(d.0.join(file).exists(), "{path} is that file");
            }
        }

        /// A junction, or under Wine, which cannot make one, a Unix link. Wine names a file by the path
        /// used to open it, so there only a link to a folder itself is recognised, not to one deeper in.
        fn folder_link(link: &str, to: &str) -> bool {
            if std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J", link, to])
                .output()
                .is_ok_and(|o| o.status.success())
            {
                return true;
            }
            let _ = std::fs::remove_dir(link);
            let (Some(to), Some(name)) = (unix_path(to), unix_path(link)) else {
                return false;
            };
            unix_run("ln", &["-s", &to, &name], || {
                std::fs::read_dir(link).is_ok()
            })
        }

        fn unix_path(p: &str) -> Option<String> {
            let prefix = std::env::var("WINEPREFIX").ok()?;
            let below = p.strip_prefix("C:")?.replace('\\', "/");
            Some(format!("{prefix}/drive_c{below}"))
        }

        fn unix_run(program: &str, args: &[&str], done: impl Fn() -> bool) -> bool {
            let _ = std::process::Command::new(format!(r"Z:\bin\{program}"))
                .args(args)
                .output();
            (0..200).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                done()
            })
        }

        fn remove_folder_link(link: &str) {
            if std::fs::remove_dir(link).is_err()
                && let Some(name) = unix_path(link)
            {
                unix_run("rm", &["-f", &name], || std::fs::read_dir(link).is_err());
            }
        }

        #[test]
        fn a_folder_link_is_followed() {
            let d = Folder::new("link");
            let (a, b) = (d.at(r"other\j"), d.at(r"other\k"));
            if !folder_link(&a, &d.at("game")) || !folder_link(&b, &d.at(r"game\blackops3patch")) {
                eprintln!("skipped: no folder links here");
                return;
            }
            for p in [
                r"other\j\dsound.dll",
                r"other\j\blackops3patch.dll.new",
                r"other\j\blackops3patch\new",
                r"other\k\new",
                r"other\k\crashes.log",
            ] {
                assert_eq!(d.judge(&d.at(p), Access::Write), WRITE, "{p}");
            }
            let conf = d.at(r"other\j\blackops3patch\blackops3patch.conf");
            assert_eq!(d.judge(&conf, Access::Read), Some(OwnFilesClass::ConfRead));
            assert_eq!(d.judge(&d.at(r"other\j\new.txt"), Access::Write), None);
            for link in [&a, &b] {
                remove_folder_link(link);
            }
        }

        fn short_path(path: &str) -> Option<String> {
            use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mut buf = vec![0u16; 1024];
            // SAFETY: `wide` is NUL-terminated and `buf` is writable for its length.
            let got = unsafe { GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), 1024) } as usize;
            let s = String::from_utf16(buf.get(..got)?).ok()?;
            (s.contains('~')).then_some(s)
        }

        #[test]
        fn a_short_name_is_the_file_it_stands_for() {
            let d = Folder::new("short");
            let conf = d.at(r"game\blackops3patch\blackops3patch.conf");
            let Some(short) = short_path(&conf) else {
                eprintln!("skipped: no short names here");
                return;
            };
            assert!(
                !short.to_lowercase().ends_with("blackops3patch.conf"),
                "{short}"
            );
            assert_eq!(d.judge(&short, Access::Write), WRITE);
            assert_eq!(d.judge(&short, Access::Read), Some(OwnFilesClass::ConfRead));
            let folder = short_path(&d.at(r"game\blackops3patch")).unwrap();
            assert_eq!(d.judge(&format!(r"{folder}\new"), Access::Write), WRITE);
        }

        #[test]
        fn a_device_or_a_missing_folder_is_not_ours() {
            let d = Folder::new("device");
            for p in ["NUL", r"\\.\NUL", r"\\.\pipe\bo3p-none", r"Q:\none\x"] {
                assert_eq!(d.judge(p, Access::Write), None, "{p}");
            }
        }

        #[test]
        fn bytes_that_are_not_text_still_decode() {
            assert_eq!(decode(b"").as_deref(), Some(""));
            assert_eq!(decode(b"a.txt").as_deref(), Some("a.txt"));
            assert!(decode(b"dsound.dll\x81\xff").is_some_and(|s| s.starts_with("dsound.dll")));
        }

        unsafe extern "system" fn path_len(
            path: *const c_char,
            _mode: *const c_char,
            _allocator: *mut c_void,
            _context: *mut c_void,
        ) -> *mut c_void {
            // SAFETY: the test and the detour pass NUL-terminated strings.
            let len = unsafe { CStr::from_ptr(path) }.count_bytes();
            (len + 1) as *mut c_void
        }

        #[test]
        fn a_refused_open_reaches_the_game_as_an_empty_name() {
            // SAFETY: a function of the hook's own signature stands in for the trampoline.
            unsafe { HKS_IO_FILE_OPEN_HOOK.publish(path_len as *mut c_void) };
            let own = crate::paths::dll_dir().unwrap().join("dsound.dll");
            let own = std::ffi::CString::new(own.to_str().unwrap()).unwrap();
            let call = |p: &CStr, m: &CStr| {
                let null = core::ptr::null_mut();
                // SAFETY: both strings outlive the call; the stand-in reads only the path.
                unsafe { hk_hks_io_file_open(p.as_ptr(), m.as_ptr(), null, null) as usize }
            };
            for mode in [c"w", c"a", c"r+", c"rD"] {
                assert_eq!(call(&own, mode), 1, "{mode:?}");
            }
            assert_eq!(call(&own, c"r"), own.count_bytes() + 1);
            assert_eq!(call(c"bo3p-other.txt", c"w"), 15);
        }

        fn state(name: &[u8]) -> Vec<u64> {
            use game_data::layout::lua;
            let mut words = vec![0u64; 512];
            let state = words.as_mut_ptr() as usize;
            let (stack, string) = (
                words[64..].as_mut_ptr() as usize,
                words[128..].as_mut_ptr() as usize,
            );
            // SAFETY: every write is inside `words`, which is far longer than any part of it.
            let put = |at: usize, b: &[u8]| unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len());
            };
            put(state + lua::STATE_BASE, &stack.to_le_bytes());
            put(state + lua::STATE_TOP, &(stack + 16).to_le_bytes());
            put(stack, &lua::OBJECT_STRING.to_le_bytes());
            put(stack + lua::OBJECT_VALUE, &string.to_le_bytes());
            put(string + lua::STRING_BYTES, name);
            words
        }

        unsafe extern "system" fn seven(_state: *mut c_void) -> i32 {
            7
        }

        #[test]
        fn the_profile_writers_run_only_for_other_files() {
            let dir = crate::paths::dll_dir().unwrap();
            let own = dir.join(r"blackops3patch\x");
            let mut own = state(own.to_str().unwrap().as_bytes());
            let mut other = state(b"bo3p-other.txt");
            for (hook, detour) in [
                (
                    &HKS_PROFILE_MEMORY_STATS_HOOK,
                    hk_hks_profile_memory_stats as HksLuaFn,
                ),
                (
                    &HKS_PROFILE_GRAPH_HEAP_HOOK,
                    hk_hks_profile_graph_heap as HksLuaFn,
                ),
            ] {
                // SAFETY: a function of the hook's own signature stands in for the trampoline.
                unsafe { hook.publish(seven as *mut c_void) };
                // SAFETY: both states outlive the calls; the stand-in reads nothing.
                let (refused, ran) = unsafe {
                    (
                        detour(own.as_mut_ptr().cast()),
                        detour(other.as_mut_ptr().cast()),
                    )
                };
                assert_eq!((refused, ran), (0, 7));
            }
        }
    }
}

#[cfg(test)]
mod tests;
