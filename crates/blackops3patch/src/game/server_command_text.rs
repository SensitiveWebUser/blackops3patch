// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_char;

use crate::game::misc_hooks::strlen;
use crate::hooks::Hook;
use crate::protections::input_class;

pub type LocalizeFormatterFn =
    unsafe extern "system" fn(i32, *const c_char, *const c_char, *mut c_char);

input_class! {
    pub enum ServercmdTextClass {
        HostMessageText => "host-message-text",
    }
}

pub static LOCALIZE_FORMATTER: Hook<LocalizeFormatterFn> = Hook::new(
    "hkCG_LocalizeMessageFormatter",
    game_data::addr::CG_LOCALIZE_MESSAGE_FORMATTER,
)
.protective();

#[cfg(windows)]
pub use sys::hk_localize_message_formatter;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::game::misc_hooks::copy_truncated;
    use crate::protections::{Evidence, LiveTelemetry, registry, sanitized};

    // STEAM-018: Host message text that overflows its buffer.
    pub unsafe extern "system" fn hk_localize_message_formatter(
        local_client: i32,
        input: *const c_char,
        label: *const c_char,
        dest: *mut c_char,
    ) {
        if dest.is_null() {
            return;
        }
        let Some(original) = LOCALIZE_FORMATTER.original() else {
            // SAFETY: `dest` is non-null and, per every caller, at least one byte.
            unsafe { *dest = 0 };
            return;
        };
        let mut scratch = [0u8; LOCALIZE_FORMAT_SCRATCH];
        // SAFETY: trampoline call; `scratch` exceeds the expansion cap and outlives the call.
        unsafe { original(local_client, input, label, scratch.as_mut_ptr().cast()) };
        let _ = sanitized(&registry::STEAM_018, evidence(&scratch), &LiveTelemetry);
        let dest = dest.cast::<core::mem::MaybeUninit<u8>>();
        // SAFETY: every caller's `dest` holds LOCALIZE_DEST_CAP bytes, possibly uninitialised: write-only.
        let out = unsafe { core::slice::from_raw_parts_mut(dest, LOCALIZE_DEST_CAP) };
        copy_truncated(out, &scratch);
    }

    fn evidence(formatted: &[u8]) -> Option<Evidence<ServercmdTextClass>> {
        needs_truncation(formatted, LOCALIZE_DEST_CAP)
            .then_some(Evidence::of(ServercmdTextClass::HostMessageText))
    }
}

pub use game_data::caps::LOCALIZE_DEST_CAP;

pub const LOCALIZE_FORMAT_SCRATCH: usize = 2 * game_data::caps::LOCALIZE_EXPANDED_MAX;

pub fn needs_truncation(formatted: &[u8], dest_len: usize) -> bool {
    strlen(formatted) >= dest_len
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::misc_hooks::tests::on_bytes::copy_truncated;
    use game_data::caps::LOCALIZE_EXPANDED_MAX;

    fn bound(formatted: &[u8]) -> (bool, [u8; LOCALIZE_DEST_CAP]) {
        let mut dest = [0xFFu8; LOCALIZE_DEST_CAP];
        let n = copy_truncated(&mut dest[..], formatted);
        assert_eq!(dest[n], 0, "NUL-terminated");
        (needs_truncation(formatted, dest.len()), dest)
    }

    #[test]
    fn worst_case_expansion_fits_scratch_and_is_bounded_to_dest() {
        const _: () = assert!(LOCALIZE_FORMAT_SCRATCH > LOCALIZE_EXPANDED_MAX);
        const _: () = assert!(LOCALIZE_DEST_CAP < LOCALIZE_EXPANDED_MAX);
        let (truncated, dest) = bound(&[b'x'; LOCALIZE_EXPANDED_MAX]);
        assert!(truncated);
        assert_eq!(strlen(&dest), LOCALIZE_DEST_CAP - 1);
    }

    #[test]
    fn truncates_to_destination_size_minus_one_nul_terminated() {
        let formatted = [b'A'; 1000];
        let (truncated, dest) = bound(&formatted);
        assert!(truncated);
        assert_eq!(
            &dest[..LOCALIZE_DEST_CAP - 1],
            &formatted[..LOCALIZE_DEST_CAP - 1]
        );
        assert_eq!(dest[LOCALIZE_DEST_CAP - 1], 0);
    }

    #[test]
    fn text_with_no_tokens_is_unchanged() {
        let (truncated, dest) = bound(b"hello world\0ignored tail");
        assert!(!truncated);
        assert_eq!(&dest[..12], b"hello world\0");
    }

    #[test]
    fn exact_fit_is_not_truncated() {
        let (truncated, dest) = bound(&[b'Z'; LOCALIZE_DEST_CAP - 1]);
        assert!(!truncated);
        assert_eq!(strlen(&dest), LOCALIZE_DEST_CAP - 1);
        assert_eq!(dest[LOCALIZE_DEST_CAP - 1], 0);
    }

    #[test]
    fn needs_truncation_agrees_with_the_bound() {
        for len in [
            0usize,
            1,
            LOCALIZE_DEST_CAP - 1,
            LOCALIZE_DEST_CAP,
            LOCALIZE_EXPANDED_MAX,
        ] {
            let (truncated, dest) = bound(&vec![b'q'; len]);
            assert_eq!(truncated, strlen(&dest) < len, "{len}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_hook_expands_into_scratch_and_copies_back_what_fits() {
        use crate::hooks::Slot as _;
        const EXPANDED: usize = 1000;
        unsafe extern "system" fn expand(
            _: i32,
            _: *const c_char,
            _: *const c_char,
            dest: *mut c_char,
        ) {
            // SAFETY: the hook's scratch and the test's buffer both hold more than this.
            unsafe {
                dest.write_bytes(b'A', EXPANDED);
                dest.add(EXPANDED).write(0);
            }
        }
        let run = |original: *mut core::ffi::c_void| {
            let mut buf = [0xEEu8; EXPANDED + 1];
            // SAFETY: null or a fake with the hook's signature, and a buffer larger than it writes.
            unsafe {
                LOCALIZE_FORMATTER.publish(original);
                let text = c"text".as_ptr();
                hk_localize_message_formatter(0, text, text, buf.as_mut_ptr().cast());
                LOCALIZE_FORMATTER.publish(core::ptr::null_mut());
            }
            buf
        };
        let mut want = [0xEEu8; EXPANDED + 1];
        want[..LOCALIZE_DEST_CAP - 1].fill(b'A');
        want[LOCALIZE_DEST_CAP - 1] = 0;
        assert_eq!(run(expand as LocalizeFormatterFn as *mut _), want);
        let mut empty = [0xEEu8; EXPANDED + 1];
        empty[0] = 0;
        assert_eq!(run(core::ptr::null_mut()), empty, "no original");
    }
}
