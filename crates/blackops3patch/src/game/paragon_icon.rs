// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{c_char, c_void};

use crate::hooks::Hook;
use crate::protections::steam::paragon_icon_index::{
    ParagonIconInput, icon_id_in_table, record_index,
};

pub type ParagonIconImageFn = unsafe extern "system" fn(i32, i32, *mut *mut c_void);

pub type ParagonIconNameFn = unsafe extern "system" fn(i32, i32) -> *const c_char;

pub type ParagonIconLookupFn = unsafe extern "system" fn(i32, i32) -> *const u8;

pub static PARAGON_ICON_IMAGE: Hook<ParagonIconImageFn> = Hook::new(
    "hkParagonIcon_GetImage",
    game_data::addr::PARAGON_ICON_IMAGE,
)
.protective();

pub static PARAGON_ICON_NAME: Hook<ParagonIconNameFn> =
    Hook::new("hkParagonIcon_GetName", game_data::addr::PARAGON_ICON_NAME).protective();

pub fn paragon_icon_input(
    mode: i32,
    id: i32,
    lookup: impl FnOnce(i32, i32) -> usize,
    table: Option<usize>,
) -> ParagonIconInput {
    let record = if icon_id_in_table(id) {
        let ret = lookup(mode, id);
        table.and_then(|t| record_index(ret, t, mode))
    } else {
        None
    };
    ParagonIconInput { id, record }
}

#[cfg(windows)]
pub use sys::{hk_paragon_icon_get_image, hk_paragon_icon_get_name};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::{game_fn, game_ptr};
    use crate::protections::sites;
    use crate::protections::{Decision, LiveTelemetry};
    use game_data::addr;

    fn refused(mode: i32, id: i32) -> bool {
        // SAFETY: PARAGON_ICON_LOOKUP is `const u8*(i32, i32)` in the game image.
        let lookup = unsafe { game_fn::<ParagonIconLookupFn>(addr::PARAGON_ICON_LOOKUP) };
        let table = game_ptr(addr::PARAGON_ICON_TABLE).map(|p| p.as_ptr() as usize);
        let input = paragon_icon_input(
            mode,
            id,
            // SAFETY: the id is in 0..64, and the lookup itself returns null for a bad mode.
            |m, i| lookup.map_or(0, |f| unsafe { f(m, i) } as usize),
            table,
        );
        sites::paragon_icon(&input, &LiveTelemetry) == Decision::Block
    }

    // STEAM-025: Player icon IDs outside their table.
    pub unsafe extern "system" fn hk_paragon_icon_get_image(
        mode: i32,
        id: i32,
        out: *mut *mut c_void,
    ) {
        let no_icon = || {
            if !out.is_null() {
                // SAFETY: the wrapper's own first act is this same store through `out`.
                unsafe { out.write(core::ptr::null_mut()) };
            }
        };
        let Some(original) = PARAGON_ICON_IMAGE.original() else {
            no_icon();
            return;
        };
        if refused(mode, id) {
            no_icon();
            return;
        }
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(mode, id, out) }
    }

    // STEAM-025: Player icon IDs outside their table.
    pub unsafe extern "system" fn hk_paragon_icon_get_name(mode: i32, id: i32) -> *const c_char {
        let Some(original) = PARAGON_ICON_NAME.original() else {
            return core::ptr::null();
        };
        if refused(mode, id) {
            return core::ptr::null();
        }
        // SAFETY: trampoline call with the game's own arguments.
        unsafe { original(mode, id) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::steam::paragon_icon_index::{
        PARAGON_ICON_MODE_STRIDE, PARAGON_ICON_RECORD,
    };
    use core::cell::Cell;

    const TABLE: usize = 0x2000_0000;

    fn record(mode: usize, index: usize) -> usize {
        TABLE + mode * PARAGON_ICON_MODE_STRIDE + index * PARAGON_ICON_RECORD
    }

    #[test]
    fn an_out_of_range_id_never_reaches_the_lookup() {
        for id in [-1, i32::MIN, 64, 255, i32::MAX] {
            let called = Cell::new(false);
            let input = paragon_icon_input(
                1,
                id,
                |_, _| {
                    called.set(true);
                    record(1, 0)
                },
                Some(TABLE),
            );
            assert!(!called.get(), "{id}");
            assert_eq!(input.record, None);
        }
    }

    #[test]
    fn an_in_range_id_reports_the_record_the_lookup_found() {
        let input = paragon_icon_input(1, 7, |_, _| record(1, 7), Some(TABLE));
        assert_eq!(
            input,
            ParagonIconInput {
                id: 7,
                record: Some(7)
            }
        );
        let past = paragon_icon_input(1, 63, |_, _| record(1, 64), Some(TABLE));
        assert_eq!(past.record, Some(64));
        let null = paragon_icon_input(1, 0, |_, _| 0, Some(TABLE));
        assert_eq!(null.record, None);
    }

    #[cfg(windows)]
    #[test]
    fn a_refused_icon_is_null_and_never_reaches_the_game() {
        use core::sync::atomic::{AtomicU32, Ordering::SeqCst};
        static RAN: AtomicU32 = AtomicU32::new(0);
        unsafe extern "system" fn image(_: i32, _: i32, _: *mut *mut c_void) {
            RAN.fetch_add(1, SeqCst);
        }
        unsafe extern "system" fn name(_: i32, _: i32) -> *const c_char {
            RAN.fetch_add(1, SeqCst);
            c"icon".as_ptr()
        }
        let refuses = |what: &str| {
            for id in [-1, 64, 255] {
                let mut out = core::ptr::dangling_mut::<c_void>();
                // SAFETY: `out` is null or writable, and the fakes read no argument.
                let name = unsafe {
                    hk_paragon_icon_get_image(1, id, &mut out);
                    hk_paragon_icon_get_image(1, id, core::ptr::null_mut());
                    hk_paragon_icon_get_name(1, id)
                };
                assert!(out.is_null() && name.is_null(), "{id}, {what}");
            }
        };
        let originals = (
            PARAGON_ICON_IMAGE.stand_in(image),
            PARAGON_ICON_NAME.stand_in(name),
        );
        refuses("hooked");
        drop(originals);
        refuses("no original");
        assert_eq!(RAN.load(SeqCst), 0);
    }

    #[test]
    fn an_unresolved_table_accepts_no_record() {
        let input = paragon_icon_input(1, 7, |_, _| record(1, 7), None);
        assert_eq!(input.record, None);
    }
}
