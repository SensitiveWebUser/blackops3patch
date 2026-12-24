// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![forbid(unsafe_code)]
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use core::fmt;

pub const MAX_ENTRIES: usize = 65_536;

pub trait Source {
    fn read_at(&self, offset: usize, out: &mut [u8]) -> bool;
}

impl Source for [u8] {
    fn read_at(&self, offset: usize, out: &mut [u8]) -> bool {
        let Some(end) = offset.checked_add(out.len()) else {
            return false;
        };
        match self.get(offset..end) {
            Some(src) => {
                out.copy_from_slice(src);
                true
            }
            None => false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    Truncated,
    BadDosMagic,
    BadLfanew,
    BadNtSignature,
    NotAmd64,
    NotPe32Plus,
    NoExportDirectory,
    RvaOutsideImage(u32),
    UnterminatedName,
    TooManyEntries,
    BadUnwindInfo(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Truncated => f.write_str("PE image is truncated"),
            Error::BadDosMagic => f.write_str("missing MZ signature"),
            Error::BadLfanew => f.write_str("invalid e_lfanew"),
            Error::BadNtSignature => f.write_str("missing PE signature"),
            Error::NotAmd64 => f.write_str("machine is not AMD64"),
            Error::NotPe32Plus => f.write_str("optional header is not PE32+"),
            Error::NoExportDirectory => f.write_str("no export directory"),
            Error::RvaOutsideImage(rva) => write!(f, "RVA 0x{rva:08X} is outside the image"),
            Error::UnterminatedName => f.write_str("unterminated name"),
            Error::TooManyEntries => f.write_str("too many directory entries"),
            Error::BadUnwindInfo(rva) => write!(f, "unwind info at RVA 0x{rva:08X} is malformed"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HeaderIds {
    pub time_date_stamp: u32,
    pub size_of_image: u32,
    pub entry_point: u32,
}

const E_LFANEW: usize = 0x3c;
const COFF_FROM_NT: usize = 4;
const OPT_FROM_NT: usize = 24;
const OPT_ENTRY_POINT: usize = 16;
const OPT_SIZE_OF_IMAGE: usize = 56;
const OPT_SIZE_OF_HEADERS: usize = 60;
const OPT_NUMBER_OF_RVA_AND_SIZES: usize = 108;
const OPT_DATA_DIRECTORIES: usize = 112;
const SECTION_HEADER_SIZE: usize = 40;
const MACHINE_AMD64: u16 = 0x8664;
const MAGIC_PE32_PLUS: u16 = 0x20B;
const DIR_EXPORT: usize = 0;
const DIR_IMPORT: usize = 1;
const DIR_EXCEPTION: usize = 3;
const DIR_LOAD_CONFIG: usize = 10;
const LOAD_CONFIG_DEPENDENT_LOAD_FLAGS: u32 = 78;
const OPT_IMAGE_BASE: usize = 24;
const RUNTIME_FUNCTION_SIZE: u32 = 12;
const UNW_FLAG_CHAININFO: u8 = 0x4;
const RUNTIME_FUNCTION_INDIRECT: u32 = 0x1;
pub const MAX_UNWIND_CHAIN: usize = 32;
const DATA_DIRECTORIES: usize = 16;
const ORDINAL_FLAG: u64 = 1 << 63;
pub const MAX_NAME: usize = 4096;

fn read_array<const N: usize, S: Source + ?Sized>(src: &S, at: usize) -> Option<[u8; N]> {
    let mut b = [0u8; N];
    src.read_at(at, &mut b).then_some(b)
}

fn read_u16<S: Source + ?Sized>(src: &S, at: usize) -> Option<u16> {
    read_array(src, at).map(u16::from_le_bytes)
}

fn read_u32<S: Source + ?Sized>(src: &S, at: usize) -> Option<u32> {
    read_array(src, at).map(u32::from_le_bytes)
}

fn add(a: usize, b: usize) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::Truncated)
}

fn rva_index(base: u32, index: usize, stride: u32) -> Result<u32, Error> {
    u32::try_from(index)
        .ok()
        .and_then(|i| i.checked_mul(stride))
        .and_then(|o| base.checked_add(o))
        .ok_or(Error::RvaOutsideImage(base))
}

fn nt_offset<S: Source + ?Sized>(src: &S) -> Result<usize, Error> {
    let mut mz = [0u8; 2];
    if !src.read_at(0, &mut mz) {
        return Err(Error::Truncated);
    }
    if &mz != b"MZ" {
        return Err(Error::BadDosMagic);
    }
    let raw = read_u32(src, E_LFANEW).ok_or(Error::Truncated)?;
    let lfanew = i32::from_le_bytes(raw.to_le_bytes());
    usize::try_from(lfanew)
        .ok()
        .filter(|&v| v > 0)
        .ok_or(Error::BadLfanew)
}

fn check_nt<S: Source + ?Sized>(src: &S, nt: usize) -> Result<(), Error> {
    let mut sig = [0u8; 4];
    if !src.read_at(nt, &mut sig) {
        return Err(Error::Truncated);
    }
    if &sig != b"PE\0\0" {
        return Err(Error::BadNtSignature);
    }
    let machine = read_u16(src, add(nt, COFF_FROM_NT)?).ok_or(Error::Truncated)?;
    if machine != MACHINE_AMD64 {
        return Err(Error::NotAmd64);
    }
    Ok(())
}

fn read_ids<S: Source + ?Sized>(src: &S, nt: usize) -> Option<HeaderIds> {
    let coff = nt.checked_add(COFF_FROM_NT)?;
    let opt = nt.checked_add(OPT_FROM_NT)?;
    Some(HeaderIds {
        time_date_stamp: read_u32(src, coff.checked_add(4)?)?,
        entry_point: read_u32(src, opt.checked_add(OPT_ENTRY_POINT)?)?,
        size_of_image: read_u32(src, opt.checked_add(OPT_SIZE_OF_IMAGE)?)?,
    })
}

pub fn header_ids<S: Source + ?Sized>(src: &S) -> Option<HeaderIds> {
    let nt = nt_offset(src).ok()?;
    check_nt(src, nt).ok()?;
    read_ids(src, nt)
}

pub fn header_ids_lenient<S: Source + ?Sized>(src: &S) -> Option<HeaderIds> {
    let nt = nt_offset(src).ok()?;
    read_ids(src, nt)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    File,
    Mapped,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Section {
    pub name: [u8; 8],
    pub virtual_address: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Export {
    pub name: Vec<u8>,
    pub rva: u32,
    pub ordinal: u32,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Import {
    pub dll: Vec<u8>,
    pub functions: Vec<Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RuntimeFunction {
    pub begin: u32,
    pub end: u32,
    pub unwind_info: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UnwindInfo {
    pub version: u8,
    pub flags: u8,
    pub size_of_prolog: u8,
    pub count_of_codes: u8,
    pub chained: Option<RuntimeFunction>,
}

#[derive(Clone, Copy)]
struct Descriptor {
    original_first_thunk: u32,
    name: u32,
    first_thunk: u32,
}

pub struct Pe<'a, S: Source + ?Sized> {
    src: &'a S,
    layout: Layout,
    sections: Vec<Section>,
    size_of_image: u32,
    size_of_headers: u32,
    image_base: u64,
    directories: [(u32, u32); DATA_DIRECTORIES],
}

impl<'a, S: Source + ?Sized> Pe<'a, S> {
    pub fn parse(src: &'a S, layout: Layout) -> Result<Self, Error> {
        let nt = nt_offset(src)?;
        check_nt(src, nt)?;
        let coff = add(nt, COFF_FROM_NT)?;
        let opt = add(nt, OPT_FROM_NT)?;
        let u16_at = |at: usize| read_u16(src, at).ok_or(Error::Truncated);
        let u32_at = |at: usize| read_u32(src, at).ok_or(Error::Truncated);

        let number_of_sections = u16_at(add(coff, 2)?)?;
        let size_of_optional_header = u16_at(add(coff, 16)?)?;
        if u16_at(opt)? != MAGIC_PE32_PLUS {
            return Err(Error::NotPe32Plus);
        }
        let size_of_image = u32_at(add(opt, OPT_SIZE_OF_IMAGE)?)?;
        let size_of_headers = u32_at(add(opt, OPT_SIZE_OF_HEADERS)?)?;
        let image_base = read_array(src, add(opt, OPT_IMAGE_BASE)?)
            .map(u64::from_le_bytes)
            .ok_or(Error::Truncated)?;
        let dir_count = u32_at(add(opt, OPT_NUMBER_OF_RVA_AND_SIZES)?)?;

        let mut directories = [(0u32, 0u32); DATA_DIRECTORIES];
        let mut at = add(opt, OPT_DATA_DIRECTORIES)?;
        for (i, slot) in directories.iter_mut().enumerate() {
            if usize::try_from(dir_count).is_ok_and(|n| i >= n) {
                break;
            }
            *slot = (u32_at(at)?, u32_at(add(at, 4)?)?);
            at = add(at, 8)?;
        }

        let mut sections = Vec::with_capacity(usize::from(number_of_sections));
        let mut at = add(opt, usize::from(size_of_optional_header))?;
        for _ in 0..number_of_sections {
            let mut h = [0u8; SECTION_HEADER_SIZE];
            if !src.read_at(at, &mut h) {
                return Err(Error::Truncated);
            }
            let field = |o: usize| {
                h.get(o..o.saturating_add(4))
                    .and_then(|b| <[u8; 4]>::try_from(b).ok())
                    .map_or(0, u32::from_le_bytes)
            };
            let mut name = [0u8; 8];
            if let Some(n) = h.get(..8) {
                name.copy_from_slice(n);
            }
            sections.push(Section {
                name,
                virtual_size: field(8),
                virtual_address: field(12),
                raw_size: field(16),
                raw_offset: field(20),
                characteristics: field(36),
            });
            at = add(at, SECTION_HEADER_SIZE)?;
        }

        Ok(Self {
            src,
            layout,
            sections,
            size_of_image,
            size_of_headers,
            image_base,
            directories,
        })
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    pub fn size_of_image(&self) -> u32 {
        self.size_of_image
    }

    pub fn image_base(&self) -> u64 {
        self.image_base
    }

    pub fn rva_to_offset(&self, rva: u32) -> Result<usize, Error> {
        let outside = Error::RvaOutsideImage(rva);
        match self.layout {
            Layout::Mapped => {
                if rva < self.size_of_image {
                    usize::try_from(rva).map_err(|_| outside)
                } else {
                    Err(outside)
                }
            }
            Layout::File => {
                if rva < self.size_of_headers {
                    return usize::try_from(rva).map_err(|_| outside);
                }
                self.sections
                    .iter()
                    .filter(|s| s.raw_size != 0)
                    .find_map(|s| {
                        let delta = rva.checked_sub(s.virtual_address)?;
                        if delta >= s.raw_size {
                            return None;
                        }
                        usize::try_from(s.raw_offset)
                            .ok()?
                            .checked_add(usize::try_from(delta).ok()?)
                    })
                    .ok_or(outside)
            }
        }
    }

    fn read(&self, rva: u32, out: &mut [u8]) -> Result<(), Error> {
        let off = self.rva_to_offset(rva)?;
        if self.src.read_at(off, out) {
            Ok(())
        } else {
            Err(Error::Truncated)
        }
    }

    fn array_rva<const N: usize>(&self, rva: u32) -> Result<[u8; N], Error> {
        let mut b = [0u8; N];
        self.read(rva, &mut b)?;
        Ok(b)
    }

    fn u16_rva(&self, rva: u32) -> Result<u16, Error> {
        self.array_rva(rva).map(u16::from_le_bytes)
    }

    fn u32_rva(&self, rva: u32) -> Result<u32, Error> {
        self.array_rva(rva).map(u32::from_le_bytes)
    }

    fn u64_rva(&self, rva: u32) -> Result<u64, Error> {
        self.array_rva(rva).map(u64::from_le_bytes)
    }

    fn name(&self, rva: u32) -> Result<Vec<u8>, Error> {
        let start = self.rva_to_offset(rva)?;
        let mut out = Vec::new();
        let mut chunk = [0u8; 64];
        while out.len() < MAX_NAME {
            let at = add(start, out.len())?;
            let got: &[u8] = if self.src.read_at(at, &mut chunk) {
                &chunk
            } else {
                let mut one = [0u8; 1];
                if !self.src.read_at(at, &mut one) {
                    return Err(Error::UnterminatedName);
                }
                if let Some(c) = chunk.first_mut() {
                    *c = one[0];
                }
                chunk.get(..1).unwrap_or(&[])
            };
            match got.iter().position(|&c| c == 0) {
                Some(end) => {
                    out.extend_from_slice(got.get(..end).unwrap_or(&[]));
                    return Ok(out);
                }
                None => out.extend_from_slice(got),
            }
        }
        Err(Error::UnterminatedName)
    }

    fn name_is(&self, rva: u32, want: &[u8]) -> Result<bool, Error> {
        if want.len() < MAX_NAME {
            let off = self.rva_to_offset(rva)?;
            let mut buf = [0u8; 256];
            if let Some(len) = want.len().checked_add(1)
                && let Some(b) = buf.get_mut(..len)
                && self.src.read_at(off, b)
            {
                return Ok(b.get(..want.len()) == Some(want) && b.last() == Some(&0));
            }
        }
        Ok(self.name(rva)? == want)
    }

    fn directory(&self, index: usize) -> Option<(u32, u32)> {
        self.directories
            .get(index)
            .copied()
            .filter(|&(rva, _)| rva != 0)
    }

    pub fn exports(&self) -> Result<Vec<Export>, Error> {
        let (dir, _) = self.directory(DIR_EXPORT).ok_or(Error::NoExportDirectory)?;
        let field = |o: u32| self.u32_rva(dir.checked_add(o).ok_or(Error::RvaOutsideImage(dir))?);
        let number_of_functions = field(20)?;
        let number_of_names = field(24)?;
        if usize::try_from(number_of_names).map_or(true, |n| n > MAX_ENTRIES) {
            return Err(Error::TooManyEntries);
        }
        let base = field(16)?;
        let functions = field(28)?;
        let names = field(32)?;
        let ordinals = field(36)?;

        let count = usize::try_from(number_of_names).map_err(|_| Error::TooManyEntries)?;
        let mut out = Vec::with_capacity(count);
        for i in 0..count {
            let name_rva = self.u32_rva(rva_index(names, i, 4)?)?;
            let name = self.name(name_rva)?;
            let index = rva_index(ordinals, i, 2)
                .and_then(|r| self.u16_rva(r))
                .ok()
                .filter(|&ord| u32::from(ord) < number_of_functions);
            let rva = index
                .and_then(|ord| {
                    let slot = rva_index(functions, usize::from(ord), 4).ok()?;
                    self.u32_rva(slot).ok()
                })
                .unwrap_or(0);
            let ordinal = index
                .and_then(|ord| base.checked_add(u32::from(ord)))
                .unwrap_or(0);
            out.push(Export { name, rva, ordinal });
        }
        Ok(out)
    }

    /// The `LoadLibraryEx` search flags the loader uses for this image's own imports; 0 when it
    /// sets none, or has no load configuration that reaches the field.
    pub fn dependent_load_flags(&self) -> Result<u16, Error> {
        let Some((dir, _)) = self.directory(DIR_LOAD_CONFIG) else {
            return Ok(0);
        };
        let at = LOAD_CONFIG_DEPENDENT_LOAD_FLAGS;
        if self.u32_rva(dir)? < at.saturating_add(2) {
            return Ok(0);
        }
        self.u16_rva(dir.checked_add(at).ok_or(Error::RvaOutsideImage(dir))?)
    }

    pub fn exception_directory(&self) -> Option<(u32, u32)> {
        self.directory(DIR_EXCEPTION)
    }

    fn runtime_function_index(&self, dir: u32, i: u32) -> Result<RuntimeFunction, Error> {
        let i = usize::try_from(i).map_err(|_| Error::TooManyEntries)?;
        self.runtime_function_at(rva_index(dir, i, RUNTIME_FUNCTION_SIZE)?)
    }

    fn runtime_function_at(&self, rva: u32) -> Result<RuntimeFunction, Error> {
        let field = |o: u32| self.u32_rva(rva.checked_add(o).ok_or(Error::RvaOutsideImage(rva))?);
        Ok(RuntimeFunction {
            begin: field(0)?,
            end: field(4)?,
            unwind_info: field(8)?,
        })
    }

    /// The `.pdata` entry covering `rva`, by binary search as the loader does (so an unsorted
    /// table gives what Windows gives). Chains are not followed.
    pub fn runtime_function(&self, rva: u32) -> Result<Option<RuntimeFunction>, Error> {
        let Some((dir, size)) = self.exception_directory() else {
            return Ok(None);
        };
        let count = size.checked_div(RUNTIME_FUNCTION_SIZE).unwrap_or(0);
        let (mut lo, mut hi) = (0u32, count);
        while lo < hi {
            let mid = lo.checked_add(hi.saturating_sub(lo) / 2).unwrap_or(lo);
            let entry = self.runtime_function_index(dir, mid)?;
            if entry.begin <= rva {
                lo = mid.saturating_add(1);
            } else {
                hi = mid;
            }
        }
        let Some(index) = lo.checked_sub(1) else {
            return Ok(None);
        };
        let entry = self.runtime_function_index(dir, index)?;
        Ok((rva < entry.end).then_some(entry))
    }

    pub fn unwind_info(&self, f: RuntimeFunction) -> Result<UnwindInfo, Error> {
        let at = f.unwind_info;
        if at & RUNTIME_FUNCTION_INDIRECT != 0 {
            return Err(Error::BadUnwindInfo(at));
        }
        let mut h = [0u8; 4];
        self.read(at, &mut h)?;
        let [version_flags, size_of_prolog, count_of_codes, _frame] = h;
        let version = version_flags & 0x7;
        let flags = version_flags >> 3;
        if !matches!(version, 1 | 2) {
            return Err(Error::BadUnwindInfo(at));
        }
        let chained = if flags & UNW_FLAG_CHAININFO != 0 {
            let slots = u32::from(count_of_codes).saturating_add(u32::from(count_of_codes) & 1);
            let parent = slots
                .checked_mul(2)
                .and_then(|codes| at.checked_add(4)?.checked_add(codes))
                .ok_or(Error::RvaOutsideImage(at))?;
            Some(self.runtime_function_at(parent)?)
        } else {
            None
        };
        Ok(UnwindInfo {
            version,
            flags,
            size_of_prolog,
            count_of_codes,
            chained,
        })
    }

    pub fn primary_function(&self, f: RuntimeFunction) -> Result<RuntimeFunction, Error> {
        let mut cur = f;
        for _ in 0..MAX_UNWIND_CHAIN {
            let parent = if cur.unwind_info & RUNTIME_FUNCTION_INDIRECT != 0 {
                Some(self.runtime_function_at(cur.unwind_info & !RUNTIME_FUNCTION_INDIRECT)?)
            } else {
                self.unwind_info(cur)?.chained
            };
            match parent {
                Some(p) => cur = p,
                None => return Ok(cur),
            }
        }
        Err(Error::TooManyEntries)
    }

    fn each_descriptor<T>(
        &self,
        mut f: impl FnMut(Descriptor) -> Result<Option<T>, Error>,
    ) -> Result<Option<T>, Error> {
        let Some((dir, _)) = self.directory(DIR_IMPORT) else {
            return Ok(None);
        };
        for i in 0..MAX_ENTRIES {
            let d = rva_index(dir, i, 20)?;
            let field = |o: u32| self.u32_rva(d.checked_add(o).ok_or(Error::RvaOutsideImage(d))?);
            let desc = Descriptor {
                original_first_thunk: field(0)?,
                name: field(12)?,
                first_thunk: field(16)?,
            };
            if desc.name == 0 {
                return Ok(None);
            }
            if let Some(v) = f(desc)? {
                return Ok(Some(v));
            }
        }
        Err(Error::TooManyEntries)
    }

    pub fn imports(&self) -> Result<Vec<Import>, Error> {
        let mut out = Vec::new();
        let mut left = MAX_ENTRIES;
        self.each_descriptor(|d| {
            let dll = self.name(d.name)?;
            let table = self.thunk_table(d);
            let functions = if table == 0 {
                Vec::new()
            } else {
                self.thunk_names(table, &mut left)?
            };
            out.push(Import { dll, functions });
            Ok(None::<()>)
        })?;
        Ok(out)
    }

    pub fn import_ordinals(&self, dll: &[u8]) -> Result<Vec<u16>, Error> {
        let mut out = Vec::new();
        let mut left = MAX_ENTRIES;
        self.each_descriptor(|d| {
            if !self.name(d.name)?.eq_ignore_ascii_case(dll) {
                return Ok(None::<()>);
            }
            let table = self.thunk_table(d);
            if table == 0 {
                return Ok(None);
            }
            for i in 0..MAX_ENTRIES {
                take_entry(&mut left)?;
                let thunk = self.u64_rva(rva_index(table, i, 8)?)?;
                if thunk == 0 {
                    return Ok(None);
                }
                if thunk & ORDINAL_FLAG != 0 {
                    out.push(u16::try_from(thunk & u64::from(u16::MAX)).unwrap_or(0));
                }
            }
            Err(Error::TooManyEntries)
        })?;
        Ok(out)
    }

    /// Without OFT a file's unbound IAT holds the names; a mapped IAT holds addresses (0: none).
    fn thunk_table(&self, d: Descriptor) -> u32 {
        match (d.original_first_thunk, self.layout) {
            (0, Layout::File) => d.first_thunk,
            (0, Layout::Mapped) => 0,
            (oft, _) => oft,
        }
    }

    fn thunk_names(&self, table: u32, left: &mut usize) -> Result<Vec<Vec<u8>>, Error> {
        let mut functions = Vec::new();
        for i in 0..MAX_ENTRIES {
            take_entry(left)?;
            let thunk = self.u64_rva(rva_index(table, i, 8)?)?;
            if thunk == 0 {
                return Ok(functions);
            }
            functions.push(if thunk & ORDINAL_FLAG != 0 {
                Vec::new()
            } else {
                self.name(hint_name_rva(thunk)?)?
            });
        }
        Err(Error::TooManyEntries)
    }

    pub fn iat_slot(&self, function: &[u8]) -> Result<Option<u32>, Error> {
        let mut left = MAX_ENTRIES;
        self.each_descriptor(|d| {
            if d.original_first_thunk == 0 || d.first_thunk == 0 {
                return Ok(None);
            }
            for i in 0..MAX_ENTRIES {
                take_entry(&mut left)?;
                let slot = rva_index(d.first_thunk, i, 8)?;
                if self.u64_rva(slot)? == 0 {
                    return Ok(None);
                }
                let thunk = self.u64_rva(rva_index(d.original_first_thunk, i, 8)?)?;
                if thunk & ORDINAL_FLAG != 0 {
                    continue;
                }
                if self.name_is(hint_name_rva(thunk)?, function)? {
                    return Ok(Some(slot));
                }
            }
            Err(Error::TooManyEntries)
        })
    }
}

fn take_entry(left: &mut usize) -> Result<(), Error> {
    *left = left.checked_sub(1).ok_or(Error::TooManyEntries)?;
    Ok(())
}

fn hint_name_rva(thunk: u64) -> Result<u32, Error> {
    let low = u32::try_from(thunk & u64::from(u32::MAX)).unwrap_or(u32::MAX);
    u32::try_from(thunk)
        .ok()
        .and_then(|r| r.checked_add(2))
        .ok_or(Error::RvaOutsideImage(low))
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_image;

#[cfg(test)]
mod tests;
