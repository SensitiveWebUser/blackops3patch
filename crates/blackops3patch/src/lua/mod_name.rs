// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::Memory;

use crate::protections::activity;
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

/// An odd name is left out and only recorded: nothing is refused.
pub fn active_mod_name<M: Memory>(mem: &M, addr: usize, t: &impl Telemetry) -> Vec<u8> {
    let (name, odd) = active_mod_name_checked(mem, addr);
    match odd {
        Some(class) => activity::CFG_011.recorded(class.code(), t),
        None => activity::CFG_011.passed(t),
    }
    name
}

fn active_mod_name_checked<M: Memory>(mem: &M, addr: usize) -> (Vec<u8>, Option<ModNameClass>) {
    let mut buf = [0u8; MAX_MOD_NAME];
    if mem.read(addr, &mut buf).is_err() {
        return (Vec::new(), Some(ModNameClass::Unreadable));
    }
    let Some(len) = buf.iter().position(|b| *b == 0) else {
        return (Vec::new(), Some(ModNameClass::Unterminated));
    };
    match buf.get(..len) {
        Some([]) => (Vec::new(), None),
        Some(name) if is_safe_mod_name(name) => (name.to_vec(), None),
        _ => (Vec::new(), Some(ModNameClass::Unsafe)),
    }
}

input_class! {
    pub enum ModNameClass {
        Unreadable => "mod-name-unreadable",
        Unterminated => "mod-name-unterminated",
        Unsafe => "mod-name-unsafe",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn active_mod_name_reads_a_bounded_safe_name() {
        for (bytes, name, odd) in [
            (&b"zm_x"[..], &b"zm_x"[..], None),
            (b"", b"", None),
            (&[b'a'; 64], b"", Some(ModNameClass::Unterminated)),
            (b"a.b", b"", Some(ModNameClass::Unsafe)),
        ] {
            assert_eq!(
                active_mod_name_checked(&mod_name_mem(bytes), 0x4000),
                (name.to_vec(), odd)
            );
        }
        assert_eq!(
            active_mod_name_checked(&FakeMemory::new(), 0x4000),
            (Vec::new(), Some(ModNameClass::Unreadable))
        );
        let t = crate::protections::CountOnly;
        assert_eq!(active_mod_name(&mod_name_mem(b"zm_x"), 0x4000, &t), b"zm_x");
    }

    #[test]
    fn an_odd_name_is_recorded_and_never_counts_as_bad_input() {
        let t = crate::protections::recording::Recording::new();
        let _ = activity::CFG_011.take();
        for _ in 0..2 {
            assert!(active_mod_name(&mod_name_mem(b"a.b"), 0x4000, &t).is_empty());
        }
        assert_eq!(t.total(), 0);
        let s = activity::CFG_011.take();
        assert_eq!((s.recorded, s.acted), (2, 0));
    }
}
