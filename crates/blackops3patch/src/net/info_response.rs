// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use game_data::layout::{Field, FieldKind};

use crate::protections::sites::InfoResponseInput;
use crate::protections::{Decision, activity};

const INFO_RESPONSE_CLASSES: [&str; 5] = [
    "info-response-header",
    "info-response-lobby-valid",
    "info-response-lobby-fields",
    "info-response-trailing-data",
    "info-response-extra-lobby",
];

pub fn info_response_class(code: u8) -> Option<&'static str> {
    activity::named(&INFO_RESPONSE_CLASSES, code)
}

use game_data::layout::info_response as resp;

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

// NET-018: Malformed lobby-list responses.
/// 0 = well formed, 1-5 = which check failed. `gate` is asked first; a Block is failure 1.
pub fn info_response_safe(
    p: &mut impl Packager,
    gate: impl FnOnce(&InfoResponseInput) -> Decision,
) -> i32 {
    if gate(&InfoResponseInput) == Decision::Block {
        return 1;
    }
    let ok = walk(p, 0, resp::HEADER);
    if !ok {
        return 1;
    }
    let _ = p.array_start(c"lobbies");
    let mut has_next = p.element(true);
    let mut c = 0usize;
    while has_next && c < resp::LOBBIES {
        let _ = p.array_start(c"lobbies");
        let mut has_next2 = p.element(true);
        let mut i = 0usize;
        let lobby = resp::LOBBY0.wrapping_add(resp::LOBBY_STRIDE.wrapping_mul(c));
        let at = |field: usize| lobby.wrapping_add(field);
        while has_next2 && i < resp::LOBBY_READS {
            if !p.boolean(c"valid", at(resp::IS_VALID)) {
                return 2;
            }
            if p.byte(at(resp::IS_VALID)) == 0 {
                has_next2 = p.element(true);
                i = i.wrapping_add(1);
                continue;
            }
            let ok = walk(p, lobby, resp::LOBBY);
            if !ok {
                return 3;
            }
            has_next2 = p.element(true);
            i = i.wrapping_add(1);
        }
        if has_next2 {
            return 5;
        }
        has_next = p.element(true);
        c = c.wrapping_add(1);
    }
    if has_next || p.overflowed() != 0 {
        return 4;
    }
    0
}

pub fn lobby_hosts(p: &impl Packager) -> [u64; resp::LOBBIES] {
    core::array::from_fn(|c| {
        let at = |field: usize| {
            resp::LOBBY0
                .wrapping_add(resp::LOBBY_STRIDE.wrapping_mul(c))
                .wrapping_add(field)
        };
        if p.byte(at(resp::IS_VALID)) == 0 {
            0
        } else {
            p.u64_at(at(resp::HOST_XUID))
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
        lm: *mut c_void,
        out: &'a mut [u8],
    }

    impl<'a> LivePackager<'a> {
        pub(crate) fn over(lm: &mut LobbyMsgBuf, out: &'a mut [u8]) -> Self {
            Self {
                lm: (lm as *mut LobbyMsgBuf).cast(),
                out,
            }
        }
        /// A slot that does not fit is a failed field, never a write past the struct.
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
                Some(f) => unsafe { f(self.lm, key.as_ptr(), slot) != 0 },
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
                Some(f) => unsafe { f(self.lm, key.as_ptr(), slot, len) != 0 },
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
                Some(f) => unsafe { f(self.lm, key.as_ptr(), slot, len, width) != 0 },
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
                Some(f) => unsafe { f(slot, self.lm) != 0 },
                None => false,
            }
        }
        fn array_start(&mut self, key: &CStr) -> bool {
            // SAFETY: ARRAY_START is `bool(LobbyMsg*, const char*)`.
            match unsafe { game_fn::<ArrayStartFn>(addr::LOBBY_MSG_RW_PACKAGE_ARRAY_START) } {
                // SAFETY: the LobbyMsg this packager was built over.
                Some(f) => unsafe { f(self.lm, key.as_ptr()) != 0 },
                None => false,
            }
        }
        fn element(&mut self, expect: bool) -> bool {
            // SAFETY: ELEMENT is `bool(LobbyMsg*, bool)`.
            match unsafe { game_fn::<ElementFn>(addr::LOBBY_MSG_RW_PACKAGE_ELEMENT) } {
                // SAFETY: as above.
                Some(f) => unsafe { f(self.lm, u8::from(expect)) != 0 },
                None => false,
            }
        }
        fn byte(&self, off: usize) -> u8 {
            self.out.get(off).copied().unwrap_or(0)
        }
        fn overflowed(&self) -> u8 {
            // SAFETY: `lm` is our LobbyMsgBuf; offset 0 is msg_t::overflowed's low byte.
            unsafe { self.lm.cast::<u8>().read() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{Call, FnPackager};
    use std::collections::VecDeque;

    fn script(
        results: &[bool],
        valid: &[u8],
    ) -> FnPackager<Vec<u8>, impl FnMut(Call<'_>, &mut [u8]) -> bool> {
        let mut results: VecDeque<bool> = results.iter().copied().collect();
        let mut valid: VecDeque<u8> = valid.iter().copied().collect();
        FnPackager::new(vec![0; resp::SIZE], move |c, out: &mut [u8]| {
            match c {
                Call::ArrayStart(_) => return true,
                Call::Bool(_, o) => out[o] = valid.pop_front().unwrap_or(0),
                _ => {}
            }
            results.pop_front().expect("script ran out")
        })
    }

    const LOBBY_FIELDS: usize = 9;

    fn open(_: &InfoResponseInput) -> Decision {
        Decision::Continue
    }

    #[test]
    fn info_response_gate_block_takes_existing_drop_path() {
        let mut s = script(&[], &[]);
        assert_eq!(info_response_safe(&mut s, |_| Decision::Block), 1);
        assert!(s.log.is_empty(), "no package call: {:?}", s.log);
    }

    #[test]
    fn info_response_header_failure_is_1() {
        let mut s = script(&[true, false], &[]);
        assert_eq!(info_response_safe(&mut s, open), 1);
        assert_eq!(s.log, vec!["uint \"nonce\" 0x0", "int \"uiscreen\" 0x4"]);
    }

    #[test]
    fn info_response_empty_outer_array_is_0_and_overflow_is_4() {
        let mut s = script(&[true, true, true, false], &[]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let mut s = script(&[true, true, true, false], &[]);
        s.over = 0x31;
        assert_eq!(info_response_safe(&mut s, open), 4);
    }

    #[test]
    fn info_response_writes_lobby_c_for_both_inner_iterations() {
        let mut r = vec![true, true, true];
        r.push(true);
        for _c in 0..2 {
            r.push(true);
            for _i in 0..2 {
                r.push(true);
                r.push(true);
            }
        }
        let mut s = script(&r, &[0, 0, 0, 0]);
        assert_eq!(info_response_safe(&mut s, open), 5);
        let valid_offsets: Vec<_> = s.log.iter().filter(|l| l.starts_with("bool")).collect();
        assert_eq!(
            valid_offsets,
            vec!["bool \"valid\" 0x10", "bool \"valid\" 0x10"]
        );
        assert!(
            s.log
                .iter()
                .filter(|l| l.starts_with("element"))
                .all(|l| l == "element true")
        );
    }

    #[test]
    fn every_info_response_slot_fits_resp_size() {
        let mut r = vec![true, true, true, true];
        for c in 0..2 {
            r.push(true);
            for i in 0..2 {
                r.push(true);
                r.extend([true; LOBBY_FIELDS]);
                r.push(i == 0);
            }
            r.push(c == 0);
        }
        let mut s = script(&r, &[1, 1, 1, 1]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let end = |line: &String| -> Option<usize> {
            let mut it = line.split(' ');
            let kind = it.next()?;
            let off = usize::from_str_radix(it.nth(1)?.strip_prefix("0x")?, 16).ok()?;
            let width = match kind {
                "uint" | "int" => 4,
                "uchar" | "bool" => 1,
                "xuid" | "u64" => 8,
                "string" | "glob" => it.next()?.parse().ok()?,
                _ => return None,
            };
            Some(off + width)
        };
        let ends: Vec<usize> = s.log.iter().filter_map(end).collect();
        assert_eq!(ends.len(), 3 + 4 * (1 + LOBBY_FIELDS), "{:?}", s.log);
        let max = ends.into_iter().max().unwrap();
        assert!(max <= resp::SIZE, "{max:#x}");
        assert_eq!(
            max,
            resp::LOBBY0 + resp::LOBBY_STRIDE + resp::UGC_VERSION + 4
        );
    }

    #[test]
    fn info_response_well_formed_two_lobbies_is_0() {
        let mut r = vec![true, true, true, true, true, true];
        r.extend([true; LOBBY_FIELDS]);
        r.extend([false, true, false, false]);
        let mut s = script(&r, &[1]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        assert!(s.log.contains(&"xuid \"hostxuid\" 0x18".to_string()));
        assert!(s.log.contains(&"string \"hostname\" 0x20 32".to_string()));
        assert!(s.log.contains(&"int \"networkmode\" 0x80".to_string()));
        assert!(s.log.contains(&"int \"mainmode\" 0x84".to_string()));
        assert!(s.log.contains(&"glob \"secid\" 0x40 8".to_string()));
        assert!(s.log.contains(&"glob \"seckey\" 0x48 16".to_string()));
        assert!(s.log.contains(&"glob \"addrbuff\" 0x59 37".to_string()));
        assert!(s.log.contains(&"string \"ugcName\" 0x88 32".to_string()));
        assert!(s.log.contains(&"uint \"ugcVersion\" 0xa8".to_string()));
    }

    #[test]
    fn info_response_second_lobby_slot_is_used_for_c_1() {
        let mut r = vec![true, true, true, true];
        r.extend([true, true, false]);
        r.push(true);
        r.extend([true, true, false]);
        r.push(false);
        let mut s = script(&r, &[0, 0]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let v: Vec<_> = s
            .log
            .iter()
            .filter(|l| l.starts_with("bool"))
            .cloned()
            .collect();
        assert_eq!(v, vec!["bool \"valid\" 0x10", "bool \"valid\" 0xb0"]);
    }

    #[test]
    fn only_a_valid_lobby_names_its_host() {
        let mut p = FnPackager::new(vec![0; resp::SIZE], |_, _: &mut [u8]| false);
        for (c, valid) in [(0, 0), (1, 1)] {
            let lobby = resp::LOBBY0 + c * resp::LOBBY_STRIDE;
            p.out[lobby + resp::IS_VALID] = valid;
            p.out[lobby + resp::HOST_XUID] = 0x40 + c as u8;
        }
        assert_eq!(lobby_hosts(&p), [0, 0x41]);
    }

    #[test]
    fn info_response_field_failures() {
        let mut s = script(&[true, true, true, true, true, false], &[1]);
        assert_eq!(info_response_safe(&mut s, open), 2);
        let mut r = vec![true, true, true, true, true, true];
        r.extend([true, true, true, false]);
        let mut s = script(&r, &[1]);
        assert_eq!(info_response_safe(&mut s, open), 3);
        let r = vec![true, true, true, true, false, true, false, true];
        let mut s = script(&r, &[]);
        assert_eq!(info_response_safe(&mut s, open), 4);
    }

    proptest::proptest! {
        #[test]
        fn info_response_safe_never_panics(
            results in proptest::collection::vec(proptest::bool::ANY, 0..256),
            resp in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
            over: u8,
        ) {
            let mut bits = results.into_iter();
            let mut p = FnPackager::new(resp, move |_, _: &mut [u8]| bits.next().unwrap_or(false));
            p.over = over;
            let r = info_response_safe(&mut p, open);
            proptest::prop_assert!((0..=5).contains(&r));
        }
    }
}
