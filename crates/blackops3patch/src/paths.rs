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

/// `None` rather than the working directory: for files the DLL deletes or writes on its own
/// initiative, which must never land wherever the process happens to run.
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

#[cfg(windows)]
mod sys {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use windows_sys::Win32::Foundation::HMODULE;
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW, GetModuleHandleW,
    };

    const LONG_PATH_MAX: usize = 32_768;

    fn module_file_name(module: HMODULE) -> Option<PathBuf> {
        let mut cap = 260usize;
        while cap <= LONG_PATH_MAX {
            let mut buf = vec![0u16; cap];
            let n = u32::try_from(cap).ok()?;
            // SAFETY: `buf` holds `n` UTF-16 units; `module` is null (the exe) or a loaded module.
            let got = unsafe { GetModuleFileNameW(module, buf.as_mut_ptr(), n) } as usize;
            if got == 0 {
                return None;
            }
            if got < cap {
                buf.truncate(got);
                return Some(PathBuf::from(OsString::from_wide(&buf)));
            }
            cap = cap.saturating_mul(2);
        }
        None
    }

    pub fn own_module_path() -> Option<PathBuf> {
        static ANCHOR: u8 = 0;
        let mut module: HMODULE = core::ptr::null_mut();
        // SAFETY: FROM_ADDRESS takes our own static; UNCHANGED_REFCOUNT needs no release.
        let ok = unsafe {
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                (&raw const ANCHOR).cast(),
                &mut module,
            )
        };
        if ok == 0 {
            return None;
        }
        module_file_name(module)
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
        let base = std::env::temp_dir().join(format!("bo3p-paths-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = data_dir_in(Some(&base));
        assert!(create_dir_at(&dir));
        assert!(dir.is_dir());
        assert!(create_dir_at(&dir), "an existing folder is fine");
        assert!(!create_dir_at(&base.join("missing").join("blackops3patch")));
        let squat = base.join("squat");
        std::fs::write(&squat, b"").unwrap();
        assert!(!create_dir_at(&squat));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
