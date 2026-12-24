// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicI64, Ordering};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PasswordHash(i64);

impl core::fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl PasswordHash {
    pub const NONE: Self = Self(0);

    /// Empty gives NONE; else the first 8 bytes of SHA-256 (never zero). Untrimmed, case-sensitive.
    pub fn of(pass: Option<&[u8]>) -> Self {
        let bytes = pass.map_or(&[][..], crate::conf::until_nul);
        if bytes.is_empty() {
            return Self::NONE;
        }
        let digest = crate::sha256::sha256(bytes);
        match digest.first_chunk::<8>().map(|h| i64::from_le_bytes(*h)) {
            Some(0) | None => Self(1),
            Some(h) => Self(h),
        }
    }

    pub fn is_set(self) -> bool {
        self.0 != 0
    }

    #[cfg(test)]
    pub fn expose_raw(self) -> i64 {
        self.0
    }
}

#[derive(Default)]
pub struct LastPassword(AtomicI64);

impl LastPassword {
    pub const fn new() -> Self {
        Self(AtomicI64::new(0))
    }

    pub fn replace(&self, hash: PasswordHash) -> PasswordHash {
        PasswordHash(self.0.swap(hash.0, Ordering::Relaxed))
    }

    pub fn current(&self) -> PasswordHash {
        PasswordHash(self.0.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_semantics() {
        assert_eq!(PasswordHash::of(None), PasswordHash::NONE);
        assert_eq!(PasswordHash::of(Some(b"")), PasswordHash::NONE);
        assert_eq!(
            PasswordHash::of(Some(b"hunter2")).expose_raw(),
            i64::from_le_bytes([0xf5, 0x2f, 0xbd, 0x32, 0xb2, 0xb3, 0xb8, 0x6f])
        );
        assert_eq!(
            PasswordHash::of(Some(b"pw\0x")),
            PasswordHash::of(Some(b"pw"))
        );
        assert_ne!(
            PasswordHash::of(Some(b" pw")),
            PasswordHash::of(Some(b"pw"))
        );
        assert!(PasswordHash::of(Some(b"pw")).is_set());
        assert!(!PasswordHash::NONE.is_set());
    }

    #[test]
    fn of_is_case_sensitive() {
        let lower = PasswordHash::of(Some(b"hunter2"));
        assert_ne!(PasswordHash::of(Some(b"Hunter2")), lower);
        assert_ne!(PasswordHash::of(Some(b"HUNTER2")), lower);
        assert_ne!(
            PasswordHash::of(Some(b"\xC4")),
            PasswordHash::of(Some(b"\xE4"))
        );
    }

    #[test]
    fn of_a_string_that_starts_with_nul_is_none() {
        assert_eq!(PasswordHash::of(Some(b"\0pw")), PasswordHash::NONE);
    }

    #[test]
    fn debug_is_redacted() {
        let h = PasswordHash::of(Some(b"hunter2"));
        assert_eq!(format!("{h:?}"), "<redacted>");
    }

    #[test]
    fn last_password_replace_returns_the_previous_value() {
        let hunter = PasswordHash::of(Some(b"hunter2"));
        let pw = PasswordHash::of(Some(b"pw"));
        let l = LastPassword::new();
        assert_eq!(l.current(), PasswordHash::NONE);
        assert_eq!(l.replace(hunter), PasswordHash::NONE);
        assert_eq!(l.replace(hunter), hunter);
        assert_eq!(l.replace(pw), hunter);
        assert_eq!(l.current(), pw);
        assert_eq!(l.replace(PasswordHash::NONE), pw);
        assert!(!l.current().is_set());
    }
}
