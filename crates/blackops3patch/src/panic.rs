// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Once;

static INSTALL: Once = Once::new();

pub fn describe<'a>(file: &'a str, line: u32, msg: Option<&'a str>) -> Describe<'a> {
    Describe {
        file,
        line,
        msg: msg.unwrap_or("Box<dyn Any>"),
    }
}

pub struct Describe<'a> {
    pub file: &'a str,
    pub line: u32,
    pub msg: &'a str,
}

impl core::fmt::Display for Describe<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.msg)
    }
}

pub fn install_hook() {
    INSTALL.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let (file, line) = info
                .location()
                .map(|l| (l.file(), l.line()))
                .unwrap_or(("?", 0));
            let d = describe(file, line, info.payload_as_str());
            logging::emergency(logging::Level::Error, "panic", format_args!("panic: {d}"));
            #[cfg(windows)]
            {
                crate::exceptions::write_panic_entry(d.file, d.line, format_args!("{}", d.msg));
                logging::os::output_debug_string(format_args!("BlackOps3Patch: panic: {d}\n"));
            }
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_is_described_as_file_line_message() {
        assert_eq!(
            describe("src/net/info.rs", 42, Some("index out of range")).to_string(),
            "src/net/info.rs:42: index out of range"
        );
        assert_eq!(describe("?", 0, None).to_string(), "?:0: Box<dyn Any>");
    }
}
