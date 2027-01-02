// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::connectionless::StoreConfigStringFn;
use crate::protections::Decision;
use core::ffi::c_char;
use game_data::caps::CONFIGSTRING_BUFFER_LEN;

static TOO_LONG: [u8; CONFIGSTRING_BUFFER_LEN + 1] = {
    let mut text = [b'x'; CONFIGSTRING_BUFFER_LEN + 1];
    text[CONFIGSTRING_BUFFER_LEN] = 0;
    text
};

/// A Block never skips the store: it stores a text too long to fit, which ends the connection.
pub fn store_config_string_filter(
    index: i32,
    text: *const c_char,
    gate: impl FnOnce(&i32) -> Decision,
    original: impl FnOnce(i32, *const c_char) -> *const c_char,
) -> *const c_char {
    if gate(&index) == Decision::Block {
        return original(0, TOO_LONG.as_ptr().cast());
    }
    original(index, text)
}

pub static CL_STORE_CONFIG_STRING: Hook<StoreConfigStringFn> = Hook::new(
    "hkCL_StoreConfigString",
    game_data::addr::CL_STORE_CONFIG_STRING,
)
.protective();

#[cfg(windows)]
pub use sys::hk_cl_store_config_string;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::protections::net::configstring_index::ConfigStringIndex;
    use crate::protections::{LiveTelemetry, gate};

    // NET-046: A host writing past the config-string arrays.
    pub unsafe extern "system" fn hk_cl_store_config_string(
        index: i32,
        text: *const c_char,
    ) -> *const c_char {
        let Some(original) = CL_STORE_CONFIG_STRING.original() else {
            return c"".as_ptr();
        };
        store_config_string_filter(
            index,
            text,
            |i| gate::<ConfigStringIndex>(i, &LiveTelemetry),
            // SAFETY: trampoline call; the index is inside the arrays and the text NUL-terminated.
            |i, t| unsafe { original(i, t) },
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::protections::recording::serial;
        use core::ffi::CStr;
        use core::sync::atomic::{AtomicI32, AtomicUsize, Ordering::Relaxed};
        use game_data::caps::CONFIGSTRINGS;

        static INDEX: AtomicI32 = AtomicI32::new(0);
        static LENGTH: AtomicUsize = AtomicUsize::new(0);

        unsafe extern "system" fn store(index: i32, text: *const c_char) -> *const c_char {
            INDEX.store(index, Relaxed);
            // SAFETY: the hook hands on a literal or its own static text.
            LENGTH.store(unsafe { CStr::from_ptr(text) }.count_bytes(), Relaxed);
            text
        }

        #[test]
        fn the_hook_stores_an_index_in_range_and_else_the_text_that_ends_the_connection() {
            let _serial = serial();
            let _original = CL_STORE_CONFIG_STRING.stand_in(store);
            let text = c"text";
            for (index, want) in [
                (CONFIGSTRINGS - 1, (CONFIGSTRINGS - 1, 4)),
                (CONFIGSTRINGS, (0, CONFIGSTRING_BUFFER_LEN)),
            ] {
                // SAFETY: a literal.
                let got = unsafe { hk_cl_store_config_string(index, text.as_ptr()) };
                assert_eq!((INDEX.load(Relaxed), LENGTH.load(Relaxed)), want, "{index}");
                assert_eq!(got == text.as_ptr(), index < CONFIGSTRINGS, "{index}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::configstring_index::{ConfigStringIndex, MAX_CONFIGSTRINGS};
    use crate::protections::recording::switch;
    use crate::protections::{CountOnly, Mode, check};
    use core::ffi::CStr;

    struct Sink {
        used: usize,
        stores: Vec<i32>,
    }

    struct Disconnected;

    impl Sink {
        fn new() -> Self {
            Self {
                used: 1,
                stores: Vec::new(),
            }
        }

        fn store(&mut self, index: i32, text: &CStr) -> Result<(), Disconnected> {
            let used = self.used + 1 + text.count_bytes();
            if used > CONFIGSTRING_BUFFER_LEN {
                return Err(Disconnected);
            }
            self.used = used;
            self.stores.push(index);
            Ok(())
        }

        fn call(&mut self, index: i32, mode: Mode) -> Result<(), Disconnected> {
            let sw = switch("NET-046", mode);
            let mut result = Ok(());
            store_config_string_filter(
                index,
                c"text".as_ptr(),
                |i| check::<ConfigStringIndex>(&sw, i, &CountOnly),
                |i, t| {
                    // SAFETY: the filter hands on this call's literal or its own static text.
                    result = self.store(i, unsafe { CStr::from_ptr(t) });
                    t
                },
            );
            result
        }
    }

    #[test]
    fn an_in_range_index_stores() {
        let mut sink = Sink::new();
        assert!(sink.call(0, Mode::Enforce).is_ok());
        assert!(sink.call(MAX_CONFIGSTRINGS - 1, Mode::Enforce).is_ok());
        assert_eq!(sink.stores, [0, MAX_CONFIGSTRINGS - 1]);
        assert_eq!(sink.used, 1 + 2 * c"text".count_bytes() + 2, "own text");
    }

    #[test]
    fn enforce_ends_the_connection_on_an_out_of_range_index() {
        for index in [MAX_CONFIGSTRINGS, i32::MAX, -1, i32::MIN] {
            let mut sink = Sink::new();
            sink.used = 0;
            assert!(sink.call(index, Mode::Enforce).is_err(), "{index}");
            assert!(sink.stores.is_empty(), "nothing is written");
        }
    }

    #[test]
    fn a_hostile_run_ends_at_its_first_out_of_range_store() {
        let mut sink = Sink::new();
        let calls = (0..100_000)
            .take_while(|&index| sink.call(index, Mode::Enforce).is_ok())
            .count();
        assert_eq!(calls, MAX_CONFIGSTRINGS as usize);
        assert_eq!(sink.stores.len(), calls);
    }

    #[test]
    fn off_and_observe_store_even_out_of_range() {
        for mode in [Mode::Off, Mode::Observe] {
            let mut sink = Sink::new();
            assert!(sink.call(MAX_CONFIGSTRINGS, mode).is_ok());
            assert_eq!(sink.stores, [MAX_CONFIGSTRINGS]);
        }
    }
}
