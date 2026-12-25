// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::image::{Image, StringHit, Xref};
use super::redirects::{
    Tally, Target, Verdict, describe_verdict, downgrade, frame_codes, redirect_sites, verdict,
};
use super::*;
use contracts::game_build::GameBuild::September2026;
use game_data::addr;
use pe::test_image::{Spec, build, put_runtime_function, put_unwind_info};

#[test]
fn an_unknown_fingerprint_is_refused() {
    let bytes = xref_image();
    let mut img = Image::parse(&bytes).unwrap();
    assert_eq!(img.build, None);
    let refused = String::from(UNSUPPORTED_IMAGE);
    assert_eq!(
        img.named("LOBBY_HOST_IS_HOST").map(|n| n.is_some()),
        Err(refused.clone())
    );
    assert_eq!(img.report_name("lobby_host_is_host"), Err(refused.clone()));
    assert_eq!(img.report_redirects(&|_, _| None), Err(refused));
    assert_eq!(img.named("1000").map(|n| n.is_some()), Ok(false));
    img.build = Some(September2026);
    let (e, rva) = img.named("lobby_host_is_host").unwrap().unwrap();
    assert_eq!(
        (e.name, rva),
        ("LOBBY_HOST_IS_HOST", addr::LOBBY_HOST_IS_HOST.0)
    );
    assert!(img.report_redirects(&|_, _| None).is_ok());
}

const NEEDLE: &[u8] = b"needle string\0";
const CODE_IN_DATA: &[u8] = &[0x48, 0x8D, 0x0D, 0x79, 0x01];

fn xref_image() -> Vec<u8> {
    let mut text = vec![0xCCu8; 0x200];
    let disp: i32 = 0x1180 - (0x1000 + 7);
    text[..3].copy_from_slice(&[0x48, 0x8D, 0x0D]);
    text[3..7].copy_from_slice(&disp.to_le_bytes());
    text[7] = 0xC3;
    put_unwind_info(&mut text, 0x1140, 0, None);
    put_runtime_function(&mut text, 0x1100, (0x1000, 0x1010, 0x1140));
    text[0x180..0x180 + NEEDLE.len()].copy_from_slice(NEEDLE);
    text[0x1A0..0x1A0 + NEEDLE.len()].copy_from_slice(NEEDLE);
    let spec = Spec {
        text,
        exports: vec![(CODE_IN_DATA.to_vec(), 0x1000)],
        exception_directory: Some((0x1100, 12)),
        ..Spec::default()
    };
    build(&spec, pe::Layout::File).bytes
}

#[test]
fn a_truncated_image_is_refused() {
    let mut bytes = xref_image();
    bytes.pop();
    assert_eq!(Image::parse(&bytes).err(), Some(pe::Error::Truncated));
}

#[test]
fn locate_finds_string_xref_in_fixture_image() {
    let bytes = xref_image();
    let img = Image::parse(&bytes).unwrap();
    let hits = img.string_xrefs(b"needle string");
    assert_eq!(
        hits,
        (
            vec![
                StringHit {
                    rva: 0x1180,
                    xrefs: vec![Xref {
                        disp_rva: 0x1003,
                        insn_rva: Some(0x1000),
                        function: Some(0x1000),
                    }],
                    xrefs_dropped: false,
                },
                StringHit {
                    rva: 0x11A0,
                    xrefs: vec![],
                    xrefs_dropped: false,
                },
            ],
            false
        )
    );
    assert_eq!(img.string_xrefs(b"needle"), (vec![], false));
    assert_eq!(img.string_xrefs(b""), (vec![], false));
    assert!(img.report_string("").contains("empty string"));
    assert!(!img.report_string("needle string").contains("stopped at"));
}

#[test]
fn string_copies_are_capped_and_a_drop_is_reported_only_when_one_happened() {
    let image_with = |copies: usize| {
        let spec = Spec {
            text: b"\0ab"
                .repeat(copies.max(1))
                .into_iter()
                .chain([0])
                .collect(),
            ..Spec::default()
        };
        build(&spec, pe::Layout::File).bytes
    };
    let exact = image_with(MAX_HITS);
    let img = Image::parse(&exact).unwrap();
    let (hits, dropped) = img.string_xrefs(b"ab");
    assert_eq!((hits.len(), dropped), (MAX_HITS, false));
    assert!(!img.report_string("ab").contains("stopped at"));
    let over = image_with(MAX_HITS + 1);
    let img = Image::parse(&over).unwrap();
    let (hits, dropped) = img.string_xrefs(b"ab");
    assert_eq!((hits.len(), dropped), (MAX_HITS, true));
    assert!(img.report_string("ab").contains("stopped at"));
}

#[test]
fn locate_finds_a_wildcard_pattern_in_code_only() {
    let bytes = xref_image();
    let img = Image::parse(&bytes).unwrap();
    let pat = parse_pattern("48 8D ?? 79 01").unwrap();
    assert_eq!(img.cstr_copies(CODE_IN_DATA).len(), 1);
    assert_eq!(img.find_pattern(&pat), vec![0x1000]);
    assert_eq!(parse_pattern("488d??7901"), Ok(pat));
    assert!(parse_pattern("48 8").is_err());
    assert!(parse_pattern("zz").is_err());
    assert!(parse_pattern("").is_err());
    assert!(
        parse_pattern("?? ??").is_err(),
        "an all-wildcard pattern matches everything"
    );
    assert_eq!(img.find_pattern(&[]), Vec::<u32>::new());
}

fn pdata_image() -> Vec<u8> {
    let mut text = vec![0xCCu8; 0x200];
    let a = (0x1000, 0x1040, 0x1180);
    put_unwind_info(&mut text, 0x1180, 4, None);
    put_codes(&mut text, 0x1180, &[[4, 0x42]]);
    put_unwind_info(&mut text, 0x1190, 0, Some(a));
    put_runtime_function(&mut text, 0x1100, a);
    put_runtime_function(&mut text, 0x110C, (0x1040, 0x1080, 0x1180));
    put_runtime_function(&mut text, 0x1118, (0x1080, 0x10A0, 0x1190));
    let spec = Spec {
        text,
        exception_directory: Some((0x1100, 36)),
        ..Spec::default()
    };
    build(&spec, pe::Layout::File).bytes
}

fn put_codes(text: &mut [u8], rva: u32, codes: &[[u8; 2]]) {
    let at = (rva - 0x1000) as usize;
    text[at + 2] = u8::try_from(codes.len()).unwrap();
    for (i, c) in codes.iter().enumerate() {
        text[at + 4 + 2 * i..at + 6 + 2 * i].copy_from_slice(c);
    }
}

#[test]
fn a_prologue_that_only_saves_registers_is_not_inside_the_prologue() {
    let mut text = vec![0xCCu8; 0x200];
    let a = (0x1000, 0x1040, 0x1180);
    put_unwind_info(&mut text, 0x1180, 6, None);
    put_codes(&mut text, 0x1180, &[[6, 0x32], [2, 0x30]]);
    let c = (0x1080, 0x10A0, 0x11A0);
    text[0x1A0] = 1 | (0x4 << 3);
    text[0x1A1] = 0xA;
    text[0x1A3] = 0;
    put_codes(&mut text, 0x11A0, &[[0xA, 0xE4], [0, 6], [5, 0x74], [0, 5]]);
    put_runtime_function(&mut text, 0x11A0 + 4 + 8, a);
    let d = (0x1040, 0x1080, 0x11C0);
    put_unwind_info(&mut text, 0x11C0, 4, None);
    put_codes(&mut text, 0x11C0, &[[4, 0x0B]]);
    let e = (0x10A0, 0x10C0, 0x11E0);
    text[0x1E0] = 1 | (0x4 << 3);
    text[0x1E1] = 4;
    text[0x1E3] = 0;
    put_codes(&mut text, 0x11E0, &[[4, 0x12]]);
    put_runtime_function(&mut text, 0x11E0 + 4 + 4, a);
    put_runtime_function(&mut text, 0x1100, a);
    put_runtime_function(&mut text, 0x110C, d);
    put_runtime_function(&mut text, 0x1118, c);
    put_runtime_function(&mut text, 0x1124, e);
    let spec = Spec {
        text,
        exception_directory: Some((0x1100, 48)),
        ..Spec::default()
    };
    let bytes = build(&spec, pe::Layout::File).bytes;
    let img = Image::parse(&bytes).unwrap();
    let v = |fault, resume| verdict(&img.site(fault), &img.site(resume));
    assert_eq!(v(0x1084, 0x1090), Verdict::SameFunction);
    assert_eq!(v(0x1090, 0x1081), Verdict::SameFunction);
    assert_eq!(v(0x1090, 0x1010), Verdict::SameChainedRoot);
    assert_eq!(v(0x1010, 0x1084), Verdict::SameChainedRoot);
    assert!(matches!(v(0x10B0, 0x1010), Verdict::Unverifiable(_)));
    assert!(matches!(v(0x1090, 0x10B0), Verdict::Unverifiable(_)));
    assert_eq!(v(0x1010, 0x1001), Verdict::InPrologue);
    assert_eq!(v(0x1010, 0x1005), Verdict::InPrologue);
    assert_eq!(v(0x1010, 0x1006), Verdict::SameFunction);
    assert_eq!(v(0x1050, 0x1043), Verdict::InPrologue);
    assert_eq!(v(0x1050, 0x1044), Verdict::SameFunction);
}

fn frame_settled_offset(version: u8, codes: &[[u8; 2]]) -> Option<u8> {
    frame_codes(version, codes).map(|(_, settled)| settled)
}

#[test]
fn same_function_verdicts_say_callee_saved_registers_are_not_compared() {
    for v in [Verdict::SameFunction, Verdict::SameChainedRoot] {
        let text = describe_verdict(&v);
        assert!(text.starts_with("same function"), "{text}");
        assert!(
            text.contains("callee-saved registers not compared"),
            "{text}"
        );
    }
}

#[test]
fn frame_settled_offset_counts_only_frame_changing_codes() {
    assert_eq!(frame_codes(1, &[[0, 0x0A]]), Some((true, 0)));
    assert_eq!(frame_codes(1, &[[5, 0x74], [0, 5]]), Some((false, 0)));
    assert_eq!(frame_codes(1, &[]), Some((false, 0)));
    let saves = [
        [9, 0x34],
        [1, 0],
        [8, 0x75],
        [0, 0],
        [1, 0],
        [7, 0x68],
        [2, 0],
        [3, 0x69],
        [3, 0],
        [0, 0],
    ];
    assert_eq!(frame_settled_offset(1, &saves[..2]), Some(0));
    assert_eq!(frame_settled_offset(1, &saves), Some(0));
    assert_eq!(
        frame_settled_offset(1, &[[9, 0x66], [1, 0], [8, 0x77], [0, 0], [1, 0]]),
        Some(0)
    );
    assert_eq!(frame_settled_offset(1, &[[1, 0x50]]), Some(1));
    assert_eq!(
        frame_settled_offset(1, &[[0x10, 0x01], [0x20, 0]]),
        Some(0x10)
    );
    assert_eq!(
        frame_settled_offset(1, &[[0x12, 0x11], [0, 0x10], [0, 0]]),
        Some(0x12)
    );
    assert_eq!(
        frame_settled_offset(1, &[[0x15, 0x03], [7, 0x42]]),
        Some(0x15)
    );
    assert_eq!(frame_settled_offset(1, &[[2, 0x1A]]), Some(2));
    assert_eq!(
        frame_settled_offset(1, &[[9, 0x04], [0, 0], [4, 0x42]]),
        Some(4)
    );
    assert_eq!(frame_settled_offset(1, &[[4, 0x0B]]), None);
    assert_eq!(frame_settled_offset(1, &[[4, 0x21], [0, 0]]), None);
    assert_eq!(frame_settled_offset(1, &[[4, 0x04]]), None);
    assert_eq!(
        frame_settled_offset(2, &[[1, 0x16], [4, 0x06], [4, 0x42]]),
        None
    );
    assert_eq!(frame_settled_offset(2, &[[4, 0x42]]), Some(4));
}

#[test]
fn verify_redirects_flags_cross_function_resume() {
    let bytes = pdata_image();
    let img = Image::parse(&bytes).unwrap();
    let v = |fault, resume| verdict(&img.site(fault), &img.site(resume));
    assert_eq!(
        v(0x1010, 0x1050),
        Verdict::CrossFunction {
            fault_function: 0x1000,
            resume_function: 0x1040
        }
    );
    assert_eq!(v(0x1010, 0x1020), Verdict::SameFunction);
    assert_eq!(v(0x1090, 0x1010), Verdict::SameChainedRoot);
    assert_eq!(v(0x1010, 0x1002), Verdict::InPrologue);
    assert_eq!(v(0x1002, 0x1010), Verdict::InPrologue);
    assert!(matches!(v(0x1010, 0x10F0), Verdict::Unverifiable(_)));
    assert!(matches!(v(0x10F0, 0x1010), Verdict::Unverifiable(_)));
    assert!(
        matches!(v(0x1010, 0x2010), Verdict::Unverifiable(_)),
        "not in an executable section"
    );
}

#[test]
fn unreadable_unwind_info_is_unverifiable_with_the_table_facts() {
    let mut text = vec![0xCCu8; 0x200];
    text[0x180] = 0xF7;
    put_runtime_function(&mut text, 0x1100, (0x1000, 0x1040, 0x1180));
    put_runtime_function(&mut text, 0x110C, (0x1040, 0x1080, 0x1180));
    let spec = Spec {
        text,
        exception_directory: Some((0x1100, 24)),
        ..Spec::default()
    };
    let bytes = build(&spec, pe::Layout::File).bytes;
    let img = Image::parse(&bytes).unwrap();
    let v = |fault, resume| verdict(&img.site(fault), &img.site(resume));
    let Verdict::Unverifiable(same) = v(0x1010, 0x1020) else {
        panic!("same entry, unreadable unwind info, must not be SameFunction");
    };
    assert!(same.contains("both in entry [0x1000, 0x1040)"), "{same}");
    let Verdict::Unverifiable(two) = v(0x1010, 0x1050) else {
        panic!("two entries, unreadable unwind info, must not be CrossFunction");
    };
    assert!(
        two.contains("[0x1000, 0x1040) and [0x1040, 0x1080)"),
        "{two}"
    );
    assert_eq!(img.function_of(0x1010), None);
}

fn encrypted_image() -> Vec<u8> {
    let mut text = vec![0u8; 0x200];
    let mut x: u32 = 0x1234_5678;
    for b in &mut text {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *b = (x >> 24) as u8;
    }
    let a = (0x1000, 0x1040, 0x1180);
    put_unwind_info(&mut text, 0x1180, 0, None);
    put_runtime_function(&mut text, 0x1100, a);
    let spec = Spec {
        text,
        exception_directory: Some((0x1100, 12)),
        ..Spec::default()
    };
    build(&spec, pe::Layout::File).bytes
}

#[test]
fn encrypted_code_is_unverifiable_and_never_decoded() {
    let bytes = encrypted_image();
    let img = Image::parse(&bytes).unwrap();
    assert!(img.entropy_around(0x1010).unwrap() > ENCRYPTED_ENTROPY);
    let plain = pdata_image();
    let plain = Image::parse(&plain).unwrap();
    assert!(plain.entropy_around(0x1010).unwrap() < ENCRYPTED_ENTROPY);
    let asked = std::cell::Cell::new(false);
    let boundary = |_: u32, _: u32| {
        asked.set(true);
        Some(true)
    };
    let v = img.check_pair(0x1010, 0x1020, &boundary);
    let Verdict::Unverifiable(why) = v else {
        panic!("encrypted code must be unverifiable, got {v:?}");
    };
    assert!(why.starts_with("bytes encrypted on disk"), "{why}");
    assert!(why.contains("both in entry [0x1000, 0x1040)"), "{why}");
    assert!(!asked.get(), "no disassembly of encrypted bytes");
    assert_eq!(
        img.function_of(0x1010),
        None,
        "unwind info in encrypted bytes is not read"
    );
    assert_eq!(
        plain.check_pair(0x1010, 0x1020, &boundary),
        Verdict::SameFunction
    );
}

#[test]
fn a_site_that_is_not_an_instruction_boundary_is_unverifiable() {
    let bytes = pdata_image();
    let img = Image::parse(&bytes).unwrap();
    let fault = img.site(0x1010);
    let resume = img.site(0x1020);
    assert_eq!(
        downgrade(verdict(&fault, &resume), Some(true), Some(false)),
        Verdict::Unverifiable(String::from(NOT_A_BOUNDARY))
    );
    assert_eq!(
        downgrade(verdict(&fault, &resume), Some(false), Some(true)),
        Verdict::Unverifiable(String::from(NOT_A_BOUNDARY))
    );
    for site in [0x1010, 0x1020] {
        assert_eq!(
            img.check_pair(0x1010, 0x1020, &|_, rva| Some(rva != site)),
            Verdict::Unverifiable(String::from(NOT_A_BOUNDARY)),
            "0x{site:X}"
        );
    }
    assert_eq!(
        downgrade(verdict(&fault, &resume), Some(true), Some(true)),
        Verdict::SameFunction
    );
    assert_eq!(
        downgrade(verdict(&fault, &resume), None, None),
        Verdict::SameFunction
    );
}

#[test]
fn only_a_same_frame_verdict_is_counted_as_the_same_function() {
    let mut t = Tally::default();
    t.add(&Verdict::SameFunction);
    t.add(&Verdict::SameChainedRoot);
    assert_eq!((t.same, t.cross, t.unverifiable), (2, 0, 0));
    t.add(&Verdict::InPrologue);
    t.add(&Verdict::CrossFunction {
        fault_function: 1,
        resume_function: 2,
    });
    assert_eq!((t.same, t.cross, t.unverifiable), (2, 2, 0));
    t.add(&Verdict::Unverifiable(String::new()));
    assert_eq!((t.same, t.cross, t.unverifiable), (2, 2, 1));
}

#[test]
fn instruction_starts_come_from_objdump_lines() {
    let out = "\n\
        x.exe:     file format pei-x86-64\n\
        \n\
        Disassembly of section .text:\n\
        \n\
        0000000140001000 <.text>:\n\
        \x20  140001000:\tsub    rsp,0x28\n\
        \x20  140001004:\tlea    rcx,[rip+0x179]\n\
        \x20  14000100b:\t(bad)\n";
    let (starts, bad) = instruction_starts(out, u64::MAX);
    assert_eq!(starts, vec![0x1_4000_1000, 0x1_4000_1004, 0x1_4000_100B]);
    assert!(bad);
    let upto = (vec![0x1_4000_1000, 0x1_4000_1004], false);
    assert_eq!(instruction_starts(out, 0x1_4000_1004), upto);
    assert!(instruction_starts("140001000:\t<unknown>\n", u64::MAX).1);
    assert!(!instruction_starts("   140001000:\tret\n", u64::MAX).1);
}

#[test]
fn redirect_sites_are_the_table() {
    let sep = redirect_sites();
    assert_eq!(sep.len(), 28);
    assert_eq!(sep[0].row, 1);
    assert_eq!(sep[0].fault, 0x22D284D);
    assert_eq!(sep[0].target, Target::Resume(0x22D31DE));
    let row7 = sep.iter().find(|s| s.row == 7).unwrap();
    assert_eq!(row7.target, Target::RipUnchanged);
    let row14 = sep.iter().find(|s| s.row == 14).unwrap();
    assert_eq!(row14.target, Target::CallEntry(0x12EA450));
    assert_eq!(sep.iter().filter(|s| s.row == 15).count(), 8);
}

#[test]
fn exe_path_defaults_next_to_the_workspace() {
    let root = std::path::Path::new("/w/blackops3patch");
    assert_eq!(
        exe_path(root, None),
        Ok(root.join("game/dump-6A7B6355/BlackOps3.exe"))
    );
    assert_eq!(default_dump(), "game/dump-6A7B6355/BlackOps3.devdump.bin");
    assert_eq!(
        exe_path(root, Some(std::ffi::OsString::from("/x/BO3.exe"))),
        Ok(std::path::PathBuf::from("/x/BO3.exe"))
    );
}

#[test]
fn exe_path_rejects_option_and_response_file_lookalikes() {
    let root = std::path::Path::new("/w/blackops3patch");
    for bad in ["-x", "--help", "@args.txt"] {
        assert!(
            exe_path(root, Some(std::ffi::OsString::from(bad))).is_err(),
            "{bad}"
        );
    }
}

#[test]
fn objdump_args_end_options_before_the_exe() {
    let a = objdump_args(
        std::path::Path::new("/x/BO3.exe"),
        0x1_4000_0000,
        0x10,
        0x20,
        false,
    );
    let n = a.len();
    assert_eq!(a[n - 2], "--");
    assert_eq!(a[n - 1], "/x/BO3.exe");
    assert!(a.contains(&std::ffi::OsString::from("--start-address=0x140000010")));
    assert!(a.contains(&std::ffi::OsString::from("--stop-address=0x140000030")));
}

#[test]
fn rva_arguments_parse_as_hex() {
    assert_eq!(parse_rva("0x1EEA320"), Ok(0x1EEA320));
    assert_eq!(parse_rva("1eea320"), Ok(0x1EEA320));
    assert!(parse_rva("0x").is_err());
    assert!(parse_rva("0x100000000").is_err());
}
