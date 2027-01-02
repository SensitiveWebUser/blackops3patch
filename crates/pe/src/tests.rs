// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use super::*;
use crate::test_image::{self, ImportSpec, Spec, build, header_only, put_u16, put_u32};
use proptest::prelude::*;

const THREE: [(&str, u32); 3] = [
    ("FirstExport", 0x1010),
    ("second_export", 0x1020),
    ("Third", 0x1030),
];

fn steam_spec() -> Spec {
    let imports = vec![
        ImportSpec::new(
            "steam_api64.dll",
            &["SteamAPI_Init", "#ord", "SteamFriends"],
        ),
        ImportSpec::new(
            "KERNEL32.dll",
            &["GetTickCount", "IsProcessorFeaturePresent", "Sleep"],
        ),
        ImportSpec::new("KERNELBASE.dll", &["IsProcessorFeaturePresent"]),
    ];
    Spec {
        imports,
        ..Spec::default()
    }
}

#[test]
fn slice_source_rejects_reads_past_the_end() {
    let bytes = [1u8, 2, 3];
    let mut out = [0u8; 2];
    assert!(bytes[..].read_at(1, &mut out));
    assert_eq!(out, [2, 3]);
    assert!(!bytes[..].read_at(2, &mut out));
    assert!(!bytes[..].read_at(usize::MAX, &mut out));
}

#[test]
fn header_ids_reads_timestamp_entry_and_size() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = build(&Spec::default(), layout);
        let ids = header_ids(&img.bytes[..]).expect("valid image");
        assert_eq!(
            ids,
            HeaderIds {
                time_date_stamp: test_image::TIME_DATE_STAMP,
                size_of_image: img.size_of_image,
                entry_point: test_image::ENTRY_POINT,
            }
        );
        assert_eq!(header_ids_lenient(&img.bytes[..]), Some(ids));
    }
}

#[test]
fn header_ids_strict_rejects_bad_headers() {
    let base = header_only(1, 2, 3);
    let lfanew = test_image::E_LFANEW as usize;

    let mut no_mz = base.clone();
    no_mz[0] = b'X';
    let mut bad_sig = base.clone();
    bad_sig[lfanew + 1] = b'X';
    let mut i386 = base.clone();
    put_u16(&mut i386, lfanew + 4, 0x014C);
    for (what, img) in [("no MZ", no_mz), ("signature", bad_sig), ("i386", i386)] {
        assert_eq!(header_ids(&img[..]), None, "{what}");
    }

    let end = base.len() as u32;
    for at in [
        0,
        end,
        0x1000,
        0x7FFF_FFF0,
        0x8000_0000,
        0xFFFF_FFF0,
        u32::MAX,
    ] {
        let mut img = base.clone();
        put_u32(&mut img, 0x3c, at);
        assert_eq!(header_ids(&img[..]), None, "e_lfanew {at:#x}");
    }

    let need = lfanew + 24 + 60;
    for len in 0..need {
        assert_eq!(header_ids(&base[..len]), None, "cut at {len}");
    }
    let ids = header_ids(&base[..need]).expect("whole headers");
    assert_eq!(
        (ids.time_date_stamp, ids.size_of_image, ids.entry_point),
        (1, 2, 3)
    );
}

#[test]
fn header_ids_lenient_skips_signature_and_machine_checks() {
    let base = build(&Spec::default(), Layout::File);
    let lfanew = test_image::E_LFANEW as usize;
    let mut img = base.bytes.clone();
    img[lfanew] = b'X';
    put_u16(&mut img, lfanew + 4, 0x014C);
    let ids = header_ids_lenient(&img[..]).expect("lenient accepts");
    assert_eq!(ids.time_date_stamp, test_image::TIME_DATE_STAMP);
    assert_eq!(header_ids(&img[..]), None);

    let mut no_mz = base.bytes.clone();
    no_mz[1] = 0;
    assert_eq!(header_ids_lenient(&no_mz[..]), None);
    let mut neg = base.bytes.clone();
    put_u32(&mut neg, 0x3c, 0xFFFF_FFFF);
    assert_eq!(header_ids_lenient(&neg[..]), None);
}

#[test]
fn parse_reads_sections_and_size_of_image() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = build(&Spec::default(), layout);
        let pe = Pe::parse(&img.bytes[..], layout).expect("parses");
        assert_eq!(pe.size_of_image(), img.size_of_image);
        let names: Vec<&[u8]> = pe.sections().iter().map(|s| &s.name[..]).collect();
        assert_eq!(
            names,
            [
                &b".text\0\0\0"[..],
                &b".rdata\0\0"[..],
                &b".bss\0\0\0\0"[..]
            ]
        );
        let text = pe.sections()[0];
        assert_eq!(text.virtual_address, test_image::TEXT_RVA);
        assert_eq!(text.raw_offset, test_image::SIZE_OF_HEADERS);
        assert_eq!(text.raw_size, test_image::FILE_ALIGN);
        assert_eq!(text.virtual_size, 0x40);
        assert_eq!(text.characteristics, 0x6000_0020);
        assert_eq!(pe.sections()[2].raw_size, 0);
    }
}

#[test]
fn parse_reports_each_header_failure_with_its_own_error() {
    let base = build(&Spec::default(), Layout::File).bytes;
    let lfanew = test_image::E_LFANEW as usize;
    let cases: Vec<(Error, Vec<u8>)> = vec![
        (Error::Truncated, base[..1].to_vec()),
        (Error::BadDosMagic, {
            let mut b = base.clone();
            b[0] = 0;
            b
        }),
        (Error::BadLfanew, {
            let mut b = base.clone();
            put_u32(&mut b, 0x3c, 0);
            b
        }),
        (Error::BadLfanew, {
            let mut b = base.clone();
            put_u32(&mut b, 0x3c, 0x9000_0000);
            b
        }),
        (Error::BadNtSignature, {
            let mut b = base.clone();
            b[lfanew + 2] = 1;
            b
        }),
        (Error::NotAmd64, {
            let mut b = base.clone();
            put_u16(&mut b, lfanew + 4, 0xAA64);
            b
        }),
        (Error::NotPe32Plus, {
            let mut b = base.clone();
            put_u16(&mut b, lfanew + 24, 0x10B);
            b
        }),
        (Error::Truncated, base[..lfanew + 24 + 100].to_vec()),
        (Error::Truncated, base[..lfanew + 24 + 240 + 50].to_vec()),
    ];
    for (want, bytes) in cases {
        assert_eq!(
            Pe::parse(&bytes[..], Layout::File).err(),
            Some(want),
            "{want:?}"
        );
    }
}

#[test]
fn exports_pair_each_name_with_its_rva_through_the_ordinal_table() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = build(&Spec::with_exports(&THREE), layout);
        let pe = Pe::parse(&img.bytes[..], layout).unwrap();
        let got = pe.exports().unwrap();
        let want: Vec<Export> = THREE
            .iter()
            .enumerate()
            .map(|(i, (n, r))| Export {
                name: n.as_bytes().to_vec(),
                rva: *r,
                ordinal: (THREE.len() - i) as u32,
            })
            .collect();
        assert_eq!(got, want, "{layout:?}");
    }
}

#[test]
fn an_image_without_an_export_directory_says_so() {
    let mut spec = Spec::with_exports(&THREE);
    spec.no_export_directory = true;
    let img = build(&spec, Layout::File);
    let pe = Pe::parse(&img.bytes[..], Layout::File).unwrap();
    assert_eq!(pe.exports(), Err(Error::NoExportDirectory));
}

#[test]
fn number_of_rva_and_sizes_below_one_means_no_export_directory() {
    let img = build(&Spec::with_exports(&THREE), Layout::File);
    let mut b = img.bytes.clone();
    put_u32(&mut b, img.offsets.opt + 108, 0);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    assert_eq!(pe.exports(), Err(Error::NoExportDirectory));
    assert_eq!(pe.imports(), Ok(Vec::new()));
}

#[test]
fn an_implausible_export_count_is_refused_before_allocating() {
    let img = build(&Spec::with_exports(&THREE), Layout::File);
    let mut b = img.bytes.clone();
    put_u32(&mut b, img.offsets.export_dir_file + 24, 65_537);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    assert_eq!(pe.exports(), Err(Error::TooManyEntries));
}

#[test]
fn an_export_name_outside_the_image_is_an_error_naming_the_rva() {
    let img = build(&Spec::with_exports(&THREE), Layout::File);
    let mut b = img.bytes.clone();
    let names_rva = u32::from_le_bytes(
        b[img.offsets.export_dir_file + 32..img.offsets.export_dir_file + 36]
            .try_into()
            .unwrap(),
    );
    let first_name_slot = test_image::rdata_file_offset(names_rva);
    put_u32(&mut b, first_name_slot, 0x00F0_0000);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    assert_eq!(pe.exports(), Err(Error::RvaOutsideImage(0x00F0_0000)));
}

#[test]
fn an_export_name_cut_off_by_the_end_of_the_file_is_unterminated() {
    let img = build(&Spec::with_exports(&[("LastName", 0x1010)]), Layout::File);
    let b = img.bytes.clone();
    let end = b
        .windows(8)
        .position(|w| w == b"LastName")
        .expect("name present")
        + 4;
    let pe_hdr = Pe::parse(&b[..end], Layout::File);
    let pe = pe_hdr.unwrap();
    assert_eq!(pe.exports(), Err(Error::UnterminatedName));
}

#[test]
fn a_name_longer_than_the_cap_is_unterminated() {
    for layout in [Layout::File, Layout::Mapped] {
        for (len, fits) in [(MAX_NAME - 1, true), (MAX_NAME, false)] {
            let long = "n".repeat(len);
            let want = (!fits).then_some(Error::UnterminatedName);

            let img = build(&Spec::with_exports(&[(&long, 0x1010)]), layout);
            let pe = Pe::parse(&img.bytes[..], layout).unwrap();
            assert_eq!(pe.exports().err(), want, "{layout:?} {len}");

            let present = "a".repeat(300);
            let spec = Spec {
                imports: vec![ImportSpec::new("a.dll", &[&present, &long])],
                ..Spec::default()
            };
            let img = build(&spec, layout);
            let pe = Pe::parse(&img.bytes[..], layout).unwrap();
            assert_eq!(pe.imports().err(), want, "{layout:?} {len}");
            assert_eq!(
                pe.iat_slot(present.as_bytes()),
                Ok(Some(img.offsets.iat_rvas[0]))
            );
            let absent = "b".repeat(300);
            assert_eq!(
                pe.iat_slot(absent.as_bytes()),
                want.map_or(Ok(None), Err),
                "{layout:?} {len}"
            );
        }
    }
}

#[test]
fn an_ordinal_index_past_the_function_table_gives_rva_and_ordinal_zero() {
    let img = build(&Spec::with_exports(&THREE), Layout::File);
    let mut b = img.bytes.clone();
    put_u32(&mut b, img.offsets.export_dir_file + 20, 1);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    let got = pe.exports().unwrap();
    let got: Vec<_> = got.iter().map(|e| (e.rva, e.ordinal)).collect();
    assert_eq!(got, [(0, 0), (0, 0), (0x1030, 1)]);
}

#[test]
fn an_unreadable_function_or_ordinal_table_gives_rva_zero_not_an_error() {
    let img = build(&Spec::with_exports(&THREE), Layout::File);
    for (field, ordinals) in [(28, [3, 2, 1]), (36, [0; 3])] {
        let mut b = img.bytes.clone();
        put_u32(&mut b, img.offsets.export_dir_file + field, 0x00F0_0000);
        let pe = Pe::parse(&b[..], Layout::File).unwrap();
        let got = pe.exports().unwrap();
        let got: Vec<_> = got.iter().map(|e| (e.rva, e.ordinal)).collect();
        assert_eq!(got, ordinals.map(|o| (0, o)), "field {field}");
    }
}

#[test]
fn file_layout_maps_header_rvas_to_themselves_and_rejects_rvas_in_sections_without_raw_data() {
    let img = build(&Spec::default(), Layout::File);
    let pe = Pe::parse(&img.bytes[..], Layout::File).unwrap();
    assert_eq!(pe.rva_to_offset(0x3c), Ok(0x3c));
    assert_eq!(
        pe.rva_to_offset(test_image::TEXT_RVA + 4),
        Ok(test_image::SIZE_OF_HEADERS as usize + 4)
    );
    assert_eq!(
        pe.rva_to_offset(test_image::BSS_RVA),
        Err(Error::RvaOutsideImage(test_image::BSS_RVA))
    );
    assert_eq!(
        pe.rva_to_offset(0x3000),
        Err(Error::RvaOutsideImage(0x3000))
    );
}

#[test]
fn file_layout_section_end_arithmetic_cannot_overflow() {
    let img = build(&Spec::default(), Layout::File);
    let mut b = img.bytes.clone();
    let s = img.offsets.sections + 80;
    put_u32(&mut b, s + 12, 0xFFFF_FFF0);
    put_u32(&mut b, s + 16, 0x100);
    put_u32(&mut b, s + 20, 0x10);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    assert_eq!(pe.rva_to_offset(0xFFFF_FFF8), Ok(0x18));
    assert_eq!(pe.rva_to_offset(0x10), Ok(0x10));
}

#[test]
fn mapped_layout_is_identity_below_size_of_image() {
    let img = build(&Spec::default(), Layout::Mapped);
    let pe = Pe::parse(&img.bytes[..], Layout::Mapped).unwrap();
    assert_eq!(pe.rva_to_offset(test_image::BSS_RVA), Ok(0x4000));
    assert_eq!(
        pe.rva_to_offset(img.size_of_image),
        Err(Error::RvaOutsideImage(img.size_of_image))
    );
}

#[test]
fn imports_list_each_dll_and_its_functions_by_name_or_ordinal() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = build(&steam_spec(), layout);
        let pe = Pe::parse(&img.bytes[..], layout).unwrap();
        let got = pe.imports().unwrap();
        let name = |s: &str| ImportedFunction::Name(s.as_bytes().to_vec());
        assert_eq!(
            got,
            vec![
                Import {
                    dll: b"steam_api64.dll".to_vec(),
                    functions: vec![
                        name("SteamAPI_Init"),
                        ImportedFunction::Ordinal(2),
                        name("SteamFriends"),
                    ],
                },
                Import {
                    dll: b"KERNEL32.dll".to_vec(),
                    functions: ["GetTickCount", "IsProcessorFeaturePresent", "Sleep"]
                        .map(name)
                        .to_vec(),
                },
                Import {
                    dll: b"KERNELBASE.dll".to_vec(),
                    functions: vec![name("IsProcessorFeaturePresent")],
                },
            ],
            "{layout:?}"
        );
    }
}

#[test]
fn exports_report_base_plus_index_as_the_ordinal() {
    for layout in [Layout::File, Layout::Mapped] {
        let spec = Spec {
            export_ordinals: vec![11, 2, 5],
            ..Spec::with_exports(&THREE)
        };
        let pe_img = build(&spec, layout);
        let pe = Pe::parse(&pe_img.bytes[..], layout).unwrap();
        let got: Vec<(u32, u32)> = pe
            .exports()
            .unwrap()
            .iter()
            .map(|e| (e.ordinal, e.rva))
            .collect();
        assert_eq!(got, [(11, 0x1010), (2, 0x1020), (5, 0x1030)], "{layout:?}");
    }
}

#[test]
fn the_entry_cap_covers_all_import_tables_together() {
    for (dlls, fits) in [(145, true), (146, false)] {
        let spec = Spec {
            imports: vec![ImportSpec::new("a.dll", &["#"; 450])],
            ..Spec::default()
        };
        let img = build(&spec, Layout::Mapped);
        let mut b = img.bytes;
        let dir = img.offsets.data_dirs + 8;
        let first = u32::from_le_bytes(b[dir..dir + 4].try_into().unwrap()) as usize;
        let text = test_image::TEXT_RVA as usize;
        b[text..text + 20 * (dlls + 1)].fill(0);
        for d in 0..dlls {
            b.copy_within(first..first + 20, text + 20 * d);
        }
        put_u32(&mut b, dir, test_image::TEXT_RVA);
        let pe = Pe::parse(&b[..], Layout::Mapped).unwrap();
        let too_many = |r: Option<Error>| assert_eq!(r, (!fits).then_some(Error::TooManyEntries));
        too_many(pe.imports().err());
        too_many(pe.iat_slot(b"absent").err());
    }
}

#[test]
fn imports_of_an_image_without_an_import_directory_are_empty() {
    let spec = Spec {
        no_import_directory: true,
        ..Spec::default()
    };
    let img = build(&spec, Layout::File);
    let pe = Pe::parse(&img.bytes[..], Layout::File).unwrap();
    assert_eq!(pe.imports(), Ok(Vec::new()));
    assert_eq!(pe.iat_slot(b"Sleep"), Ok(None));
}

#[test]
fn a_file_descriptor_without_an_int_falls_back_to_the_iat_for_names() {
    let mut spec = steam_spec();
    spec.imports[1].no_oft = true;
    let file = build(&spec, Layout::File);
    let pe = Pe::parse(&file.bytes[..], Layout::File).unwrap();
    assert_eq!(pe.imports().unwrap()[1].functions.len(), 3);
    let mapped = build(&spec, Layout::Mapped);
    let pe = Pe::parse(&mapped.bytes[..], Layout::Mapped).unwrap();
    assert_eq!(pe.imports().unwrap()[1].functions, []);
}

#[test]
fn iat_slot_is_the_first_matching_name_in_any_dll() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = build(&steam_spec(), layout);
        let pe = Pe::parse(&img.bytes[..], layout).unwrap();
        let k32 = img.offsets.iat_rvas[1];
        assert_eq!(
            pe.iat_slot(b"IsProcessorFeaturePresent"),
            Ok(Some(k32 + 8)),
            "{layout:?}"
        );
        assert_eq!(pe.iat_slot(b"Sleep"), Ok(Some(k32 + 16)));
        assert_eq!(
            pe.iat_slot(b"SteamFriends"),
            Ok(Some(img.offsets.iat_rvas[0] + 16))
        );
        assert_eq!(pe.iat_slot(b"Missing"), Ok(None));
        assert_eq!(pe.iat_slot(b"Sleepy"), Ok(None));
        assert_eq!(pe.iat_slot(b"Slee"), Ok(None));
        assert_eq!(pe.iat_slot(b""), Ok(None));
    }
}

#[test]
fn iat_slot_skips_a_descriptor_without_an_int() {
    let mut spec = steam_spec();
    spec.imports[1].no_oft = true;
    let img = build(&spec, Layout::Mapped);
    let pe = Pe::parse(&img.bytes[..], Layout::Mapped).unwrap();
    assert_eq!(
        pe.iat_slot(b"IsProcessorFeaturePresent"),
        Ok(Some(img.offsets.iat_rvas[2]))
    );
    assert_eq!(pe.iat_slot(b"Sleep"), Ok(None));
}

const ENDLESS_DESCRIPTORS: u32 = 0x1000_0000;
const ENDLESS_THUNKS: u32 = 0x2000_0000;

struct Endless {
    img: Vec<u8>,
    name: u32,
    oft: u32,
    ft: u32,
}

impl Endless {
    fn new(oft: u32, ft: u32) -> Self {
        let built = build(&steam_spec(), Layout::Mapped);
        let mut img = built.bytes;
        let name = img
            .windows(13)
            .position(|w| w == b"KERNEL32.dll\0")
            .unwrap() as u32;
        put_u32(
            &mut img,
            test_image::E_LFANEW as usize + 24 + 56,
            0xFFFF_FFF0,
        );
        put_u32(&mut img, built.offsets.data_dirs + 8, ENDLESS_DESCRIPTORS);
        Self { img, name, oft, ft }
    }

    fn byte(&self, at: usize) -> u8 {
        let thunk = (super::ORDINAL_FLAG | 1).to_le_bytes();
        if let Some(rel) = at.checked_sub(ENDLESS_THUNKS as usize) {
            return thunk[rel % 8];
        }
        let Some(rel) = at.checked_sub(ENDLESS_DESCRIPTORS as usize) else {
            return 0;
        };
        let field = match rel % 20 {
            0..4 => self.oft,
            12..16 => self.name,
            16..20 => self.ft,
            _ => 0,
        };
        field.to_le_bytes()[rel % 4]
    }
}

impl Source for Endless {
    fn read_at(&self, offset: usize, out: &mut [u8]) -> bool {
        for (i, o) in out.iter_mut().enumerate() {
            let at = offset + i;
            *o = self.img.get(at).copied().unwrap_or_else(|| self.byte(at));
        }
        true
    }
}

#[test]
fn an_unterminated_descriptor_run_stops_at_the_entry_cap() {
    let src = Endless::new(0, 0);
    let pe = Pe::parse(&src, Layout::Mapped).unwrap();
    assert_eq!(pe.imports(), Err(Error::TooManyEntries));
    assert_eq!(pe.iat_slot(b"Sleep"), Err(Error::TooManyEntries));
}

#[test]
fn an_unterminated_thunk_table_stops_at_the_entry_cap() {
    let src = Endless::new(ENDLESS_THUNKS, ENDLESS_THUNKS);
    let pe = Pe::parse(&src, Layout::Mapped).unwrap();
    assert_eq!(pe.imports(), Err(Error::TooManyEntries));
    assert_eq!(pe.iat_slot(b"Sleep"), Err(Error::TooManyEntries));
}

#[test]
fn a_descriptor_run_that_reaches_the_end_of_its_section_data_is_an_error() {
    let img = build(&steam_spec(), Layout::File);
    let mut b = img.bytes.clone();
    let end = test_image::rdata_file_offset(test_image::RDATA_RVA);
    let fill_from = test_image::SIZE_OF_HEADERS as usize;
    for d in b[fill_from..end].chunks_mut(20) {
        d.fill(0);
        if d.len() >= 16 {
            put_u32(d, 12, test_image::RDATA_RVA);
        }
    }
    put_u32(&mut b, img.offsets.data_dirs + 8, test_image::TEXT_RVA);
    let pe = Pe::parse(&b[..], Layout::File).unwrap();
    let past = Error::RvaOutsideImage(test_image::TEXT_RVA + test_image::FILE_ALIGN);
    assert_eq!(pe.imports(), Err(past));
    assert_eq!(pe.iat_slot(b"Sleep"), Err(past));
}

#[test]
fn dependent_load_flags_are_read_only_when_the_load_config_reaches_them() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = |load_config| {
            build(
                &Spec {
                    load_config,
                    ..Spec::default()
                },
                layout,
            )
        };
        for (load_config, want) in [
            (Some((80, 0x800)), 0x800),
            (Some((79, 0x800)), 0),
            (Some((64, 0x800)), 0),
            (None, 0),
        ] {
            let b = img(load_config).bytes;
            let pe = Pe::parse(&b[..], layout).unwrap();
            assert_eq!(
                pe.dependent_load_flags(),
                Ok(want),
                "{layout:?} {load_config:?}"
            );
        }
        let mut outside = img(Some((80, 0x800)));
        put_u32(
            &mut outside.bytes,
            outside.offsets.data_dirs + 80,
            0x00F0_0000,
        );
        let pe = Pe::parse(&outside.bytes[..], layout).unwrap();
        assert_eq!(
            pe.dependent_load_flags(),
            Err(Error::RvaOutsideImage(0x00F0_0000)),
            "{layout:?}"
        );
    }
}

fn exercise(bytes: &[u8]) {
    let _ = header_ids(bytes);
    let _ = header_ids_lenient(bytes);
    for layout in [Layout::File, Layout::Mapped] {
        if let Ok(pe) = Pe::parse(bytes, layout) {
            let _ = pe.sections();
            let _ = pe.exports();
            let _ = pe.imports();
            let _ = pe.dependent_load_flags();
            let _ = pe.iat_slot(b"IsProcessorFeaturePresent");
            let _ = pe.rva_to_offset(0x2000);
            let _ = pe.image_base();
            let mut probes = vec![0, 0x0FFF, 0x10A0, u32::MAX, u32::MAX - 1];
            probes.extend((0x1000..0x10A0).step_by(0x10));
            if let Some((dir, size)) = pe.exception_directory() {
                probes.extend([
                    dir,
                    dir.wrapping_add(size),
                    dir.wrapping_add(size).wrapping_sub(1),
                ]);
            }
            for rva in probes {
                if let Ok(Some(f)) = pe.runtime_function(rva) {
                    let _ = pe.unwind_info(f);
                    let _ = pe.primary_function(f);
                }
            }
        }
    }
}

fn rich_image(layout: Layout) -> Vec<u8> {
    let spec = Spec {
        imports: steam_spec().imports,
        load_config: Some((80, 0x800)),
        ..Spec::with_exports(&THREE)
    };
    build(&spec, layout).bytes
}

#[test]
fn every_truncation_of_a_valid_image_is_handled() {
    for layout in [Layout::File, Layout::Mapped] {
        for full in [rich_image(layout), pdata_image_in(layout)] {
            for len in 0..full.len() {
                exercise(&full[..len]);
            }
        }
    }
}

#[test]
fn the_pdata_seed_reaches_the_unwind_code_in_both_layouts() {
    for layout in [Layout::File, Layout::Mapped] {
        let img = pdata_image_in(layout);
        let pe = Pe::parse(&img[..], layout).unwrap();
        let c = pe.runtime_function(0x1090).unwrap().unwrap();
        assert_eq!(pe.primary_function(c).unwrap().begin, 0x1000, "{layout:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        exercise(&bytes);
    }

    #[test]
    fn arbitrary_bytes_behind_a_valid_dos_header_never_panic(
        tail in proptest::collection::vec(any::<u8>(), 0..1024),
        lfanew in 0u32..0x500,
    ) {
        let mut b = vec![0u8; 0x40];
        b[0] = b'M';
        b[1] = b'Z';
        put_u32(&mut b, 0x3c, lfanew);
        b.extend_from_slice(&tail);
        if let Some(at) = (lfanew as usize).checked_add(4)
            && at <= b.len()
        {
            b[lfanew as usize..at].copy_from_slice(b"PE\0\0");
        }
        exercise(&b);
    }

    #[test]
    fn corrupting_a_valid_image_never_panics(
        edits in proptest::collection::vec((any::<usize>(), any::<u8>(), any::<bool>()), 1..24),
        mapped in any::<bool>(),
    ) {
        let layout = if mapped { Layout::Mapped } else { Layout::File };
        let mut b = rich_image(layout);
        let len = b.len();
        let rdata = if mapped {
            test_image::RDATA_RVA as usize
        } else {
            test_image::rdata_file_offset(test_image::RDATA_RVA)
        };
        for (at, v, in_rdata) in edits {
            let at = if in_rdata { rdata + at % (len - rdata) } else { at % len };
            b[at] = v;
        }
        exercise(&b);
    }

    #[test]
    fn corrupting_a_pdata_image_never_panics(
        edits in proptest::collection::vec((0usize..0x200, any::<u8>()), 1..24),
        dir_edit in proptest::option::of((any::<u32>(), any::<u32>())),
        mapped in any::<bool>(),
    ) {
        let layout = if mapped { Layout::Mapped } else { Layout::File };
        let mut b = pdata_image_in(layout);
        let text = if mapped { test_image::TEXT_RVA as usize } else { test_image::SIZE_OF_HEADERS as usize };
        for (at, v) in edits {
            b[text + at] = v;
        }
        if let Some((rva, size)) = dir_edit {
            let dd = test_image::E_LFANEW as usize + 4 + 20 + 112 + 24;
            put_u32(&mut b, dd, rva);
            put_u32(&mut b, dd + 4, size);
        }
        exercise(&b);
    }

    #[test]
    fn truncating_a_corrupted_pdata_image_never_panics(
        edits in proptest::collection::vec((0usize..0x200, any::<u8>()), 0..8),
        cut in 0usize..0x800,
    ) {
        let mut b = pdata_image_in(Layout::File);
        let text = test_image::SIZE_OF_HEADERS as usize;
        for (at, v) in edits {
            b[text + at] = v;
        }
        let len = b.len().saturating_sub(cut);
        exercise(&b[..len]);
    }
}

fn pdata_image() -> Vec<u8> {
    pdata_image_in(Layout::File)
}

fn pdata_image_in(layout: Layout) -> Vec<u8> {
    let mut text = vec![0xCCu8; 0x200];
    let a = (0x1000, 0x1040, 0x1180);
    test_image::put_unwind_info(&mut text, 0x1180, 4, None);
    test_image::put_unwind_info(&mut text, 0x1190, 0, Some(a));
    test_image::put_runtime_function(&mut text, 0x1100, a);
    test_image::put_runtime_function(&mut text, 0x110C, (0x1040, 0x1080, 0x1180));
    test_image::put_runtime_function(&mut text, 0x1118, (0x1080, 0x10A0, 0x1190));
    build(&Spec::with_pdata(text, 3), layout).bytes
}

#[test]
fn runtime_function_is_the_entry_covering_the_rva() {
    let img = pdata_image();
    let pe = Pe::parse(&img[..], Layout::File).unwrap();
    assert_eq!(pe.exception_directory(), Some((0x1100, 36)));
    let f = |rva| pe.runtime_function(rva).unwrap().map(|f| (f.begin, f.end));
    assert_eq!(f(0x1000), Some((0x1000, 0x1040)));
    assert_eq!(f(0x103F), Some((0x1000, 0x1040)));
    assert_eq!(f(0x1040), Some((0x1040, 0x1080)));
    assert_eq!(f(0x109F), Some((0x1080, 0x10A0)));
    assert_eq!(f(0x10A0), None, "end is exclusive");
    assert_eq!(f(0x0FFF), None);
}

#[test]
fn unwind_info_reads_the_prolog_and_the_chained_parent() {
    let img = pdata_image();
    let pe = Pe::parse(&img[..], Layout::File).unwrap();
    let a = pe.runtime_function(0x1000).unwrap().unwrap();
    let c = pe.runtime_function(0x1090).unwrap().unwrap();
    let ua = pe.unwind_info(a).unwrap();
    assert_eq!((ua.version, ua.size_of_prolog, ua.chained), (1, 4, None));
    let uc = pe.unwind_info(c).unwrap();
    assert_eq!(uc.chained, Some(a));
    assert_eq!(pe.primary_function(c), Ok(a));
    assert_eq!(pe.primary_function(a), Ok(a));
}

#[test]
fn an_image_without_pdata_has_no_runtime_functions() {
    let img = build(&Spec::default(), Layout::File).bytes;
    let pe = Pe::parse(&img[..], Layout::File).unwrap();
    assert_eq!(pe.exception_directory(), None);
    assert_eq!(pe.runtime_function(0x1000), Ok(None));
    assert_eq!(pe.image_base(), 0x1_8000_0000);
}

#[test]
fn a_chain_that_loops_is_an_error_not_a_hang() {
    let mut text = vec![0xCCu8; 0x200];
    let a = (0x1000, 0x1040, 0x1180);
    test_image::put_unwind_info(&mut text, 0x1180, 0, Some(a));
    test_image::put_runtime_function(&mut text, 0x1100, a);
    let img = build(&Spec::with_pdata(text, 1), Layout::File).bytes;
    let pe = Pe::parse(&img[..], Layout::File).unwrap();
    let f = pe.runtime_function(0x1000).unwrap().unwrap();
    assert_eq!(pe.primary_function(f), Err(Error::TooManyEntries));
}

#[test]
fn an_indirect_entry_leads_to_the_entry_it_points_at() {
    for layout in [Layout::File, Layout::Mapped] {
        let mut text = vec![0xCCu8; 0x200];
        let direct = (0x1000, 0x1040, 0x1180);
        test_image::put_unwind_info(&mut text, 0x1180, 0, None);
        test_image::put_runtime_function(&mut text, 0x1100, direct);
        test_image::put_runtime_function(&mut text, 0x110C, (0x1040, 0x1080, 0x1100 | 1));
        test_image::put_runtime_function(&mut text, 0x1118, (0x1080, 0x10A0, 0x1118 | 1));
        let img = build(&Spec::with_pdata(text, 3), layout).bytes;
        let pe = Pe::parse(&img[..], layout).unwrap();
        let entry = |rva| pe.runtime_function(rva).unwrap().unwrap();
        let indirect = entry(0x1040);
        assert_eq!(pe.primary_function(indirect), Ok(entry(0x1000)));
        assert_eq!(pe.unwind_info(indirect), Err(Error::BadUnwindInfo(0x1101)));
        let itself = entry(0x1080);
        assert_eq!(pe.primary_function(itself), Err(Error::TooManyEntries));
    }
}

#[test]
fn unwind_info_with_an_unknown_version_is_rejected() {
    let mut text = vec![0xCCu8; 0x200];
    text[0x180] = 7;
    test_image::put_runtime_function(&mut text, 0x1100, (0x1000, 0x1040, 0x1180));
    let img = build(&Spec::with_pdata(text, 1), Layout::File).bytes;
    let pe = Pe::parse(&img[..], Layout::File).unwrap();
    let f = pe.runtime_function(0x1000).unwrap().unwrap();
    assert_eq!(pe.unwind_info(f), Err(Error::BadUnwindInfo(0x1180)));
}
