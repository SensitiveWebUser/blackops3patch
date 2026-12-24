// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use game_data::layout::{LOBBY_MSG_PAYLOAD_EXTENT, LobbyMsg, MsgT};

pub type LobbyMsgFn = unsafe extern "system" fn(i32, *const c_void, u64, *mut c_void);

pub const MSG_T_SIZE: usize = size_of::<MsgT>();
pub const LOBBY_MSG_SIZE: usize = size_of::<LobbyMsg>();

pub const OFF_OVERFLOWED: usize = offset_of!(MsgT, overflowed);
pub const OFF_DATA: usize = offset_of!(MsgT, data);
pub const OFF_MAXSIZE: usize = offset_of!(MsgT, maxsize);
pub const OFF_CURSIZE: usize = offset_of!(MsgT, cursize);
pub const OFF_READCOUNT: usize = offset_of!(MsgT, readcount);
pub const OFF_SPLIT_SIZE: usize = offset_of!(MsgT, split_size);
pub const OFF_MSG_TYPE: usize = offset_of!(LobbyMsg, msg_type);
pub const OFF_PACKAGE_TYPE: usize = offset_of!(LobbyMsg, package_type);

const _: () = assert!(LOBBY_MSG_PAYLOAD_EXTENT <= LOBBY_MSG_SIZE);

pub const fn is_read_package(package_type: i32) -> bool {
    package_type == game_data::layout::PACKAGE_TYPE_READ
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsgBuf(pub [u8; MSG_T_SIZE]);

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LobbyMsgBuf(pub [u8; LOBBY_MSG_SIZE]);

const _: () = assert!(core::mem::size_of::<MsgBuf>() == MSG_T_SIZE);
const _: () = assert!(core::mem::align_of::<MsgBuf>() == 8);
const _: () = assert!(core::mem::size_of::<LobbyMsgBuf>() == LOBBY_MSG_SIZE);
const _: () = assert!(core::mem::align_of::<LobbyMsgBuf>() == 8);

fn chunk<const N: usize>(b: &[u8], off: usize) -> Option<[u8; N]> {
    b.get(off..)?.first_chunk::<N>().copied()
}

fn le_u32(b: &[u8], off: usize) -> u32 {
    chunk(b, off).map_or(0, u32::from_le_bytes)
}

fn le_u64(b: &[u8], off: usize) -> u64 {
    chunk(b, off).map_or(0, u64::from_le_bytes)
}

impl MsgBuf {
    pub const fn zeroed() -> Self {
        Self([0; MSG_T_SIZE])
    }

    pub fn copy_from(bytes: &[u8]) -> Option<Self> {
        bytes.first_chunk::<MSG_T_SIZE>().copied().map(Self)
    }

    pub fn overflowed(&self) -> u8 {
        self.0.get(OFF_OVERFLOWED).copied().unwrap_or(0)
    }
    pub fn data(&self) -> u64 {
        le_u64(&self.0, OFF_DATA)
    }
    #[cfg(test)]
    pub fn maxsize(&self) -> u32 {
        le_u32(&self.0, OFF_MAXSIZE)
    }
    pub fn cursize(&self) -> u32 {
        le_u32(&self.0, OFF_CURSIZE)
    }
    pub fn split_size(&self) -> u32 {
        le_u32(&self.0, OFF_SPLIT_SIZE)
    }
    pub fn readcount(&self) -> u32 {
        le_u32(&self.0, OFF_READCOUNT)
    }
    pub fn unread(&self) -> u32 {
        self.cursize().wrapping_sub(self.readcount())
    }
}

impl LobbyMsgBuf {
    pub const fn zeroed() -> Self {
        Self([0; LOBBY_MSG_SIZE])
    }
    pub fn msg_type(&self) -> i32 {
        le_u32(&self.0, OFF_MSG_TYPE).cast_signed()
    }
    #[cfg(test)]
    pub fn package_type(&self) -> i32 {
        le_u32(&self.0, OFF_PACKAGE_TYPE).cast_signed()
    }
    #[cfg(test)]
    pub fn overflowed(&self) -> u8 {
        self.0.get(OFF_OVERFLOWED).copied().unwrap_or(0)
    }
    pub fn with_payload(payload: &[u8; LOBBY_MSG_PAYLOAD_EXTENT]) -> Self {
        let mut lm = Self::zeroed();
        if let Some(head) = lm.0.get_mut(..LOBBY_MSG_PAYLOAD_EXTENT) {
            head.copy_from_slice(payload);
        }
        lm
    }
}

/// # Safety
/// `lm` must point to at least `LOBBY_MSG_PAYLOAD_EXTENT` readable bytes.
pub unsafe fn read_payload(lm: *const c_void) -> [u8; LOBBY_MSG_PAYLOAD_EXTENT] {
    let mut copy = [0u8; LOBBY_MSG_PAYLOAD_EXTENT];
    // SAFETY: the caller guarantees `lm` has that many readable bytes; `copy` is ours.
    unsafe {
        core::ptr::copy_nonoverlapping(
            lm.cast::<u8>(),
            copy.as_mut_ptr(),
            LOBBY_MSG_PAYLOAD_EXTENT,
        );
    }
    copy
}

/// Runs `parse` over a copy of the dispatcher's `lm`, writing into an `N`-byte struct, so the
/// game's read position is untouched. `None` for a null `lm`.
#[cfg(windows)]
pub(crate) fn parse_copy<const N: usize, T>(
    lm: *const c_void,
    parse: impl FnOnce(&mut crate::net::info_response::LivePackager<'_>) -> Option<T>,
) -> Option<T> {
    if lm.is_null() {
        return None;
    }
    // SAFETY: a non-null `lm` is the dispatcher's LobbyMsg, whose fields end at the extent.
    let mut copy = LobbyMsgBuf::with_payload(&unsafe { read_payload(lm) });
    let mut out = [0u8; N];
    let mut p = crate::net::info_response::LivePackager::over(&mut copy, &mut out);
    parse(&mut p)
}

pub fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    chunk(b, off).map(u16::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(over: u8, data: u64, cursize: u32, readcount: u32, maxsize: u32) -> Vec<u8> {
        let mut b = vec![0u8; 0x40];
        b[0] = over;
        b[8..16].copy_from_slice(&data.to_le_bytes());
        b[0x18..0x1C].copy_from_slice(&maxsize.to_le_bytes());
        b[0x1C..0x20].copy_from_slice(&cursize.to_le_bytes());
        b[0x24..0x28].copy_from_slice(&readcount.to_le_bytes());
        b
    }

    #[test]
    fn msg_fields_are_read_at_the_game_offsets() {
        let b = header(0x31, 0x1122_3344_5566_7788, 0x40, 0x10, 0x99);
        let m = MsgBuf::copy_from(&b).unwrap();
        assert_eq!(m.overflowed(), 0x31);
        assert_eq!(m.data(), 0x1122_3344_5566_7788);
        assert_eq!(m.maxsize(), 0x99);
        assert_eq!(m.cursize(), 0x40);
        assert_eq!(m.readcount(), 0x10);
        assert_eq!(m.unread(), 0x30);
    }

    #[test]
    fn unread_wraps_as_unsigned() {
        let m = MsgBuf::copy_from(&header(0, 0, 1, 2, 0)).unwrap();
        assert_eq!(m.unread(), u32::MAX);
    }

    #[test]
    fn copy_from_rejects_short_input() {
        assert!(MsgBuf::copy_from(&[0u8; MSG_T_SIZE - 1]).is_none());
        assert!(MsgBuf::copy_from(&[]).is_none());
        assert!(MsgBuf::copy_from(&[0u8; MSG_T_SIZE]).is_some());
    }

    #[test]
    fn lobby_msg_type_is_read_at_its_offset() {
        let mut lm = LobbyMsgBuf::zeroed();
        lm.0[OFF_MSG_TYPE..OFF_MSG_TYPE + 4].copy_from_slice(&(-2i32).to_le_bytes());
        assert_eq!(lm.msg_type(), -2);
    }

    #[test]
    fn reading_is_true_only_for_package_type_2() {
        assert!(is_read_package(2));
        for other in [0, 1, 3, -1, -2, 0x102, i32::MIN, i32::MAX] {
            assert!(!is_read_package(other), "{other}");
        }
        let mut lm = LobbyMsgBuf::zeroed();
        assert!(!is_read_package(lm.package_type()));
        lm.0[OFF_PACKAGE_TYPE..OFF_PACKAGE_TYPE + 4].copy_from_slice(&2i32.to_le_bytes());
        assert!(is_read_package(lm.package_type()));
        let mut other = LobbyMsgBuf([0xFF; LOBBY_MSG_SIZE]);
        other.0[OFF_PACKAGE_TYPE..OFF_PACKAGE_TYPE + 4].copy_from_slice(&2i32.to_le_bytes());
        assert!(is_read_package(other.package_type()));
        lm.0[OFF_PACKAGE_TYPE..OFF_PACKAGE_TYPE + 4].copy_from_slice(&1i32.to_le_bytes());
        assert!(!is_read_package(lm.package_type()));
    }

    #[test]
    fn payload_copy_is_the_fields_with_zero_padding() {
        let mut src = LobbyMsgBuf([0xAB; LOBBY_MSG_SIZE]);
        src.0[OFF_MSG_TYPE..OFF_MSG_TYPE + 4].copy_from_slice(&7i32.to_le_bytes());
        // SAFETY: `src` has LOBBY_MSG_SIZE >= LOBBY_MSG_PAYLOAD_EXTENT bytes.
        let payload = unsafe { read_payload((&raw const src).cast()) };
        assert_eq!(payload[..], src.0[..LOBBY_MSG_PAYLOAD_EXTENT]);
        let lm = LobbyMsgBuf::with_payload(&payload);
        assert_eq!(lm.msg_type(), 7);
        assert_eq!(
            lm.0[..LOBBY_MSG_PAYLOAD_EXTENT],
            src.0[..LOBBY_MSG_PAYLOAD_EXTENT]
        );
        assert!(lm.0[LOBBY_MSG_PAYLOAD_EXTENT..].iter().all(|&b| b == 0));
    }

    #[test]
    fn typed_reads_reject_out_of_range() {
        let b = [1u8, 2, 3, 4, 5];
        assert_eq!(read_u16(&b, 3), Some(0x0504));
        assert_eq!(read_u16(&b, 4), None);
        assert_eq!(read_u16(&b, usize::MAX), None);
        assert_eq!(read_u16(&b, 5), None);
        assert_eq!(read_u16(&b, 6), None);
        assert_eq!(read_u16(&[0u8; 2], 0), Some(0));
    }

    proptest::proptest! {
        #[test]
        fn typed_reads_match_explicit_bounds(b in proptest::collection::vec(proptest::num::u8::ANY, 0..16), off in 0usize..20) {
            let fits = |n: usize| off + n <= b.len();
            proptest::prop_assert_eq!(read_u16(&b, off).is_some(), fits(2));
            if fits(2) {
                proptest::prop_assert_eq!(read_u16(&b, off), Some(u16::from_le_bytes([b[off], b[off + 1]])));
            }
        }
    }
}
