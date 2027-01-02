// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Once;

static INSTALL: Once = Once::new();

pub fn install_hook() {
    INSTALL.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            let (file, line) = info
                .location()
                .map(|l| (l.file(), l.line()))
                .unwrap_or(("?", 0));
            let msg = info.payload_as_str().unwrap_or("Box<dyn Any>");
            logging::emergency(
                logging::Level::Error,
                "panic",
                format_args!("panic: {file}:{line}: {msg}"),
            );
            #[cfg(windows)]
            {
                crate::exceptions::write_panic_entry(file, line, format_args!("{msg}"));
                logging::os::output_debug_string(format_args!(
                    "BlackOps3Patch: panic: {file}:{line}: {msg}\n"
                ));
            }
        }));
    });
}
