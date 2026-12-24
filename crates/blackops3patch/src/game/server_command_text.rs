// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_char;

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
        // SAFETY: every caller sizes `dest` to at least LOCALIZE_DEST_CAP bytes.
        let out = unsafe { core::slice::from_raw_parts_mut(dest.cast::<u8>(), LOCALIZE_DEST_CAP) };
        let _ = servercmd_text_bound(&scratch, out);
    }

    fn evidence(formatted: &[u8]) -> Option<Evidence<ServercmdTextClass>> {
        needs_truncation(formatted, LOCALIZE_DEST_CAP).then_some(Evidence {
            class: ServercmdTextClass::HostMessageText,
            value: None,
        })
    }
}

pub use game_data::caps::LOCALIZE_DEST_CAP;

pub const LOCALIZE_FORMAT_SCRATCH: usize = 2 * game_data::caps::LOCALIZE_EXPANDED_MAX;

fn text_len(s: &[u8]) -> usize {
    s.iter().position(|&b| b == 0).unwrap_or(s.len())
}

pub fn needs_truncation(formatted: &[u8], dest_len: usize) -> bool {
    text_len(formatted) >= dest_len
}

pub fn servercmd_text_bound(formatted: &[u8], dest: &mut [u8]) -> bool {
    let Some(cap) = dest.len().checked_sub(1) else {
        return false;
    };
    let text = text_len(formatted);
    let n = text.min(cap);
    if let (Some(d), Some(s)) = (dest.get_mut(..n), formatted.get(..n)) {
        d.copy_from_slice(s);
    }
    if let Some(slot) = dest.get_mut(n) {
        *slot = 0;
    }
    needs_truncation(formatted, dest.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::caps::LOCALIZE_EXPANDED_MAX;

    #[test]
    fn worst_case_expansion_fits_scratch_and_is_bounded_to_dest() {
        const _: () = assert!(LOCALIZE_FORMAT_SCRATCH > LOCALIZE_EXPANDED_MAX);
        const _: () = assert!(LOCALIZE_DEST_CAP < LOCALIZE_EXPANDED_MAX);
        let worst = vec![b'x'; LOCALIZE_EXPANDED_MAX];
        let mut dest = [0u8; LOCALIZE_DEST_CAP];
        assert!(servercmd_text_bound(&worst, &mut dest));
        assert_eq!(text_len(&dest), LOCALIZE_DEST_CAP - 1);
    }

    #[test]
    fn truncates_to_destination_size_minus_one_nul_terminated() {
        let formatted = vec![b'A'; 1000];
        let mut dest = [0xFFu8; LOCALIZE_DEST_CAP];
        assert!(servercmd_text_bound(&formatted, &mut dest));
        assert_eq!(
            &dest[..LOCALIZE_DEST_CAP - 1],
            &formatted[..LOCALIZE_DEST_CAP - 1]
        );
        assert_eq!(dest[LOCALIZE_DEST_CAP - 1], 0);
    }

    #[test]
    fn text_with_no_tokens_is_unchanged() {
        let formatted = b"hello world\0ignored tail";
        let mut dest = [0xFFu8; LOCALIZE_DEST_CAP];
        assert!(!servercmd_text_bound(formatted, &mut dest));
        assert_eq!(&dest[..11], b"hello world");
        assert_eq!(dest[11], 0);
    }

    #[test]
    fn exact_fit_is_not_truncated() {
        let formatted = vec![b'Z'; LOCALIZE_DEST_CAP - 1];
        let mut dest = [0xFFu8; LOCALIZE_DEST_CAP];
        assert!(!servercmd_text_bound(&formatted, &mut dest));
        assert_eq!(text_len(&dest), LOCALIZE_DEST_CAP - 1);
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
            let formatted = vec![b'q'; len];
            let mut dest = [0u8; LOCALIZE_DEST_CAP];
            assert_eq!(
                needs_truncation(&formatted, LOCALIZE_DEST_CAP),
                servercmd_text_bound(&formatted, &mut dest),
                "{len}"
            );
        }
    }

    #[test]
    fn the_switch_stays_locked_to_enforce() {
        use crate::protections::{Lock, Mode, registry::STEAM_018};
        assert_eq!(STEAM_018.lock(), Lock::Enforce);
        assert_eq!(STEAM_018.mode(), Mode::Enforce);
    }

    #[test]
    fn empty_destination_is_a_no_op() {
        let mut dest: [u8; 0] = [];
        assert!(!servercmd_text_bound(b"anything", &mut dest));
    }
}
