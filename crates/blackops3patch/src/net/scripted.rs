// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;
use core::fmt;

use super::info::Packager;
use crate::protections::net::lobby_inspect::scripted::ScriptedPackager;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call<'k> {
    Uint(&'k CStr, usize),
    Int(&'k CStr, usize),
    Uchar(&'k CStr, usize),
    Bool(&'k CStr, usize),
    Short(&'k CStr, usize),
    U64(&'k CStr, usize),
    Float(&'k CStr, usize),
    Xuid(&'k CStr, usize),
    String(&'k CStr, usize, i32),
    Glob(&'k CStr, usize, i32),
    Mutable(usize),
    ArrayStart(&'k CStr),
    Element(bool),
}

impl fmt::Display for Call<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Call::Uint(k, o) => write!(f, "uint {k:?} {o:#x}"),
            Call::Int(k, o) => write!(f, "int {k:?} {o:#x}"),
            Call::Uchar(k, o) => write!(f, "uchar {k:?} {o:#x}"),
            Call::Bool(k, o) => write!(f, "bool {k:?} {o:#x}"),
            Call::Short(k, o) => write!(f, "short {k:?} {o:#x}"),
            Call::U64(k, o) => write!(f, "u64 {k:?} {o:#x}"),
            Call::Float(k, o) => write!(f, "float {k:?} {o:#x}"),
            Call::Xuid(k, o) => write!(f, "xuid {k:?} {o:#x}"),
            Call::String(k, o, m) => write!(f, "string {k:?} {o:#x} {m}"),
            Call::Glob(k, o, l) => write!(f, "glob {k:?} {o:#x} {l}"),
            Call::Mutable(o) => write!(f, "mutable {o:#x}"),
            Call::ArrayStart(k) => write!(f, "array {k:?}"),
            Call::Element(e) => write!(f, "element {e}"),
        }
    }
}

pub struct FnPackager<B, F> {
    pub out: B,
    pub over: u8,
    pub log: Vec<String>,
    answer: F,
}

impl<B: AsRef<[u8]> + AsMut<[u8]>, F: FnMut(Call<'_>, &mut [u8]) -> bool> FnPackager<B, F> {
    pub fn new(out: B, answer: F) -> Self {
        Self {
            out,
            over: 0,
            log: Vec::new(),
            answer,
        }
    }
    fn call(&mut self, c: Call<'_>) -> bool {
        self.log.push(c.to_string());
        (self.answer)(c, self.out.as_mut())
    }
}

impl<B: AsRef<[u8]> + AsMut<[u8]>, F: FnMut(Call<'_>, &mut [u8]) -> bool> Packager
    for FnPackager<B, F>
{
    fn uint(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Uint(k, o))
    }
    fn int(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Int(k, o))
    }
    fn uchar(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Uchar(k, o))
    }
    fn boolean(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Bool(k, o))
    }
    fn short(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Short(k, o))
    }
    fn u64(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::U64(k, o))
    }
    fn float(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Float(k, o))
    }
    fn xuid(&mut self, k: &CStr, o: usize) -> bool {
        self.call(Call::Xuid(k, o))
    }
    fn string(&mut self, k: &CStr, o: usize, m: i32) -> bool {
        self.call(Call::String(k, o, m))
    }
    fn glob(&mut self, k: &CStr, o: usize, l: i32) -> bool {
        self.call(Call::Glob(k, o, l))
    }
    fn mutable_client_info(&mut self, o: usize) -> bool {
        self.call(Call::Mutable(o))
    }
    fn array_start(&mut self, k: &CStr) -> bool {
        self.call(Call::ArrayStart(k))
    }
    fn element(&mut self, e: bool) -> bool {
        self.call(Call::Element(e))
    }
    fn byte(&self, o: usize) -> u8 {
        self.out.as_ref().get(o).copied().unwrap_or(0)
    }
    fn overflowed(&self) -> u8 {
        self.over
    }
}

pub fn put_i32(out: &mut [u8], off: usize, v: i32) {
    if let Some(slot) = off.checked_add(4).and_then(|end| out.get_mut(off..end)) {
        slot.copy_from_slice(&v.to_le_bytes());
    }
}

pub fn chain_parse_holds(
    results: &[bool],
    fields: usize,
    parse: impl FnOnce(&mut ScriptedPackager) -> bool,
) -> bool {
    let mut p = ScriptedPackager::new(results);
    let ok = parse(&mut p);
    let calls = (0..fields)
        .position(|i| results.get(i) != Some(&true))
        .map_or(fields, |i| i + 1);
    let all = results
        .get(..fields)
        .is_some_and(|r| r.iter().all(|&ok| ok));
    p.log.len() == calls && ok == all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_logged_answered_and_written() {
        let mut out = [0u8; 8];
        let mut p = FnPackager::new(&mut out, |c, out: &mut [u8]| match c {
            Call::Int(_, o) => {
                put_i32(out, o, -2);
                true
            }
            _ => false,
        });
        assert!(p.int(c"a", 4));
        assert!(!p.glob(c"b", 0, 3));
        p.over = 0x31;
        assert_eq!(p.i32_at(4), -2);
        assert_eq!(p.byte(99), 0);
        assert_eq!(p.overflowed(), 0x31);
        assert_eq!(p.log, ["int \"a\" 0x4", "glob \"b\" 0x0 3"]);
    }

    #[test]
    fn put_i32_ignores_a_slot_that_does_not_fit() {
        let mut out = [0u8; 4];
        put_i32(&mut out, 1, -1);
        put_i32(&mut out, usize::MAX, -1);
        assert_eq!(out, [0; 4]);
    }
}
