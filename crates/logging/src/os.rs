// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{Clock, LineBuf, Timestamp};
use core::fmt::Write as _;

pub fn output_debug_string(args: core::fmt::Arguments<'_>) {
    let mut line = LineBuf::<513>::with_reserve(1);
    let _ = line.write_fmt(args);
    if !line.push_reserved("\0") {
        return;
    }
    // SAFETY: `line` ends in the NUL just pushed and outlives the call.
    unsafe {
        windows_sys::Win32::System::Diagnostics::Debug::OutputDebugStringA(line.as_bytes().as_ptr())
    };
}

pub fn delete_pending(file: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_STANDARD_INFO, FileStandardInfo, GetFileInformationByHandleEx,
    };
    let mut info = FILE_STANDARD_INFO::default();
    // SAFETY: `file` is an open handle; `info` is writable and its size is the one passed.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStandardInfo,
            (&raw mut info).cast(),
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    ok != 0 && info.DeletePending != 0
}

#[derive(Clone, Copy, Default, Debug)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = Default::default();
        // SAFETY: `t` is a valid, writable SYSTEMTIME that outlives the call.
        unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
        Timestamp {
            year: t.wYear,
            month: u8::try_from(t.wMonth).unwrap_or(0),
            day: u8::try_from(t.wDay).unwrap_or(0),
            hour: u8::try_from(t.wHour).unwrap_or(0),
            minute: u8::try_from(t.wMinute).unwrap_or(0),
            second: u8::try_from(t.wSecond).unwrap_or(0),
            millis: t.wMilliseconds,
        }
    }

    fn thread_id(&self) -> u32 {
        // SAFETY: GetCurrentThreadId has no preconditions.
        unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }
    }
}
