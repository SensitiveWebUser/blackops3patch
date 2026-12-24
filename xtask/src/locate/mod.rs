// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

mod image;
mod redirects;

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub use image::Image;

pub const EXE_ENV: &str = "BO3P_EXE";
pub const EXE_REQUIRED_ENV: &str = "BO3P_EXE_REQUIRED";
pub const UNSUPPORTED_IMAGE: &str = "this image is not the supported game build";
pub const DEFAULT_EXE: &str = "game/BlackOps3.exe";
pub const DEFAULT_DUMP: &str = "game/BlackOps3.devdump.bin";
pub const OBJDUMP: &str = "x86_64-w64-mingw32-objdump";
pub const DEFAULT_DISASM_LEN: u32 = 0x80;
pub const MAX_DISASM_LEN: u32 = 0x1_0000;
pub const MAX_HITS: usize = 64;
const IMAGE_SCN_MEM_EXECUTE: u32 = 0x2000_0000;
pub const ENCRYPTED_ENTROPY: f64 = 7.2;
const ENTROPY_WINDOW: usize = 4096;

pub const NOT_A_BOUNDARY: &str = "not an instruction boundary in a linear sweep from its .pdata \
     chunk start: the code there may be encrypted (Arxan) or mixed with data";

pub fn image_tests_unchecked() -> String {
    format!(
        "the real-image tests passed without checking: {EXE_ENV} is not set and {DEFAULT_DUMP} \
         is missing ({EXE_REQUIRED_ENV}=1 fails them instead)"
    )
}

pub fn image_tests_may_skip(required: Option<&OsStr>) -> bool {
    required.is_none_or(|v| v != "1")
}

pub fn exe_path(root: &Path, env: Option<OsString>) -> Result<PathBuf, String> {
    match env {
        Some(p) if !p.is_empty() => {
            if p.as_encoded_bytes()
                .first()
                .is_some_and(|c| matches!(c, b'-' | b'@'))
            {
                return Err(format!(
                    "{EXE_ENV}={} starts with `-` or `@`; use ./ in front of it",
                    p.to_string_lossy()
                ));
            }
            Ok(PathBuf::from(p))
        }
        _ => Ok(root.join(DEFAULT_EXE)),
    }
}

pub fn parse_rva(s: &str) -> Result<u32, String> {
    let digits = s
        .strip_prefix("0x")
        .or_else(|| s.strip_prefix("0X"))
        .unwrap_or(s);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("`{s}` is not a hex RVA"));
    }
    u32::from_str_radix(digits, 16).map_err(|_| format!("`{s}` is not a 32-bit RVA"))
}

pub fn parse_pattern(s: &str) -> Result<Vec<Option<u8>>, String> {
    let compact: Vec<u8> = s.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.is_empty() || !compact.len().is_multiple_of(2) {
        return Err(format!("`{s}` is not a whole number of hex bytes"));
    }
    let mut out = Vec::with_capacity(compact.len() / 2);
    for pair in compact.chunks(2) {
        if pair == b"??" {
            out.push(None);
            continue;
        }
        let byte = std::str::from_utf8(pair)
            .ok()
            .filter(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
            .and_then(|p| u8::from_str_radix(p, 16).ok())
            .ok_or_else(|| format!("`{s}`: bad byte `{}`", String::from_utf8_lossy(pair)))?;
        out.push(Some(byte));
    }
    if out.iter().all(Option::is_none) {
        return Err(String::from("a pattern needs at least one concrete byte"));
    }
    Ok(out)
}

pub fn instruction_starts(objdump: &str) -> (Vec<u64>, bool) {
    let mut starts = Vec::new();
    let mut bad = false;
    for line in objdump.lines() {
        let Some((addr, rest)) = line.trim_start().split_once(":\t") else {
            continue;
        };
        let Ok(a) = u64::from_str_radix(addr, 16) else {
            continue;
        };
        starts.push(a);
        bad |= rest.contains("(bad)");
    }
    (starts, bad)
}

pub fn objdump_args(exe: &Path, image_base: u64, rva: u32, len: u32, raw: bool) -> Vec<OsString> {
    let start = image_base.wrapping_add(u64::from(rva));
    let stop = start.wrapping_add(u64::from(len));
    let mut a: Vec<OsString> = ["-d", "-M", "intel", "-w"]
        .into_iter()
        .map(OsString::from)
        .collect();
    if !raw {
        a.push(OsString::from("--no-show-raw-insn"));
    }
    a.push(OsString::from(format!("--start-address=0x{start:X}")));
    a.push(OsString::from(format!("--stop-address=0x{stop:X}")));
    a.push(OsString::from("--"));
    a.push(exe.as_os_str().to_owned());
    a
}
#[cfg(test)]
mod real_image;
#[cfg(test)]
mod tests;
