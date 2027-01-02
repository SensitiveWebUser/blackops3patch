// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![allow(non_snake_case)]

pub const E_FAIL: i32 = 0x8000_4005_u32 as i32;

macro_rules! forwarders {
    ($( $name:ident ( $($arg:ident : $ty:ty),* $(,)? ); )*) => {
        #[cfg(test)]
        const FORWARDED: [(&str, usize); 12] = [
            $( (stringify!($name), 0 $(+ { let _ = stringify!($arg); 1 })*) ),*
        ];

        $(
            /// # Safety
            /// The caller's contract is the system export's contract.
            #[cfg(windows)]
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $name($($arg: $ty),*) -> i32 {
                #[allow(clippy::panic)]
                const NAME: &core::ffi::CStr = match core::ffi::CStr::from_bytes_with_nul(
                    concat!(stringify!($name), "\0").as_bytes(),
                ) {
                    Ok(name) => name,
                    Err(_) => panic!("forwarder name is not a C string"),
                };
                match crate::shell::real_proc(NAME) {
                    Some(addr) => {
                        // SAFETY: non-null `GetProcAddress` result for the same-named export.
                        let real = unsafe {
                            core::mem::transmute::<usize, unsafe extern "system" fn($($ty),*) -> i32>(addr)
                        };
                        // SAFETY: the caller passes what the system export of this name accepts.
                        unsafe { real($($arg),*) }
                    }
                    None => E_FAIL,
                }
            }
        )*
    };
}

#[cfg(windows)]
use core::ffi::c_void;
#[cfg(windows)]
type P = *mut c_void;

forwarders! {
    DirectSoundCreate(guid: P, out: P, outer: P);
    DirectSoundEnumerateA(cb: P, ctx: P);
    DirectSoundEnumerateW(cb: P, ctx: P);
    DllCanUnloadNow();
    DllGetClassObject(rclsid: P, riid: P, out: P);
    DirectSoundCaptureCreate(guid: P, out: P, outer: P);
    DirectSoundCaptureEnumerateA(cb: P, ctx: P);
    DirectSoundCaptureEnumerateW(cb: P, ctx: P);
    GetDeviceID(src: P, dest: P);
    DirectSoundFullDuplexCreate(
        capture_guid: P,
        render_guid: P,
        capture_desc: P,
        render_desc: P,
        hwnd: P,
        level: u32,
        full_duplex: P,
        capture_buffer: P,
        render_buffer: P,
        outer: P,
    );
    DirectSoundCreate8(guid: P, out: P, outer: P);
    DirectSoundCaptureCreate8(guid: P, out: P, outer: P);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwarded_names_are_the_contract_list() {
        let names: Vec<&str> = FORWARDED.iter().map(|(n, _)| *n).collect();
        let contract: Vec<&str> = contracts::exports::DSOUND_EXPORTS
            .iter()
            .map(|(_, n)| *n)
            .collect();
        assert_eq!(names, contract);
    }

    #[test]
    fn forwarded_arities_match_the_sdk_signatures() {
        let arities: Vec<usize> = FORWARDED.iter().map(|(_, a)| *a).collect();
        assert_eq!(arities, [3, 2, 2, 0, 3, 3, 2, 2, 2, 10, 3, 3]);
    }
}
