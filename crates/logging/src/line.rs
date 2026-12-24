// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

pub struct LineBuf<const N: usize> {
    buf: [u8; N],
    len: usize,
    limit: usize,
    truncated: bool,
}

impl<const N: usize> Default for LineBuf<N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> LineBuf<N> {
    pub const fn new() -> Self {
        Self::with_reserve(0)
    }

    pub const fn with_reserve(reserve: usize) -> Self {
        Self {
            buf: [0; N],
            len: 0,
            limit: N.saturating_sub(reserve),
            truncated: false,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or(&[])
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.as_bytes()).unwrap_or("")
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[cfg(test)]
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.truncated = false;
    }

    pub fn push_reserved(&mut self, s: &str) -> bool {
        let Some(end) = self.len.checked_add(s.len()) else {
            return false;
        };
        match self.buf.get_mut(self.len..end) {
            Some(dst) => {
                dst.copy_from_slice(s.as_bytes());
                self.len = end;
                true
            }
            None => false,
        }
    }

    fn copy_in(&mut self, bytes: &[u8]) {
        let end = self.len.saturating_add(bytes.len());
        if let Some(dst) = self.buf.get_mut(self.len..end) {
            dst.copy_from_slice(bytes);
            self.len = end;
        }
    }

    fn cut_to(&mut self, at: usize) {
        let mut at = at.min(self.len);
        while at > 0 && self.buf.get(at).is_some_and(|&b| is_continuation(b)) {
            at = at.saturating_sub(1);
        }
        self.len = at;
    }
}

fn is_continuation(b: u8) -> bool {
    b & 0xC0 == 0x80
}

fn floor_boundary(s: &str, max: usize) -> &str {
    let mut at = max.min(s.len());
    while !s.is_char_boundary(at) {
        at = at.saturating_sub(1);
    }
    s.get(..at).unwrap_or("")
}

impl<const N: usize> fmt::Write for LineBuf<N> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if self.truncated {
            return Ok(());
        }
        let room = self.limit.saturating_sub(self.len);
        if s.len() <= room {
            self.copy_in(s.as_bytes());
            return Ok(());
        }
        self.truncated = true;
        const MARK: &str = "...";
        let keep_until = self.limit.saturating_sub(MARK.len());
        if self.len > keep_until {
            self.cut_to(keep_until);
        } else {
            let head = floor_boundary(s, keep_until.saturating_sub(self.len));
            self.copy_in(head.as_bytes());
        }
        let dots = self.limit.saturating_sub(self.len).min(MARK.len());
        self.copy_in(MARK.as_bytes().get(..dots).unwrap_or(&[]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::fmt::Write as _;
    use proptest::prelude::*;

    #[test]
    fn text_that_fits_is_kept_verbatim() {
        let mut b = LineBuf::<16>::new();
        write!(b, "a={} b={}", 1, 2.5).unwrap();
        assert_eq!(b.as_str(), "a=1 b=2.5");
        assert!(!b.is_truncated());
        assert_eq!(b.len(), 9);
    }

    #[test]
    fn exactly_full_is_not_truncated() {
        let mut b = LineBuf::<4>::new();
        b.write_str("abcd").unwrap();
        assert_eq!(b.as_str(), "abcd");
        assert!(!b.is_truncated());
    }

    #[test]
    fn overflow_is_cut_and_marked_with_three_dots() {
        let mut b = LineBuf::<10>::new();
        b.write_str("hello world, long").unwrap();
        assert_eq!(b.as_str(), "hello w...");
        assert!(b.is_truncated());
        b.write_str("more").unwrap();
        assert_eq!(b.as_str(), "hello w...");
    }

    #[test]
    fn overflow_across_pieces_backs_into_earlier_text() {
        let mut b = LineBuf::<10>::new();
        b.write_str("123456789").unwrap();
        b.write_str("ab").unwrap();
        assert_eq!(b.as_str(), "1234567...");
    }

    #[test]
    fn a_cut_never_splits_a_character() {
        let mut b = LineBuf::<10>::new();
        b.write_str("abcdé€xyz").unwrap();
        assert_eq!(b.as_str(), "abcdé...");
        let mut b = LineBuf::<9>::new();
        b.write_str("€€€€").unwrap();
        assert_eq!(b.as_str(), "€€...");
    }

    #[test]
    fn tiny_buffers_hold_only_dots() {
        let mut b = LineBuf::<2>::new();
        b.write_str("abc").unwrap();
        assert_eq!(b.as_str(), "..");
        let mut b = LineBuf::<0>::new();
        b.write_str("abc").unwrap();
        assert_eq!(b.as_str(), "");
        assert!(b.is_truncated());
    }

    #[test]
    fn the_reserve_survives_truncation() {
        let mut b = LineBuf::<12>::with_reserve(2);
        b.write_str("0123456789abcdef").unwrap();
        assert_eq!(b.as_str(), "0123456...");
        assert!(b.push_reserved("\r\n"));
        assert_eq!(b.as_str(), "0123456...\r\n");
        assert!(!b.push_reserved("x"));
    }

    #[test]
    fn clear_resets_length_and_flag() {
        let mut b = LineBuf::<4>::new();
        b.write_str("toolong").unwrap();
        b.clear();
        assert!(b.is_empty() && !b.is_truncated());
        b.write_str("ok").unwrap();
        assert_eq!(b.as_str(), "ok");
    }

    proptest! {
        #[test]
        fn a_reserve_moves_the_terminator_not_the_cut(pieces in proptest::collection::vec(".{0,40}", 0..12)) {
            let mut plain = LineBuf::<64>::new();
            let mut reserved = LineBuf::<65>::with_reserve(1);
            for p in &pieces {
                plain.write_str(p).unwrap();
                reserved.write_str(p).unwrap();
            }
            prop_assert_eq!(plain.as_bytes(), reserved.as_bytes());
            prop_assert!(reserved.push_reserved("\0"));
        }

        #[test]
        fn never_exceeds_capacity_and_keeps_a_prefix(
            pieces in proptest::collection::vec(".{0,40}", 0..12),
            reserve in 0usize..4,
        ) {
            let mut b = LineBuf::<64>::with_reserve(reserve);
            for p in &pieces {
                b.write_str(p).unwrap();
            }
            let whole: String = pieces.concat();
            let limit = 64 - reserve;
            prop_assert!(b.len() <= limit);
            prop_assert!(core::str::from_utf8(b.as_bytes()).is_ok());
            if b.is_truncated() {
                prop_assert!(whole.len() > limit);
                let kept = b.as_str().strip_suffix("...").unwrap();
                prop_assert!(whole.starts_with(kept));
                prop_assert!(limit - b.len() < 4, "cut further back than one character");
            } else {
                prop_assert_eq!(b.as_str(), whole.as_str());
            }
        }
    }
}
