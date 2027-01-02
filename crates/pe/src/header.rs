// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::{Error, Source};

pub const E_LFANEW: usize = 0x3c;
pub const COFF_FROM_NT: usize = 4;
pub const COFF_NUMBER_OF_SECTIONS: usize = 2;
pub const COFF_TIME_DATE_STAMP: usize = 4;
pub const COFF_SIZE_OF_OPTIONAL_HEADER: usize = 16;
pub const OPT_FROM_NT: usize = 24;
pub const OPT_ENTRY_POINT: usize = 16;
pub const OPT_IMAGE_BASE: usize = 24;
pub const OPT_SIZE_OF_IMAGE: usize = 56;
pub const OPT_SIZE_OF_HEADERS: usize = 60;
pub const OPT_NUMBER_OF_RVA_AND_SIZES: usize = 108;
pub const OPT_DATA_DIRECTORIES: usize = 112;
pub const SECTION_HEADER_SIZE: usize = 40;
pub const SEC_VIRTUAL_SIZE: usize = 8;
pub const SEC_VIRTUAL_ADDRESS: usize = 12;
pub const SEC_SIZE_OF_RAW_DATA: usize = 16;
pub const SEC_POINTER_TO_RAW_DATA: usize = 20;
pub const SEC_CHARACTERISTICS: usize = 36;

pub fn read_array<const N: usize, S: Source + ?Sized>(
    src: &S,
    at: usize,
) -> Result<[u8; N], Error> {
    let mut b = [0u8; N];
    if src.read_at(at, &mut b) {
        Ok(b)
    } else {
        Err(Error::Truncated)
    }
}

pub fn read_u16<S: Source + ?Sized>(src: &S, at: usize) -> Result<u16, Error> {
    read_array(src, at).map(u16::from_le_bytes)
}

pub fn read_u32<S: Source + ?Sized>(src: &S, at: usize) -> Result<u32, Error> {
    read_array(src, at).map(u32::from_le_bytes)
}

pub fn offset(base: usize, by: usize) -> Result<usize, Error> {
    base.checked_add(by).ok_or(Error::Truncated)
}
