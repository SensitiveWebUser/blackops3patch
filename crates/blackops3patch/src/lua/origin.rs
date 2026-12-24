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
    pub fn word(self) -> &'static str {
        match self {
            ModOrigin::Mod(_) => "mod",
            ModOrigin::Usermap(_) => "usermap",
            ModOrigin::Unknown => "unknown",
        }
    }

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

pub fn file_name(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|b| matches!(b, b'\\' | b'/')) {
        Some(i) => path.get(i + 1..).unwrap_or(&[]),
        None => path,
    }
}

fn write_escaped(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    for &b in bytes {
        if (0x20..0x7F).contains(&b) {
            fmt::Write::write_char(f, char::from(b))?;
        } else {
            write!(f, "\\x{b:02X}")?;
        }
    }
    Ok(())
}

pub(crate) fn write_field(f: &mut fmt::Formatter<'_>, bytes: &[u8], cut: bool) -> fmt::Result {
    if bytes.is_empty() && !cut {
        return f.write_str("-");
    }
    write_escaped(f, bytes)?;
    if cut { f.write_str("...") } else { Ok(()) }
}

pub(crate) fn capped(bytes: &[u8], cap: usize) -> (&[u8], bool) {
    match bytes.get(..cap) {
        Some(head) if bytes.len() > cap => (head, true),
        _ => (bytes, false),
    }
}

pub(crate) struct CappedField<'a> {
    bytes: &'a [u8],
    cut: bool,
}

impl<'a> CappedField<'a> {
    pub(crate) fn new(bytes: &'a [u8], cap: usize) -> Self {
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
    fn file_name_table() {
        let long = [b'a'; 300];
        let cases: &[(&[u8], &[u8])] = &[
            (b"x.dll", b"x.dll"),
            (
                b"C:\\Steam\\workshop\\content\\311210\\123\\x.dll",
                b"x.dll",
            ),
            (b"mods/zm_x/bin/x64/x.dll", b"x.dll"),
            (b"mods\\zm_x/x.dll", b"x.dll"),
            (b"..\\..\\x.dll", b"x.dll"),
            (b"\\\\server\\share\\dir\\x.dll", b"x.dll"),
            (b"\\\\?\\C:\\dir\\x.dll", b"x.dll"),
            (b"C:\\dir\\", b""),
            (b"", b""),
            (b"dir/", b""),
            (b"a b.dll", b"a b.dll"),
        ];
        for (path, want) in cases {
            assert_eq!(
                file_name(path),
                *want,
                "{:?}",
                path.escape_ascii().to_string()
            );
        }
        let mut p = b"C:\\d\\".to_vec();
        p.extend_from_slice(&long);
        assert_eq!(file_name(&p), &long[..]);
    }

    #[test]
    fn classify_origin_table() {
        assert_eq!(classify_origin(b"zm_x", b""), ModOrigin::Mod(b"zm_x"));
        assert_eq!(classify_origin(b"zm_x", b"123"), ModOrigin::Mod(b"zm_x"));
        assert_eq!(classify_origin(b"", b"123"), ModOrigin::Usermap(b"123"));
        assert_eq!(classify_origin(b"", b""), ModOrigin::Unknown);
        assert_eq!(ModOrigin::Mod(b"a").word(), "mod");
        assert_eq!(ModOrigin::Usermap(b"a").word(), "usermap");
        assert_eq!(ModOrigin::Unknown.word(), "unknown");
    }
}
