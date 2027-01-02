// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModOrigin<'a> {
    Mod(&'a [u8]),
    Usermap(&'a [u8]),
    Unknown,
}

impl<'a> ModOrigin<'a> {
    pub(crate) fn id(self) -> &'a [u8] {
        match self {
            ModOrigin::Mod(id) | ModOrigin::Usermap(id) => id,
            ModOrigin::Unknown => b"",
        }
    }
}

pub fn classify_origin<'a>(mod_name: &'a [u8], usermap: &'a [u8]) -> ModOrigin<'a> {
    if !mod_name.is_empty() {
        ModOrigin::Mod(mod_name)
    } else if !usermap.is_empty() {
        ModOrigin::Usermap(usermap)
    } else {
        ModOrigin::Unknown
    }
}

fn write_escaped(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    for &b in bytes {
        if (b' '..=b'~').contains(&b) {
            fmt::Write::write_char(f, char::from(b))?;
        } else {
            write!(f, "\\x{b:02X}")?;
        }
    }
    Ok(())
}

fn write_field(f: &mut fmt::Formatter<'_>, bytes: &[u8], cut: bool) -> fmt::Result {
    if bytes.is_empty() && !cut {
        return f.write_str("-");
    }
    write_escaped(f, bytes)?;
    if cut { f.write_str("...") } else { Ok(()) }
}

fn capped(bytes: &[u8], cap: usize) -> (&[u8], bool) {
    match bytes.get(..cap) {
        Some(head) if bytes.len() > cap => (head, true),
        _ => (bytes, false),
    }
}

pub struct CappedField<'a> {
    bytes: &'a [u8],
    cut: bool,
}

impl<'a> CappedField<'a> {
    pub fn new(bytes: &'a [u8], cap: usize) -> Self {
        let (bytes, cut) = capped(bytes, cap);
        Self { bytes, cut }
    }
}

impl fmt::Display for CappedField<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_field(f, self.bytes, self.cut)
    }
}

#[cfg(windows)]
pub fn origin_names() -> (Vec<u8>, Vec<u8>) {
    use crate::lua::mod_name::active_mod_name;
    use crate::mem::ProbedMemory;
    use game_data::addr;

    let Some(game) = crate::state::GAME.get() else {
        return (Vec::new(), Vec::new());
    };
    let read = |rva| {
        active_mod_name(
            &ProbedMemory,
            game.addr(rva),
            &crate::protections::LiveTelemetry,
        )
    };
    (read(addr::MODS_LOADED_MOD_NAME), read(addr::USERMAP_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_origin_table() {
        assert_eq!(classify_origin(b"zm_x", b""), ModOrigin::Mod(b"zm_x"));
        assert_eq!(classify_origin(b"zm_x", b"123"), ModOrigin::Mod(b"zm_x"));
        assert_eq!(classify_origin(b"", b"123"), ModOrigin::Usermap(b"123"));
        assert_eq!(classify_origin(b"", b""), ModOrigin::Unknown);
    }
}
