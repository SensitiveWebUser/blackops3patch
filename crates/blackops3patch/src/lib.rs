// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub mod arxan;
#[cfg(test)]
mod attacks;
#[cfg(windows)]
pub mod close_game;
pub mod config_watch;
#[cfg(any(test, feature = "devdump"))]
pub mod devdump;
pub mod exceptions;
pub mod exports;
#[cfg(windows)]
pub mod front;
pub mod game;
#[cfg(any(test, feature = "devdump"))]
pub mod hang;
pub mod hooks;
pub mod image_load_policy;
pub mod journal;
pub mod lifecycle;
pub mod lua;
pub mod mem;
pub mod net;
pub mod panic;
pub mod paths;
pub mod protections;
pub mod report;
pub mod settings;
mod slots;
pub mod state;
pub mod steam;
#[cfg(test)]
#[cfg(windows)]
mod test_child;
#[cfg(test)]
#[cfg(windows)]
mod test_window;
#[cfg(test)]
use contracts::test_dir;

#[cfg(windows)]
pub fn log_target() -> &'static logging::Logger<logging::FileSink, logging::SystemClock> {
    static TARGET: std::sync::OnceLock<logging::Logger<logging::FileSink, logging::SystemClock>> =
        std::sync::OnceLock::new();
    TARGET.get_or_init(|| {
        let sink = logging::FileSink::new(
            paths::data_dir(),
            contracts::files::TRACE_LOG,
            contracts::files::TRACE_LOG_ROTATED,
        );
        logging::Logger::new(sink, logging::SystemClock, logging::MAX_BYTES)
    })
}
