// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use game_data::layout::{LOBBY_MSG_PAYLOAD_EXTENT, LobbyMsg, MsgT};
use game_data::memory::bytes_at;

pub type LobbyMsgFn = unsafe extern "system" fn(i32, *const c_void, u64, *mut c_void);

pub const LOBBY_MSG_SIZE: usize = size_of::<LobbyMsg>();

pub const OFF_OVERFLOWED: usize = offset_of!(MsgT, overflowed);
pub const OFF_MSG_TYPE: usize = offset_of!(LobbyMsg, msg_type);
pub const OFF_PACKAGE_TYPE: usize = offset_of!(LobbyMsg, package_type);

const _: () = assert!(LOBBY_MSG_PAYLOAD_EXTENT <= LOBBY_MSG_SIZE);

pub const fn is_read_package(package_type: i32) -> bool {
    package_type == game_data::layout::PACKAGE_TYPE_READ
}

#[repr(C, align(8))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LobbyMsgBuf(pub [u8; LOBBY_MSG_SIZE]);

const _: () = assert!(core::mem::size_of::<LobbyMsgBuf>() == LOBBY_MSG_SIZE);
const _: () = assert!(core::mem::align_of::<LobbyMsgBuf>() == 8);

fn le_u32(b: &[u8], off: usize) -> u32 {
    bytes_at(b, off).map_or(0, u32::from_le_bytes)
}

/// The bytes the reader has left.
pub fn unread(m: &MsgT) -> u32 {
    m.cursize.wrapping_sub(m.readcount)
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
    #[cfg(any(windows, test))]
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

#[cfg(windows)]
#[repr(C, align(8))]
pub(crate) struct Out<const N: usize>(pub(crate) [u8; N]);

/// Runs `parse` over a copy of the dispatcher's `lm`, writing into an `N`-byte struct. The game's
/// read position must not move. `None` for a null `lm`.
///
/// # Safety
/// `lm` is null or the dispatcher's LobbyMsg, readable for the call.
#[cfg(windows)]
pub(crate) unsafe fn parse_copy<const N: usize, T>(
    lm: *const c_void,
    parse: impl FnOnce(&mut crate::net::packager::LivePackager<'_>) -> Option<T>,
) -> Option<T> {
    if lm.is_null() {
        return None;
    }
    // SAFETY: `lm` is a readable LobbyMsg by this function's contract; its fields end at the extent.
    let mut copy = LobbyMsgBuf::with_payload(&unsafe { read_payload(lm) });
    let mut out = Out([0; N]);
    let mut p = crate::net::packager::LivePackager::over(&mut copy, &mut out.0);
    parse(&mut p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unread_wraps_as_unsigned() {
        for (cursize, readcount, want) in [(0x40, 0x10, 0x30), (1, 2, u32::MAX)] {
            let m = MsgT {
                cursize,
                readcount,
                ..MsgT::default()
            };
            assert_eq!(unread(&m), want);
        }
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
}
