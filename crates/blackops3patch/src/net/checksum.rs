// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::GameNet;
use crate::hooks::Hook;
use crate::protections::{Telemetry, activity};

/// Payload length without the trailing checksum word when it matches, else -1.
/// LOAD-BEARING: the game's original is never called.
pub fn verify_packet_checksum(payload: &[u8], g: &impl GameNet) -> i64 {
    verify_with(payload, |body| g.sys_checksum(body))
}

const CHECKSUM_CLASSES: [&str; 2] = ["checksum-short-packet", "checksum-mismatch"];
const SHORT: u8 = 0;
const MISMATCH: u8 = 1;

pub fn checksum_class(code: u8) -> Option<&'static str> {
    activity::named(&CHECKSUM_CLASSES, code)
}

#[inline]
pub fn report_checksum(len: usize, got: i64, t: &impl Telemetry) {
    let reason = if len < 2 { SHORT } else { MISMATCH };
    activity::NET_003.count(activity::verdict(got >= 0, reason), t);
}

fn verify_with(payload: &[u8], sys_checksum: impl FnOnce(&[u8]) -> u16) -> i64 {
    let Some(body_len) = payload.len().checked_sub(2) else {
        return -1;
    };
    let (Some(body), Some(wire)) = (
        payload.get(..body_len),
        super::msg::read_u16(payload, body_len),
    ) else {
        return -1;
    };
    if wire == sys_checksum(body) {
        i64::try_from(body_len).unwrap_or(-1)
    } else {
        -1
    }
}

pub type VerifyPacketChecksumFn = unsafe extern "system" fn(*const u8, i32) -> i64;
pub type SysChecksumFn = unsafe extern "system" fn(*const u8, i32) -> u16;

pub static VERIFY_PACKET_CHECKSUM: Hook<VerifyPacketChecksumFn> = Hook::new(
    "hkSys_VerifyPacketChecksum",
    game_data::addr::SYS_VERIFY_PACKET_CHECKSUM,
)
.protective();

#[cfg(windows)]
pub use sys::hk_sys_verify_packet_checksum;

#[cfg(windows)]
mod sys {
    use super::*;

    // NET-003: Game packets with a bad checksum or under 2 bytes.
    pub unsafe extern "system" fn hk_sys_verify_packet_checksum(
        payload: *const u8,
        payload_len: i32,
    ) -> i64 {
        let len = usize::try_from(payload_len).unwrap_or(0);
        let bytes: &[u8] = if payload.is_null() || len == 0 {
            &[]
        } else {
            // SAFETY: the game's receive buffer and the length it received into it.
            unsafe { core::slice::from_raw_parts(payload, len) }
        };
        let got = verify_packet_checksum(bytes, &super::super::live::LiveGame);
        report_checksum(bytes.len(), got, &crate::protections::LiveTelemetry);
        got
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    fn packet(len: usize, wire: u16) -> Vec<u8> {
        let mut p = vec![0xAAu8; len];
        if len >= 2 {
            p[len - 2..].copy_from_slice(&wire.to_le_bytes());
        }
        p
    }

    #[test]
    fn checksum_framing_rows() {
        type Row = (u16, u16, usize, i64);
        #[rustfmt::skip]
        let rows: &[Row] = &[
            (0x1234, 0x1234, 10, 8),
            (0x1234, 0x1235, 10, -1),
            (0x1234, 0x444c, 10, -1),
            (0x0000, 0x0000, 2, 0),
            (0x1234, 0x1234, 4, 2),
        ];
        for &(sys, wire, len, want) in rows {
            let got = verify_packet_checksum(&packet(len, wire), &G { sys });
            assert_eq!(got, want, "row sys={sys:#x} wire={wire:#x} len={len}");
        }
    }

    #[test]
    fn short_payloads_are_rejected_without_checksumming() {
        for len in [0usize, 1] {
            let called = Cell::new(false);
            let got = verify_with(&vec![0u8; len], |_| {
                called.set(true);
                0
            });
            assert_eq!(got, -1);
            assert!(!called.get());
        }
    }

    #[test]
    fn checksum_covers_the_body_and_the_word_is_little_endian() {
        let p = [1u8, 2, 3, 0x34, 0x12];
        let seen = Cell::new(0usize);
        let got = verify_with(&p, |body| {
            assert_eq!(body, &[1, 2, 3]);
            seen.set(body.len());
            0x1234
        });
        assert_eq!(got, 3);
        assert_eq!(seen.get(), 3);
        assert_eq!(verify_with(&p, |_| 0x3412), -1);
    }

    struct G {
        sys: u16,
    }
    impl GameNet for G {
        fn sys_checksum(&self, _: &[u8]) -> u16 {
            self.sys
        }
    }

    #[test]
    fn checksum_reports_activity() {
        use crate::protections::recording::Recording;
        let t = Recording::new();
        let g = G { sys: 0x1234 };
        let _ = activity::NET_003.take();
        for p in [packet(10, 0x1234), packet(10, 0x4321), packet(1, 0)] {
            report_checksum(p.len(), verify_packet_checksum(&p, &g), &t);
        }
        let s = activity::NET_003.take();
        assert_eq!((s.checked, s.passed, s.acted), (3, 1, 2));
        assert_eq!((s.reasons[0], s.reasons[1]), (1, 1));
        assert_eq!(checksum_class(1), Some("checksum-mismatch"));
        assert!(
            t.lines().is_empty(),
            "a summary record writes no per-call line"
        );
    }

    proptest::proptest! {
        #[test]
        fn verify_never_panics(bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..4096), ok: bool) {
            let n = bytes.len();
            let wire = if n >= 2 { u16::from_le_bytes([bytes[n - 2], bytes[n - 1]]) } else { 0 };
            let r = verify_with(&bytes, |_| if ok { wire } else { !wire });
            if bytes.len() < 2 || !ok {
                proptest::prop_assert_eq!(r, -1);
            } else {
                proptest::prop_assert_eq!(r, bytes.len() as i64 - 2);
            }
        }

        #[test]
        fn verify_packet_checksum_never_panics(
            bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
            sys: u16,
        ) {
            let r = verify_packet_checksum(&bytes, &G { sys });
            let n = bytes.len();
            let ok = n >= 2 && u16::from_le_bytes([bytes[n - 2], bytes[n - 1]]) == sys;
            proptest::prop_assert_eq!(r, if ok { n as i64 - 2 } else { -1 });
        }
    }
}
