// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use game_data::layout::{Field, FieldKind};

pub trait Packager {
    fn uint(&mut self, key: &CStr, off: usize) -> bool;
    fn int(&mut self, key: &CStr, off: usize) -> bool;
    fn uchar(&mut self, key: &CStr, off: usize) -> bool;
    fn boolean(&mut self, key: &CStr, off: usize) -> bool;
    fn short(&mut self, key: &CStr, off: usize) -> bool;
    fn u64(&mut self, key: &CStr, off: usize) -> bool;
    fn float(&mut self, key: &CStr, off: usize) -> bool;
    fn xuid(&mut self, key: &CStr, off: usize) -> bool;
    fn string(&mut self, key: &CStr, off: usize, max: i32) -> bool;
    fn glob(&mut self, key: &CStr, off: usize, len: i32) -> bool;
    fn mutable_client_info(&mut self, off: usize) -> bool;
    fn array_start(&mut self, key: &CStr) -> bool;
    fn element(&mut self, expect: bool) -> bool;
    fn byte(&self, off: usize) -> u8;
    fn overflowed(&self) -> u8;
    fn i32_at(&self, off: usize) -> i32 {
        let b = |k: usize| off.checked_add(k).map_or(0, |o| self.byte(o));
        i32::from_le_bytes([b(0), b(1), b(2), b(3)])
    }
    fn u64_at(&self, off: usize) -> u64 {
        u64::from_le_bytes(core::array::from_fn(|k| {
            off.checked_add(k).map_or(0, |o| self.byte(o))
        }))
    }
}

pub fn walk(p: &mut (impl Packager + ?Sized), base: usize, rows: &[Field]) -> bool {
    rows.iter().all(|f| {
        let off = base.wrapping_add(f.off);
        match f.kind {
            FieldKind::Int => p.int(f.key, off),
            FieldKind::Uint => p.uint(f.key, off),
            FieldKind::Uchar => p.uchar(f.key, off),
            FieldKind::Bool => p.boolean(f.key, off),
            FieldKind::Short => p.short(f.key, off),
            FieldKind::U64 => p.u64(f.key, off),
            FieldKind::Float => p.float(f.key, off),
            FieldKind::Xuid => p.xuid(f.key, off),
            FieldKind::String { max } => p.string(f.key, off, max),
            FieldKind::Glob { len } => p.glob(f.key, off, len),
            FieldKind::MutableClientInfo => p.mutable_client_info(off),
        }
    })
}

#[cfg(windows)]
pub(crate) use sys::LivePackager;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::net::msg::LobbyMsgBuf;
    use core::ffi::{c_char, c_void};
    use game_data::addr;
    use game_data::layout::MUTABLE_CLIENT_INFO_SIZE;

    type PkgFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut c_void) -> u8;
    type PkgLenFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut c_void, i32) -> u8;
    type PkgGlobFn =
        unsafe extern "system" fn(*mut c_void, *const c_char, *mut c_void, i32, usize) -> u8;
    type MutableClientInfoFn = unsafe extern "system" fn(*mut c_void, *mut c_void) -> u8;
    type ArrayStartFn = unsafe extern "system" fn(*mut c_void, *const c_char) -> u8;
    type ElementFn = unsafe extern "system" fn(*mut c_void, u8) -> u8;

    pub(crate) struct LivePackager<'a> {
        lm: &'a mut LobbyMsgBuf,
        out: &'a mut [u8],
    }

    impl<'a> LivePackager<'a> {
        pub(crate) fn over(lm: &'a mut LobbyMsgBuf, out: &'a mut [u8]) -> Self {
            Self { lm, out }
        }
        fn lm(&mut self) -> *mut c_void {
            (&raw mut *self.lm).cast()
        }
        /// The address of `width` bytes at `off`, or `None` when they do not fit in the struct.
        fn slot(&mut self, off: usize, width: usize) -> Option<*mut c_void> {
            let end = off.checked_add(width)?;
            let s = self.out.get_mut(off..end)?;
            Some(s.as_mut_ptr().cast())
        }
        fn len_slot(&mut self, off: usize, len: i32) -> Option<(*mut c_void, usize)> {
            let width = usize::try_from(len).ok()?;
            Some((self.slot(off, width)?, width))
        }
        fn call(&mut self, rva: game_data::Rva, key: &CStr, off: usize, width: usize) -> bool {
            let Some(slot) = self.slot(off, width) else {
                return false;
            };
            // SAFETY: callers pass `bool(LobbyMsg*, const char*, T*)`, `width == size_of::<T>()`.
            match unsafe { game_fn::<PkgFn>(rva) } {
                // SAFETY: the slot lies inside our struct (checked above).
                Some(f) => unsafe { f(self.lm(), key.as_ptr(), slot) != 0 },
                None => false,
            }
        }
        fn call_len(&mut self, rva: game_data::Rva, key: &CStr, off: usize, len: i32) -> bool {
            let Some((slot, _)) = self.len_slot(off, len) else {
                return false;
            };
            // SAFETY: String is `bool(LobbyMsg*, const char*, char*, int)`.
            match unsafe { game_fn::<PkgLenFn>(rva) } {
                // SAFETY: the slot lies inside our struct (checked above).
                Some(f) => unsafe { f(self.lm(), key.as_ptr(), slot, len) != 0 },
                None => false,
            }
        }
    }

    impl Packager for LivePackager<'_> {
        fn uint(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_UINT, key, off, size_of::<u32>())
        }
        fn int(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_INT, key, off, size_of::<i32>())
        }
        fn uchar(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_UCHAR, key, off, size_of::<u8>())
        }
        fn boolean(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_BOOL, key, off, size_of::<bool>())
        }
        fn short(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_SHORT, key, off, size_of::<i16>())
        }
        fn u64(&mut self, key: &CStr, off: usize) -> bool {
            self.call(
                addr::LOBBY_MSG_RW_PACKAGE_UINT64,
                key,
                off,
                size_of::<u64>(),
            )
        }
        fn float(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_FLOAT, key, off, size_of::<f32>())
        }
        fn xuid(&mut self, key: &CStr, off: usize) -> bool {
            self.call(addr::LOBBY_MSG_RW_PACKAGE_XUID, key, off, size_of::<u64>())
        }
        fn string(&mut self, key: &CStr, off: usize, max: i32) -> bool {
            self.call_len(addr::LOBBY_MSG_RW_PACKAGE_STRING, key, off, max)
        }
        fn glob(&mut self, key: &CStr, off: usize, len: i32) -> bool {
            let Some((slot, width)) = self.len_slot(off, len) else {
                return false;
            };
            // SAFETY: the address has the signature `PkgGlobFn`.
            match unsafe { game_fn::<PkgGlobFn>(addr::LOBBY_MSG_RW_PACKAGE_GLOB) } {
                // SAFETY: the slot lies inside our struct and that is the size we pass.
                Some(f) => unsafe { f(self.lm(), key.as_ptr(), slot, len, width) != 0 },
                None => false,
            }
        }
        fn mutable_client_info(&mut self, off: usize) -> bool {
            let Some(slot) = self.slot(off, MUTABLE_CLIENT_INFO_SIZE) else {
                return false;
            };
            // SAFETY: MSG_MUTABLE_CLIENT_INFO_PACKAGE is `bool(void* out, LobbyMsg*)`.
            match unsafe { game_fn::<MutableClientInfoFn>(addr::MSG_MUTABLE_CLIENT_INFO_PACKAGE) } {
                // SAFETY: it writes at most MUTABLE_CLIENT_INFO_SIZE bytes, inside our struct.
                Some(f) => unsafe { f(slot, self.lm()) != 0 },
                None => false,
            }
        }
        fn array_start(&mut self, key: &CStr) -> bool {
            // SAFETY: ARRAY_START is `bool(LobbyMsg*, const char*)`.
            match unsafe { game_fn::<ArrayStartFn>(addr::LOBBY_MSG_RW_PACKAGE_ARRAY_START) } {
                // SAFETY: the LobbyMsg this packager was built over.
                Some(f) => unsafe { f(self.lm(), key.as_ptr()) != 0 },
                None => false,
            }
        }
        fn element(&mut self, expect: bool) -> bool {
            // SAFETY: ELEMENT is `bool(LobbyMsg*, bool)`.
            match unsafe { game_fn::<ElementFn>(addr::LOBBY_MSG_RW_PACKAGE_ELEMENT) } {
                // SAFETY: the LobbyMsg this packager was built over.
                Some(f) => unsafe { f(self.lm(), u8::from(expect)) != 0 },
                None => false,
            }
        }
        fn byte(&self, off: usize) -> u8 {
            self.out.get(off).copied().unwrap_or(0)
        }
        fn overflowed(&self) -> u8 {
            self.lm.overflowed()
        }
    }
}
