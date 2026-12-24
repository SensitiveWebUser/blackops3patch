// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char, c_void};

use crate::hooks::Hook;
use crate::protections::sites::{PackageElementInput, PackageFieldInput};
use crate::protections::{Decision, Telemetry, activity};

use game_data::netproto::datamask;
use game_data::netproto::lobby_type::FIELD_LAST as LOBBY_TYPE_LAST;
use game_data::netproto::nat_type::UNKNOWN as NAT_TYPE_UNKNOWN;

const LOBBY_TYPE_RANGE: u8 = 0;
const DATAMASK_ZERO: u8 = 1;
const DATAMASK_BIT_9: u8 = 2;
const NAT_TYPE_CLAMPED: u8 = 3;
const PACKAGE_CLASSES: [&str; 4] = [
    "lobby-type-out-of-range",
    "datamask-zero",
    "datamask-bit-9-while-idle",
    "nattype-above-unknown",
];

pub fn package_class(code: u8) -> Option<&'static str> {
    activity::named(&PACKAGE_CLASSES, code)
}

const LOBBY_TYPE_KEYS: [&CStr; 3] = [c"lobbytype", c"srclobbytype", c"destlobbytype"];

fn gated(
    key: &CStr,
    value: i64,
    reading: bool,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
) -> bool {
    gate(&PackageFieldInput {
        key,
        value,
        reading,
    }) == Decision::Continue
}

pub fn package_filter_int(
    val: i32,
    key: &CStr,
    reading: bool,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !gated(key, i64::from(val), reading, gate) {
        return false;
    }
    let in_range = u32::try_from(val).is_ok_and(|v| v <= LOBBY_TYPE_LAST);
    lobby_type_ok(key, in_range, &activity::NET_005, &ieq, t)
}

fn is_lobby_type_key(key: &CStr, ieq: &impl Fn(&CStr, &CStr) -> bool) -> bool {
    LOBBY_TYPE_KEYS.iter().any(|k| ieq(key, k))
}

fn lobby_type_ok(
    key: &CStr,
    in_range: bool,
    record: &activity::Activity,
    ieq: &impl Fn(&CStr, &CStr) -> bool,
    t: &impl Telemetry,
) -> bool {
    if !is_lobby_type_key(key, ieq) {
        return true;
    }
    record.count(activity::verdict(in_range, LOBBY_TYPE_RANGE), t);
    in_range
}

// NET-007: Bad lobby data mask.
pub fn package_filter_uint(
    val: u32,
    key: &CStr,
    reading: bool,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    datamask_state: impl FnOnce() -> i32,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !gated(key, i64::from(val), reading, gate)
        || !lobby_type_ok(key, val <= LOBBY_TYPE_LAST, &activity::NET_006, &ieq, t)
    {
        return false;
    }
    if ieq(key, c"datamask") {
        if val == 0 {
            activity::NET_007.acted(DATAMASK_ZERO, t);
            return false;
        }
        let state = datamask_state()
            .wrapping_shl(datamask::STATE_SHIFT)
            .wrapping_shr(datamask::STATE_SHIFT);
        if state != 0 {
            activity::NET_007.passed(t);
            return true;
        }
        let ok = val & datamask::BIT_9 == 0;
        activity::NET_007.count(activity::verdict(ok, DATAMASK_BIT_9), t);
        return ok;
    }
    true
}

pub fn package_filter_uchar(
    val: &mut u8,
    key: &CStr,
    reading: bool,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !gated(key, i64::from(*val), reading, gate) {
        return false;
    }
    if ieq(key, c"nattype") {
        let ok = *val <= NAT_TYPE_UNKNOWN;
        activity::NET_008.count(activity::verdict(ok, NAT_TYPE_CLAMPED), t);
        if !ok {
            *val = NAT_TYPE_UNKNOWN;
        }
    }
    true
}

pub struct PackagedField<'k> {
    pub key: &'k CStr,
    pub reading: bool,
}

pub fn package_int_hook<'k>(
    succeeded: bool,
    value: impl FnOnce() -> i32,
    field: impl FnOnce() -> PackagedField<'k>,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !succeeded {
        return false;
    }
    let v = value();
    let f = field();
    package_filter_int(v, f.key, f.reading, ieq, gate, t)
}

pub fn package_uint_hook<'k>(
    succeeded: bool,
    value: impl FnOnce() -> u32,
    field: impl FnOnce() -> PackagedField<'k>,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    datamask_state: impl FnOnce() -> i32,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !succeeded {
        return false;
    }
    let v = value();
    let f = field();
    package_filter_uint(v, f.key, f.reading, ieq, datamask_state, gate, t)
}

pub fn package_uchar_hook<'k, 's>(
    succeeded: bool,
    slot: impl FnOnce() -> Option<&'s mut u8>,
    field: impl FnOnce() -> PackagedField<'k>,
    ieq: impl Fn(&CStr, &CStr) -> bool,
    gate: impl FnOnce(&PackageFieldInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> bool {
    if !succeeded {
        return false;
    }
    let Some(slot) = slot() else {
        return true;
    };
    let mut v = *slot;
    let f = field();
    let out = package_filter_uchar(&mut v, f.key, f.reading, ieq, gate, t);
    *slot = v;
    out
}

pub fn package_element_filter(
    reading: bool,
    overflowed: bool,
    original: impl FnOnce() -> i32,
    gate: impl FnOnce(&PackageElementInput) -> Decision,
) -> i32 {
    if gate(&PackageElementInput {
        reading,
        overflowed,
    }) == Decision::Block
    {
        return 0;
    }
    original()
}

pub type PackageIntFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut i32) -> u8;
pub type PackageUIntFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut u32) -> u8;
pub type PackageUCharFn = unsafe extern "system" fn(*mut c_void, *const c_char, *mut u8) -> u8;
pub type PackageElementFn = unsafe extern "system" fn(*mut c_void, i32) -> i32;

pub static PACKAGE_INT: Hook<PackageIntFn> = Hook::new(
    "hkLobbyMsgRW_PackageInt",
    game_data::addr::LOBBY_MSG_RW_PACKAGE_INT,
)
.protective();
pub static PACKAGE_UINT: Hook<PackageUIntFn> = Hook::new(
    "hkLobbyMsgRW_PackageUInt",
    game_data::addr::LOBBY_MSG_RW_PACKAGE_UINT,
)
.protective();
pub static PACKAGE_UCHAR: Hook<PackageUCharFn> = Hook::new(
    "hkLobbyMsgRW_PackageUChar",
    game_data::addr::LOBBY_MSG_RW_PACKAGE_UCHAR,
)
.protective();

pub static PACKAGE_ELEMENT: Hook<PackageElementFn> = Hook::new(
    "hkLobbyMsgRW_PackageElement",
    game_data::addr::LOBBY_MSG_RW_PACKAGE_ELEMENT,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_package_element, hk_package_int, hk_package_uchar, hk_package_uint};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::live;
    use crate::protections::{LiveTelemetry, sites};

    fn key_of<'k>(key: *const c_char) -> &'k CStr {
        if key.is_null() {
            return c"";
        }
        // SAFETY: the game passes a NUL-terminated string literal as the field key.
        unsafe { CStr::from_ptr(key) }
    }

    fn lm_u32(lm: *mut c_void, offset: usize) -> u32 {
        if lm.is_null() {
            return 0;
        }
        // SAFETY: `offset..offset + 4` lies inside the game's LobbyMsg fields; unaligned read.
        unsafe { lm.cast::<u8>().add(offset).cast::<u32>().read_unaligned() }
    }

    fn reading(lm: *mut c_void) -> bool {
        crate::net::msg::is_read_package(
            lm_u32(lm, crate::net::msg::OFF_PACKAGE_TYPE).cast_signed(),
        )
    }

    fn overflowed(lm: *mut c_void) -> bool {
        lm_u32(lm, crate::net::msg::OFF_OVERFLOWED) != 0
    }

    /// # Safety
    /// A non-null `val` must be readable.
    unsafe fn read_out<T: Copy + Default>(val: *const T) -> T {
        if val.is_null() {
            return T::default();
        }
        // SAFETY: non-null and readable, per the caller.
        unsafe { val.read_unaligned() }
    }

    fn field_of<'k>(lm: *mut c_void, key: *const c_char) -> PackagedField<'k> {
        PackagedField {
            key: key_of(key),
            reading: reading(lm),
        }
    }

    // NET-035: Reads past the end of a lobby message.
    /// Both fields are read before the original runs: had the message already overflowed?
    pub unsafe extern "system" fn hk_package_element(lm: *mut c_void, add_element: i32) -> i32 {
        let Some(original) = PACKAGE_ELEMENT.original() else {
            return 0;
        };
        package_element_filter(
            reading(lm),
            overflowed(lm),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(lm, add_element) },
            |i| sites::package_element(i, &LiveTelemetry),
        )
    }

    // NET-005: Lobby type out of range (signed fields).
    pub unsafe extern "system" fn hk_package_int(
        lm: *mut c_void,
        key: *const c_char,
        val: *mut i32,
    ) -> u8 {
        let Some(original) = PACKAGE_INT.original() else {
            return 0;
        };
        // SAFETY: trampoline call with the game's own arguments.
        let succeeded = unsafe { original(lm, key, val) } != 0;
        u8::from(package_int_hook(
            succeeded,
            // SAFETY: a non-null `val` is the game's output slot the original just wrote.
            || unsafe { read_out(val) },
            || field_of(lm, key),
            live::stricmp_eq,
            |i| sites::package_field(i, &LiveTelemetry),
            &LiveTelemetry,
        ))
    }

    // NET-006: Lobby type out of range (unsigned fields).
    pub unsafe extern "system" fn hk_package_uint(
        lm: *mut c_void,
        key: *const c_char,
        val: *mut u32,
    ) -> u8 {
        let Some(original) = PACKAGE_UINT.original() else {
            return 0;
        };
        // SAFETY: trampoline call with the game's own arguments.
        let succeeded = unsafe { original(lm, key, val) } != 0;
        u8::from(package_uint_hook(
            succeeded,
            // SAFETY: a non-null `val` is the game's output slot the original just wrote.
            || unsafe { read_out(val) },
            || field_of(lm, key),
            live::stricmp_eq,
            live::datamask_state,
            |i| sites::package_field(i, &LiveTelemetry),
            &LiveTelemetry,
        ))
    }

    // NET-008: NAT type out of range.
    pub unsafe extern "system" fn hk_package_uchar(
        lm: *mut c_void,
        key: *const c_char,
        val: *mut u8,
    ) -> u8 {
        let Some(original) = PACKAGE_UCHAR.original() else {
            return 0;
        };
        // SAFETY: trampoline call with the game's own arguments.
        let succeeded = unsafe { original(lm, key, val) } != 0;
        u8::from(package_uchar_hook(
            succeeded,
            // SAFETY: a non-null `val` is the output slot just written; nothing else refers to it.
            || unsafe { val.as_mut() },
            || field_of(lm, key),
            live::stricmp_eq,
            |i| sites::package_field(i, &LiveTelemetry),
            &LiveTelemetry,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::CountOnly;
    use core::cell::Cell;
    use std::ffi::CString;

    fn ieq(a: &CStr, b: &CStr) -> bool {
        crate::net::ascii_stricmp_eq(a.to_bytes(), b.to_bytes())
    }

    fn open(_: &PackageFieldInput<'_>) -> Decision {
        Decision::Continue
    }

    fn int(val: i32, key: &str) -> bool {
        let k = CString::new(key).unwrap();
        package_filter_int(val, &k, true, ieq, open, &CountOnly)
    }

    fn uint(val: u32, key: &str, state: impl FnOnce() -> i32) -> bool {
        let k = CString::new(key).unwrap();
        package_filter_uint(val, &k, true, ieq, state, open, &CountOnly)
    }

    fn uchar(val: &mut u8, key: &str) -> bool {
        let k = CString::new(key).unwrap();
        package_filter_uchar(val, &k, true, ieq, open, &CountOnly)
    }

    #[test]
    fn net_043_refuses_targetlobby_2_through_the_site() {
        use crate::protections::CountOnly;
        use crate::protections::sites::package_field;
        let read = |val: i32| {
            package_filter_int(
                val,
                c"targetlobby",
                true,
                ieq,
                |i| package_field(i, &CountOnly),
                &CountOnly,
            )
        };
        assert!(!read(2));
        assert!(!read(-1));
        assert!(read(0));
        assert!(read(1));
    }

    #[test]
    fn package_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        for a in [
            &activity::NET_005,
            &activity::NET_006,
            &activity::NET_007,
            &activity::NET_008,
        ] {
            let _ = a.take();
        }
        let read_int = |v, key: &CStr| package_filter_int(v, key, true, ieq, open, &t);
        assert!(read_int(1, c"lobbytype"));
        assert!(!read_int(7, c"destlobbytype"));
        assert!(read_int(7, c"heartbeatnum"), "another key is not checked");
        assert_eq!(counts(&activity::NET_005), (2, 1, 1, 0));
        let read_uint =
            |v, key: &CStr, state| package_filter_uint(v, key, true, ieq, || state, open, &t);
        assert!(read_uint(2, c"srclobbytype", 0));
        assert!(!read_uint(3, c"srclobbytype", 0));
        assert_eq!(counts(&activity::NET_006), (2, 1, 1, 0));
        assert!(read_uint(0x200, c"datamask", 1));
        assert!(!read_uint(0x200, c"datamask", 0));
        assert!(!read_uint(0, c"datamask", 0));
        let s = activity::NET_007.take();
        assert_eq!((s.checked, s.passed, s.acted), (3, 1, 2));
        assert_eq!((s.reasons[1], s.reasons[2]), (1, 1));
        let mut v = 3;
        assert!(package_filter_uchar(
            &mut v, c"nattype", true, ieq, open, &t
        ));
        let mut v = 9;
        assert!(package_filter_uchar(
            &mut v, c"NatType", true, ieq, open, &t
        ));
        assert_eq!(v, NAT_TYPE_UNKNOWN);
        assert_eq!(counts(&activity::NET_008), (2, 1, 1, 0));
        assert_eq!(package_class(2), Some("datamask-bit-9-while-idle"));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn package_int_filter_rows() {
        assert!(int(2, "lobbytype"));
        assert!(!int(3, "LobbyType"));
        assert!(!int(-1, "srclobbytype"));
        assert!(!int(99, "destlobbytype"));
        assert!(int(0, "destlobbytype"));
        assert!(int(99, "heartbeatnum"));
        assert!(int(i32::MIN, "lobbytypes"));
    }

    #[test]
    fn net_043_tightens_lobbytype_to_one_through_the_site() {
        use crate::protections::CountOnly;
        use crate::protections::sites::package_field;
        let read = |val: i32, key: &str| {
            let k = CString::new(key).unwrap();
            package_filter_int(
                val,
                &k,
                true,
                ieq,
                |i| package_field(i, &CountOnly),
                &CountOnly,
            )
        };
        assert!(read(0, "lobbytype"));
        assert!(read(1, "lobbytype"));
        assert!(!read(2, "lobbytype"));
        assert!(!read(3, "lobbytype"));
        assert!(read(2, "srclobbytype"));
        assert!(read(2, "destlobbytype"));
    }

    #[test]
    fn package_uint_filter_rows() {
        let no_state = || -> i32 { panic!("datamask state must not be read") };
        assert!(!uint(0xFFFF_FFFF, "lobbytype", no_state));
        assert!(uint(2, "lobbytype", no_state));
        assert!(!uint(3, "SRCLOBBYTYPE", no_state));
        assert!(uint(77, "other", no_state));
        assert!(!uint(0, "datamask", no_state));
        assert!(!uint(0x200, "datamask", || 0));
        assert!(uint(0x1FF, "datamask", || 0));
        assert!(!uint(0x200, "DataMask", || 0x10));
        assert!(uint(0x200, "datamask", || 0x8));
        assert!(uint(0x200, "datamask", || 0x1));
        assert!(uint(0xFFFF_FFFF, "datamask", || -1));
        assert!(!uint(0xFFFF_FFFF, "datamask", || 0x7FFF_FFF0));
    }

    #[test]
    fn package_uchar_filter_rows() {
        let mut v = 9;
        assert!(uchar(&mut v, "nattype"));
        assert_eq!(v, 4);
        let mut v = 4;
        assert!(uchar(&mut v, "NATTYPE"));
        assert_eq!(v, 4);
        let mut v = 255;
        assert!(uchar(&mut v, "nattype"));
        assert_eq!(v, 4);
        let mut v = 200;
        assert!(uchar(&mut v, "other"));
        assert_eq!(v, 200);
        let mut v = 3;
        assert!(uchar(&mut v, "nattype"));
        assert_eq!(v, 3);
    }

    #[test]
    fn package_field_gate_block_takes_existing_drop_path() {
        let seen = core::cell::RefCell::new(Vec::new());
        let block = |i: &PackageFieldInput<'_>| {
            seen.borrow_mut()
                .push((i.key.to_bytes().to_vec(), i.value, i.reading));
            Decision::Block
        };
        let no_cmp = |_: &CStr, _: &CStr| -> bool { panic!("no key compared") };
        assert!(!package_filter_int(
            -5,
            c"heartbeatnum",
            true,
            no_cmp,
            block,
            &CountOnly
        ));
        assert!(!package_filter_uint(
            u32::MAX,
            c"datamask",
            false,
            no_cmp,
            || panic!("state read"),
            block,
            &CountOnly
        ));
        let mut v = 9;
        assert!(!package_filter_uchar(
            &mut v, c"nattype", true, no_cmp, block, &CountOnly
        ));
        assert_eq!(v, 9, "a Block must not clamp");
        assert_eq!(
            *seen.borrow(),
            [
                (b"heartbeatnum".to_vec(), -5, true),
                (b"datamask".to_vec(), i64::from(u32::MAX), false),
                (b"nattype".to_vec(), 9, true),
            ]
        );
    }

    fn no_field<'k>() -> PackagedField<'k> {
        panic!("the field must not be read")
    }

    #[test]
    fn a_failed_original_is_passed_through_unread() {
        let no_cmp = |_: &CStr, _: &CStr| -> bool { panic!("no key compared") };
        let no_gate = |_: &PackageFieldInput<'_>| -> Decision { panic!("gate must not run") };
        assert!(!package_int_hook(
            false,
            || panic!("value read"),
            no_field,
            no_cmp,
            no_gate,
            &CountOnly
        ));
        assert!(!package_uint_hook(
            false,
            || panic!("value read"),
            no_field,
            no_cmp,
            || panic!("state read"),
            no_gate,
            &CountOnly
        ));
        assert!(!package_uchar_hook(
            false,
            || panic!("slot read"),
            no_field,
            no_cmp,
            no_gate,
            &CountOnly
        ));
    }

    #[test]
    fn a_null_uchar_slot_keeps_the_success_unfiltered() {
        let no_gate = |_: &PackageFieldInput<'_>| -> Decision { panic!("gate must not run") };
        assert!(package_uchar_hook(
            true,
            || None,
            no_field,
            ieq,
            no_gate,
            &CountOnly
        ));
    }

    #[test]
    fn package_hooks_filter_after_success() {
        let field = |key: &'static CStr| move || PackagedField { key, reading: true };
        assert!(package_int_hook(
            true,
            || 1,
            field(c"lobbytype"),
            ieq,
            open,
            &CountOnly
        ));
        assert!(!package_int_hook(
            true,
            || 3,
            field(c"lobbytype"),
            ieq,
            open,
            &CountOnly
        ));
        assert!(package_uint_hook(
            true,
            || 0x200,
            field(c"datamask"),
            ieq,
            || 1,
            open,
            &CountOnly
        ));
        assert!(!package_uint_hook(
            true,
            || 0,
            field(c"datamask"),
            ieq,
            || 1,
            open,
            &CountOnly
        ));
        let mut v = 9u8;
        assert!(package_uchar_hook(
            true,
            || Some(&mut v),
            field(c"nattype"),
            ieq,
            open,
            &CountOnly
        ));
        assert_eq!(v, NAT_TYPE_UNKNOWN);
        let mut v = 9u8;
        let block = |_: &PackageFieldInput<'_>| Decision::Block;
        assert!(!package_uchar_hook(
            true,
            || Some(&mut v),
            field(c"nattype"),
            ieq,
            block,
            &CountOnly
        ));
        assert_eq!(v, 9, "a Block writes the byte back unchanged");
    }

    #[test]
    fn package_hooks_hand_the_field_to_the_gate() {
        let seen = core::cell::RefCell::new(Vec::new());
        let gate = |i: &PackageFieldInput<'_>| {
            seen.borrow_mut()
                .push((i.key.to_bytes().to_vec(), i.value, i.reading));
            Decision::Continue
        };
        let f = |reading| {
            move || PackagedField {
                key: c"heartbeatnum",
                reading,
            }
        };
        assert!(package_int_hook(
            true,
            || -5,
            f(false),
            ieq,
            gate,
            &CountOnly
        ));
        assert!(package_uint_hook(
            true,
            || 7,
            f(true),
            ieq,
            || 0,
            gate,
            &CountOnly
        ));
        let mut v = 3u8;
        assert!(package_uchar_hook(
            true,
            || Some(&mut v),
            f(false),
            ieq,
            gate,
            &CountOnly
        ));
        assert_eq!(
            *seen.borrow(),
            [
                (b"heartbeatnum".to_vec(), -5, false),
                (b"heartbeatnum".to_vec(), 7, true),
                (b"heartbeatnum".to_vec(), 3, false),
            ]
        );
    }

    fn element_gate(i: &PackageElementInput) -> Decision {
        crate::protections::sites::package_element(i, &crate::protections::CountOnly)
    }

    #[test]
    fn not_overflowed_calls_original() {
        for reading in [true, false] {
            for want in [0, 1, 0x101, -1] {
                let calls = Cell::new(0);
                let got = package_element_filter(
                    reading,
                    false,
                    || {
                        calls.set(calls.get() + 1);
                        want
                    },
                    element_gate,
                );
                assert_eq!((got, calls.get()), (want, 1));
            }
        }
    }

    #[test]
    fn overflowed_read_returns_zero_without_the_original() {
        let got =
            package_element_filter(true, true, || panic!("original must not run"), element_gate);
        assert_eq!(got, 0);
    }

    #[test]
    fn overflowed_write_still_calls_original() {
        assert_eq!(package_element_filter(false, true, || 1, element_gate), 1);
    }

    use proptest::prelude::prop_oneof;
    use proptest::strategy::Strategy as _;

    fn key() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
        let named = proptest::sample::select(vec![
            "lobbytype",
            "srclobbytype",
            "destlobbytype",
            "targetlobby",
            "nattype",
            "datamask",
        ]);
        prop_oneof![
            3 => (named, proptest::collection::vec(proptest::bool::ANY, 16)).prop_map(|(n, up)| {
                n.bytes().zip(up).map(|(b, u)| if u { b.to_ascii_uppercase() } else { b }).collect()
            }),
            2 => proptest::collection::vec(1u8..=255, 0..4096),
        ]
    }

    fn site(i: &PackageFieldInput<'_>) -> Decision {
        crate::protections::sites::package_field(i, &crate::protections::CountOnly)
    }

    fn net_043_holds(got: bool, reading: bool, k: &CStr, val: i64) -> bool {
        let checked = got && reading;
        !(checked && ieq(k, c"lobbytype") && val > 1)
            && !(checked && ieq(k, c"targetlobby") && !(0..=1).contains(&val))
    }

    proptest::proptest! {
        #[test]
        fn package_filter_int_never_panics(
            val: i32, reading: bool, key in key(),
        ) {
            let k = CString::new(key).unwrap();
            let got = package_filter_int(val, &k, reading, ieq, site, &CountOnly);
            if got && is_lobby_type_key(&k, &ieq) {
                proptest::prop_assert!((0..=LOBBY_TYPE_LAST.cast_signed()).contains(&val));
            }
            proptest::prop_assert!(net_043_holds(got, reading, &k, i64::from(val)));
        }

        #[test]
        fn package_filter_uint_never_panics(
            val: u32, reading: bool, state: i32, key in key(),
        ) {
            let k = CString::new(key).unwrap();
            let got = package_filter_uint(val, &k, reading, ieq, || state, site, &CountOnly);
            if got && is_lobby_type_key(&k, &ieq) {
                proptest::prop_assert!(val <= LOBBY_TYPE_LAST);
            }
            proptest::prop_assert!(net_043_holds(got, reading, &k, i64::from(val)));
        }

        #[test]
        fn package_filter_uchar_never_panics(
            mut val: u8, reading: bool, key in key(),
        ) {
            let k = CString::new(key).unwrap();
            let got = package_filter_uchar(&mut val, &k, reading, ieq, site, &CountOnly);
            if got && ieq(&k, c"nattype") {
                proptest::prop_assert!(val <= NAT_TYPE_UNKNOWN);
            }
        }
    }
}
