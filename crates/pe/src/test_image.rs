// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![allow(
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::cast_possible_truncation,
    clippy::expect_used
)]

use crate::Layout;

pub const FILE_ALIGN: u32 = 0x200;
pub const SECTION_ALIGN: u32 = 0x1000;
pub const SIZE_OF_HEADERS: u32 = 0x400;
pub const E_LFANEW: u32 = 0x80;
pub const TEXT_RVA: u32 = 0x1000;
pub const RDATA_RVA: u32 = 0x2000;
pub const BSS_RVA: u32 = 0x4000;
pub const TIME_DATE_STAMP: u32 = 0x6A7B_6355;
pub const ENTRY_POINT: u32 = 0x1010;
pub const IAT_BASE: u64 = 0x7FF8_0000_0000;

#[derive(Clone, Debug)]
pub struct ImportSpec {
    pub dll: Vec<u8>,
    pub functions: Vec<Option<Vec<u8>>>,
    pub no_oft: bool,
}

impl ImportSpec {
    pub fn new(dll: &str, functions: &[&str]) -> Self {
        Self {
            dll: dll.as_bytes().to_vec(),
            functions: functions
                .iter()
                .map(|f| (!f.starts_with('#')).then(|| f.as_bytes().to_vec()))
                .collect(),
            no_oft: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Spec {
    pub exports: Vec<(Vec<u8>, u32)>,
    pub export_ordinals: Vec<u16>,
    pub imports: Vec<ImportSpec>,
    pub no_export_directory: bool,
    pub no_import_directory: bool,
    pub text: Vec<u8>,
    pub exception_directory: Option<(u32, u32)>,
    pub load_config: Option<(u32, u16)>,
}

impl Spec {
    pub fn with_exports(names: &[(&str, u32)]) -> Self {
        Self {
            exports: names
                .iter()
                .map(|(n, r)| (n.as_bytes().to_vec(), *r))
                .collect(),
            ..Self::default()
        }
    }

    /// `entries` rows of an exception table that `text` holds at 0x1100.
    pub fn with_pdata(text: Vec<u8>, entries: u32) -> Self {
        Self {
            text,
            exception_directory: Some((0x1100, entries * 12)),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Offsets {
    pub opt: usize,
    pub data_dirs: usize,
    pub sections: usize,
    pub export_dir_file: usize,
    pub iat_rvas: [u32; 8],
}

pub struct Built {
    pub bytes: Vec<u8>,
    pub offsets: Offsets,
    pub size_of_image: u32,
}

pub fn put_u16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn put_u32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn put_u64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

pub fn header_only(time_date_stamp: u32, size_of_image: u32, entry_point: u32) -> Vec<u8> {
    let mut b = vec![0u8; 0x200];
    let nt = E_LFANEW as usize;
    b[..2].copy_from_slice(b"MZ");
    put_u32(&mut b, 0x3C, E_LFANEW);
    b[nt..nt + 4].copy_from_slice(b"PE\0\0");
    put_u16(&mut b, nt + 4, 0x8664);
    put_u32(&mut b, nt + 8, time_date_stamp);
    let opt = nt + 24;
    put_u16(&mut b, opt, 0x20B);
    put_u32(&mut b, opt + 16, entry_point);
    put_u32(&mut b, opt + 56, size_of_image);
    b
}

struct Body {
    base: u32,
    bytes: Vec<u8>,
}

impl Body {
    fn rva(&self) -> u32 {
        self.base + self.bytes.len() as u32
    }
    fn align(&mut self, a: usize) {
        while !self.bytes.len().is_multiple_of(a) {
            self.bytes.push(0);
        }
    }
    fn cstr(&mut self, s: &[u8]) -> u32 {
        let r = self.rva();
        self.bytes.extend_from_slice(s);
        self.bytes.push(0);
        r
    }
    fn zeros(&mut self, n: usize) -> u32 {
        let r = self.rva();
        self.bytes.resize(self.bytes.len() + n, 0);
        r
    }
    fn at(&mut self, rva: u32) -> usize {
        (rva - self.base) as usize
    }
}

pub fn build(spec: &Spec, layout: Layout) -> Built {
    let mut rdata = Body {
        base: RDATA_RVA,
        bytes: Vec::new(),
    };

    let mut export_rva = 0u32;
    if !spec.no_export_directory {
        rdata.align(4);
        export_rva = rdata.zeros(40);
        let n = spec.exports.len();
        let slots = |i: usize| match spec.export_ordinals.get(i) {
            Some(&o) => usize::from(o) - 1,
            None => n - 1 - i,
        };
        let n_funcs = (0..n).map(|i| slots(i) + 1).max().unwrap_or(0);
        let funcs = rdata.zeros(4 * n_funcs);
        let names = rdata.zeros(4 * n);
        let ords = rdata.zeros(2 * n);
        let dll_name = rdata.cstr(b"test.dll");
        for (i, (name, rva)) in spec.exports.iter().enumerate() {
            let slot = slots(i);
            let name_rva = rdata.cstr(name);
            let f = rdata.at(funcs) + 4 * slot;
            put_u32(&mut rdata.bytes, f, *rva);
            let nm = rdata.at(names) + 4 * i;
            put_u32(&mut rdata.bytes, nm, name_rva);
            let o = rdata.at(ords) + 2 * i;
            put_u16(&mut rdata.bytes, o, slot as u16);
        }
        let d = rdata.at(export_rva);
        put_u32(&mut rdata.bytes, d + 12, dll_name);
        put_u32(&mut rdata.bytes, d + 16, 1);
        put_u32(&mut rdata.bytes, d + 20, n_funcs as u32);
        put_u32(&mut rdata.bytes, d + 24, n as u32);
        put_u32(&mut rdata.bytes, d + 28, funcs);
        put_u32(&mut rdata.bytes, d + 32, names);
        put_u32(&mut rdata.bytes, d + 36, ords);
    }

    let mut import_rva = 0u32;
    let mut iat_rvas = [0u32; 8];
    if !spec.no_import_directory {
        rdata.align(8);
        import_rva = rdata.zeros(20 * (spec.imports.len() + 1));
        for (d, imp) in spec.imports.iter().enumerate() {
            rdata.align(8);
            let n = imp.functions.len();
            let int = rdata.zeros(8 * (n + 1));
            let iat = rdata.zeros(8 * (n + 1));
            iat_rvas[d] = iat;
            for (i, f) in imp.functions.iter().enumerate() {
                let thunk = match f {
                    Some(name) => {
                        rdata.align(2);
                        let hint = rdata.zeros(2);
                        rdata.cstr(name);
                        u64::from(hint)
                    }
                    None => (1u64 << 63) | (i as u64 + 1),
                };
                let at = rdata.at(int) + 8 * i;
                put_u64(&mut rdata.bytes, at, thunk);
                let at = rdata.at(iat) + 8 * i;
                let resolved = match layout {
                    Layout::File => thunk,
                    Layout::Mapped => IAT_BASE + i as u64,
                };
                put_u64(&mut rdata.bytes, at, resolved);
            }
            let name = rdata.cstr(&imp.dll);
            let at = rdata.at(import_rva) + 20 * d;
            put_u32(&mut rdata.bytes, at, if imp.no_oft { 0 } else { int });
            put_u32(&mut rdata.bytes, at + 12, name);
            put_u32(&mut rdata.bytes, at + 16, iat);
        }
    }

    let mut load_config_rva = 0u32;
    if let Some((size, flags)) = spec.load_config {
        rdata.align(8);
        load_config_rva = rdata.zeros(80);
        let at = rdata.at(load_config_rva);
        put_u32(&mut rdata.bytes, at, size);
        put_u16(&mut rdata.bytes, at + 78, flags);
    }

    let text: Vec<u8> = if spec.text.is_empty() {
        vec![0xCC; 0x40]
    } else {
        assert!(
            spec.text.len() <= FILE_ALIGN as usize,
            "test image .text too large"
        );
        spec.text.clone()
    };
    let text_raw = SIZE_OF_HEADERS;
    let text_raw_size = round_up(text.len() as u32, FILE_ALIGN);
    let rdata_raw = text_raw + text_raw_size;
    let rdata_raw_size = round_up(rdata.bytes.len().max(1) as u32, FILE_ALIGN);
    assert!(
        RDATA_RVA + rdata_raw_size <= BSS_RVA,
        "test image .rdata too large"
    );
    let size_of_image = BSS_RVA + SECTION_ALIGN;
    let file_len = (rdata_raw + rdata_raw_size) as usize;

    let mut h = vec![0u8; SIZE_OF_HEADERS as usize];
    h[0] = b'M';
    h[1] = b'Z';
    put_u32(&mut h, 0x3c, E_LFANEW);
    let pe = E_LFANEW as usize;
    h[pe..pe + 4].copy_from_slice(b"PE\0\0");
    let coff = pe + 4;
    put_u16(&mut h, coff, 0x8664);
    put_u16(&mut h, coff + 2, 3);
    put_u32(&mut h, coff + 4, TIME_DATE_STAMP);
    put_u16(&mut h, coff + 16, 240);
    put_u16(&mut h, coff + 18, 0x2022);
    let opt = coff + 20;
    put_u16(&mut h, opt, 0x20B);
    put_u32(&mut h, opt + 16, ENTRY_POINT);
    put_u64(&mut h, opt + 24, 0x1_8000_0000);
    put_u32(&mut h, opt + 32, SECTION_ALIGN);
    put_u32(&mut h, opt + 36, FILE_ALIGN);
    put_u32(&mut h, opt + 56, size_of_image);
    put_u32(&mut h, opt + 60, SIZE_OF_HEADERS);
    put_u32(&mut h, opt + 108, 16);
    let dd = opt + 112;
    if export_rva != 0 {
        put_u32(&mut h, dd, export_rva);
        put_u32(&mut h, dd + 4, 40);
    }
    if import_rva != 0 {
        put_u32(&mut h, dd + 8, import_rva);
        put_u32(&mut h, dd + 12, 20 * (spec.imports.len() as u32 + 1));
    }
    if let Some((rva, size)) = spec.exception_directory {
        put_u32(&mut h, dd + 24, rva);
        put_u32(&mut h, dd + 28, size);
    }
    if let Some((size, _)) = spec.load_config {
        put_u32(&mut h, dd + 80, load_config_rva);
        put_u32(&mut h, dd + 84, size);
    }
    let sec = opt + 240;
    type SectionRow<'a> = (&'a [u8; 8], u32, u32, u32, u32, u32);
    let sections: [SectionRow; 3] = [
        (
            b".text\0\0\0",
            TEXT_RVA,
            text.len() as u32,
            text_raw,
            text_raw_size,
            0x6000_0020,
        ),
        (
            b".rdata\0\0",
            RDATA_RVA,
            rdata.bytes.len() as u32,
            rdata_raw,
            rdata_raw_size,
            0x4000_0040,
        ),
        (b".bss\0\0\0\0", BSS_RVA, 0x100, 0, 0, 0xC000_0080),
    ];
    for (i, (name, va, vsz, raw, raw_sz, ch)) in sections.iter().enumerate() {
        let s = sec + 40 * i;
        h[s..s + 8].copy_from_slice(*name);
        put_u32(&mut h, s + 8, *vsz);
        put_u32(&mut h, s + 12, *va);
        put_u32(&mut h, s + 16, *raw_sz);
        put_u32(&mut h, s + 20, *raw);
        put_u32(&mut h, s + 36, *ch);
    }

    let offsets = Offsets {
        opt,
        data_dirs: dd,
        sections: sec,
        export_dir_file: if export_rva != 0 {
            (rdata_raw + export_rva - RDATA_RVA) as usize
        } else {
            0
        },
        iat_rvas,
    };

    let bytes = match layout {
        Layout::File => {
            let mut f = vec![0u8; file_len];
            f[..h.len()].copy_from_slice(&h);
            f[text_raw as usize..text_raw as usize + text.len()].copy_from_slice(&text);
            f[rdata_raw as usize..rdata_raw as usize + rdata.bytes.len()]
                .copy_from_slice(&rdata.bytes);
            f
        }
        Layout::Mapped => {
            let mut m = vec![0u8; size_of_image as usize];
            m[..h.len()].copy_from_slice(&h);
            m[TEXT_RVA as usize..TEXT_RVA as usize + text.len()].copy_from_slice(&text);
            m[RDATA_RVA as usize..RDATA_RVA as usize + rdata.bytes.len()]
                .copy_from_slice(&rdata.bytes);
            m
        }
    };
    Built {
        bytes,
        offsets,
        size_of_image,
    }
}

fn round_up(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

pub fn put_runtime_function(text: &mut [u8], rva: u32, f: (u32, u32, u32)) {
    let at = (rva - TEXT_RVA) as usize;
    put_u32(text, at, f.0);
    put_u32(text, at + 4, f.1);
    put_u32(text, at + 8, f.2);
}

pub fn put_unwind_info(
    text: &mut [u8],
    rva: u32,
    size_of_prolog: u8,
    chained: Option<(u32, u32, u32)>,
) {
    let at = (rva - TEXT_RVA) as usize;
    let flags: u8 = if chained.is_some() { 0x4 } else { 0 };
    text[at] = 1 | (flags << 3);
    text[at + 1] = size_of_prolog;
    text[at + 2] = 0;
    text[at + 3] = 0;
    if let Some(parent) = chained {
        put_runtime_function(text, rva + 4, parent);
    }
}

pub fn rdata_file_offset(rva: u32) -> usize {
    let text_raw_size = FILE_ALIGN;
    (SIZE_OF_HEADERS + text_raw_size + rva - RDATA_RVA) as usize
}
