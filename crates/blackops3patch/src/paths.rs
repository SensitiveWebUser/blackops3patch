// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn parent_dir(module_path: &Path) -> Option<PathBuf> {
    module_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
}

/// The last part of a path. Write only this to a log, never the whole path.
pub fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|b| matches!(b, b'\\' | b'/')) {
        Some(i) => path.get(i.saturating_add(1)..).unwrap_or(&[]),
        None => path,
    }
}

pub fn dll_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| sys::own_module_path().and_then(|p| parent_dir(&p)))
        .as_deref()
}

pub fn data_dir_in(dll_dir: Option<&Path>) -> PathBuf {
    dll_dir.map_or_else(
        || PathBuf::from(contracts::files::DATA_DIR),
        contracts::files::data_dir,
    )
}

pub fn data_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| data_dir_in(dll_dir()))
}

/// `None` when the DLL's folder is unknown. Use it for files the DLL writes or deletes by itself.
pub fn known_data_dir() -> Option<&'static Path> {
    dll_dir().map(|_| data_dir())
}

pub fn create_dir_at(dir: &Path) -> bool {
    std::fs::create_dir(dir).is_ok() || dir.is_dir()
}

pub fn create_data_dir() -> bool {
    create_dir_at(data_dir())
}

pub fn exe_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| sys::exe_path().and_then(|p| parent_dir(&p)))
        .as_deref()
}

#[cfg(any(windows, test))]
const LONG_PATH_MAX: usize = 32_768;

/// `get` fills the buffer and returns the length: 0 when it failed, the buffer's own when it is too
/// small.
#[cfg(any(windows, test))]
fn read_path(get: impl Fn(&mut [u16]) -> usize) -> Option<Vec<u16>> {
    let mut buf = vec![0u16; 260];
    loop {
        let cap = buf.len();
        match get(&mut buf) {
            0 => return None,
            got if got < cap => {
                buf.truncate(got);
                return Some(buf);
            }
            _ if cap >= LONG_PATH_MAX => return None,
            _ => buf.resize(cap.saturating_mul(2).min(LONG_PATH_MAX), 0),
        }
    }
}

#[cfg(windows)]
mod sys {
    use core::ffi::CStr;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleA, GetModuleHandleExW, GetModuleHandleW, GetProcAddress,
    };

    pub fn module_file_name(module: HMODULE) -> Option<PathBuf> {
        let path = super::read_path(|buf| {
            let n = u32::try_from(buf.len()).unwrap_or(0);
            // SAFETY: `buf` holds `n` UTF-16 units; `module` is null (the exe) or a loaded module.
            unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), n) as usize }
        })?;
        Some(PathBuf::from(OsString::from_wide(&path)))
    }

    pub fn module_at(addr: usize) -> Option<HMODULE> {
        let mut module: HMODULE = core::ptr::null_mut();
        // SAFETY: FROM_ADDRESS only looks `addr` up; UNCHANGED_REFCOUNT needs no release.
        let ok = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                addr as *const u16,
                &mut module,
            )
        };
        (ok != 0 && !module.is_null()).then_some(module)
    }

    /// 0 for a module that is not loaded or a name it does not export.
    pub fn proc_address(module: &CStr, name: &CStr) -> usize {
        // SAFETY: both strings are NUL-terminated; `m` is a loaded module, checked for null.
        unsafe {
            let m = GetModuleHandleA(module.as_ptr().cast());
            if m.is_null() {
                return 0;
            }
            GetProcAddress(m, name.as_ptr().cast()).map_or(0, |f| f as usize)
        }
    }

    pub fn own_module_path() -> Option<PathBuf> {
        static ANCHOR: u8 = 0;
        module_at(&raw const ANCHOR as usize).and_then(module_file_name)
    }

    pub fn exe_path() -> Option<PathBuf> {
        module_file_name(core::ptr::null_mut())
    }

    pub fn exe_base() -> usize {
        // SAFETY: GetModuleHandleW(NULL) has no preconditions and returns the exe's base.
        unsafe { GetModuleHandleW(core::ptr::null()) as usize }
    }
}

#[cfg(windows)]
pub use sys::exe_base;
#[cfg(all(windows, any(test, feature = "devdump")))]
pub(crate) use sys::module_file_name;
#[cfg(windows)]
pub(crate) use sys::{module_at, proc_address};

#[cfg(not(windows))]
mod sys {
    use std::path::PathBuf;

    pub fn own_module_path() -> Option<PathBuf> {
        None
    }

    pub fn exe_path() -> Option<PathBuf> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parent_dir_is_the_directory_or_none_for_a_bare_name() {
        assert_eq!(
            parent_dir(Path::new("/games/bo/blackops3patch.dll")),
            Some(PathBuf::from("/games/bo"))
        );
        assert_eq!(parent_dir(Path::new("blackops3patch.dll")), None);
        assert_eq!(parent_dir(Path::new("")), None);
    }

    #[test]
    fn a_path_of_any_valid_length_is_read_whole() {
        let read = |len: usize| {
            read_path(|buf| {
                let n = len.min(buf.len());
                buf[..n].fill(7);
                n
            })
        };
        assert_eq!(read(0), None, "a failed call");
        for len in [1, 259, 260, 16_639, 16_640, LONG_PATH_MAX - 1] {
            assert_eq!(read(len), Some(vec![7; len]), "{len}");
        }
        assert_eq!(read(LONG_PATH_MAX), None, "longer than any path");
    }

    #[test]
    fn file_name_table() {
        let long = [b'a'; 300];
        let cases: &[(&[u8], &[u8])] = &[
            (b"x.dll", b"x.dll"),
            (
                b"C:\\Steam\\workshop\\content\\311210\\123\\x.dll",
                b"x.dll",
            ),
            (b"mods/zm_x/bin/x64/x.dll", b"x.dll"),
            (b"mods\\zm_x/x.dll", b"x.dll"),
            (b"..\\..\\x.dll", b"x.dll"),
            (b"\\\\server\\share\\dir\\x.dll", b"x.dll"),
            (b"\\\\?\\C:\\dir\\x.dll", b"x.dll"),
            (b"C:\\dir\\", b""),
            (b"", b""),
            (b"dir/", b""),
            (b"a b.dll", b"a b.dll"),
            (b"/home/jane/.steam/x.dll", b"x.dll"),
            (b"Z:\\home\\jane/mixed\\y.dll", b"y.dll"),
        ];
        for (path, want) in cases {
            assert_eq!(
                file_name(path),
                *want,
                "{:?}",
                path.escape_ascii().to_string()
            );
        }
        let mut p = b"C:\\d\\".to_vec();
        p.extend_from_slice(&long);
        assert_eq!(file_name(&p), &long[..]);
    }

    #[cfg(not(windows))]
    #[test]
    fn off_windows_both_directories_are_unknown() {
        assert_eq!(dll_dir(), None);
        assert_eq!(exe_dir(), None);
        assert_eq!(data_dir(), Path::new("blackops3patch"));
        assert_eq!(known_data_dir(), None);
    }

    #[test]
    fn data_dir_is_the_folder_beside_the_dll_or_relative_without_one() {
        assert_eq!(
            data_dir_in(Some(Path::new("/games/bo"))),
            PathBuf::from("/games/bo/blackops3patch")
        );
        assert_eq!(data_dir_in(None), PathBuf::from("blackops3patch"));
    }

    #[test]
    fn create_dir_at_makes_the_folder_once_and_accepts_an_existing_one() {
        let base = crate::test_dir::TempDir::new("paths-create");
        let dir = data_dir_in(Some(&base));
        assert!(create_dir_at(&dir));
        assert!(dir.is_dir());
        assert!(create_dir_at(&dir), "an existing folder is fine");
        assert!(!create_dir_at(&base.join("missing").join("blackops3patch")));
        let squat = base.join("squat");
        std::fs::write(&squat, b"").unwrap();
        assert!(!create_dir_at(&squat));
    }
}
