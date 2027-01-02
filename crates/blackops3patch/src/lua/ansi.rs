// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const CP_UTF8: u32 = 65001;
pub const WC_ERR_INVALID_CHARS: u32 = 0x80;
pub const WC_NO_BEST_FIT_CHARS: u32 = 0x400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NarrowFlags {
    pub flags: u32,
    pub check_default: bool,
}

pub fn narrow_flags(acp: u32) -> NarrowFlags {
    if acp == CP_UTF8 {
        NarrowFlags {
            flags: WC_ERR_INVALID_CHARS,
            check_default: false,
        }
    } else {
        NarrowFlags {
            flags: WC_NO_BEST_FIT_CHARS,
            check_default: true,
        }
    }
}

/// Whether the narrowed bytes read back as `original`. Never pass on bytes that do not.
pub fn round_trips(original: &str, back: Option<&str>) -> bool {
    back == Some(original)
}

#[cfg(windows)]
pub use sys::{ansi_to_string, file_path_to_string, string_to_ansi};

#[cfg(windows)]
mod sys {
    use super::{narrow_flags, round_trips};
    use windows_sys::Win32::Globalization::{
        self as win, CP_ACP, CP_OEMCP, GetACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar,
        WideCharToMultiByte,
    };

    use windows_sys::Win32::Storage::FileSystem::AreFileApisANSI;

    const _: () = assert!(super::CP_UTF8 == win::CP_UTF8);
    const _: () = assert!(super::WC_ERR_INVALID_CHARS == win::WC_ERR_INVALID_CHARS);
    const _: () = assert!(super::WC_NO_BEST_FIT_CHARS == win::WC_NO_BEST_FIT_CHARS);

    pub fn ansi_to_string(bytes: &[u8]) -> Option<String> {
        let len = i32::try_from(bytes.len()).ok().filter(|&n| n > 0)?;
        // SAFETY: `bytes` is readable for `len` bytes; a null output asks for the size.
        let need = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                bytes.as_ptr(),
                len,
                core::ptr::null_mut(),
                0,
            )
        };
        let mut wide = vec![0u16; usize::try_from(need).ok().filter(|&n| n > 0)?];
        // SAFETY: `bytes` is readable for `len` bytes and `wide` is writable for `need` units.
        let got = unsafe {
            MultiByteToWideChar(
                CP_ACP,
                MB_ERR_INVALID_CHARS,
                bytes.as_ptr(),
                len,
                wide.as_mut_ptr(),
                need,
            )
        };
        wide.truncate(usize::try_from(got).ok()?);
        String::from_utf16(&wide).ok()
    }

    /// The name the C runtime opens for `bytes`: bytes that are no text are kept, not refused.
    pub fn file_path_to_string(bytes: &[u8]) -> Option<String> {
        // SAFETY: no arguments.
        let ansi = unsafe { AreFileApisANSI() } != 0;
        decode_path(if ansi { CP_ACP } else { CP_OEMCP }, bytes)
    }

    pub(super) fn decode_path(page: u32, bytes: &[u8]) -> Option<String> {
        if bytes.is_empty() {
            return Some(String::new());
        }
        let len = i32::try_from(bytes.len()).ok()?;
        let mut wide = vec![0u16; bytes.len().checked_mul(2)?];
        let cap = i32::try_from(wide.len()).ok()?;
        // SAFETY: `bytes` is readable for `len` bytes and `wide` writable for `cap` units.
        let got =
            unsafe { MultiByteToWideChar(page, 0, bytes.as_ptr(), len, wide.as_mut_ptr(), cap) };
        let got = usize::try_from(got).ok().filter(|&n| n > 0)?;
        Some(String::from_utf16_lossy(wide.get(..got)?))
    }

    pub fn string_to_ansi(s: &str) -> Option<Vec<u8>> {
        let wide: Vec<u16> = s.encode_utf16().collect();
        if wide.is_empty() || wide.contains(&0) {
            return None;
        }
        let len = i32::try_from(wide.len()).ok()?;
        // SAFETY: no arguments.
        let mode = narrow_flags(unsafe { GetACP() });
        let mut lossy = 0i32;
        let used: *mut i32 = if mode.check_default {
            &mut lossy
        } else {
            core::ptr::null_mut()
        };
        // SAFETY: `wide` is readable for `len` units; `used` is null or `lossy`.
        let need = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                mode.flags,
                wide.as_ptr(),
                len,
                core::ptr::null_mut(),
                0,
                core::ptr::null(),
                used,
            )
        };
        if lossy != 0 {
            return None;
        }
        let mut out = vec![0u8; usize::try_from(need).ok().filter(|&n| n > 0)?];
        // SAFETY: `wide` holds `len` units and `out` `need` bytes; `used` is null or `lossy`.
        let got = unsafe {
            WideCharToMultiByte(
                CP_ACP,
                mode.flags,
                wide.as_ptr(),
                len,
                out.as_mut_ptr(),
                need,
                core::ptr::null(),
                used,
            )
        };
        if lossy != 0 {
            return None;
        }
        out.truncate(usize::try_from(got).ok()?);
        round_trips(s, ansi_to_string(&out).as_deref()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_flags_avoid_what_a_utf8_code_page_rejects() {
        for (acp, flags, check_default) in [
            (1252, WC_NO_BEST_FIT_CHARS, true),
            (932, WC_NO_BEST_FIT_CHARS, true),
            (CP_UTF8, WC_ERR_INVALID_CHARS, false),
        ] {
            let want = NarrowFlags {
                flags,
                check_default,
            };
            assert_eq!(narrow_flags(acp), want, "{acp}");
        }
    }

    #[test]
    fn round_trips_only_when_the_text_comes_back_the_same() {
        assert!(round_trips("C:\\G\\x.dll", Some("C:\\G\\x.dll")));
        assert!(!round_trips("C:\\G\\\u{e9}.dll", Some("C:\\G\\e.dll")));
        assert!(!round_trips("C:\\G\\x.dll", None));
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_is_no_text_is_still_a_path() {
        assert_eq!(file_path_to_string(b"").as_deref(), Some(""));
        assert_eq!(file_path_to_string(b"a.txt").as_deref(), Some("a.txt"));
        for page in [CP_UTF8, 1252, 932] {
            let path = sys::decode_path(page, b"dsound.dll\x81\xff");
            assert!(path.is_some_and(|p| p.starts_with("dsound.dll")), "{page}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn string_to_ansi_gives_the_exact_form_or_nothing() {
        use windows_sys::Win32::Globalization::GetACP;
        assert_eq!(
            string_to_ansi("C:\\m\\x.dll").as_deref(),
            Some(&b"C:\\m\\x.dll"[..])
        );
        assert_eq!(string_to_ansi(""), None);
        assert_eq!(string_to_ansi("C:\\m\0x.dll"), None);
        // SAFETY: no arguments.
        if unsafe { GetACP() } == 1252 {
            assert_eq!(
                string_to_ansi("\u{e9}.dll").as_deref(),
                Some(&b"\xE9.dll"[..])
            );
            for inexact in ["C:\\m\\\u{4e2d}.dll", "C:\\m\\\u{ff21}.dll"] {
                assert_eq!(string_to_ansi(inexact), None, "{inexact:?}");
            }
        }
    }
}
