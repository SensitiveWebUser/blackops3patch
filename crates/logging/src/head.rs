// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{Level, Timestamp};
use core::fmt;

pub(crate) const MODULE_WIDTH: usize = 12;
const TID_WIDTH: usize = 5;

const HEAD_MAX: usize = 64;

pub(crate) struct Head {
    buf: [u8; HEAD_MAX],
    len: usize,
}

impl Head {
    pub(crate) fn new(ts: Timestamp, level: Level, thread_id: u32) -> Self {
        let mut h = Self {
            buf: [0; HEAD_MAX],
            len: 0,
        };
        h.push(&date_time(ts));
        h.push(level.label().as_bytes());
        h.push(b" t");
        let digits = Digits::new(thread_id);
        h.push(digits.as_bytes());
        h.spaces(TID_WIDTH.saturating_sub(digits.as_bytes().len()));
        h.push(b" ");
        h
    }

    pub(crate) fn as_str(&self) -> &str {
        core::str::from_utf8(self.buf.get(..self.len).unwrap_or(&[])).unwrap_or("")
    }

    fn push(&mut self, bytes: &[u8]) {
        let end = self.len.saturating_add(bytes.len());
        if let Some(dst) = self.buf.get_mut(self.len..end) {
            dst.copy_from_slice(bytes);
            self.len = end;
        }
    }

    fn spaces(&mut self, n: usize) {
        self.push(SPACES.get(..n).unwrap_or(SPACES));
    }
}

pub(crate) fn stamp(at: &[u8; 24]) -> &str {
    core::str::from_utf8(at).unwrap_or("")
}

pub(crate) fn date_time(ts: Timestamp) -> [u8; 24] {
    let d = |n: u16, place: u16| b'0' + ((n / place) % 10) as u8;
    let (y, ms) = (ts.year, ts.millis);
    let [mo, da, h, mi, s] = [ts.month, ts.day, ts.hour, ts.minute, ts.second].map(u16::from);
    [
        d(y, 1000),
        d(y, 100),
        d(y, 10),
        d(y, 1),
        b'-',
        d(mo, 10),
        d(mo, 1),
        b'-',
        d(da, 10),
        d(da, 1),
        b' ',
        d(h, 10),
        d(h, 1),
        b':',
        d(mi, 10),
        d(mi, 1),
        b':',
        d(s, 10),
        d(s, 1),
        b'.',
        d(ms, 100),
        d(ms, 10),
        d(ms, 1),
        b' ',
    ]
}

const SPACES: &[u8] = b"            ";

struct Digits {
    buf: [u8; 10],
    start: usize,
}

impl Digits {
    fn new(mut n: u32) -> Self {
        let mut d = Self {
            buf: [b'0'; 10],
            start: 10,
        };
        loop {
            d.start = d.start.saturating_sub(1);
            if let Some(slot) = d.buf.get_mut(d.start) {
                *slot = b'0'.saturating_add((n % 10) as u8);
            }
            n /= 10;
            if n == 0 || d.start == 0 {
                return d;
            }
        }
    }

    fn as_bytes(&self) -> &[u8] {
        self.buf.get(self.start..).unwrap_or(&[])
    }
}

pub(crate) fn write_padded(out: &mut impl fmt::Write, s: &str, width: usize) -> fmt::Result {
    fmt::Write::write_str(&mut Escape(&mut *out), s)?;
    let shown = s
        .chars()
        .take(width)
        .map(|c| if escaped(c) { ESCAPE_LEN } else { 1 })
        .fold(0usize, usize::saturating_add);
    let fill = width.saturating_sub(shown);
    let spaces = core::str::from_utf8(SPACES).unwrap_or("");
    out.write_str(spaces.get(..fill).unwrap_or(spaces))
}

/// Every C0 control but tab is written as `\xNN`, so a CR/LF cannot forge a log line.
fn escaped(c: char) -> bool {
    c < ' ' && c != '\t'
}

const ESCAPE_LEN: usize = 4;

pub(crate) struct Escape<'a, W: fmt::Write>(pub &'a mut W);

impl<W: fmt::Write> fmt::Write for Escape<'_, W> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut rest = s;
        while let Some(i) = rest.find(escaped) {
            let (head, tail) = rest.split_at(i);
            self.0.write_str(head)?;
            let b = tail.as_bytes().first().copied().unwrap_or(0);
            let hex = |n: u8| char::from(HEX.get(usize::from(n & 0xf)).copied().unwrap_or(b'0'));
            self.0.write_str("\\x")?;
            self.0.write_char(hex(b >> 4))?;
            self.0.write_char(hex(b))?;
            rest = tail.get(1..).unwrap_or("");
        }
        self.0.write_str(rest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LINE_MAX, LineBuf, render_line};
    use core::fmt::Write as _;
    use proptest::prelude::*;

    fn reference(
        ts: Timestamp,
        level: Level,
        tid: u32,
        module: &str,
        msg: &str,
    ) -> LineBuf<LINE_MAX> {
        let mut out = LineBuf::<LINE_MAX>::with_reserve(2);
        let _ = write!(
            out,
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {} t{:<5} {:<12} ",
            ts.year,
            ts.month,
            ts.day,
            ts.hour,
            ts.minute,
            ts.second,
            ts.millis,
            level.label(),
            tid,
            module,
        );
        let _ = out.write_str(msg);
        let _ = out.push_reserved("\r\n");
        out
    }

    fn level() -> impl Strategy<Value = Level> {
        prop_oneof![
            Just(Level::Error),
            Just(Level::Warn),
            Just(Level::Info),
            Just(Level::Debug)
        ]
    }

    #[test]
    fn digits_and_padding_edges() {
        assert_eq!(Digits::new(0).as_bytes(), b"0");
        assert_eq!(Digits::new(u32::MAX).as_bytes(), b"4294967295");
        let h = Head::new(
            Timestamp {
                year: u16::MAX,
                month: u8::MAX,
                day: 0,
                hour: 9,
                minute: 10,
                second: 99,
                millis: u16::MAX,
            },
            Level::Debug,
            u32::MAX,
        );
        assert_eq!(h.as_str(), "5535-55-00 09:10:99.535 DEBUG t4294967295 ");
        let real = Timestamp {
            year: 9999,
            month: 99,
            day: 99,
            hour: 99,
            minute: 99,
            second: 99,
            millis: 999,
        };
        assert_eq!(
            Head::new(real, Level::Info, 1).as_str(),
            "9999-99-99 99:99:99.999 INFO  t1     "
        );
        let mut s = String::new();
        write_padded(&mut s, "é", 3).unwrap();
        assert_eq!(s, "é  ", "padding counts characters, not bytes");
    }

    proptest! {
        #[test]
        fn every_clock_value_gives_the_fixed_columns(
            year in any::<u16>(), millis in any::<u16>(), fields in any::<[u8; 5]>(),
        ) {
            let [month, day, hour, minute, second] = fields;
            let got = date_time(Timestamp { year, month, day, hour, minute, second, millis });
            for (g, want) in got.iter().zip(b"0000-00-00 00:00:00.000 ") {
                let shape = if g.is_ascii_digit() { &b'0' } else { g };
                prop_assert_eq!(shape, want);
            }
        }

        #[test]
        fn head_matches_the_format_macro(
            year in 0u16..=9999,
            month in 0u8..=99,
            day in 0u8..=99,
            hour in 0u8..=99,
            minute in 0u8..=99,
            second in 0u8..=99,
            millis in 0u16..=999,
            level in level(),
            tid in prop_oneof![0u32..100_000, any::<u32>()],
            module in "\\PC{0,20}", msg in "\\PC{0,600}",
        ) {
            let ts = Timestamp { year, month, day, hour, minute, second, millis };
            let mut got = LineBuf::<LINE_MAX>::with_reserve(2);
            render_line(&mut got, ts, level, tid, &module, format_args!("{msg}"));
            let want = reference(ts, level, tid, &module, &msg);
            prop_assert_eq!(got.as_str(), want.as_str());
            prop_assert_eq!(got.is_truncated(), want.is_truncated());
        }

        #[test]
        fn truncation_inside_the_head_matches_the_format_macro(
            tid in any::<u32>(), module in "\\PC{400,600}",
        ) {
            let ts = Timestamp::default();
            let mut got = LineBuf::<LINE_MAX>::with_reserve(2);
            render_line(&mut got, ts, Level::Info, tid, &module, format_args!("tail"));
            let want = reference(ts, Level::Info, tid, &module, "tail");
            prop_assert_eq!(got.as_str(), want.as_str());
        }
    }
}
