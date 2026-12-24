// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::Memory;

use crate::protections::activity::{self, Verdict};
use crate::protections::{InputClass, Telemetry, input_class};

pub const MAX_MOD_NAME: usize = game_data::caps::MOD_NAME_READ_CAP;

// CFG-011: Mod and map names with path, control or odd characters.
pub fn is_safe_mod_name(name: &[u8]) -> bool {
    !name.is_empty()
        && name.len() < MAX_MOD_NAME
        && name
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
}

pub fn active_mod_name<M: Memory>(mem: &M, addr: usize, t: &impl Telemetry) -> Vec<u8> {
    let (name, v) = active_mod_name_checked(mem, addr);
    activity::CFG_011.count(v, t);
    name
}

fn active_mod_name_checked<M: Memory>(mem: &M, addr: usize) -> (Vec<u8>, Verdict) {
    let mut buf = [0u8; MAX_MOD_NAME];
    if mem.read(addr, &mut buf).is_err() {
        return (Vec::new(), Verdict::Acted(ModNameClass::Unreadable.code()));
    }
    let Some(len) = buf.iter().position(|b| *b == 0) else {
        return (
            Vec::new(),
            Verdict::Acted(ModNameClass::Unterminated.code()),
        );
    };
    match buf.get(..len) {
        Some([]) => (Vec::new(), Verdict::Passed),
        Some(name) if is_safe_mod_name(name) => (name.to_vec(), Verdict::Passed),
        _ => (Vec::new(), Verdict::Acted(ModNameClass::Unsafe.code())),
    }
}

input_class! {
    pub enum ModNameClass {
        Unreadable => "mod-name-unreadable",
        Unterminated => "mod-name-unterminated",
        Unsafe => "mod-name-unsafe",
    }
}

pub fn mod_name_class(code: u8) -> Option<&'static str> {
    activity::class_name::<ModNameClass>(code)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::activity::ClassTable;
    use game_data::memory::fake::FakeMemory;

    #[test]
    fn safe_mod_names_are_1_to_63_bytes_of_alnum_underscore_dash() {
        assert!(!is_safe_mod_name(b""));
        assert!(is_safe_mod_name(b"a"));
        assert!(is_safe_mod_name(&[b'a'; 63]));
        assert!(!is_safe_mod_name(&[b'a'; 64]));
        assert!(is_safe_mod_name(b"zm_mod-1"));
        assert!(is_safe_mod_name(b"A_Z-09"));
        assert!(!is_safe_mod_name(b"a.b"));
        assert!(!is_safe_mod_name(b"a b"));
        assert!(!is_safe_mod_name(b"\xC3\xA9"));
    }

    fn mod_name_mem(bytes: &[u8]) -> FakeMemory {
        let mut m = FakeMemory::new();
        let mut buf = [0u8; 64];
        buf[..bytes.len()].copy_from_slice(bytes);
        m.map(0x4000, &buf);
        m
    }

    fn read(m: &FakeMemory) -> Vec<u8> {
        active_mod_name(m, 0x4000, &crate::protections::CountOnly)
    }

    #[test]
    fn class_names_and_codes_are_fixed() {
        let got: Vec<_> = ModNameClass::VARIANTS
            .iter()
            .map(|c| (c.code(), mod_name_class(c.code())))
            .collect();
        assert_eq!(
            got,
            [
                (0, Some("mod-name-unreadable")),
                (1, Some("mod-name-unterminated")),
                (2, Some("mod-name-unsafe")),
            ]
        );
        assert_eq!(mod_name_class(3), None);
    }

    #[test]
    fn active_mod_name_reads_a_bounded_safe_name() {
        assert_eq!(read(&mod_name_mem(b"zm_x")), b"zm_x");
        assert_eq!(read(&mod_name_mem(&[b'a'; 64])), b"");
        assert_eq!(read(&mod_name_mem(b"")), b"");
        assert_eq!(read(&mod_name_mem(b"a.b")), b"");
        assert_eq!(read(&FakeMemory::new()), b"");
    }
}
