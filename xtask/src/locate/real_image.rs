// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command as Process;
use std::sync::{Arc, Mutex, Once, OnceLock};

use game_data::addr::Rva;

use super::image::{Image, Site};
use super::{
    EXE_ENV, EXE_REQUIRED_ENV, MAX_INSN_LEN, OBJDUMP, image_tests_may_skip, is_start, objdump_args,
    objdump_lines, undecodable,
};

macro_rules! image_or_skip {
    ($img:ident) => {
        image_or_skip!(_loaded, $img);
    };
    ($l:ident, $img:ident) => {
        let Some(($l, $img)) = $crate::locate::real_image::supported_image() else {
            return;
        };
    };
}

macro_rules! f {
    ($name:ident) => {
        (stringify!($name), game_data::addr::$name)
    };
}

mod arxan_counts;
mod asset_stream_pins;
mod dlc_pins;
mod error_pins;
mod fastfile_chunk_pins;
mod gap_pins;
mod id_pins;
mod identities;
mod image_checks;
mod instant_message;
mod layout_pins;
mod layout_rows;
mod live_pins;
mod map_pins;
mod matcher;
mod message_layouts;
mod net_pins;
mod patch_pins;
mod redirect_rows;
mod return_checks;
mod runtime_layout;
mod shapes;
mod site_pins;
mod ui_pins;
mod wire_pins;

use matcher::{Expect, Insn, Shows, call_setup, call_target, last_writer, rip_rva, shows};

struct Loaded {
    path: PathBuf,
    bytes: Vec<u8>,
}

static LOADED: OnceLock<Option<Loaded>> = OnceLock::new();

fn loaded() -> Option<&'static Loaded> {
    LOADED
        .get_or_init(|| {
            let path = PathBuf::from(std::env::var_os(EXE_ENV).filter(|p| !p.is_empty())?);
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("{EXE_ENV}={}: {e}", path.display()));
            Some(Loaded { path, bytes })
        })
        .as_ref()
}

fn skip() {
    assert!(
        image_tests_may_skip(std::env::var_os(EXE_REQUIRED_ENV).as_deref()),
        "{EXE_REQUIRED_ENV}=1 but {EXE_ENV} is not set"
    );
    static NOTED: Once = Once::new();
    NOTED.call_once(|| {
        let _ = writeln!(
            std::io::stderr(),
            "note: real-image tests pass without checking: {EXE_ENV} is not set"
        );
    });
}

/// The image and its file. When no image is named, notes the skip and returns `None`.
fn supported_image() -> Option<(&'static Loaded, Image<'static>)> {
    let Some(l) = loaded() else {
        skip();
        return None;
    };
    let img = Image::parse(&l.bytes).expect("BO3P_EXE is not a PE image");
    assert!(
        img.require_supported().is_ok(),
        "{EXE_ENV} must be the supported game build"
    );
    Some((l, img))
}

#[test]
fn the_image_is_the_supported_build() {
    image_or_skip!(_img);
}

fn objdump(l: &Loaded, img: &Image, rva: u32, len: u32) -> String {
    let out = Process::new(OBJDUMP)
        .args(objdump_args(&l.path, img.image_base(), rva, len, false))
        .output()
        .unwrap_or_else(|e| panic!("{OBJDUMP} is needed with {EXE_ENV} set: {e}"));
    assert!(out.status.success(), "{OBJDUMP} failed at 0x{rva:X}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn disasm(l: &Loaded, img: &Image, rva: u32, len: u32) -> Vec<Insn> {
    objdump_lines(&objdump(l, img, rva, len))
        .filter_map(|(at, text)| {
            let rva = u32::try_from(at.checked_sub(img.image_base())?).ok()?;
            let text = matcher::insn_text(text);
            Some(Insn { rva, text })
        })
        .collect()
}

const FUNCTION_ALIGN: u32 = 16;

fn function_entry(img: &Image, rva: u32) -> Result<Option<pe::RuntimeFunction>, String> {
    match img.site(rva) {
        Site::Code {
            chunk,
            unwind: Ok(u),
            ..
        } if chunk.begin == rva && u.root.begin == rva => Ok(Some(chunk)),
        Site::Unverifiable { .. }
            if img.section_at(rva).is_some_and(|(_, exec)| exec)
                && rva.is_multiple_of(FUNCTION_ALIGN)
                && img.encrypted(rva).is_none() =>
        {
            Ok(None)
        }
        Site::Code {
            chunk,
            unwind: Ok(u),
            ..
        } => Err(format!(
            "inside function 0x{:X} (chunk [0x{:X}, 0x{:X})), not at an entry",
            u.root.begin, chunk.begin, chunk.end
        )),
        Site::Code {
            unwind: Err(why), ..
        } => Err(why),
        Site::Unverifiable { why, .. } => Err(why),
    }
}

fn is_boundary(l: &Loaded, img: &Image, chunk_begin: u32, rva: u32) -> bool {
    let text = objdump(l, img, chunk_begin, rva - chunk_begin + MAX_INSN_LEN);
    is_start(&text, img.image_base() + u64::from(rva))
}

const LEAF_WINDOW: u32 = 0x400;

/// The instructions at `rva`, read once per run of the tests.
fn cached(rva: u32, read: impl FnOnce() -> Vec<Insn>) -> Arc<[Insn]> {
    static LISTS: Mutex<BTreeMap<u32, Arc<[Insn]>>> = Mutex::new(BTreeMap::new());
    let known = LISTS.lock().expect("the lists").get(&rva).cloned();
    known.unwrap_or_else(|| {
        let list: Arc<[Insn]> = read().into();
        let mut lists = LISTS.lock().expect("the lists");
        Arc::clone(lists.entry(rva).or_insert(list))
    })
}

/// The ranges to disassemble for a function's sorted chunks: touching ones in one run, and the run
/// that starts at the entry first.
fn runs(root: u32, chunks: &[pe::RuntimeFunction]) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for c in chunks {
        match out.last_mut() {
            Some((_, end)) if *end == c.begin && c.begin != root => *end = c.end,
            _ => out.push((c.begin, c.end)),
        }
    }
    out.sort_by_key(|&(begin, _)| begin != root);
    out
}

fn chunks_by_root(img: &Image) -> &'static HashMap<u32, Vec<pe::RuntimeFunction>> {
    static CHUNKS: OnceLock<HashMap<u32, Vec<pe::RuntimeFunction>>> = OnceLock::new();
    CHUNKS.get_or_init(|| img.chunks_by_root())
}

/// Every instruction of the function that starts at `root`.
fn root_insns(l: &Loaded, img: &Image, root: u32) -> Arc<[Insn]> {
    cached(root, || {
        let chunks = chunks_by_root(img).get(&root);
        runs(root, chunks.expect("a root has .pdata chunks"))
            .into_iter()
            .flat_map(|(begin, end)| disasm(l, img, begin, end - begin))
            .collect()
    })
}

/// The function that starts at `rva`, or the leaf there up to its `int3` padding.
fn function_insns(l: &Loaded, img: &Image, rva: u32) -> Result<Arc<[Insn]>, String> {
    Ok(match function_entry(img, rva)? {
        Some(_) => root_insns(l, img, rva),
        None => cached(rva, || {
            disasm(l, img, rva, LEAF_WINDOW)
                .into_iter()
                .take_while(|i| i.mnemonic() != "int3")
                .collect()
        }),
    })
}

/// [`function_insns`], but `rva` may be anywhere in its function.
fn insns_around(l: &Loaded, img: &Image, rva: u32) -> Result<Arc<[Insn]>, String> {
    match img.function_of(rva) {
        Some(root) => Ok(root_insns(l, img, root)),
        None => function_insns(l, img, rva),
    }
}

/// Where code or data names `target`, apart from the direct calls at `calls`. Four bytes right after a
/// zero do not count.
fn other_routes(img: &Image, target: Rva, calls: &[u32]) -> Vec<u32> {
    let mut out = img.qword_slots_in(img.image_base() + u64::from(target.0), true);
    let named = img.disp32_sites(&HashSet::from([target.0]));
    let named = named.get(&target.0).into_iter().flatten();
    out.extend(named.filter(|&&at| {
        img.raw(at - 1, 1) != Some(&[0]) && !calls.iter().any(|call| call + 1 == at)
    }));
    out
}

/// The entry of every function that calls `target`, once for each call, and the call's index there.
/// Fails when anything else names `target`, or when a call cannot be read.
#[track_caller]
fn callers(l: &Loaded, img: &Image, target: Rva) -> Vec<(u32, usize)> {
    let (read, mut out): (Vec<u32>, Vec<(u32, usize)>) = img
        .call_sites(target.0)
        .into_iter()
        .filter_map(|at| {
            let list = insns_around(l, img, at).ok()?;
            let index = list.iter().position(|i| i.rva == at)?;
            (call_target(list.get(index)?, img.image_base()) == Some(target.0))
                .then_some((at, (list.first()?.rva, index)))
        })
        .unzip();
    let others = other_routes(img, target, &read);
    assert!(others.is_empty(), "{:#x}: {others:x?}", target.0);
    out.sort_unstable();
    out
}

fn insns(l: &Loaded, img: &Image, f: (&str, Rva)) -> Arc<[Insn]> {
    function_insns(l, img, f.1.0).unwrap_or_else(|why| panic!("{} (0x{:X}): {why}", f.0, f.1.0))
}

/// Whether `i` points at the string `key`.
fn names(img: &Image, i: &Insn, key: &[u8]) -> bool {
    let base = img.image_base();
    let mut want = key.to_vec();
    want.push(0);
    rip_rva(i, base).and_then(|r| img.raw(r, want.len())) == Some(want.as_slice())
}

/// Whether the last thing put in rdx, where a packager takes its key, is the string `key`.
fn is_handed(img: &Image, setup: &[Insn], key: &[u8]) -> bool {
    last_writer(setup, "rdx").is_some_and(|w| names(img, &setup[w], key))
}

/// The first call in `list`, from `from` on, that is handed the string `key` and whose target
/// `callee` accepts.
fn call_naming(
    img: &Image,
    list: &[Insn],
    from: usize,
    key: &[u8],
    callee: impl Fn(u32) -> bool,
) -> Option<usize> {
    (from..list.len()).find(|&i| {
        call_target(&list[i], img.image_base()).is_some_and(&callee)
            && is_handed(img, call_setup(list, i), key)
    })
}

fn check(l: &Loaded, img: &Image, rows: &[Expect]) -> Vec<String> {
    let base = img.image_base();
    let mut bad = Vec::new();
    for r in rows {
        let (name, rva) = r.func;
        let list = match function_insns(l, img, rva.0) {
            Ok(list) => list,
            Err(why) => {
                bad.push(format!("{name} (0x{:X}): {why}", rva.0));
                continue;
            }
        };
        let hit = match &r.shows {
            Shows::InCallee(inner) => list
                .iter()
                .filter_map(|i| call_target(i, base))
                .filter_map(|c| function_insns(l, img, c).ok())
                .any(|callee| callee.iter().any(|i| shows(i, inner, base))),
            s => list.iter().any(|i| shows(i, s, base)),
        };
        if !hit {
            bad.push(format!(
                "{name} (0x{:X}): no instruction shows {}",
                rva.0, r.proves
            ));
        }
    }
    bad
}

/// Fails naming every problem in `bad`; `what` says what they are problems of.
#[track_caller]
fn none_off(bad: &[String], what: &str) {
    assert!(
        bad.is_empty(),
        "{} {what} off:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

#[track_caller]
fn rows_hold(l: &Loaded, img: &Image, rows: &[Expect], what: &str) {
    let bad = check(l, img, rows);
    none_off(&bad, &format!("{what} rows"));
}

fn controls_miss(l: &Loaded, img: &Image, controls: &[Expect]) {
    for c in controls {
        let _ = insns(l, img, c.func);
        assert_eq!(
            check(l, img, core::slice::from_ref(c)).len(),
            1,
            "a control row matched {} (0x{:X}): {}",
            c.func.0,
            c.func.1.0,
            c.proves
        );
    }
}

/// The image offsets a switch's jump table holds for its `cases`.
fn jump_table(img: &Image, table: u32, cases: usize) -> Option<Vec<u32>> {
    let bytes = img.raw(table, cases.checked_mul(4)?)?;
    let entries = bytes.as_chunks::<4>().0;
    Some(entries.iter().map(|e| u32::from_le_bytes(*e)).collect())
}

fn log2(v: usize) -> u64 {
    assert!(v.is_power_of_two(), "{v:#x} is not a shift");
    u64::from(v.trailing_zeros())
}

fn as_u64(v: usize) -> u64 {
    u64::try_from(v).expect("fits")
}

#[test]
fn a_jump_and_a_stored_pointer_are_other_routes_to_a_function() {
    use pe::test_image::{RDATA_RVA, Spec, build, put_u64, rdata_file_offset};
    let mut text = vec![0xCC; 0x200];
    for (at, opcode) in [(0x10, 0xE8), (0x20, 0xE8), (0x30, 0xE9)] {
        text[at] = opcode;
        let to = u32::try_from(0x100 - (at + 5)).expect("a small offset");
        text[at + 1..at + 5].copy_from_slice(&to.to_le_bytes());
    }
    text[0xFB..0x100].fill(0);
    let spec = Spec {
        text,
        ..Spec::with_exports(&[("f", 0x1000)])
    };
    let mut bytes = build(&spec, pe::Layout::File).bytes;
    let base = Image::parse(&bytes).expect("an image").image_base();
    put_u64(&mut bytes, rdata_file_offset(RDATA_RVA), base + 0x1100);
    let img = Image::parse(&bytes).expect("an image");
    let routes = |calls: &[u32]| other_routes(&img, Rva(0x1100), calls);
    assert_eq!(img.call_sites(0x1100), [0x1010, 0x1020]);
    assert_eq!(routes(&[0x1010, 0x1020]), [RDATA_RVA, 0x1031]);
    assert_eq!(routes(&[0x1010]), [RDATA_RVA, 0x1021, 0x1031]);
}

#[test]
fn a_key_is_what_the_call_gets_last() {
    let mut text = vec![0xCC; 0x200];
    text[0x180..0x184].copy_from_slice(b"key\0");
    let spec = pe::test_image::Spec {
        text,
        ..Default::default()
    };
    let bytes = pe::test_image::build(&spec, pe::Layout::File).bytes;
    let img = Image::parse(&bytes).expect("an image");
    let lea = format!("lea rdx,[rip+0x1] # {:#x}", img.image_base() + 0x1180);
    let handed = |later: &str| {
        let list = matcher::tests::insns(&[&lea, later, "call 0x200"]);
        is_handed(&img, call_setup(&list, 2), b"key")
    };
    assert!(handed("mov r8,rdi"));
    assert!(!handed("mov rdx,rax"));
}

#[test]
fn a_functions_runs_join_touching_chunks_and_start_at_the_entry() {
    let chunk = |begin, end| pe::RuntimeFunction {
        begin,
        end,
        unwind_info: 0,
    };
    let chunks = [
        chunk(0x10, 0x20),
        chunk(0x20, 0x30),
        chunk(0x30, 0x2100),
        chunk(0x3000, 0x3010),
    ];
    assert_eq!(
        runs(0x20, &chunks),
        [(0x20, 0x2100), (0x10, 0x20), (0x3000, 0x3010)]
    );
}
