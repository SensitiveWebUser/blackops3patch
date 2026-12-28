// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(unsafe_op_in_unsafe_fn)]
#![deny(clippy::arithmetic_side_effects)]
#![cfg_attr(test, allow(clippy::arithmetic_side_effects))]

pub mod activation;
pub mod attach;
pub mod forwarders;
#[cfg(windows)]
#[path = "../../blackops3patch/src/front.rs"]
#[allow(dead_code)]
mod front;
mod paths;
pub mod real;

pub use paths::{MAX_PATH, sibling_path};

#[cfg(windows)]
mod shell;

#[used]
pub static PROXY_MARKER: [u8; contracts::files::PROXY_MARKER.len()] =
    marker::<{ contracts::files::PROXY_MARKER.len() }>(contracts::files::PROXY_MARKER);

#[allow(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
const fn marker<const N: usize>(src: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let mut i = 0;
    while i < N && i < src.len() {
        out[i] = src[i];
        i += 1;
    }
    out
}

pub fn win32_error_line(prefix: &str, code: u32) -> String {
    format!("{prefix}{code}.\r\n")
}

pub fn panic_line(file: &str, line: u32, msg: &str) -> String {
    format!("panic: {file}:{line}: {msg}\r\n")
}

pub fn real_proc_missing_line(name: &str) -> String {
    format!("forwarder: export not found in system dsound.dll: {name}\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_error_line_appends_the_code_in_decimal() {
        assert_eq!(win32_error_line("p ", u32::MAX), "p 4294967295.\r\n");
    }

    #[test]
    fn panic_line_format() {
        assert_eq!(
            panic_line("src/shell.rs", 42, "boom"),
            "panic: src/shell.rs:42: boom\r\n"
        );
    }

    #[test]
    fn marker_holds_the_patch_dll_name() {
        assert_eq!(&PROXY_MARKER[..], contracts::files::PROXY_MARKER);
    }
}
