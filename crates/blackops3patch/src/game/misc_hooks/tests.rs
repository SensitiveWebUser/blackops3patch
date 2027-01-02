// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use contracts::game_build::GameBuild;
use game_data::memory::fake::FakeMemory;
use game_data::patches::code_hash;
use game_data::{MemoryExt, Rva};
use on_bytes::{copy_truncated, system_info_copy};

pub(crate) mod on_bytes {
    use core::mem::MaybeUninit;

    /// # Safety
    /// Only initialised bytes may be written through the result.
    unsafe fn write_only(buf: &mut [u8]) -> &mut [MaybeUninit<u8>] {
        // SAFETY: the layouts match, and by the contract every byte stays initialised.
        unsafe { &mut *(core::ptr::from_mut(buf) as *mut [MaybeUninit<u8>]) }
    }

    pub fn copy_truncated(dest: &mut [u8], src: &[u8]) -> usize {
        // SAFETY: it writes only the bytes of `src` and a NUL.
        super::super::copy_truncated(unsafe { write_only(dest) }, src)
    }

    pub fn system_info_copy(out: &mut [u8]) -> bool {
        // SAFETY: it writes only the bytes of the version text and a NUL.
        super::super::system_info_copy(unsafe { write_only(out) })
    }
}

fn directive(input: &[u8]) -> (Directive, Vec<u8>) {
    let mut out = [0x5Au8; INPUT_CAP];
    let d = replace_directive_changed(input, &mut out).0;
    let got = match d {
        Directive::Forward { len } => {
            assert_eq!(out[len], 0, "NUL-terminated");
            out[..len].to_vec()
        }
        Directive::Reject => Vec::new(),
    };
    (d, got)
}

fn fwd(input: &[u8]) -> Vec<u8> {
    let (d, got) = directive(input);
    assert!(matches!(d, Directive::Forward { .. }), "{d:?}");
    got
}

#[test]
fn replace_directive_vectors() {
    assert_eq!(fwd(b"plain text"), b"plain text");
    assert_eq!(fwd(b"^BBUTTON_A^ press"), b"^BBUTTON_A^ press");
    assert_eq!(fwd(b"^Bunterminated"), b"^.unterminated");
    assert_eq!(fwd(b"x^B"), b"x^.");
    assert_eq!(fwd(b"^1colour ^B"), b"^1colour ^.");
    let ok63 = [&b"^B"[..], &[b'a'; 63], b"^"].concat();
    assert_eq!(fwd(&ok63), ok63);
    let long64 = [&b"^B"[..], &[b'a'; 64], b"^"].concat();
    assert_eq!(fwd(&long64), [&b"^."[..], &[b'a'; 64], b"^"].concat());
    assert_eq!(fwd(b"[{+attack}]"), b"[{+attack}]");
    assert_eq!(fwd(b"[{+attack}"), b"..+attack}");
    assert_eq!(fwd(b"a[{b[{c}]"), b"a[{b[{c}]");
    let near = [&b"[{"[..], &[b'k'; 0xFD], b"}]"].concat();
    assert_eq!(fwd(&near), near);
    let far = [&b"[{"[..], &[b'k'; 0xFE], b"}]"].concat();
    assert!(fwd(&far).starts_with(b"..kk"));
    assert_eq!(fwd(b""), b"");
}

#[test]
fn replace_directive_length_limit() {
    assert_eq!(fwd(&[b'a'; 4095]).len(), 4095);
    assert_eq!(directive(&[b'a'; 4096]).0, Directive::Reject);
    let mut small = [0u8; 4];
    assert_eq!(
        replace_directive_changed(b"abcd", &mut small).0,
        Directive::Reject
    );
}

#[test]
fn replace_directive_stops_at_an_embedded_nul_like_strlen() {
    assert_eq!(fwd(b"^Bx\0^"), b"^.x");
}

fn model(source: &[u8], dest_size: usize) -> (ModelString, Vec<u8>, Vec<u8>) {
    let mut input = [0x5Au8; INPUT_CAP];
    let r = model_string_replacement(source, &mut input);
    let len = match r {
        ModelString::Forward { len } | ModelString::Replaced { len } => len,
    };
    assert_eq!(input[len], 0);
    let mut dest = vec![0x5Au8; dest_size];
    if matches!(r, ModelString::Replaced { .. }) {
        copy_truncated(&mut dest[..], &input[..len]);
    }
    (r, input[..len].to_vec(), dest)
}

#[test]
fn model_string_vectors() {
    let (r, input, _) = model(b"$(name)", 32);
    assert_eq!(
        (r, input.as_slice()),
        (ModelString::Forward { len: 7 }, &b"$(name)"[..])
    );

    let (r, _, dest) = model(b"hi $(name", 32);
    assert!(matches!(r, ModelString::Replaced { .. }));
    assert_eq!(&dest[..10], b"hi ..name\0");

    let (r, input, _) = model(b"a$(b$(c)", 32);
    assert!(matches!(r, ModelString::Forward { .. }));
    assert_eq!(input, b"a$(b$(c)");

    let (r, input, _) = model(b"end$", 32);
    assert!(matches!(r, ModelString::Forward { .. }));
    assert_eq!(input, b"end$");

    let (r, _, dest) = model(b"$(unclosed long text", 8);
    assert!(matches!(r, ModelString::Replaced { .. }));
    assert_eq!(dest, b"..unclo\0");

    let (r, input, _) = model(b"", 32);
    assert_eq!((r, input.len()), (ModelString::Forward { len: 0 }, 0));
}

#[test]
fn model_string_truncates_long_sources_to_4095() {
    let src = vec![b'a'; 5000];
    let (r, input, _) = model(&src, 32);
    assert_eq!(r, ModelString::Forward { len: 4095 });
    assert_eq!(input.len(), 4095);
}

#[test]
fn copy_truncated_matches_strncpy_s_truncate() {
    let mut d = [0x5Au8; 4];
    assert_eq!(copy_truncated(&mut d[..], b"ab"), 2);
    assert_eq!(d, [b'a', b'b', 0, 0x5A]);
    let mut d = [0x5Au8; 4];
    assert_eq!(copy_truncated(&mut d[..], b"abcdef"), 3);
    assert_eq!(d, [b'a', b'b', b'c', 0]);
    let mut d: [u8; 0] = [];
    assert_eq!(copy_truncated(&mut d[..], b"x"), 0);
}

#[test]
fn copy_truncated_writes_into_uninitialised_buffers() {
    use core::mem::MaybeUninit;
    let mut d = [MaybeUninit::<u8>::uninit(); 6];
    assert_eq!(super::copy_truncated(&mut d, b"ab"), 2);
    // SAFETY: indices 0..3 were just written by copy_truncated ("ab" + NUL).
    let got: Vec<u8> = d[..3].iter().map(|b| unsafe { b.assume_init() }).collect();
    assert_eq!(got, [b'a', b'b', 0]);
    let mut one = [MaybeUninit::<u8>::uninit(); 1];
    assert!(super::system_info_copy(&mut one));
    // SAFETY: a 1-byte buffer gets just its NUL.
    assert_eq!(unsafe { one[0].assume_init() }, 0);
}

#[test]
fn model_path_vectors() {
    for ok in [&b""[..], b"a.b.c", b".."] {
        assert!(model_path_allowed(ok), "{ok:?}");
    }
    assert!(model_path_allowed(&[b'a'; 63]));
    assert!(!model_path_allowed(&[b'a'; 64]));
    assert!(!model_path_allowed(&[&[b'a'; 64][..], b".b"].concat()));
    assert!(model_path_allowed(
        &[&b"b."[..], &[b'a'; 63], b".c"].concat()
    ));
    assert!(!model_path_allowed(&[&b"b."[..], &[b'a'; 64]].concat()));
}

#[test]
fn allocate_node_vectors() {
    let p63 = [b'a'; 63];
    let p64 = [b'a'; 64];
    let [null_path, exhausted, over_length] = [0, 1, 2].map(Verdict::Acted);
    assert_eq!(
        allocate_node_verdict(None, || panic!("counter read for a null path")),
        null_path
    );
    assert_eq!(allocate_node_verdict(Some(&p64), || 5), over_length);
    assert_eq!(allocate_node_verdict(Some(&p63), || 5), Verdict::Passed);
    assert_eq!(allocate_node_verdict(Some(&p63), || 0), exhausted);
    assert_eq!(
        allocate_node_verdict(Some(&[&[b'a'; 32][..], b".", &[b'b'; 31]].concat()), || 1),
        over_length
    );
    assert_eq!(allocate_node_verdict(Some(b"x"), || 1), Verdict::Passed);
    assert_eq!(
        [0, 1, 2].map(allocate_node_class),
        [
            Some("model-node-null-path"),
            Some("model-node-pool-exhausted"),
            Some("model-node-path-over-length"),
        ]
    );
}

#[test]
fn model_pool_exhausted_at_zero_and_past_the_pool() {
    assert!(model_pool_exhausted(0));
    for head in [1, 0x7FFF, 0x8000, 0x8FFF] {
        assert!(!model_pool_exhausted(head), "{head:#x}");
        assert_eq!(
            allocate_node_verdict(Some(b"x"), || head),
            Verdict::Passed,
            "{head:#x}"
        );
    }
    assert_eq!(allocate_node_verdict(Some(b"x"), || 0), Verdict::Acted(1));
    for head in [MODEL_POOL_NODES, 0x9001, 0xFFFF] {
        assert!(model_pool_exhausted(head), "{head:#x}");
        assert_eq!(
            allocate_node_verdict(Some(b"x"), || head),
            Verdict::Acted(1),
            "{head:#x}"
        );
    }
}

#[test]
fn character_index_slot_vectors() {
    const A1: usize = 0x1000;
    assert_eq!(character_index_slot(0, 0), None);
    assert_eq!(character_index_slot(A1, -1), None);
    assert_eq!(character_index_slot(A1, 0), Some(A1 + 56));
    assert_eq!(character_index_slot(A1, 1), Some(A1 + 80));
    assert_eq!(character_index_slot(A1, 2), Some(A1 + 104));
    assert_eq!(character_index_slot(A1, 1000), Some(A1 + 24056));
    assert_eq!(
        character_index_slot(usize::MAX, 0),
        Some(55),
        "wraps as unsigned arithmetic"
    );
}

fn slot_holding(at: usize, value: u64) -> FakeMemory {
    let mut mem = FakeMemory::new();
    mem.map(at, &value.to_le_bytes());
    mem
}

#[test]
fn character_index_decisions() {
    const A1: usize = 0x1000;
    let mem = slot_holding(A1 + 56, 7);
    assert_eq!(
        character_index(A1, 0, |_| false, &mem),
        CharacterIndex::CallOriginal
    );
    assert_eq!(
        character_index(A1, 0, |_| false, &slot_holding(A1 + 56, 0)),
        CharacterIndex::Reject
    );
    for bad in [A1 + 56, A1 + 63] {
        assert_eq!(
            character_index(A1, 0, |p| p == bad, &mem),
            CharacterIndex::Reject,
            "{bad:#x}"
        );
    }
    assert_eq!(
        character_index(0, 0, |_| panic!("probe"), &mem),
        CharacterIndex::Reject
    );
    assert_eq!(
        character_index(A1, -1, |_| panic!("probe"), &mem),
        CharacterIndex::Reject
    );
    assert_eq!(CHARACTER_INDEX_REJECT, -1.0);
}

#[test]
fn character_index_slot_unreadable_after_the_probe_is_rejected() {
    const A1: usize = 0x1000;
    let mut mem = FakeMemory::new();
    assert_eq!(
        character_index(A1, 0, |_| false, &mem),
        CharacterIndex::Reject
    );
    mem.map(A1 + 56, &7u64.to_le_bytes());
    assert_eq!(
        character_index(A1, 0, |_| false, &mem),
        CharacterIndex::CallOriginal
    );
    let mut half = FakeMemory::new();
    half.map(A1 + 56, &[1, 2, 3, 4]);
    assert_eq!(
        character_index(A1, 0, |_| false, &half),
        CharacterIndex::Reject
    );
}

#[test]
fn system_info_copy_vectors() {
    let full = contracts::version::VERSION_FULL.as_bytes();
    let mut empty: [u8; 0] = [];
    assert!(!system_info_copy(&mut empty[..]));

    let mut one = [0x5Au8; 1];
    assert!(system_info_copy(&mut one[..]));
    assert_eq!(one, [0]);

    let mut ten = [0x5Au8; 10];
    assert!(system_info_copy(&mut ten[..]));
    assert_eq!(&ten[..9], &full[..9]);
    assert_eq!(ten[9], 0);

    let mut exact = vec![0x5Au8; full.len() + 1];
    assert!(system_info_copy(&mut exact[..]));
    assert_eq!(&exact[..full.len()], full);
    assert_eq!(exact[full.len()], 0);
}

#[test]
fn qmemcpy_rejects_sizes_outside_an_int() {
    let max = i64::from(i32::MAX);
    for size in [
        -1,
        i64::from(i32::MIN),
        i64::MIN,
        max + 1,
        i64::MAX,
        0xFFFF_FFFF,
    ] {
        assert!(qmemcpy_rejects(size), "{size:#x}");
    }
    assert!(qmemcpy_rejects(0x1_0000_0004));
    for size in [0, 1, max] {
        assert!(!qmemcpy_rejects(size), "{size:#x}");
    }
}

#[test]
fn qmemcpy_action_faults_only_on_a_null_destination() {
    for size in [0, 1, i64::from(i32::MAX)] {
        for dest_null in [false, true] {
            assert_eq!(
                qmemcpy_action(size, dest_null),
                QmemcpyAction::Forward,
                "{size}"
            );
        }
    }
    for size in [-1, i64::from(i32::MIN), i64::from(i32::MAX) + 1] {
        assert_eq!(qmemcpy_action(size, false), QmemcpyAction::Refuse, "{size}");
        assert_eq!(qmemcpy_action(size, true), QmemcpyAction::Fault, "{size}");
    }
}

#[test]
fn qmemcpy_refusal_zeroes_only_the_first_destination_byte() {
    let mut dest = [7; 4];
    qmemcpy_refuse(&mut dest[0]);
    assert_eq!(dest, [0, 7, 7, 7]);
}

#[test]
fn subscribe_ugc_follows_the_auto_install_flag() {
    assert!(!subscribe_ugc_allowed(false));
    assert!(subscribe_ugc_allowed(true));
}

#[test]
fn idle_update_only_in_campaign_case_sensitive() {
    assert!(idle_update_runs(Some(b"CP")));
    for m in [&b"cp"[..], b"MP", b"ZM", b"CPX", b""] {
        assert!(!idle_update_runs(Some(m)), "{m:?}");
    }
    assert!(!idle_update_runs(None), "null mode returns 0");
}

#[test]
fn memory_patch_writes_resolve_against_the_build() {
    const AROUND: Around = Around {
        before: 1,
        after: 1,
        hash: 7,
    };
    const PATCHES: [BytePatch; 2] = [
        BytePatch {
            name: "a",
            protect_at: Rva(0x1EEA632),
            protect_len: 4,
            write_at: Rva(0x1EEA633),
            bytes: &[0xB7],
            around: AROUND,
        },
        BytePatch {
            name: "b",
            protect_at: Rva(0x1964766),
            protect_len: 5,
            write_at: Rva(0x1964766),
            bytes: &[0x90; 5],
            around: AROUND,
        },
    ];
    let base = 0x1_4000_0000usize;
    let sep = Game {
        base,
        build: Some(GameBuild::September2026),
    };
    let w: Vec<_> = memory_patch_writes(&sep, &PATCHES).collect();
    assert_eq!(w[0].at, base + 0x1EEA633);
    assert_eq!(w[0].protect_at, base + 0x1EEA632);
    assert_eq!((w[0].protect_len, w[0].bytes), (4, &[0xB7u8][..]));
    assert_eq!(w[1].at, base + 0x1964766);
    assert_eq!((w[0].name, w[1].name), ("a", "b"));
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].around, AROUND);
}

const SITE: usize = 0x1000;
const SITE_CODE: [u8; 9] = [1, 2, 3, 0xAA, 0xBB, 4, 5, 6, 7];

fn site_patch() -> PatchWrite {
    PatchWrite {
        name: "p",
        at: SITE + 3,
        protect_at: SITE + 3,
        protect_len: 2,
        bytes: &[0x90; 2],
        around: Around {
            before: 3,
            after: 4,
            hash: code_hash([1, 2, 3, 4, 5, 6, 7].iter()),
        },
    }
}

fn apply_to(code: &[u8], sticks: bool) -> (bool, usize, Vec<u8>) {
    struct Site(std::cell::RefCell<FakeMemory>);
    impl Memory for Site {
        fn read(&self, addr: usize, out: &mut [u8]) -> Result<(), game_data::Unreadable> {
            self.0.borrow().read(addr, out)
        }
    }
    let mut m = FakeMemory::new();
    m.map(SITE, code);
    let site = Site(m.into());
    let mut writes = 0;
    let ok = apply_patch(&site_patch(), &site, |w| {
        writes += 1;
        if sticks {
            site.0.borrow_mut().write(w.at, w.bytes);
        }
    });
    let left = (0..code.len()).map(|i| site.u8(SITE + i).unwrap());
    (ok, writes, left.collect())
}

#[test]
fn a_byte_patch_is_written_over_the_games_own_code() {
    let want = vec![1, 2, 3, 0x90, 0x90, 4, 5, 6, 7];
    assert_eq!(apply_to(&SITE_CODE, true), (true, 1, want.clone()));
    assert_eq!(apply_to(&want, true), (true, 1, want));
}

#[test]
fn a_byte_patch_is_not_written_when_the_code_around_it_differs() {
    for i in [0, 1, 2, 5, 6, 7, 8] {
        let mut code = SITE_CODE;
        code[i] ^= 0xFF;
        assert_eq!(apply_to(&code, true), (false, 0, code.to_vec()), "byte {i}");
    }
    let short = &SITE_CODE[..8];
    assert_eq!(apply_to(short, true), (false, 0, short.to_vec()));
}

#[test]
fn a_byte_patch_that_did_not_stick_is_not_applied() {
    assert_eq!(apply_to(&SITE_CODE, false), (false, 1, SITE_CODE.to_vec()));
}

mod reference {
    use super::super::{at, find, find_byte, set};

    pub fn strlen(s: &[u8]) -> usize {
        s.iter().position(|&b| b == 0).unwrap_or(s.len())
    }

    pub fn brace_pass(buf: &mut [u8]) {
        let mut token = find(buf, 0, b"[{");
        while let Some(t) = token {
            let after = t + 2;
            let close_ok = find(buf, after, b"}]").is_some_and(|e| e - t < 0x100);
            if !close_ok {
                set(buf, t, b'.');
                set(buf, t + 1, b'.');
            }
            token = find(buf, after, b"[{");
        }
    }

    pub fn dollar_pass(buf: &mut [u8]) -> bool {
        let max = buf.len();
        let mut replaced = false;
        let mut i = 0usize;
        while i < max {
            if at(buf, i) == b'$' && i + 1 < max && at(buf, i + 1) == b'(' {
                match find_byte(buf, i + 2, b')') {
                    Some(j) => i = j,
                    None => {
                        replaced = true;
                        set(buf, i, b'.');
                        set(buf, i + 1, b'.');
                        i += 1;
                    }
                }
            }
            i += 1;
        }
        replaced
    }
}

mod reader {
    fn at(text: &[u8], i: usize) -> Result<u8, &'static str> {
        match i.cmp(&text.len()) {
            core::cmp::Ordering::Less => Ok(text[i]),
            core::cmp::Ordering::Equal => Ok(0),
            core::cmp::Ordering::Greater => Err("read past the terminator"),
        }
    }

    fn char_end(text: &[u8], i: usize) -> Result<usize, &'static str> {
        Ok(match at(text, i)? {
            0xC0..=0xDF => i + 2,
            0xE0..=0xEF => i + 3,
            _ => i + 1,
        })
    }

    fn button_end(text: &[u8], name: usize) -> Result<usize, &'static str> {
        for n in 0..64 {
            if at(text, name + n)? == b'^' {
                return Ok(name + n + 1);
            }
        }
        Err("button name overruns its buffer")
    }

    pub fn glyphs(text: &[u8]) -> Result<(), &'static str> {
        let mut i = 0;
        while at(text, i)? != 0 {
            if text[i] != b'^' {
                i = char_end(text, i)?;
                continue;
            }
            let letter = i + 1;
            i = match at(text, letter)? {
                0 => return Ok(()),
                b'B' => button_end(text, letter + 1)?,
                b'A' => char_end(text, letter + 1)?,
                b'H' | b'I' => {
                    let icon = usize::from(at(text, letter + 3)?);
                    let mut k = 0;
                    while k < 3 && at(text, letter + k)? != b'^' {
                        k += 1;
                    }
                    letter + k + icon + 1
                }
                _ => letter + 1,
            };
        }
        Ok(())
    }

    pub fn width(text: &[u8]) -> Result<(), &'static str> {
        let mut i = 0;
        while at(text, i)? != 0 {
            let caret = text[i] == b'^';
            i = char_end(text, i)?;
            if caret {
                i = match at(text, i)? {
                    b'0'..=b'9' | b'F' | b'L' => i + 1,
                    b'C' if at(text, i + 1)?.is_ascii_digit() => i + 2,
                    b'A' => i + 2,
                    b'B' => button_end(text, i + 1)?,
                    _ => i,
                };
            }
        }
        Ok(())
    }

    pub fn console(text: &[u8]) -> Result<(), &'static str> {
        let mut i = 0;
        while at(text, i)? != 0 {
            let caret = text[i] == b'^';
            i = char_end(text, i)?;
            if caret {
                i = match at(text, i)? {
                    b'0'..=b'9' | b'F' => i + 1,
                    b'H' | b'I' => {
                        let len = usize::try_from(at(text, i + 3)?.cast_signed())
                            .map_err(|_| "steps back")?;
                        i + 4 + len
                    }
                    _ => i,
                };
            }
        }
        Ok(())
    }

    #[track_caller]
    pub fn assert_safe(text: &[u8]) {
        let shown = text.escape_ascii();
        assert_eq!((glyphs(text), width(text)), (Ok(()), Ok(())), "{shown}");
    }
}

#[test]
fn the_reader_model_fails_on_known_bad_text() {
    let long = [&b"^B"[..], &[b'a'; 64], b"^"].concat();
    for bad in [
        &b"^Bx"[..],
        b"^^Bx^B",
        b"\xC3",
        b"^A",
        b"^Hwh\x05icon",
        &long,
    ] {
        assert!(reader::glyphs(bad).is_err(), "{}", bad.escape_ascii());
    }
    assert!(reader::width(b"^^Bx").is_err());
    assert_eq!(reader::glyphs(b"^^Bx"), Ok(()));
}

#[test]
fn a_mispaired_caret_does_not_hide_a_broken_button() {
    let tail = [b'k'; 70];
    let texts: [&[u8]; 9] = [
        b"^^B^B",
        b"^^Bx^B",
        &[&b"^^Ba^B"[..], &tail].concat(),
        &[&b"\xC3^Bab^B"[..], &tail, b"^"].concat(),
        b"^A^Bx^B",
        b"^Hwh\x01^Bx^B",
        b"^x^^Bname",
        b"^Hwh\x05icon",
        b"name\xE2\x82",
    ];
    for text in texts {
        reader::assert_safe(&fwd(text));
    }
}

#[test]
fn well_formed_escapes_are_untouched() {
    for text in [
        &b"^BBUTTON_A^Back"[..],
        b"^1Press ^BBUTTON_A^^BBUTTON_B^ to ^7Buy",
        b"^Hwh\x04icon rest",
        b"^A\xC3\xA9 caf\xC3\xA9 \xE2\x82\xAC^3Bold",
        b"^Hwh\x04icon ^BBUTTON_A^Back",
        b"^Iwh\x04icon^BBUTTON_A^Hold to use",
        b"^A\xC3\xA9 ^BBUTTON_A^Inspect",
        b"^C3x ^BBUTTON_A^Back",
        b"^F^L^BBUTTON_A^Back",
        b"100^",
    ] {
        reader::assert_safe(text);
        assert_eq!(fwd(text), text, "{}", text.escape_ascii());
    }
}

struct FakeText<'a> {
    expanded: Option<&'a [u8]>,
    inputs: Vec<Vec<u8>>,
    out: Vec<u8>,
}

impl<'a> FakeText<'a> {
    fn new(expanded: Option<&'a [u8]>) -> Self {
        FakeText {
            expanded,
            inputs: Vec::new(),
            out: Vec::new(),
        }
    }
}

impl TextCall for FakeText<'_> {
    fn original(&mut self, input: &[u8]) -> bool {
        let text = CStr::from_bytes_until_nul(input).expect("NUL-terminated");
        self.inputs.push(text.to_bytes().to_vec());
        self.out = self.expanded.unwrap_or_default().to_vec();
        self.expanded.is_some()
    }

    fn fill(&mut self, text: &[u8]) {
        self.out = text.to_vec();
    }

    fn filled(&mut self) -> &mut [u8] {
        &mut self.out
    }
}

fn directive_hook(expanded: &[u8]) -> Vec<u8> {
    let mut call = FakeText::new(Some(expanded));
    let t = crate::protections::CountOnly;
    assert!(replace_directive_text(b"^B[{+attack}]^", &mut call, &t));
    call.out
}

#[test]
fn the_game_expands_only_cleaned_text_and_never_refused_text() {
    let t = crate::protections::CountOnly;
    let long = [b'a'; INPUT_CAP];
    for (source, done, inputs) in [
        (&b"[{+attack"[..], true, &[b"..+attack".to_vec()][..]),
        (&long, false, &[]),
    ] {
        let mut call = FakeText::new(Some(b"x"));
        assert_eq!(replace_directive_text(source, &mut call, &t), done);
        assert_eq!(call.inputs, inputs);
    }
    let mut call = FakeText::new(Some(b"x"));
    assert!(model_string_text(b"$(open", &mut call, &t));
    assert!(call.inputs.is_empty());
    assert_eq!(call.out, b"..open");
}

#[test]
fn an_expanded_binding_that_breaks_a_button_is_neutralised() {
    let long = [&b"^B"[..], &[b'k'; 64], b"^"].concat();
    reader::assert_safe(&directive_hook(&long));
    reader::assert_safe(&directive_hook(b"^^BBUTTON_A^Bold"));
    assert_eq!(directive_hook(b"^BBUTTON_A^"), b"^BBUTTON_A^");
}

fn model_hook(source: &[u8], expanded: Option<&[u8]>) -> (bool, Vec<u8>) {
    let mut call = FakeText::new(expanded);
    let done = model_string_text(source, &mut call, &crate::protections::CountOnly);
    let drawn = if done { call.out } else { source.to_vec() };
    (done, drawn)
}

#[test]
fn an_expanded_model_value_cannot_carry_a_broken_button() {
    for value in [&b"^Bx"[..], b"^^Bx^B", b"abc\xC3"] {
        reader::assert_safe(&model_hook(b"$(name)", Some(value)).1);
    }
    let good = b"^BBUTTON_A^ ^2name";
    assert_eq!(model_hook(b"$(name)", Some(good)), (true, good.to_vec()));
}

#[test]
fn text_without_a_model_string_is_still_checked_before_it_is_drawn() {
    reader::assert_safe(&model_hook(b"^Bx", None).1);
    let long = [&[b'a'; 5000][..], b"^Bx"].concat();
    reader::assert_safe(&model_hook(&long, None).1);
    for good in [&b"^BBUTTON_A^ plain"[..], &[b'a'; 5000]] {
        assert_eq!(model_hook(good, None), (false, good.to_vec()));
    }
}

fn markup() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    let alphabet = proptest::sample::select(b"$()[{}]^Ba.\0".to_vec());
    proptest::collection::vec(alphabet, 0..600)
}

fn well_formed() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    let part = proptest::sample::select(vec![
        &b"^BBUTTON_A^"[..],
        b"^Hwh\x04icon",
        b"^Iwh\x05\xC3\xA9con",
        b"^Ax",
        b"^A\xE2\x82\xAC",
        b"^C3",
        b"^F",
        b"^L",
        b"^7",
        b"^x",
        b"\xC3\xA9",
        b"Back",
        b"Hold",
        b"Inspect",
        b"A",
    ]);
    proptest::strategy::Strategy::prop_map(proptest::collection::vec(part, 0..20), |p| p.concat())
}

fn escapes() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    let alphabet = proptest::sample::select(b"^^^BBAHICFL17.x\x02\x14\x80\xC3\xE2".to_vec());
    proptest::collection::vec(alphabet, 0..200)
}

fn wrapped(text: &[u8], class: WrappedTextClass) -> Vec<u8> {
    match clean_wrapped_text(text, class) {
        Some(mut copy) => {
            assert_eq!(copy.pop(), Some(0), "NUL-terminated");
            assert_ne!(copy, text);
            copy
        }
        None => text.to_vec(),
    }
}

#[test]
fn console_text_never_steps_back_or_past_its_end() {
    use WrappedTextClass::{Console, CountedLines};
    for bad in [
        &b"some text before ^Hwh\xF8icon"[..],
        b"some text before ^Iwh\x80icon",
        b"^Hwh\x05icon",
        b"^BX^Hold",
        b"^Bx",
        b"^^Bx^B",
        b"abc\xE2",
    ] {
        let clean = wrapped(bad, Console);
        assert_ne!(clean, bad, "{}", bad.escape_ascii());
        assert_eq!(reader::console(&clean), Ok(()));
        assert_eq!(reader::glyphs(&clean), Ok(()));
    }
    let long_name = [&b"^Hwh\x80"[..], &[b'n'; 0x80]].concat();
    assert_eq!(reader::console(&long_name), Err("steps back"));
    reader::assert_safe(&long_name);
    assert_eq!(clean_wrapped_text(&long_name, CountedLines), None);
    assert!(clean_wrapped_text(&long_name, Console).is_some());
    let good = [
        &b"^1red ^Hwh\x7F"[..],
        &[b'n'; 0x7F],
        "\u{e9}t\u{e9}\n".as_bytes(),
    ]
    .concat();
    assert_eq!(clean_wrapped_text(&good, Console), None);
    for ends in [&b"score ^"[..], b"^"] {
        assert_eq!(clean_wrapped_text(ends, Console), None, "nothing to change");
    }
}

#[test]
fn an_empty_model_name_that_closes_is_left_alone() {
    let mut input = [0u8; INPUT_CAP];
    for (text, whole) in [
        (&b"$()"[..], true),
        (b"a$()b", true),
        (b"$(", false),
        (b")$(", false),
    ] {
        let m = model_string_replacement(text, &mut input);
        let forwarded = matches!(m, ModelString::Forward { .. });
        assert_eq!(forwarded, whole, "{text:?}");
    }
}

proptest::proptest! {
    #[test]
    fn no_wrapped_text_breaks_the_games_readers(text in wrap_escapes()) {
        let console = wrapped(&text, WrappedTextClass::Console);
        proptest::prop_assert_eq!(reader::console(&console), Ok(()));
        proptest::prop_assert_eq!(reader::glyphs(&console), Ok(()));
        let counted = wrapped(&text, WrappedTextClass::CountedLines);
        proptest::prop_assert_eq!(reader::glyphs(&counted), Ok(()));
    }

    #[test]
    fn no_text_breaks_the_games_readers(text in escapes()) {
        reader::assert_safe(&fwd(&text));
        reader::assert_safe(&model_hook(&text, None).1);
        reader::assert_safe(&model_hook(b"$(name)", Some(&text)).1);
    }

    #[test]
    fn whole_escapes_are_never_changed(text in well_formed()) {
        reader::assert_safe(&text);
        proptest::prop_assert_eq!(fwd(&text), text);
    }

    #[test]
    fn brace_pass_matches_the_reference(src in markup()) {
        let n = strlen(&src);
        let (mut new, mut old) = (src[..n].to_vec(), src[..n].to_vec());
        brace_pass(&mut new);
        reference::brace_pass(&mut old);
        proptest::prop_assert_eq!(new, old);
    }

    #[test]
    fn model_string_matches_the_reference(src in markup()) {
        let mut input = [0x5Au8; INPUT_CAP];
        let r = model_string_replacement(&src, &mut input);
        let n = reference::strlen(&src).min(INPUT_CAP - 1);
        let mut old = src[..n].to_vec();
        let replaced = reference::dollar_pass(&mut old);
        let want = if replaced {
            ModelString::Replaced { len: n }
        } else {
            ModelString::Forward { len: n }
        };
        proptest::prop_assert_eq!(r, want);
        proptest::prop_assert_eq!(&input[..n], &old[..]);
        proptest::prop_assert_eq!(input[n], 0);
    }
}

fn wrap_escapes() -> impl proptest::strategy::Strategy<Value = Vec<u8>> {
    let alphabet = proptest::sample::select(b"^^^BHHIIF1.x\n\x02\x14\x7F\x80\xF8\xC3\xE2".to_vec());
    proptest::collection::vec(alphabet, 0..300)
}

#[test]
fn worst_case_inputs_match_the_reference() {
    let dollars: Vec<u8> = b"$(".iter().copied().cycle().take(4095).collect();
    let mut input = [0u8; INPUT_CAP];
    let r = model_string_replacement(&dollars, &mut input);
    let mut old = dollars.clone();
    assert!(reference::dollar_pass(&mut old));
    assert_eq!(r, ModelString::Replaced { len: 4095 });
    assert_eq!(&input[..4095], &old[..]);

    for src in [
        b"[{"
            .iter()
            .copied()
            .cycle()
            .take(4094)
            .collect::<Vec<u8>>(),
        [&b"[{".repeat(1000)[..], b"}]"].concat(),
        [&b"[{x".repeat(1000)[..], b"}]"].concat(),
    ] {
        let (mut new, mut old) = (src.clone(), src.clone());
        brace_pass(&mut new);
        reference::brace_pass(&mut old);
        assert_eq!(new, old);
    }
}

#[cfg(windows)]
unsafe extern "system" fn fake_model_string(
    _ctrl: i32,
    _elem: *mut c_char,
    source: *const c_char,
    dest: *mut c_char,
    _size: u32,
) -> u8 {
    // SAFETY: the hook passes a terminated string and the test's 8-byte buffer.
    unsafe {
        if CStr::from_ptr(source) != c"$(name)" {
            return 0;
        }
        dest.copy_from_nonoverlapping(c"^Bx".as_ptr(), 4);
    }
    1
}

#[cfg(windows)]
#[test]
fn the_model_string_hook_cleans_the_games_own_buffer() {
    let _original = DO_MODEL_STRING.stand_in(fake_model_string);
    let hook = |source: &CStr| {
        let mut dest = [0x5A as c_char; 8];
        // SAFETY: a terminated source and a writable buffer of the size given.
        let r = unsafe {
            hk_do_model_string(
                0,
                core::ptr::null_mut(),
                source.as_ptr(),
                dest.as_mut_ptr(),
                8,
            )
        };
        (r, dest.map(|c| c as u8))
    };
    let got = [c"$(name)", c"plain", c"^Bx", c"$(open"].map(hook);
    assert_eq!(got[0], (1, *b"^.x\0ZZZZ"));
    assert_eq!(got[1], (0, *b"ZZZZZZZZ"));
    assert_eq!(got[2], (1, *b"^.x\0ZZZZ"));
    assert_eq!(got[3], (1, *b"..open\0Z"));
}

#[cfg(windows)]
static WRAPPED: std::sync::Mutex<Vec<Vec<u8>>> = std::sync::Mutex::new(Vec::new());

#[cfg(windows)]
unsafe extern "system" fn fake_con_print(
    _lc: i32,
    _channel: i32,
    text: *const c_char,
    _a4: i32,
    width: i32,
    _color: c_char,
    flags: i32,
) -> c_char {
    assert_eq!((width, flags), (640, -3));
    // SAFETY: the hook passes a terminated string.
    let text = unsafe { CStr::from_ptr(text) }.to_bytes().to_vec();
    WRAPPED.lock().unwrap().push(text);
    7
}

#[cfg(windows)]
unsafe extern "system" fn fake_count_lines(
    _lc: i32,
    text: *const c_char,
    _font: *mut c_char,
    width: f32,
    scale: f32,
    a6: f32,
) -> u32 {
    assert_eq!((width, scale, a6), (1.0, 2.0, 3.0));
    // SAFETY: the hook passes a terminated string.
    let text = unsafe { CStr::from_ptr(text) }.to_bytes().to_vec();
    WRAPPED.lock().unwrap().push(text);
    4
}

#[cfg(windows)]
#[test]
fn the_wrapping_hooks_hand_the_game_cleaned_text() {
    let _originals = (
        CON_PRINT_TEXT.stand_in(fake_con_print),
        COUNT_TEXT_LINES.stand_in(fake_count_lines),
    );
    let null = core::ptr::null_mut();
    let got = [c"plain", c"text ^Hwh\xF8icon"].map(|t| {
        // SAFETY: a terminated string; the fakes use nothing else.
        unsafe { hk_con_print_text(0, 1, t.as_ptr(), 0, 640, 55, -3) }
    });
    // SAFETY: a terminated string; the fake uses nothing else.
    let lines = unsafe { hk_count_text_lines(0, c"^Bx".as_ptr(), null, 1.0, 2.0, 3.0) };
    assert_eq!((got, lines), ([7, 7], 4));
    assert_eq!(
        *WRAPPED.lock().unwrap(),
        [&b"plain"[..], b"text ^.wh\xF8icon", b"^.x"]
    );
}

#[cfg(windows)]
static FORWARDED: std::sync::Mutex<Vec<[i64; 3]>> = std::sync::Mutex::new(Vec::new());

#[cfg(windows)]
fn forwards() -> Vec<[i64; 3]> {
    std::mem::take(&mut *FORWARDED.lock().unwrap())
}

#[cfg(windows)]
unsafe extern "system" fn fake_qmemcpy(dest: *mut c_char, src: *mut c_char, size: i64) -> i64 {
    FORWARDED
        .lock()
        .unwrap()
        .push([dest as i64, src as i64, size]);
    7
}

#[cfg(windows)]
unsafe extern "system" fn fake_character_index(a1: i64, a2: i32, a3: i32) -> f32 {
    FORWARDED.lock().unwrap().push([a1, a2.into(), a3.into()]);
    7.0
}

#[cfg(windows)]
unsafe extern "system" fn fake_model_path(parent: i64, path: *const c_char) -> i32 {
    FORWARDED.lock().unwrap().push([parent, path as i64, 0]);
    7
}

#[cfg(windows)]
unsafe extern "system" fn fake_allocate_node(a: i32, path: *const c_char, p: u8) -> i32 {
    FORWARDED
        .lock()
        .unwrap()
        .push([a.into(), path as i64, p.into()]);
    7
}

#[cfg(windows)]
unsafe extern "system" fn fake_subscribe(a1: i64) -> u8 {
    FORWARDED.lock().unwrap().push([a1, 0, 0]);
    7
}

#[cfg(windows)]
#[test]
fn the_guarding_hooks_forward_only_what_they_allow() {
    use game_data::layout::character_index::SLOT_BASE;
    use std::sync::atomic::Ordering::SeqCst;
    let paths = [
        (
            &GET_MODEL_FROM_PATH_0,
            hk_get_model_from_path_0 as ModelPathFn,
        ),
        (&GET_MODEL_FROM_PATH, hk_get_model_from_path),
        (&CREATE_MODEL_FROM_PATH, hk_create_model_from_path),
    ];
    let _originals = (
        QMEMCPY.stand_in(fake_qmemcpy),
        CHARACTER_INDEX.stand_in(fake_character_index),
        ALLOCATE_NODE.stand_in(fake_allocate_node),
        SUBSCRIBE_UGC.stand_in(fake_subscribe),
        paths.map(|(hook, _)| hook.stand_in(fake_model_path)),
    );

    let (mut dest, mut src) = ([0x5A as c_char; 2], [1 as c_char; 2]);
    let (d, s) = (dest.as_mut_ptr(), src.as_mut_ptr());
    // SAFETY: a writable destination; the fake copies nothing.
    assert_eq!(unsafe { hk_qmemcpy(d, s, 2) }, 7);
    assert_eq!(forwards(), [[d as i64, s as i64, 2]]);
    // SAFETY: a writable destination; a negative length copies nothing.
    assert_eq!(unsafe { hk_qmemcpy(d, s, -1) }, 0);
    assert_eq!((forwards(), dest), (vec![], [0, 0x5A]));

    let mut table = [0u64; 16];
    table[SLOT_BASE / 8] = 1;
    let table = table.as_ptr() as i64;
    // SAFETY: the hook probes the table before it reads it.
    assert_eq!(unsafe { hk_character_index(table, 0, 3) }, 7.0);
    assert_eq!(forwards(), [[table, 0, 3]]);
    // SAFETY: the hook refuses a negative index before it reads the table.
    let refused = unsafe { hk_character_index(table, -1, 3) };
    assert_eq!((refused, forwards()), (CHARACTER_INDEX_REJECT, vec![]));

    let long = std::ffi::CString::new([b'k'; MODEL_KEY_LIMIT]).unwrap();
    for (_, hook) in paths {
        let good = c"a.b".as_ptr();
        // SAFETY: a terminated string.
        assert_eq!(unsafe { hook(5, good) }, 7);
        assert_eq!(forwards(), [[5, good as i64, 0]]);
        for bad in [long.as_ptr(), core::ptr::null()] {
            // SAFETY: a terminated string or null.
            assert_eq!(unsafe { hook(5, bad) }, 0);
            assert_eq!(forwards(), [[0i64; 3]; 0]);
        }
    }
    let good = c"a.b".as_ptr();
    // SAFETY: a terminated string or null.
    let allocate = |path, head| unsafe { sys::allocate_node(1, path, 1, || head) };
    assert_eq!(allocate(good, 1), 7);
    assert_eq!(forwards(), [[1, good as i64, 1]]);
    for (bad, head) in [(long.as_ptr(), 1), (core::ptr::null(), 1), (good, 0)] {
        assert_eq!(allocate(bad, head), 0);
        assert_eq!(forwards(), [[0i64; 3]; 0]);
    }
    for path in [good, long.as_ptr(), core::ptr::null()] {
        // SAFETY: a terminated string or null.
        assert_eq!(unsafe { hk_allocate_node(1, path, 1) }, 0, "no game");
        assert_eq!(forwards(), [[0i64; 3]; 0]);
    }

    let auto_install = &crate::state::SETTINGS.auto_install_mods;
    let before = auto_install.swap(false, SeqCst);
    // SAFETY: the hook and the fake only pass the number on.
    let refused = unsafe { hk_subscribe_ugc(9) };
    assert_eq!((refused, forwards()), (0, vec![]));
    auto_install.store(true, SeqCst);
    // SAFETY: the hook and the fake only pass the number on.
    let allowed = unsafe { hk_subscribe_ugc(9) };
    auto_install.store(before, SeqCst);
    assert_eq!((allowed, forwards()), (7, vec![[9, 0, 0]]));
}

#[cfg(windows)]
unsafe extern "system" fn fake_replace_directive(
    _lc: i32,
    input: *const c_char,
    out: *mut c_char,
) -> *const c_char {
    // SAFETY: the detour passes a terminated input, and the test an output with room for it.
    unsafe {
        let n = std::ffi::CStr::from_ptr(input).to_bytes_with_nul().len();
        core::ptr::copy_nonoverlapping(input, out, n);
        out.write(b'^' as c_char);
        out.add(1).write(b'B' as c_char);
    }
    out
}

#[cfg(windows)]
static INFO_ASKED: std::sync::Mutex<Option<(i32, i32, i32)>> = std::sync::Mutex::new(None);

#[cfg(windows)]
unsafe extern "system" fn fake_system_info(
    ctrl: i32,
    info_type: i32,
    _out: *mut c_char,
    out_len: i32,
) -> u8 {
    *INFO_ASKED.lock().unwrap() = Some((ctrl, info_type, out_len));
    7
}

#[cfg(windows)]
#[test]
fn the_text_hooks_write_only_their_own_part_of_the_buffer() {
    use game_data::live::system_info::VERSION;
    let _originals = (
        REPLACE_DIRECTIVE.stand_in(fake_replace_directive),
        SYSTEM_INFO.stand_in(fake_system_info),
    );
    let mut out = [b'^' as c_char; 16];
    // SAFETY: a terminated input and an output with room for it.
    let got = unsafe { hk_replace_directive(0, c"..text".as_ptr(), out.as_mut_ptr()) };
    assert_eq!(got, out.as_ptr());
    assert_eq!(
        out[..7],
        c"^.text"
            .to_bytes_with_nul()
            .iter()
            .map(|b| *b as c_char)
            .collect::<Vec<_>>()[..]
    );
    assert!(out[7..].iter().all(|b| *b == b'^' as c_char), "{out:?}");
    // SAFETY: a null output is never written.
    assert!(unsafe { hk_replace_directive(0, c"text".as_ptr(), core::ptr::null_mut()) }.is_null());

    let mut guarded = [0x5A as c_char; 24];
    let inner = guarded[8..16].as_mut_ptr();
    for (buf, len) in [(inner, 0), (inner, -1), (core::ptr::null_mut(), 8)] {
        // SAFETY: nothing is written to an empty or null buffer.
        assert_eq!(unsafe { hk_system_info(0, VERSION, buf, len) }, 0, "{len}");
    }
    assert_eq!(guarded, [0x5A as c_char; 24]);
    // SAFETY: eight writable bytes.
    let filled = unsafe { hk_system_info(0, VERSION, guarded[8..16].as_mut_ptr(), 8) };
    assert_eq!(filled, 1);
    assert_eq!(guarded[15], 0);
    assert!(
        guarded[8..15].iter().all(|b| *b != 0x5A && *b != 0),
        "{guarded:?}"
    );
    for outside in [&guarded[..8], &guarded[16..]] {
        assert!(outside.iter().all(|b| *b == 0x5A), "{guarded:?}");
    }
    assert_eq!(*INFO_ASKED.lock().unwrap(), None);
    // SAFETY: the fake writes nothing.
    let other = unsafe { hk_system_info(3, VERSION + 1, guarded.as_mut_ptr(), 8) };
    assert_eq!(other, 7);
    assert_eq!(*INFO_ASKED.lock().unwrap(), Some((3, VERSION + 1, 8)));
}

static LUA_FORWARDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static BROWSER_FORWARDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

unsafe extern "system" fn fake_exec_lua_cmd() {
    LUA_FORWARDS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

unsafe extern "system" fn fake_browser_open(_a1: i64) -> c_char {
    BROWSER_FORWARDS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    1
}

#[test]
fn browser_and_lua_command_neutralisers_never_reach_the_game() {
    use std::sync::atomic::Ordering::SeqCst;
    let _originals = (
        EXEC_LUA_CMD.stand_in(fake_exec_lua_cmd),
        BROWSER_OPEN.stand_in(fake_browser_open),
    );
    assert!(EXEC_LUA_CMD.original().is_some());
    assert!(BROWSER_OPEN.original().is_some());
    // SAFETY: neither touches its argument or any game state.
    let (open0, open1) = unsafe {
        hk_exec_lua_cmd();
        (hk_browser_open(0), hk_browser_open(-1))
    };
    assert_eq!((open0, open1), (0, 0));
    assert_eq!(LUA_FORWARDS.load(SeqCst), 0);
    assert_eq!(BROWSER_FORWARDS.load(SeqCst), 0);
}

#[test]
fn window_text_is_the_pinned_title() {
    assert_eq!(
        WINDOW_TEXT.to_bytes(),
        b"Call of Duty: Black Ops III (BlackOps3Patch)"
    );
}

proptest::proptest! {
    #[test]
    fn replace_directive_never_panics(
        translated in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
        out_len in 0usize..4200,
    ) {
        let mut out = vec![0u8; out_len];
        let _ = replace_directive_changed(&translated, &mut out).0;
    }

    #[test]
    fn copy_truncated_never_panics(
        cap in 0usize..64,
        src in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
    ) {
        let mut d = vec![0u8; cap];
        let n = copy_truncated(&mut d[..], &src);
        proptest::prop_assert!(n <= cap.saturating_sub(1));
    }

    #[test]
    fn model_path_allowed_never_panics(path in proptest::collection::vec(proptest::num::u8::ANY, 0..4096)) {
        let _ = model_path_allowed(&path);
    }

    #[test]
    fn allocate_node_verdict_never_panics(
        path in proptest::option::of(proptest::collection::vec(proptest::num::u8::ANY, 0..4096)),
        free: u16,
    ) {
        let _ = allocate_node_verdict(path.as_deref(), || free);
    }
}

#[test]
fn misc_hooks_reports_activity() {
    let _serial = crate::protections::recording::serial();
    use crate::protections::activity::{
        STEAM_007, STEAM_008, STEAM_009, STEAM_010, STEAM_011, STEAM_012, STEAM_013, STEAM_014,
        STEAM_015, STEAM_016,
    };
    use crate::protections::recording::{Recording, counts};
    let t = Recording::new();
    for a in [
        &STEAM_007, &STEAM_008, &STEAM_009, &STEAM_010, &STEAM_011, &STEAM_012, &STEAM_013,
        &STEAM_014, &STEAM_015, &STEAM_016,
    ] {
        let _ = a.take();
    }
    let mut out = [0u8; 64];
    for s in [&b"plain"[..], b"^Bbroken", &[b'x'; INPUT_CAP][..]] {
        let (d, changed) = replace_directive_changed(s, &mut out);
        report_directive(d, changed, &t);
    }
    let s = STEAM_007.take();
    assert_eq!((s.checked(), s.passed, s.acted), (3, 1, 2));
    assert_eq!((s.reasons[0], s.reasons[1]), (1, 1));

    let mut input = [0u8; INPUT_CAP];
    report_model_string(model_string_replacement(b"$(ok)", &mut input), false, &t);
    report_model_string(model_string_replacement(b"$(open", &mut input), true, &t);
    report_model_string(model_string_replacement(b"$(ok)", &mut input), true, &t);
    let s = STEAM_008.take();
    assert_eq!((s.checked(), s.passed, s.acted), (3, 1, 2));
    assert_eq!((s.reasons[0], s.reasons[1]), (1, 1));

    report_model_path(model_path_allowed(b"a.b"), &t);
    report_model_path(model_path_allowed(&[b'k'; MODEL_KEY_LIMIT]), &t);
    assert_eq!(counts(&STEAM_009), (2, 1, 1, 0));

    report_allocate_node(allocate_node_verdict(Some(b"a.b"), || 1), &t);
    report_allocate_node(allocate_node_verdict(Some(b"a.b"), || 0), &t);
    let s = STEAM_010.take();
    assert_eq!((s.checked(), s.passed, s.acted, s.reasons[1]), (2, 1, 1, 1));

    let mem = slot_holding(0x1000 + 56, 1);
    report_character_index(character_index(0x1000, 0, |_| false, &mem), &t);
    report_character_index(character_index(0, 0, |_| false, &mem), &t);
    assert_eq!(counts(&STEAM_011), (2, 1, 1, 0));

    report_qmemcpy(qmemcpy_rejects(4), &t);
    report_qmemcpy(qmemcpy_rejects(-1), &t);
    assert_eq!(counts(&STEAM_012), (2, 1, 1, 0));

    report_system_info(64, &t);
    report_system_info(4, &t);
    report_system_info(0, &t);
    let s = STEAM_016.take();
    assert_eq!((s.checked(), s.passed, s.acted), (3, 1, 2));
    assert!(
        t.lines().is_empty(),
        "the summary records write no per-call line"
    );

    report_subscribe_ugc(subscribe_ugc_allowed(true), &t);
    t.now.set(1_000);
    report_subscribe_ugc(subscribe_ugc_allowed(false), &t);
    assert_eq!(counts(&STEAM_013), (2, 1, 1, 0));
    report_refused(&STEAM_014, "ExecLuaCMD", &t);
    report_refused(&STEAM_015, "browser open", &t);
    assert_eq!(counts(&STEAM_014), (1, 0, 1, 0));
    assert_eq!(counts(&STEAM_015), (1, 0, 1, 0));
    assert_eq!(
        t.lines(),
        [
            "protect: STEAM-013 checked workshop subscribe: passed",
            "protect: STEAM-013 checked workshop subscribe: blocked",
            "protect: STEAM-014 checked ExecLuaCMD: blocked",
            "protect: STEAM-015 checked browser open: blocked",
        ]
    );
}

#[test]
fn user_name_len_caps_like_the_game() {
    let cap = game_data::caps::USER_NAME_CAP;
    for (size, want) in [
        (-1, -1),
        (0, 0),
        (cap - 1, cap - 1),
        (cap, cap),
        (cap + 1, cap),
        (i32::MAX, cap),
    ] {
        assert_eq!(user_name_len(size), want, "{size}");
    }
}

#[test]
fn cleaned_console_and_counted_text_is_counted_by_kind() {
    use crate::protections::activity::STEAM_041;
    use crate::protections::recording::Recording;
    let t = Recording::new();
    let _ = STEAM_041.take();
    for (class, cleaned) in [
        (WrappedTextClass::Console, false),
        (WrappedTextClass::Console, true),
        (WrappedTextClass::CountedLines, true),
        (WrappedTextClass::CountedLines, true),
    ] {
        report_wrapped_text(class, cleaned, &t);
    }
    let s = STEAM_041.take();
    assert_eq!((s.checked(), s.passed, s.acted), (4, 1, 3));
    assert_eq!((s.reasons[0], s.reasons[1]), (1, 2));
}

#[test]
fn text_the_game_expanded_into_a_broken_escape_is_counted() {
    let _serial = crate::protections::recording::serial();
    use crate::protections::activity::{STEAM_007, STEAM_008};
    use crate::protections::recording::{Recording, counts};
    let t = Recording::new();
    let _ = (STEAM_007.take(), STEAM_008.take());
    for (source, expanded) in [
        (&b"plain"[..], &b"plain"[..]),
        (b"plain", b"^Bopen"),
        (b"^Bopen", b"plain"),
    ] {
        let mut call = FakeText::new(Some(expanded));
        assert!(replace_directive_text(source, &mut call, &t));
    }
    assert_eq!(counts(&STEAM_007), (3, 1, 2, 0));
    for expanded in [&b"plain"[..], b"^Bopen", b"^Bopen"] {
        let mut call = FakeText::new(Some(expanded));
        assert!(model_string_text(b"plain", &mut call, &t));
    }
    assert_eq!(counts(&STEAM_008), (3, 1, 2, 0));
}
