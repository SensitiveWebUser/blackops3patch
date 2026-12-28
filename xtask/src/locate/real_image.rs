// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::mem::offset_of;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command as Process;
use std::sync::{Once, OnceLock};

use game_data::addr::{self, Kind, Rva};
use game_data::anchors::{
    ACTIVE_CLIENT_LOOKUP, ACTIVE_CLIENT_XUID, AGREEMENT_RESPONSE_READER, CHARACTER_INDEX_SIBLING,
    CONTENT_RELAY_READER, DEMO_XANIM_FIND, DEMO_XANIM_LIST_END, DW_INSTANT_HANDLE_LOBBY_MESSAGE,
    FRIEND_NAME_GETTER, GSC_EXPORT_LOOKUP, HOST_HEARTBEAT_READER, INFO_RESPONSE_LOBBY_READER,
    INFO_RESPONSE_READER, JOIN_PARTY_READER, LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
    LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX, LOBBY_STATE_GAME_READER, LOBBY_STATE_READER,
    LUI_NOTIFY_SENDER, MEMBER_BY_XUID, MEMBER_VIEW, P2P_SESSION_REQUEST, PLAYER_DATA_BYTE_GETTER,
    PLAYER_SLOT_OF_XUID, RELIABLE_DATA_READER, SESSION_HOST_ADR, TEXT_GLYPH_PARSER,
    TEXT_WRAP_PARSER, TICKET_REQUEST_SENDER, TICKET_SENDER, TLS_ARGS_READER, UI_MODEL_POOL_INIT,
    USER_DATA_INIT,
};
use game_data::layout::{self, Field, FieldKind, LobbyMsg, MsgT};
use game_data::patches::MEMORY_PATCHES;

use super::image::{Image, Site};
use super::{
    EXE_ENV, EXE_REQUIRED_ENV, MAX_INSN_LEN, OBJDUMP, image_tests_may_skip, objdump_args,
    undecodable,
};

mod matcher;

use matcher::{
    Expect, Insn, Shows, call_setup, call_target, callee, jmp_target, leaves_the_run, load_width,
    negative_imm, operands, rip_target, sets, shows, store_width, traced_from, traced_furthest,
};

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

macro_rules! image_or_skip {
    ($img:ident) => {
        image_or_skip!(_loaded, $img);
    };
    ($l:ident, $img:ident) => {
        let Some($l) = loaded() else {
            skip();
            return;
        };
        let $img = Image::parse(&$l.bytes).expect("BO3P_EXE is not a PE image");
    };
}

fn disasm(l: &Loaded, img: &Image, rva: u32, len: u32) -> Vec<Insn> {
    let base = img.image_base();
    let out = Process::new(OBJDUMP)
        .args(objdump_args(&l.path, base, rva, len, false))
        .output()
        .unwrap_or_else(|e| panic!("{OBJDUMP} is needed with {EXE_ENV} set: {e}"));
    assert!(out.status.success(), "{OBJDUMP} failed at 0x{rva:X}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let (a, rest) = line.trim_start().split_once(":\t")?;
            let a = u64::from_str_radix(a, 16).ok()?;
            let rva = u32::try_from(a.checked_sub(base)?).ok()?;
            Some(Insn {
                rva,
                text: matcher::insn_text(rest),
            })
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

#[test]
fn the_image_is_the_supported_build() {
    image_or_skip!(img);
    assert!(
        img.require_supported().is_ok(),
        "{EXE_ENV} must be the supported game build"
    );
}

fn insn_end(list: &[Insn], i: usize) -> Option<u32> {
    list.get(i.checked_add(1)?).map(|n| n.rva)
}

fn is_boundary(l: &Loaded, img: &Image, chunk_begin: u32, rva: u32) -> bool {
    let list = disasm(l, img, chunk_begin, rva - chunk_begin + MAX_INSN_LEN);
    let mut upto = list.iter().take_while(|i| i.rva <= rva);
    upto.clone().any(|i| i.rva == rva) && !upto.any(|i| undecodable(&i.text))
}

fn mid_instruction_patch(rva: Rva) -> bool {
    MEMORY_PATCHES
        .iter()
        .any(|p| p.write_at == rva && p.write_at != p.protect_at)
        || [
            addr::PROCESS_PRIORITY_PATCH_1,
            addr::PROCESS_PRIORITY_PATCH_2,
            addr::MOVZX_PATCH_1,
            addr::MOVZX_PATCH_2,
            addr::CMD_TOKENIZE_STRING_INTERNAL_PATCH,
        ]
        .contains(&rva)
}

#[test]
fn every_address_entry_lands_on_its_kind() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let mut bad = Vec::new();
    for e in addr::ALL {
        let rva = e.rva.0;
        let Some((section, exec)) = img.section_at(rva) else {
            bad.push(format!("{}: 0x{rva:X} is in no section", e.name));
            continue;
        };
        let why = match e.kind {
            Kind::Hook | Kind::Function if !exec => Some(String::from("not in executable code")),
            Kind::Hook | Kind::Function => function_entry(&img, rva).err(),
            Kind::Data | Kind::SteamInterface if exec => {
                Some(format!("in executable section {:?}", section.name))
            }
            Kind::SteamInterface if !rva.is_multiple_of(8) => {
                Some(String::from("not pointer-aligned"))
            }
            Kind::Data | Kind::SteamInterface => None,
            Kind::CodeSite if !exec => Some(String::from("not in executable code")),
            Kind::CodeSite if mid_instruction_patch(e.rva) => None,
            Kind::CodeSite => match img.site(rva) {
                Site::Code { chunk, .. } if img.encrypted(rva).is_none() => {
                    (!is_boundary(l, &img, chunk.begin, rva))
                        .then(|| String::from("not an instruction start"))
                }
                _ => None,
            },
        };
        if let Some(why) = why {
            bad.push(format!("{} ({:?}) at 0x{rva:X}: {why}", e.name, e.kind));
        }
    }
    assert!(
        bad.is_empty(),
        "{} entries off:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

const RETURN_CHECK_LEAF_WINDOW: u32 = 0x400;
const MAX_THUNK_HOPS: usize = 4;

const UNFOLLOWED_THUNKS: &[&str] = &["CBUF_ADD_TEXT"];

enum Scan {
    Checked(bool),
    Unfollowed,
}

fn unwound_sections(img: &Image, chunks: &HashMap<u32, Vec<pe::RuntimeFunction>>) -> Vec<u32> {
    let mut out: Vec<u32> = chunks
        .keys()
        .filter_map(|&root| img.section_at(root).map(|(s, _)| s.virtual_address))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A `lea` of base + `addr::RETURN_CHECK_BOUND` anywhere in the code at `rva`: every `.pdata`
/// chunk of its function, or a leaf up to its `int3` padding; in-image `jmp` thunks are followed.
fn checks_its_return_address(
    l: &Loaded,
    img: &Image,
    chunks: &HashMap<u32, Vec<pe::RuntimeFunction>>,
    unwound: &[u32],
    rva: u32,
) -> Scan {
    let base = img.image_base();
    let tail = format!("# {:#x}", base + u64::from(addr::RETURN_CHECK_BOUND));
    let end = img.image_end();
    let mut at = rva;
    let mut found = false;
    for _ in 0..MAX_THUNK_HOPS {
        if !img
            .section_at(at)
            .is_some_and(|(s, _)| unwound.contains(&s.virtual_address))
        {
            return Scan::Unfollowed;
        }
        let mut insns: Vec<Insn> = match (img.function_of(at), function_entry(img, at)) {
            (Some(root), _) => chunks
                .get(&root)
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .flat_map(|c| disasm(l, img, c.begin, c.end - c.begin))
                .collect(),
            (None, Ok(None)) => disasm(l, img, at, RETURN_CHECK_LEAF_WINDOW)
                .into_iter()
                .take_while(|i| i.mnemonic() != "int3")
                .collect(),
            _ => return Scan::Unfollowed,
        };
        found |= insns
            .iter()
            .any(|i| i.mnemonic() == "lea" && i.text.ends_with(&tail));
        insns.retain(|i| i.rva == at);
        match insns.first().and_then(|i| jmp_target(i, base)) {
            Some(t) if t < end && t != at => at = t,
            _ => return Scan::Checked(found),
        }
    }
    Scan::Unfollowed
}

struct PatchSources {
    files: Vec<(PathBuf, String)>,
    slots: Vec<(String, String)>,
}

const IDENT: fn(char) -> bool = |c| c.is_ascii_alphanumeric() || c == '_';

impl PatchSources {
    fn load() -> Self {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask sits in the workspace")
            .join("crates/blackops3patch/src");
        let mut files = Vec::new();
        let mut dirs = vec![root];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("patch sources") {
                let path = entry.expect("patch sources").path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && path.file_name().is_some_and(|n| n != "tests.rs")
                {
                    let mut text = std::fs::read_to_string(&path).expect("patch source");
                    if let Some(at) = text.find("#[cfg(test)]\nmod tests") {
                        text.truncate(at);
                    }
                    files.push((path, text));
                }
            }
        }
        let slots = files
            .iter()
            .flat_map(|(_, text)| Self::slots_in(text))
            .collect();
        Self { files, slots }
    }

    fn slots_in(text: &str) -> Vec<(String, String)> {
        text.split("static ")
            .skip(1)
            .filter_map(|rest| {
                let name: String = rest.chars().take_while(|&c| IDENT(c)).collect();
                let decl = rest[name.len()..].split(';').next()?;
                if !decl.starts_with(": Hook<") {
                    return None;
                }
                let target = decl.split("addr::").nth(1)?;
                Some((name, target.chars().take_while(|&c| IDENT(c)).collect()))
            })
            .collect()
    }

    fn slots_for<'a>(&'a self, target: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.slots
            .iter()
            .filter(move |(_, t)| t == target)
            .map(|(s, _)| s.as_str())
    }

    fn files_with<'a>(&'a self, needle: &'a str) -> impl Iterator<Item = &'a (PathBuf, String)> {
        self.files.iter().filter(move |(_, t)| t.contains(needle))
    }

    fn tail_jumped(&self, target: &str) -> bool {
        self.slots_for(target).any(|slot| {
            self.files_with("tail_jump_detour! {")
                .any(|(_, t)| t.contains(&format!("static {slot}: Hook<")))
        })
    }

    fn word_hits<'t>(text: &'t str, word: &'t str) -> impl Iterator<Item = usize> + 't {
        text.match_indices(word)
            .map(|(at, _)| at)
            .filter(move |&at| {
                !text[..at].ends_with(IDENT) && !text[at + word.len()..].starts_with(IDENT)
            })
    }

    fn in_slot_decl(text: &str, at: usize) -> bool {
        let before = &text[..at];
        before.rfind("static ").is_some_and(|s| {
            let decl = &before[s + "static ".len()..];
            let name_len = decl.chars().take_while(|&c| IDENT(c)).count();
            decl[name_len..].starts_with(": Hook<") && !decl.contains(';')
        })
    }

    fn slot_shadows(&self, target: &str) -> bool {
        self.slots_for(target).any(|slot| slot == target)
    }

    fn raw_called(&self, target: &str) -> bool {
        self.files
            .iter()
            .any(|(_, text)| Self::word_hits(text, target).any(|at| !Self::in_slot_decl(text, at)))
    }

    fn replaced_slot_escapes(&self, target: &str) -> Vec<String> {
        let mut out = Vec::new();
        for (path, text) in &self.files {
            let table = path.ends_with("hooks/table.rs");
            for at in Self::word_hits(text, target) {
                if !Self::in_slot_decl(text, at) {
                    out.push(format!("{target} named in {}", path.display()));
                }
            }
            for slot in self.slots_for(target) {
                for at in Self::word_hits(text, slot) {
                    let declared = text[..at].ends_with("static ")
                        && text[at + slot.len()..].starts_with(": Hook<");
                    let row = table
                        && text[..at].rfind("row!(").is_some_and(|r| {
                            !text[r + "row!(".len()..at].contains(['(', ')', ';'])
                        });
                    if !declared && !row {
                        out.push(format!("slot {slot} used in {}", path.display()));
                    }
                }
            }
        }
        out
    }
}

fn names(list: &[Rva]) -> Vec<&'static str> {
    list.iter()
        .map(|r| {
            addr::ALL
                .iter()
                .find(|e| e.rva == *r && e.kind == Kind::Hook)
                .map_or("<not a hook entry>", |e| e.name)
        })
        .collect()
}

#[test]
fn replaced_return_checked_hooks_never_reach_their_original() {
    let src = PatchSources::load();
    let mut bad = Vec::new();
    for name in names(addr::REPLACED_RETURN_CHECKED) {
        if src.slots_for(name).next().is_none() {
            bad.push(format!("{name}: no hook slot declares it"));
        }
        if src.slot_shadows(name) {
            bad.push(format!(
                "{name}: rename its slot so its uses differ from the address"
            ));
        }
        bad.extend(src.replaced_slot_escapes(name));
    }
    assert!(src.raw_called("LOBBY_MSG_RW_PACKAGE_INT"));
    assert!(!src.replaced_slot_escapes("CG_PARSE_LUI_NOTIFY").is_empty());
    assert!(
        bad.is_empty(),
        "replaced hooks reaching the original:\n{}",
        bad.join("\n")
    );
}

#[test]
fn replaced_slot_escapes_catch_aliases_and_shared_helpers() {
    let decl = "pub static MENU: Hook<F> = Hook::new(\"hk\", game_data::addr::MENU_F);\n\
                pub static MENU_CACHED: Hook<F> = Hook::new(\"hk2\", addr::MENU_F_CACHED);\n\
                fn hk() { MENU_CACHED.original(); }\n";
    let with = |extra: &str| {
        let files = vec![
            (PathBuf::from("net/menu.rs"), format!("{decl}{extra}")),
            (
                PathBuf::from("hooks/table.rs"),
                String::from("row!(\n    crate::net::menu,\n    MENU,\n    hk\n),"),
            ),
        ];
        let slots = files
            .iter()
            .flat_map(|(_, t)| PatchSources::slots_in(t))
            .collect();
        PatchSources { files, slots }.replaced_slot_escapes("MENU_F")
    };
    assert_eq!(with(""), Vec::<String>::new());
    assert_eq!(with("fn f() { forward(&MENU); }").len(), 1);
    assert_eq!(
        with("use game_data::addr as a; fn f() { call(a::MENU_F); }").len(),
        1
    );
    assert_eq!(with("use game_data::addr::{X, MENU_F};").len(), 1);
}

#[test]
fn return_checked_lists_name_distinct_hooks() {
    let (kept, replaced) = (
        names(addr::RETURN_CHECKED),
        names(addr::REPLACED_RETURN_CHECKED),
    );
    assert!(!kept.iter().chain(&replaced).any(|n| n.starts_with('<')));
    assert!(!kept.iter().any(|n| replaced.contains(n)), "listed twice");
}

// Calling such a function from the DLL hangs the game (a detour's call to its original counts):
// hooked ones must tail-jump or replace the original, and nothing reached raw may carry the check.
#[test]
fn return_checked_functions_are_exactly_the_tail_jump_detours() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let chunks = img.chunks_by_root();
    let unwound = unwound_sections(&img, &chunks);
    assert!(!unwound.is_empty(), "no .pdata functions");
    let src = PatchSources::load();
    let kept = names(addr::RETURN_CHECKED);
    let replaced = names(addr::REPLACED_RETURN_CHECKED);
    let mut bad = Vec::new();
    let mut unfollowed = Vec::new();
    for e in addr::ALL.iter() {
        let checked = match e.kind {
            Kind::Hook | Kind::Function => {
                match checks_its_return_address(l, &img, &chunks, &unwound, e.rva.0) {
                    Scan::Checked(c) => c,
                    Scan::Unfollowed => {
                        unfollowed.push(e.name);
                        continue;
                    }
                }
            }
            _ => continue,
        };
        let tail_jumps = kept.contains(&e.name) && src.tail_jumped(e.name);
        let allowed = e.kind == Kind::Hook && (tail_jumps || replaced.contains(&e.name));
        if checked != allowed {
            bad.push(format!(
                "{} ({:?}): return-checked {checked}, but listed and detoured for {allowed}",
                e.name, e.kind
            ));
        }
        if checked && e.kind == Kind::Hook && src.slot_shadows(e.name) {
            bad.push(format!(
                "{}: return-checked; rename its slot apart from it",
                e.name
            ));
        } else if checked && e.kind == Kind::Hook && src.raw_called(e.name) {
            bad.push(format!("{}: return-checked but called raw", e.name));
        }
    }
    assert!(bad.is_empty(), "{} off:\n{}", bad.len(), bad.join("\n"));
    unfollowed.sort_unstable();
    let mut want = UNFOLLOWED_THUNKS.to_vec();
    want.sort_unstable();
    assert_eq!(unfollowed, want, "entries the scan cannot follow");
}

#[test]
fn every_hook_target_is_a_hookable_function_entry() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let mut bad = Vec::new();
    for e in addr::ALL.iter().filter(|e| e.kind == Kind::Hook) {
        let rva = e.rva.0;
        let chunk = match function_entry(&img, rva) {
            Ok(c) => c,
            Err(why) => {
                bad.push(format!("{}: {why}", e.name));
                continue;
            }
        };
        if chunk.is_some_and(|c| c.end - c.begin < 5) {
            bad.push(format!("{}: function shorter than a 5-byte jump", e.name));
            continue;
        }
        let list = disasm(l, &img, rva, 16);
        if list.is_empty() {
            bad.push(format!("{}: nothing decodes", e.name));
            continue;
        }
        for (i, insn) in list.iter().enumerate() {
            if insn.rva >= rva + 5 {
                break;
            }
            if undecodable(&insn.text) || leaves_the_run(insn.mnemonic()) {
                bad.push(format!(
                    "{}: `{}` within the first 5 bytes",
                    e.name,
                    insn.mnemonic()
                ));
                break;
            }
            if let (Some(c), Some(n)) = (chunk, insn_end(&list, i))
                && n > c.end
            {
                bad.push(format!("{}: prologue runs past the function", e.name));
            }
        }
        if let Site::Code { chunk: next, .. } = img.site(rva + 4)
            && next.begin != rva
        {
            bad.push(format!(
                "{}: another function starts inside the patch",
                e.name
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "{} hook targets off:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

const DG_WIRE_OVERHEAD: usize = 3;

macro_rules! f {
    ($name:ident) => {
        (stringify!($name), addr::$name)
    };
}

const FUNCTION_WINDOW: u32 = 0x2000;
const LEAF_WINDOW: u32 = 0x400;

fn function_insns(l: &Loaded, img: &Image, rva: u32) -> Result<Vec<Insn>, String> {
    Ok(match function_entry(img, rva)? {
        Some(_) => disasm(l, img, rva, FUNCTION_WINDOW)
            .into_iter()
            .filter(|i| img.function_of(i.rva) == Some(rva))
            .collect(),
        None => disasm(l, img, rva, LEAF_WINDOW)
            .into_iter()
            .take_while(|i| i.mnemonic() != "int3")
            .collect(),
    })
}

fn insns(l: &Loaded, img: &Image, f: (&str, Rva)) -> Vec<Insn> {
    function_insns(l, img, f.1.0).unwrap_or_else(|why| panic!("{}: {why}", f.0))
}

fn check(l: &Loaded, img: &Image, rows: &[Expect]) -> Vec<String> {
    let base = img.image_base();
    let mut bad = Vec::new();
    for r in rows {
        let (name, rva) = r.func;
        let list = match function_insns(l, img, rva.0) {
            Ok(list) => list,
            Err(why) => {
                bad.push(format!("{name}: {why}"));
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
            bad.push(format!("{name}: no instruction shows {}", r.proves));
        }
    }
    bad
}

#[test]
fn layout_offsets_agree_with_the_instructions_that_use_them() {
    use Shows::{Access, Lea3, Rip, Via};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let stride = layout::lobby_session::MEMBER_STRIDE;
    assert!(stride.is_multiple_of(3) && (stride / 3).is_power_of_two());
    let stride_shift = u64::from((stride / 3).trailing_zeros());
    let view_0 = layout::lobby_session::member_view(0).expect("lobby type 0 has a view");
    let view_1 = layout::lobby_session::member_view(1).expect("lobby type 1 has a view");
    let view_step = view_1 - view_0;
    assert!(view_step.is_power_of_two() && view_0.is_multiple_of(view_step));
    assert!(layout::lobby_session::member_view(2).is_none());
    let (view_first, view_shift) = (view_0 / view_step, u64::from(view_step.trailing_zeros()));
    use layout::lobby_session as lobby;
    use layout::player_data as player;
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let via = |op, base, disp| Via { op, base, disp };
    let imm = |mnemonic, imm| Shows::Imm { mnemonic, imm };
    let d = |width, disp| Access {
        width,
        disp,
        imm: None,
    };
    let rows = [
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: d("DWORD", offset_of!(MsgT, cursize)),
            proves: "msg_t.cursize",
        },
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: d("DWORD", offset_of!(MsgT, split_size)),
            proves: "msg_t.splitSize",
        },
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: d("DWORD", offset_of!(MsgT, readcount)),
            proves: "msg_t.readcount",
        },
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: d("QWORD", offset_of!(MsgT, data)),
            proves: "msg_t.data",
        },
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: d("QWORD", offset_of!(MsgT, split_data)),
            proves: "msg_t.splitData",
        },
        Expect {
            func: f!(MSG_READ_BYTE),
            shows: Access {
                width: "DWORD",
                disp: offset_of!(MsgT, overflowed),
                imm: Some(1),
            },
            proves: "a 32-bit msg_t.overflowed set to 1",
        },
        Expect {
            func: f!(MSG_INIT_READ_ONLY),
            shows: Access {
                width: "DWORD",
                disp: offset_of!(MsgT, read_only),
                imm: Some(1),
            },
            proves: "a 32-bit msg_t.readOnly set to 1",
        },
        Expect {
            func: f!(MSG_INIT_READ_ONLY),
            shows: d("DWORD", offset_of!(MsgT, maxsize)),
            proves: "msg_t.maxsize",
        },
        Expect {
            func: f!(LOBBY_MSG_RW_PREP_READ_MSG),
            shows: Access {
                width: "DWORD",
                disp: offset_of!(LobbyMsg, package_type),
                imm: Some(layout::PACKAGE_TYPE_READ as u64),
            },
            proves: "LobbyMsg.packageType = read",
        },
        Expect {
            func: f!(LOBBY_MSG_RW_PREP_READ_MSG),
            shows: d("BYTE", offset_of!(LobbyMsg, encode_flags)),
            proves: "LobbyMsg.encodeFlags",
        },
        Expect {
            func: f!(LOBBY_MSG_RW_PREP_WRITE_MSG),
            shows: Access {
                width: "DWORD",
                disp: offset_of!(LobbyMsg, package_type),
                imm: Some(layout::PACKAGE_TYPE_WRITE as u64),
            },
            proves: "LobbyMsg.packageType = write",
        },
        Expect {
            func: f!(LOBBY_MSG_RW_PACKAGE_ELEMENT),
            shows: d("DWORD", offset_of!(LobbyMsg, package_type)),
            proves: "the element reader switching on LobbyMsg.packageType",
        },
        Expect {
            func: f!(LOBBY_MSG_RW_PACKAGE_ELEMENT),
            shows: d("DWORD", offset_of!(MsgT, overflowed)),
            proves: "the element reader testing the 32-bit overflowed field",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: d("DWORD", layout::netadr::TYPE),
            proves: "netadr.type",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Shows::Imm {
                mnemonic: "cmp",
                imm: u64::from(layout::netadr::TYPE_DEMONWARE),
            },
            proves: "the Demonware netadr type",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Shows::Imm {
                mnemonic: "cmp",
                imm: u64::from(layout::netadr::TYPE_IP),
            },
            proves: "the IP netadr type",
        },
        Expect {
            func: f!(LOBBY_HOST_DISCONNECT_HANDLER),
            shows: d("QWORD", layout::LOBBY_SESSION_HOST_XUID),
            proves: "LobbySession.host xuid",
        },
        Expect {
            func: f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            shows: d("QWORD", layout::LOBBY_SESSION_0D_LEADER_XUID),
            proves: "LobbySession.leader xuid",
        },
        Expect {
            func: f!(SV_EXECUTE_CLIENT_MESSAGE),
            shows: callee(Shows::Access {
                width: "DWORD",
                disp: layout::CLIENT_RELIABLE_SEQUENCE,
                imm: None,
            }),
            proves: "client_t.reliableSequence",
        },
        Expect {
            func: f!(SV_EXECUTE_CLIENT_MESSAGE),
            shows: callee(Shows::Access {
                width: "DWORD",
                disp: layout::CLIENT_RELIABLE_ACKNOWLEDGE,
                imm: None,
            }),
            proves: "client_t.reliableAcknowledge",
        },
        Expect {
            func: f!(LIVE_PRESENCE_SERIALIZE),
            shows: d("QWORD", layout::presence::COUNT_PTR),
            proves: "the presence count pointer",
        },
        Expect {
            func: f!(DEMO_ADD_XANIM),
            shows: Rip {
                target: addr::DEMO_XANIM_COUNT,
                plus: 0,
            },
            proves: "the XAnim count",
        },
        Expect {
            func: f!(DEMO_ADD_XANIM),
            shows: Rip {
                target: addr::DEMO_XANIM_COUNT,
                plus: 4,
            },
            proves: "the XAnim records right after the count",
        },
        Expect {
            func: f!(DEMO_ADD_XANIM),
            shows: Shows::Imm {
                mnemonic: "add",
                imm: 12,
            },
            proves: "12-byte XAnim records",
        },
        row(
            MEMBER_BY_XUID,
            via("lea", "rcx", lobby::MEMBERS),
            "the member array offset",
        ),
        row(
            MEMBER_BY_XUID,
            via("QWORD", "rcx", 0),
            "a member slot's XUID in its first word",
        ),
        row(
            MEMBER_BY_XUID,
            imm("cmp", lobby::MEMBER_SLOTS as u64),
            "the member slot count",
        ),
        row(
            MEMBER_BY_XUID,
            imm("shl", stride_shift),
            "the member slot stride (shift)",
        ),
        row(MEMBER_BY_XUID, Lea3, "the member slot stride (scale)"),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            via("lea", "r8", lobby::MEMBERS),
            "the member array offset in the slot accessor",
        ),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            imm("shl", stride_shift),
            "the member slot stride (shift) in the slot accessor",
        ),
        row(
            f!(LOBBY_SESSION_GET_CLIENT_BY_CLIENT_NUM),
            Lea3,
            "the member slot stride (scale) in the slot accessor",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "QWORD",
                base: "rdi",
                disp: lobby::MEMBER_PTR,
            }),
            "the member record pointer in a slot",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "DWORD",
                base: "rsi",
                disp: lobby::LOBBY_TYPE,
            }),
            "the session's lobby type selecting the view",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "BYTE",
                base: "rax",
                disp: 0,
            }),
            "the view's in-lobby byte",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "DWORD",
                base: "rax",
                disp: lobby::VIEW_NETADR,
            }),
            "the view's netadr start",
        ),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "DWORD",
                base: "rax",
                disp: lobby::VIEW_NETADR + layout::netadr::SIZE - 4,
            }),
            "the view's netadr end",
        ),
        row(
            MEMBER_VIEW,
            via("lea", "rdi", view_first),
            "the view of lobby type 0",
        ),
        row(MEMBER_VIEW, imm("shl", view_shift), "the view stride"),
        row(
            MEMBER_VIEW,
            imm("cmp", 1),
            "the highest lobby type that has a view",
        ),
        row(
            SESSION_HOST_ADR,
            via("XMMWORD", "rbx", lobby::HOST_ADR),
            "a netadr-sized read at the session's host address",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            Rip {
                target: addr::ACTIVE_CLIENT_POOL,
                plus: 0,
            },
            "the member record pool",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            Rip {
                target: addr::ACTIVE_CLIENT_POOL,
                plus: layout::active_client::XUID as u32,
            },
            "the XUID of the pool's first record",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("add", layout::active_client::STRIDE as u64),
            "the member record size (walk)",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("imul", layout::active_client::STRIDE as u64),
            "the member record size (index)",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("cmp", layout::active_client::PER_CONTROLLER as u64),
            "the records per controller",
        ),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm(
                "imul",
                (layout::active_client::STRIDE * layout::active_client::PER_CONTROLLER) as u64,
            ),
            "the controller block size",
        ),
        row(
            ACTIVE_CLIENT_XUID,
            via("QWORD", "rdi", layout::active_client::XUID),
            "the member record's XUID",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            Rip {
                target: addr::S_PLAYER_DATA_PTR,
                plus: 0,
            },
            "the player data table",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            Rip {
                target: addr::S_PLAYER_DATA_PTR,
                plus: (player::CONTROLLERS * player::SLOT_STRIDE) as u32,
            },
            "the end of the player data table (controller count)",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            imm("add", player::SLOT_STRIDE as u64),
            "the player data slot stride",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            via("QWORD", "rdx", player::XUID),
            "the XUID in a player data slot",
        ),
        Expect {
            func: f!(CMD_MENU_RESPONSE_CACHED_F),
            shows: Rip {
                target: addr::SV_SERVER_ID,
                plus: 0,
            },
            proves: "the server id global",
        },
    ];
    let bad = check(l, &img, &rows);
    assert!(
        bad.is_empty(),
        "{} layout rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    let off_by_one = Expect {
        func: f!(MSG_READ_BYTE),
        shows: d("DWORD", offset_of!(MsgT, cursize) + 1),
        proves: "a field that is not there",
    };
    assert_eq!(check(l, &img, &[off_by_one]).len(), 1);
    let controls = [
        row(
            MEMBER_BY_XUID,
            via("lea", "rcx", lobby::MEMBERS + 1),
            "off by one",
        ),
        row(
            MEMBER_BY_XUID,
            imm("cmp", lobby::MEMBER_SLOTS as u64 + 1),
            "off by one",
        ),
        row(MEMBER_BY_XUID, imm("shl", stride_shift + 1), "off by one"),
        row(
            LOBBY_SESSION_GET_CLIENT_NET_ADR_BY_INDEX,
            callee(Via {
                op: "DWORD",
                base: "rax",
                disp: lobby::VIEW_NETADR + 1,
            }),
            "off by one",
        ),
        row(MEMBER_VIEW, via("lea", "rdi", view_first + 1), "off by one"),
        row(
            ACTIVE_CLIENT_LOOKUP,
            imm("imul", layout::active_client::STRIDE as u64 + 1),
            "off by one",
        ),
        row(
            ACTIVE_CLIENT_XUID,
            via("QWORD", "rdi", layout::active_client::XUID + 1),
            "off by one",
        ),
        row(
            PLAYER_SLOT_OF_XUID,
            imm("add", player::SLOT_STRIDE as u64 + 1),
            "off by one",
        ),
    ];
    assert_eq!(
        check(l, &img, &controls).len(),
        controls.len(),
        "a control row matched the image"
    );
}

fn log2(v: usize) -> u64 {
    assert!(v.is_power_of_two(), "{v:#x} is not a shift");
    u64::from(v.trailing_zeros())
}

#[test]
fn lobby_message_layouts_agree_with_their_readers() {
    use Shows::{Access, Imm, LeaScaled, LeaTimes, VCall, Via};
    use layout::{host_heartbeat as hb, join_party as jp, lobby_state as ls};
    use layout::{info_response as resp, lobby_msg_fields as frames, p2p_ticket as ticket};
    const TICKET_AT: usize = 0x30;
    image_or_skip!(l, img);
    assert_eq!(resp::LOBBY_STRIDE, 5 << 5);
    img.require_supported().expect("not the supported build");
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let lea = |base, disp| Via {
        op: "lea",
        base,
        disp,
    };
    let imm = |mnemonic, imm: usize| Imm {
        mnemonic,
        imm: imm as u64,
    };
    let d = |width, disp| Access {
        width,
        disp,
        imm: None,
    };
    let slots = layout::LOBBY_CLIENT_SLOTS;
    assert_eq!(ls::CLIENT18_STRIDE, 9 * 4);
    let rows = [
        row(
            LOBBY_STATE_READER,
            d("DWORD", ls::CLIENT_COUNT),
            "the client count",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::CLIENTS),
            "the client list",
        ),
        row(
            LOBBY_STATE_READER,
            imm("imul", ls::CLIENT_STRIDE),
            "the client record size",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::MIGRATE_BITS),
            "the field after the 18 clients",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::NOMINEES),
            "the nominee list",
        ),
        row(
            LOBBY_STATE_READER,
            imm("cmp", ls::MAX_NOMINEES),
            "the nominee slots",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            d("DWORD", ls::MAIN_MODE),
            "the main mode read back",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            d("DWORD", ls::LOBBY_MODE),
            "the lobby mode read back",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::VOTE_COUNT),
            "the vote count",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::VOTES),
            "the vote list",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("shl", log2(ls::VOTE_STRIDE) as usize),
            "the vote size",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::PLIST_ID),
            "the field after the 216 votes",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rsi", ls::CLIENTS18),
            "the 18-entry list",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            LeaTimes(9),
            "the 18-entry list's stride (times 9)",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            LeaScaled(4),
            "the 18-entry list's stride (times 4)",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("cmp", slots),
            "the 18-entry list's length",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::SETTINGS_SIZE),
            "the settings size",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::SETTINGS),
            "the settings blob",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            imm("mov", ls::SETTINGS_MAX as usize),
            "the settings blob's buffer size",
        ),
        row(
            HOST_HEARTBEAT_READER,
            lea("r15", hb::NOMINEES),
            "the heartbeat nominee list",
        ),
        row(
            HOST_HEARTBEAT_READER,
            imm("cmp", hb::MAX_NOMINEES),
            "the heartbeat nominee slots",
        ),
        row(
            HOST_HEARTBEAT_READER,
            imm("add", hb::NOMINEE_STRIDE),
            "the nominee size",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rdi", jp::MEMBER_COUNT),
            "the member count",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rsi", jp::MEMBERS),
            "the member list",
        ),
        row(
            JOIN_PARTY_READER,
            imm("shl", log2(jp::MEMBER_STRIDE) as usize),
            "the member size",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rdi", jp::SPLITSCREEN),
            "the field after the 18 members",
        ),
        row(
            TLS_ARGS_READER,
            Via {
                op: "QWORD",
                base: "rax",
                disp: layout::cmd_args::TLS_ARGS,
            },
            "the argument state in the TLS block",
        ),
        row(
            TLS_ARGS_READER,
            d("DWORD", layout::cmd_args::ARGC),
            "argc per nesting level",
        ),
        row(
            TLS_ARGS_READER,
            d("QWORD", layout::cmd_args::ARGV),
            "argv per nesting level",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall(game_data::steam::NETWORKING_IS_P2P_PACKET_AVAILABLE * 8),
            "IsP2PPacketAvailable's slot",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall(game_data::steam::NETWORKING_READ_P2P_PACKET * 8),
            "ReadP2PPacket's slot",
        ),
        row(
            P2P_SESSION_REQUEST,
            d("QWORD", game_data::steam::NETWORKING_ACCEPT_P2P_SESSION * 8),
            "AcceptP2PSessionWithUser's slot",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::KIND_TICKET as usize),
            "the ticket record's kind",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::TICKET_CAP as usize),
            "the ticket's capacity",
        ),
        row(
            TICKET_SENDER,
            Via {
                op: "DWORD",
                base: "rsp",
                disp: TICKET_AT + ticket::LENGTH,
            },
            "the ticket's length",
        ),
        row(
            TICKET_SENDER,
            Via {
                op: "lea",
                base: "rsp",
                disp: TICKET_AT + ticket::TICKET,
            },
            "the ticket",
        ),
        row(
            TICKET_SENDER,
            Via {
                op: "QWORD",
                base: "rsp",
                disp: TICKET_AT + ticket::SENDER,
            },
            "the sender after the ticket",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::RECORD_SIZE),
            "the ticket record's size",
        ),
        row(
            TICKET_REQUEST_SENDER,
            imm("mov", ticket::KIND_REQUEST as usize),
            "the ticket request's kind",
        ),
        row(
            TICKET_REQUEST_SENDER,
            imm("mov", ticket::REQUEST_SIZE),
            "the ticket request's size",
        ),
        row(
            f!(LIVE_PRESENCE_SERIALIZE),
            imm("sar", layout::presence::COUNT_SHIFT as usize),
            "the party count's shift",
        ),
        row(
            f!(LIVE_PRESENCE_SERIALIZE),
            imm("and", layout::presence::COUNT_FIELD as usize),
            "the party count's width",
        ),
        row(
            f!(STEAM_P2P_DISPATCH),
            lea("r8", layout::p2p_im::HEADER),
            "the P2P header before the instant message",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            d("DWORD", ls::CLIENT18_VOTE_COUNT),
            "a client's vote count in the 18-entry list",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("cmp", ls::MAX_CLIENT_VOTES as usize),
            "the vote append's per-client cap",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("add", resp::LOBBY0),
            "the first info-response lobby",
        ),
        row(
            INFO_RESPONSE_READER,
            LeaTimes(resp::LOBBY_STRIDE as u64 >> 5),
            "the info-response lobby stride (times 5)",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("shl", 5),
            "the info-response lobby stride (times 32)",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("cmp", resp::LOBBIES),
            "the info-response lobby count",
        ),
        row(
            INFO_RESPONSE_LOBBY_READER,
            imm("cmp", resp::LOBBY_READS),
            "the per-lobby reader's loop count",
        ),
        row(
            f!(LOBBY_PEER_INFO_HANDLER),
            Via {
                op: "QWORD",
                base: "rsp",
                disp: HANDLER_FRAME_AT as usize + frames::peer_info::SIZE - 8,
            },
            "the peer-info frame's last word, cleared",
        ),
        row(
            f!(LOBBY_HOST_DISCONNECT_HANDLER),
            Via {
                op: "QWORD",
                base: "rsp",
                disp: HANDLER_FRAME_AT as usize + frames::host_disconnect::SIZE - 8,
            },
            "the host-disconnect frame's last word, cleared",
        ),
    ];
    let bad = check(l, &img, &rows);
    assert!(
        bad.is_empty(),
        "{} lobby-message layout rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    let controls = [
        row(
            LOBBY_STATE_READER,
            imm("imul", ls::CLIENT_STRIDE + 1),
            "off by one",
        ),
        row(
            LOBBY_STATE_READER,
            lea("rdi", ls::NOMINEES + 1),
            "off by one",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rdi", ls::VOTES + 1),
            "off by one",
        ),
        row(
            LOBBY_STATE_GAME_READER,
            lea("rsi", ls::CLIENTS18 + 1),
            "off by one",
        ),
        row(LOBBY_STATE_GAME_READER, LeaTimes(7), "another stride"),
        row(
            HOST_HEARTBEAT_READER,
            imm("cmp", hb::MAX_NOMINEES + 1),
            "off by one",
        ),
        row(
            JOIN_PARTY_READER,
            lea("rdi", jp::SPLITSCREEN + 1),
            "off by one",
        ),
        row(
            TLS_ARGS_READER,
            d("QWORD", layout::cmd_args::ARGV + 8),
            "the next slot",
        ),
        row(
            f!(STEAM_GS_P2P_PUMP),
            VCall((game_data::steam::NETWORKING_READ_P2P_PACKET + 1) * 8),
            "the next slot",
        ),
        row(
            TICKET_SENDER,
            imm("mov", ticket::RECORD_SIZE + 1),
            "off by one",
        ),
        row(
            f!(STEAM_P2P_DISPATCH),
            lea("r8", layout::p2p_im::HEADER + 1),
            "off by one",
        ),
        row(
            f!(LOBBY_CLIENT_RELIABLE_HANDLER),
            imm("cmp", ls::MAX_CLIENT_VOTES as usize + 1),
            "off by one",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("add", resp::LOBBY0 + 1),
            "off by one",
        ),
        row(
            INFO_RESPONSE_READER,
            imm("cmp", resp::LOBBIES + 1),
            "off by one",
        ),
        row(
            INFO_RESPONSE_LOBBY_READER,
            imm("cmp", resp::LOBBY_READS + 1),
            "off by one",
        ),
        row(
            f!(LOBBY_PEER_INFO_HANDLER),
            Via {
                op: "QWORD",
                base: "rsp",
                disp: HANDLER_FRAME_AT as usize + frames::peer_info::SIZE,
            },
            "the word past the frame",
        ),
    ];
    assert_eq!(
        check(l, &img, &controls).len(),
        controls.len(),
        "a control row matched the image"
    );
}

type ReaderRows = ((&'static str, Rva), &'static str, i64, &'static [Field]);

const HANDLER_FRAME_AT: i64 = 0x20;
const MIGRATE_TEST_FRAME_AT: i64 = 0x40;

fn packager_of(kind: FieldKind) -> Option<(Rva, Option<i32>)> {
    use FieldKind as K;
    Some(match kind {
        K::Int => (addr::LOBBY_MSG_RW_PACKAGE_INT, None),
        K::Uint => (addr::LOBBY_MSG_RW_PACKAGE_UINT, None),
        K::Uchar => (addr::LOBBY_MSG_RW_PACKAGE_UCHAR, None),
        K::Bool => (addr::LOBBY_MSG_RW_PACKAGE_BOOL, None),
        K::Short => (addr::LOBBY_MSG_RW_PACKAGE_SHORT, None),
        K::U64 => (addr::LOBBY_MSG_RW_PACKAGE_UINT64, None),
        K::Float => (addr::LOBBY_MSG_RW_PACKAGE_FLOAT, None),
        K::Xuid => (addr::LOBBY_MSG_RW_PACKAGE_XUID, None),
        K::String { max } => (addr::LOBBY_MSG_RW_PACKAGE_STRING, Some(max)),
        K::Glob { len } => (addr::LOBBY_MSG_RW_PACKAGE_GLOB, Some(len)),
        K::MutableClientInfo => return None,
    })
}

fn rows_off(
    l: &Loaded,
    img: &Image,
    func: (&str, Rva),
    root: &str,
    at: i64,
    rows: &[Field],
) -> Vec<String> {
    let (name, rva) = func;
    let base = img.image_base();
    let list = match function_insns(l, img, rva.0) {
        Ok(list) => list,
        Err(why) => return vec![format!("{name}: {why}")],
    };
    let names_key = |i: &Insn, key: &[u8]| {
        rip_target(i)
            .and_then(|a| u32::try_from(a.checked_sub(base)?).ok())
            .and_then(|r| img.bytes_at(r, key.len()))
            == Some(key)
    };
    let mut bad = Vec::new();
    let mut from = 0usize;
    for f in rows {
        let key = f.key.to_bytes_with_nul();
        let shown = String::from_utf8_lossy(f.key.to_bytes());
        let Some((pkg, size)) = packager_of(f.kind) else {
            bad.push(format!("{name}: `{shown}` has no keyed packager"));
            continue;
        };
        let call = (from..list.len()).find(|&i| {
            call_target(&list[i], base) == Some(pkg.0)
                && call_setup(&list, i).iter().any(|s| names_key(s, key))
        });
        let Some(i) = call else {
            bad.push(format!(
                "{name}: `{shown}` is not packaged with its kind after the row before"
            ));
            continue;
        };
        from = i + 1;
        let want = at + f.off as i64;
        let got = traced_from(&list, i, "r8", root);
        if got != Some(want) {
            bad.push(format!(
                "{name}: `{shown}` at {got:?}, not {want:#x} from {root}"
            ));
        }
        if let Some(n) = size
            && !sets(call_setup(&list, i), "r9d", u64::from(n.unsigned_abs()))
        {
            bad.push(format!("{name}: `{shown}` is not {n} bytes"));
        }
    }
    bad
}

#[test]
fn field_rows_agree_with_the_readers_that_package_them() {
    use layout::info_response as resp;
    use layout::lobby_msg_fields as frames;
    use layout::lobby_state as ls;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    const VALID: &[Field] = &[Field::boolean(c"valid", resp::IS_VALID)];
    let sets: [ReaderRows; 16] = [
        (
            RELIABLE_DATA_READER,
            "rcx",
            0,
            frames::reliable_data::FIELDS,
        ),
        (
            CONTENT_RELAY_READER,
            "rcx",
            0,
            frames::content_relay::FIELDS,
        ),
        (
            f!(LOBBY_PEER_INFO_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::peer_info::FIELDS,
        ),
        (
            f!(LOBBY_HOST_DISCONNECT_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::host_disconnect::FIELDS,
        ),
        (
            f!(LOBBY_CLIENT_DISCONNECT_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::host_disconnect::FIELDS,
        ),
        (
            AGREEMENT_RESPONSE_READER,
            "rsp",
            HANDLER_FRAME_AT,
            frames::agreement_response::FIELDS,
        ),
        (
            f!(LOBBY_MIGRATE_TEST_HANDLER),
            "rsp",
            MIGRATE_TEST_FRAME_AT,
            frames::migrate_test::FIELDS,
        ),
        (
            f!(LOBBY_MIGRATE_START_HANDLER),
            "rsp",
            HANDLER_FRAME_AT,
            frames::migrate_start::FIELDS,
        ),
        (INFO_RESPONSE_READER, "rcx", 0, resp::HEADER),
        (INFO_RESPONSE_LOBBY_READER, "rcx", 0, VALID),
        (INFO_RESPONSE_LOBBY_READER, "rcx", 0, resp::LOBBY),
        (LOBBY_STATE_READER, "rcx", 0, ls::HEADER),
        (LOBBY_STATE_READER, "rcx", 0, ls::MIGRATION),
        (LOBBY_STATE_GAME_READER, "rcx", 0, ls::GAME_HEADER),
        (
            HOST_HEARTBEAT_READER,
            "rcx",
            0,
            layout::host_heartbeat::HEADER,
        ),
        (JOIN_PARTY_READER, "rcx", 0, layout::join_party::TRAILER),
    ];
    let bad: Vec<String> = sets
        .iter()
        .flat_map(|&(func, root, at, rows)| rows_off(l, &img, func, root, at, rows))
        .collect();
    assert!(
        bad.is_empty(),
        "{} field rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    let moved = [Field::int(
        c"lobbytype",
        frames::reliable_data::LOBBY_TYPE + 1,
    )];
    let rekinded = [Field::uint(c"lobbytype", frames::reliable_data::LOBBY_TYPE)];
    let resized = [Field::string(c"hostname", resp::HOST_NAME, 31)];
    let swapped = [resp::HEADER[1], resp::HEADER[0]];
    for (func, rows) in [
        (RELIABLE_DATA_READER, &moved[..]),
        (RELIABLE_DATA_READER, &rekinded[..]),
        (INFO_RESPONSE_LOBBY_READER, &resized[..]),
        (INFO_RESPONSE_READER, &swapped[..]),
    ] {
        assert!(
            !rows_off(l, &img, func, "rcx", 0, rows).is_empty(),
            "a control matched {}",
            func.0
        );
    }
    let shifted = rows_off(
        l,
        &img,
        f!(LOBBY_PEER_INFO_HANDLER),
        "rsp",
        HANDLER_FRAME_AT + 4,
        frames::peer_info::FIELDS,
    );
    assert_eq!(shifted.len(), frames::peer_info::FIELDS.len());
}

fn unnamed_packager_width(l: &Loaded, img: &Image, rva: u32) -> Option<i64> {
    let base = img.image_base();
    let entry: Vec<Insn> = disasm(l, img, rva, LEAF_WINDOW)
        .into_iter()
        .take_while(|i| i.mnemonic() != "int3")
        .collect();
    let read_at = entry.iter().find_map(|i| {
        let m = i.mnemonic();
        let t = i.text.split_whitespace().nth(1)?.strip_prefix("0x")?;
        let t = u32::try_from(u64::from_str_radix(t, 16).ok()?.checked_sub(base)?).ok()?;
        let at = entry.iter().position(|x| x.rva == t)?;
        (m.starts_with('j') && m != "jmp" && entry.get(at)?.mnemonic() == "jmp").then_some(at)
    })?;
    let load = load_width(entry.get(..read_at)?, "r8")?;
    let read = jmp_target(entry.get(read_at)?, base)?;
    let body = function_insns(l, img, read).ok()?;
    let ptr = body.iter().find_map(|i| {
        let t = i.text.split_whitespace().nth(1)?;
        t.strip_suffix(",r8").filter(|_| i.mnemonic() == "mov")
    })?;
    (store_width(&body, ptr)? == load).then_some(load)
}

#[test]
fn the_mutable_client_info_size_covers_every_field_its_packager_writes() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let rva = addr::MSG_MUTABLE_CLIENT_INFO_PACKAGE.0;
    let list = function_insns(l, &img, rva).expect("packager");
    let kinds = [
        FieldKind::Int,
        FieldKind::Uint,
        FieldKind::Uchar,
        FieldKind::Bool,
        FieldKind::Short,
        FieldKind::U64,
        FieldKind::Float,
        FieldKind::Xuid,
        FieldKind::String { max: 0 },
        FieldKind::Glob { len: 0 },
    ];
    let stack_cap = |setup: &[Insn]| {
        setup.iter().find_map(|i| {
            let imm = i.text.split_once("QWORD PTR [rsp+0x20],0x")?.1;
            i64::from_str_radix(imm.trim(), 16).ok()
        })
    };
    let mut ends = Vec::new();
    let mut untraced = Vec::new();
    for (i, insn) in list.iter().enumerate() {
        let m = insn.mnemonic();
        if m.starts_with('j') {
            let inside = jmp_target(insn, base)
                .or_else(|| {
                    let t = insn.text.split_whitespace().nth(1)?.strip_prefix("0x")?;
                    u32::try_from(u64::from_str_radix(t, 16).ok()?.checked_sub(base)?).ok()
                })
                .is_some_and(|t| img.function_of(t) == Some(rva));
            if !inside {
                untraced.push(format!(
                    "{:#x}: `{}` leaves the packager",
                    insn.rva, insn.text
                ));
            }
            continue;
        }
        if m != "call" {
            continue;
        }
        let Some(target) = call_target(insn, base) else {
            untraced.push(format!("{:#x}: indirect call", insn.rva));
            continue;
        };
        let setup = call_setup(&list, i);
        let width = match kinds
            .iter()
            .find(|k| packager_of(**k).is_some_and(|(p, _)| p.0 == target))
        {
            Some(FieldKind::String { .. }) => (1..=0x400u64)
                .find(|n| sets(setup, "r9d", *n))
                .map(|n| n as i64),
            Some(FieldKind::Glob { .. }) => stack_cap(setup),
            Some(k) => Some(
                Field {
                    key: c"",
                    off: 0,
                    kind: *k,
                }
                .width() as i64,
            ),
            None => unnamed_packager_width(l, &img, target),
        };
        let at = traced_furthest(&list, i, "r8", "rcx", base);
        match (at, width) {
            (Some(at), Some(width)) => ends.push(at + width),
            _ => untraced.push(format!(
                "{:#x}: call {target:#x} at {at:?}, {width:?} bytes",
                insn.rva
            )),
        }
    }
    assert!(untraced.is_empty(), "untraced: {untraced:#?}");
    assert!(ends.len() > 40, "only {} fields traced", ends.len());
    let furthest = *ends.iter().max().expect("fields") as usize;
    assert!(
        furthest <= layout::MUTABLE_CLIENT_INFO_SIZE
            && layout::MUTABLE_CLIENT_INFO_SIZE == furthest.next_multiple_of(8),
        "furthest field ends at {furthest:#x}"
    );
}

#[test]
fn enforced_size_limits_match_the_game_caps() {
    use Shows::Imm;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let as_u64 = |v: usize| v as u64;
    let wire = |payload: usize| as_u64(payload + DG_WIRE_OVERHEAD);
    assert_eq!(game_data::caps::DG_RECV_MAX, game_data::caps::DG_LIMIT_IP);
    const { assert!(netauth::limits::IM_BUF >= game_data::caps::IM_P2P_CAP) };
    let rows = [
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Shows::Via {
                op: "lea",
                base: "rsp",
                disp: 0x580,
            },
            proves: "the datagram buffer end",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Shows::Via {
                op: "lea",
                base: "rsp",
                disp: 0x580 - game_data::caps::DG_SEND_BUF,
            },
            proves: "the datagram buffer size",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Shows::Via {
                op: "lea",
                base: "rbp",
                disp: 2,
            },
            proves: "the datagram checksum bytes",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: Imm {
                mnemonic: "mov",
                imm: wire(game_data::caps::DG_LIMIT_IP),
            },
            proves: "the IP datagram cap",
        },
        Expect {
            func: f!(NET_SEND_PACKET),
            shows: callee(Imm {
                mnemonic: "cmp",
                imm: wire(game_data::caps::DG_LIMIT_DW),
            }),
            proves: "the Demonware datagram cap",
        },
        Expect {
            func: LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
            shows: Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::LOBBY_TRANSPORT_CAP),
            },
            proves: "the lobby message buffer",
        },
        Expect {
            func: f!(P2P_SEND_INSTANT),
            shows: Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::IM_P2P_CAP),
            },
            proves: "the P2P instant-message cap",
        },
        Expect {
            func: f!(NET_FRAGMENT_SEND),
            shows: Imm {
                mnemonic: "cmp",
                imm: as_u64(game_data::caps::FRAG_CAP_STOCK),
            },
            proves: "the fragmented-message cap",
        },
        Expect {
            func: f!(NET_FRAGMENT_SEND),
            shows: Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::FRAG_STOCK),
            },
            proves: "the stock fragment size on send",
        },
        Expect {
            func: f!(NET_FRAGMENT_ASSEMBLE),
            shows: Imm {
                mnemonic: "imul",
                imm: as_u64(game_data::caps::FRAG_STOCK),
            },
            proves: "the stock fragment size on reassembly",
        },
        Expect {
            func: f!(STEAM_GS_P2P_PUMP),
            shows: Imm {
                mnemonic: "cmp",
                imm: as_u64(game_data::caps::GS_P2P_BUF),
            },
            proves: "the game server's P2P read buffer",
        },
        Expect {
            func: f!(PARAGON_ICON_LOOKUP),
            shows: Imm {
                mnemonic: "cmp",
                imm: u64::from(game_data::caps::PARAGON_ICON_COUNT),
            },
            proves: "the paragon icon table length",
        },
        Expect {
            func: f!(PARAGON_ICON_LOOKUP),
            shows: Imm {
                mnemonic: "imul",
                imm: as_u64(game_data::caps::PARAGON_ICON_RECORD),
            },
            proves: "the paragon icon record size",
        },
        Expect {
            func: f!(CMD_MENU_RESPONSE_F),
            shows: Imm {
                mnemonic: "cmp",
                imm: u64::from(game_data::caps::MAX_MENU_INDEX),
            },
            proves: "the menu index bound",
        },
        Expect {
            func: f!(CMD_MENU_RESPONSE_F),
            shows: Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::MENU_BUF),
            },
            proves: "the menu-response argument buffer",
        },
        Expect {
            func: f!(CG_LOCALIZE_MESSAGE_FORMATTER),
            shows: Imm {
                mnemonic: "cmp",
                imm: as_u64(game_data::caps::LOCALIZE_DEST_CAP),
            },
            proves: "the formatter's pre-expansion gate",
        },
        Expect {
            func: f!(CG_LOCALIZE_MESSAGE_FORMATTER),
            shows: Imm {
                mnemonic: "cmp",
                imm: as_u64(game_data::caps::LOCALIZE_EXPANDED_MAX),
            },
            proves: "the formatter's post-expansion gate",
        },
        Expect {
            func: LUI_NOTIFY_SENDER,
            shows: Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::LUI_NOTIFY_SENDER_BUF),
            },
            proves: "the LUI-notify sender's command buffer (its memset size)",
        },
    ];
    let bad = check(l, &img, &rows);
    assert!(
        bad.is_empty(),
        "{} limit rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );
    let off = |func, shows| Expect {
        func,
        shows,
        proves: "off by one",
    };
    let controls = [
        off(
            f!(NET_SEND_PACKET),
            Shows::Via {
                op: "lea",
                base: "rsp",
                disp: 0x580 - game_data::caps::DG_SEND_BUF - 1,
            },
        ),
        off(
            f!(NET_SEND_PACKET),
            Imm {
                mnemonic: "mov",
                imm: wire(game_data::caps::DG_LIMIT_IP + 1),
            },
        ),
        off(
            f!(NET_SEND_PACKET),
            callee(Imm {
                mnemonic: "cmp",
                imm: wire(game_data::caps::DG_LIMIT_DW + 1),
            }),
        ),
        off(
            LOBBY_MSG_TRANSPORT_SEND_TO_ADR,
            Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::LOBBY_TRANSPORT_CAP + 1),
            },
        ),
        off(
            LUI_NOTIFY_SENDER,
            Imm {
                mnemonic: "mov",
                imm: as_u64(game_data::caps::LUI_NOTIFY_SENDER_BUF + 1),
            },
        ),
    ];
    assert_eq!(
        check(l, &img, &controls).len(),
        controls.len(),
        "a control row matched the image"
    );
}

fn dsound_import_ordinals(bytes: &[u8]) -> Vec<u16> {
    let pe = pe::Pe::parse(bytes, pe::Layout::File).expect("BO3P_EXE is not a PE image");
    let names = pe.imports().expect("import directory");
    let dsound: Vec<_> = names
        .iter()
        .filter(|i| {
            i.dll
                .eq_ignore_ascii_case(contracts::files::PROXY_DLL.as_bytes())
        })
        .collect();
    assert_eq!(dsound.len(), 1, "one DSOUND.dll import descriptor");
    assert!(
        dsound.iter().all(|i| i.functions.iter().all(Vec::is_empty)),
        "the game imports DSOUND.dll by name too; pin those names"
    );
    pe.import_ordinals(contracts::files::PROXY_DLL.as_bytes())
        .expect("DSOUND.dll thunk table")
}

#[test]
fn the_game_binds_the_proxy_by_ordinal_to_direct_sound_create8() {
    image_or_skip!(l, _img);
    let ordinals = dsound_import_ordinals(&l.bytes);
    assert_eq!(ordinals.len(), 1, "the game imports one DSOUND.dll ordinal");
    let names: Vec<Option<&str>> = ordinals
        .iter()
        .map(|o| contracts::exports::dsound_export_name(*o))
        .collect();
    assert_eq!(names, [Some("DirectSoundCreate8")]);
    let mut alphabetical: Vec<&str> = contracts::exports::DSOUND_EXPORTS
        .iter()
        .map(|(_, n)| *n)
        .collect();
    alphabetical.sort_unstable();
    let by_name = ordinals
        .first()
        .and_then(|o| alphabetical.get(usize::from(*o).checked_sub(1)?));
    assert_ne!(by_name, Some(&"DirectSoundCreate8"));
}

const IM_COPY_AT: usize = 0x20;

struct ImSwitch {
    first: u64,
    span: u64,
    default: u32,
    table: u32,
}

fn hex_after(text: &str, prefix: &str) -> Option<u64> {
    let v = text.split_once(prefix)?.1;
    let v: String = v.chars().take_while(char::is_ascii_hexdigit).collect();
    u64::from_str_radix(&v, 16).ok()
}

fn rebase(insn: &Insn) -> Option<u64> {
    let (m, _, src) = operands(&insn.text)?;
    (m == "add").then(|| negative_imm(src))?
}

fn im_switch(l: &Loaded, img: &Image) -> ImSwitch {
    let base = img.image_base();
    let list = function_insns(l, img, addr::DW_INSTANT_DISPATCH_MESSAGE.0).expect("dispatcher");
    let at = list
        .iter()
        .position(|i| rebase(i).is_some())
        .expect("the type switch's rebase");
    let first = rebase(&list[at]).expect("rebase immediate");
    let span = hex_after(&list[at + 1].text, ",0x").expect("the switch's range compare");
    assert_eq!(list[at + 1].mnemonic(), "cmp", "{}", list[at + 1].text);
    assert_eq!(list[at + 2].mnemonic(), "ja", "{}", list[at + 2].text);
    let default = u32::try_from(
        hex_after(&list[at + 2].text, "0x")
            .and_then(|a| a.checked_sub(base))
            .expect("default target"),
    )
    .expect("default RVA");
    let rest = &list[at + 3..];
    assert!(
        rest.iter()
            .take(4)
            .any(|i| i.mnemonic() == "lea" && i.text.ends_with(&format!("# {base:#x}"))),
        "the jump table is not image-base relative"
    );
    let load = rest
        .iter()
        .take(4)
        .find(|i| i.text.contains("*4+0x"))
        .expect("the jump-table load");
    let table = u32::try_from(hex_after(&load.text, "*4+0x").expect("table")).expect("table RVA");
    ImSwitch {
        first,
        span,
        default,
        table,
    }
}

impl ImSwitch {
    fn case(&self, img: &Image, im_type: u8) -> u32 {
        let Some(i) = u64::from(im_type)
            .checked_sub(self.first)
            .filter(|&i| i <= self.span)
        else {
            return self.default;
        };
        let at = self.table + u32::try_from(i * 4).expect("entry offset");
        let b = img.bytes_at(at, 4).expect("jump-table entry");
        u32::from_le_bytes(b.try_into().expect("4 bytes"))
    }
}

fn first_call(l: &Loaded, img: &Image, rva: u32, window: u32) -> Option<u32> {
    let base = img.image_base();
    disasm(l, img, rva, window)
        .iter()
        .find_map(|i| call_target(i, base))
}

#[test]
fn instant_message_constants_agree_with_the_dispatcher() {
    use game_data::layout::instant_message as im;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let rows = [
        Expect {
            func: f!(DW_INSTANT_DISPATCH_MESSAGE),
            shows: Shows::Imm {
                mnemonic: "cmp",
                imm: u64::from(im::MARKER),
            },
            proves: "the marker before the type byte",
        },
        Expect {
            func: DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            shows: Shows::Imm {
                mnemonic: "mov",
                imm: im::BUFFER as u64,
            },
            proves: "the lobby-message copy's cap",
        },
        Expect {
            func: DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            shows: Shows::Via {
                op: "lea",
                base: "rsp",
                disp: IM_COPY_AT,
            },
            proves: "the lobby-message copy",
        },
        Expect {
            func: DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            shows: Shows::Via {
                op: "QWORD",
                base: "rsp",
                disp: IM_COPY_AT + im::BUFFER,
            },
            proves: "the stack cookie right past the copy",
        },
    ];
    let bad = check(l, &img, &rows);
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    let off = |func, shows| Expect {
        func,
        shows,
        proves: "off by one",
    };
    let controls = [
        off(
            f!(DW_INSTANT_DISPATCH_MESSAGE),
            Shows::Imm {
                mnemonic: "cmp",
                imm: u64::from(im::MARKER) + 1,
            },
        ),
        off(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            Shows::Imm {
                mnemonic: "mov",
                imm: im::BUFFER as u64 + 1,
            },
        ),
        off(
            DW_INSTANT_HANDLE_LOBBY_MESSAGE,
            Shows::Via {
                op: "QWORD",
                base: "rsp",
                disp: IM_COPY_AT + im::BUFFER + 1,
            },
        ),
    ];
    assert_eq!(
        check(l, &img, &controls).len(),
        controls.len(),
        "a control row matched the image"
    );

    let sw = im_switch(l, &img);
    for (name, t) in [
        ("lobby message", im::LOBBY_MESSAGE),
        ("command buffer", im::CBUF),
        ("join request", im::JOIN_REQUEST),
        ("Demonware connected", im::DW_CONNECTED),
    ] {
        assert_ne!(sw.case(&img, t), sw.default, "{name} ({t}) is no case");
    }
    for t in [
        im::LOBBY_MESSAGE - 1,
        im::LOBBY_MESSAGE + 1,
        im::CBUF - 1,
        im::JOIN_REQUEST + 1,
        im::DW_CONNECTED - 1,
        im::DW_CONNECTED + 1,
    ] {
        assert_eq!(sw.case(&img, t), sw.default, "control {t} is a case");
    }
    let lobby = sw.case(&img, im::LOBBY_MESSAGE);
    assert_eq!(
        first_call(l, &img, lobby, 0x20),
        Some(DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0),
        "the lobby-message case hands the body to the lobby-message handler"
    );
    for t in [im::CBUF, im::JOIN_REQUEST, im::DW_CONNECTED] {
        assert_ne!(
            first_call(l, &img, sw.case(&img, t), 0x20),
            Some(DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0),
            "control: case {t} is not the lobby-message case"
        );
    }
    assert_eq!(
        first_call(l, &img, DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0, 0x80)
            .map(|c| c == addr::MSG_READ_DATA.0),
        Some(true),
        "the lobby-message handler copies with MSG_ReadData"
    );
    let handle_im = disasm(l, &img, DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0, 0x80)
        .iter()
        .filter_map(|i| call_target(i, img.image_base()))
        .nth(1);
    assert_eq!(handle_im, Some(addr::LOBBY_MSG_HANDLE_IM.0));
}

fn mnemonic_and_operands(i: &Insn) -> (&str, String) {
    let ops = i.text.split('#').next().unwrap_or("");
    let ops = ops.split_once(char::is_whitespace).map_or("", |(_, r)| r);
    (
        i.mnemonic(),
        ops.chars().filter(|c| !c.is_whitespace()).collect(),
    )
}

fn saved_into(list: &[Insn], src: &str) -> Option<String> {
    list.iter().find_map(|i| match mnemonic_and_operands(i) {
        ("mov", ops) => ops.strip_suffix(&format!(",{src}")).map(str::to_owned),
        _ => None,
    })
}

fn moved_before_call(list: &[Insn], base: u64, dst: &str, src: &str, target: u32) -> bool {
    let want = format!("{dst},{src}");
    list.iter()
        .take_while(|i| call_target(i, base) != Some(target))
        .any(|i| mnemonic_and_operands(i) == ("mov", want.clone()))
}

#[test]
fn instant_message_controller_reaches_handle_im_unchanged() {
    use game_data::layout::instant_message as im;
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let dispatcher =
        function_insns(l, &img, addr::DW_INSTANT_DISPATCH_MESSAGE.0).expect("dispatcher");
    let bound = |max: u32| {
        let cmp = format!("edx,{max:#x}");
        dispatcher.windows(2).any(|w| {
            mnemonic_and_operands(&w[0]) == ("cmp", cmp.clone()) && w[1].mnemonic() == "ja"
        })
    };
    assert!(
        bound(im::MAX_CONTROLLER),
        "the dispatcher's controller bound"
    );
    assert!(!bound(im::MAX_CONTROLLER + 1), "control: off by one");
    let kept = saved_into(&dispatcher, "edx").expect("the dispatcher keeps its controller");
    let lobby = im_switch(l, &img).case(&img, im::LOBBY_MESSAGE);
    let case = disasm(l, &img, lobby, 0x20);
    let handler = DW_INSTANT_HANDLE_LOBBY_MESSAGE.1.0;
    assert!(
        moved_before_call(&case, base, "edx", &kept, handler),
        "the lobby-message case passes the dispatcher's controller"
    );
    assert!(
        !moved_before_call(&case, base, "edx", "eax", handler),
        "control: a register the case never passes"
    );
    let body = disasm(l, &img, handler, 0x80);
    let kept = saved_into(&body, "edx").expect("the handler keeps its controller");
    assert!(
        moved_before_call(&body, base, "ecx", &kept, addr::LOBBY_MSG_HANDLE_IM.0),
        "the handler passes its controller to HandleIM"
    );
}

fn type_branches(list: &[Insn], disp: usize) -> Vec<i64> {
    let load = format!("DWORD PTR [rsp+{disp:#x}]");
    let mut out = Vec::new();
    for (k, _) in list
        .iter()
        .enumerate()
        .filter(|(_, i)| i.mnemonic() == "mov" && i.text.ends_with(&load))
    {
        let mut acc = 0i64;
        for i in &list[k + 1..] {
            let ops = i.text.split_whitespace().nth(1).unwrap_or("");
            match i.mnemonic() {
                "test" if ops.split_once(',').is_some_and(|(a, b)| a == b) => out.push(acc),
                "dec" => {
                    acc += 1;
                    out.push(acc);
                }
                "cmp" => match hex_after(ops, ",0x") {
                    Some(v) => out.push(acc + v as i64),
                    None => break,
                },
                m if m.starts_with('j') && m != "jmp" => {}
                _ => break,
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

#[test]
fn handle_im_prepares_its_read_first_and_branches_on_the_info_types() {
    use game_data::netproto::msg_type::{INFO_REQUEST, INFO_RESPONSE};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let list = function_insns(l, &img, addr::LOBBY_MSG_HANDLE_IM.0).expect("HandleIM");
    let call = list
        .iter()
        .position(|i| call_target(i, base).is_some())
        .expect("a call");
    assert_eq!(
        call_target(&list[call], base),
        Some(addr::LOBBY_MSG_RW_PREP_READ_DATA.0),
        "PrepReadData is HandleIM's first call"
    );
    assert_ne!(
        call_target(&list[call], base),
        Some(addr::LOBBY_MSG_RW_PREP_READ_MSG.0),
        "control"
    );
    let lm = list[..call]
        .iter()
        .rev()
        .find(|i| i.mnemonic() == "lea" && i.text.contains("rcx,[rsp+"))
        .and_then(|i| hex_after(&i.text, "[rsp+0x"))
        .expect("the LobbyMsg handed to PrepReadData") as usize;
    let at = lm + offset_of!(LobbyMsg, msg_type);
    let want = vec![i64::from(INFO_REQUEST), i64::from(INFO_RESPONSE)];
    assert_eq!(type_branches(&list, at), want, "HandleIM's type branches");
    assert!(
        type_branches(&list, at + 4).is_empty(),
        "control: next field"
    );
    for wrong in [
        vec![i64::from(INFO_REQUEST), i64::from(INFO_RESPONSE) + 1],
        vec![i64::from(INFO_REQUEST) + 1, i64::from(INFO_RESPONSE)],
    ] {
        assert_ne!(type_branches(&list, at), wrong, "control");
    }
}

mod net_pins;

fn scaled_access(i: &Insn, scale: usize, disp: usize) -> bool {
    i.text.contains(&format!("*{scale}+{disp:#x}]"))
}

fn shows_scaled(l: &Loaded, img: &Image, func: (&str, Rva), scale: usize, disp: usize) -> bool {
    function_insns(l, img, func.1.0)
        .unwrap_or_else(|why| panic!("{}: {why}", func.0))
        .iter()
        .any(|i| scaled_access(i, scale, disp))
}

#[test]
fn ui_steam_and_lua_values_match_the_game() {
    use Shows::{Imm, LeaTimes, Rip, Via};
    use game_data::caps;
    use layout::{cinematic, gsc, lobby_kind, lui_notify, player};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let row = |func, shows, proves| Expect {
        func,
        shows,
        proves,
    };
    let imm = |mnemonic, imm: usize| Imm {
        mnemonic,
        imm: imm as u64,
    };
    let rsp = |op, disp| Via {
        op,
        base: "rsp",
        disp,
    };
    let hks = caps::HKS_REQUIRE_BUF;
    let rows = [
        row(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::UI_STRING_INPUT_BUF),
            "the localised string's input bound",
        ),
        row(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::KEY_BINDING_NAME_BUF),
            "the key binding name's buffer",
        ),
        row(
            f!(UI_DO_MODEL_STRING_REPLACEMENT),
            imm("cmp", caps::UI_STRING_INPUT_BUF),
            "the model string's input bound",
        ),
        row(
            TEXT_GLYPH_PARSER,
            imm("cmp", caps::TEXT_BUTTON_NAME_BUF),
            "the button name's buffer",
        ),
        row(
            TEXT_WRAP_PARSER,
            imm("cmp", caps::TEXT_BUTTON_NAME_BUF),
            "the button name's buffer when wrapping",
        ),
        row(
            f!(UI_MODEL_ALLOCATE_NODE),
            imm("cmp", caps::UI_MODEL_KEY_BUF),
            "the node key bound",
        ),
        row(
            f!(UI_MODEL_GET_MODEL_FROM_PATH_0),
            imm("cmp", caps::UI_MODEL_KEY_BUF),
            "the path key bound (get, first form)",
        ),
        row(
            f!(UI_MODEL_GET_MODEL_FROM_PATH),
            imm("cmp", caps::UI_MODEL_KEY_BUF),
            "the path key bound (get)",
        ),
        row(
            f!(UI_MODEL_CREATE_MODEL_FROM_PATH),
            imm("cmp", caps::UI_MODEL_KEY_BUF),
            "the path key bound (create)",
        ),
        row(
            UI_MODEL_POOL_INIT,
            imm("mov", usize::from(caps::UI_MODEL_POOL_NODES)),
            "the model pool's node count",
        ),
        row(
            f!(DEMO_ADD_XANIM),
            imm("add", caps::DEMO_XANIM_RECORD),
            "the XAnim record size",
        ),
        row(
            DEMO_XANIM_FIND,
            Rip {
                target: DEMO_XANIM_LIST_END,
                plus: 0,
            },
            "the object after the XAnim list",
        ),
        row(f!(HKS_LOADER_C), rsp("lea", 0x20), "the C loader's buffer"),
        row(
            f!(HKS_LOADER_C),
            rsp("QWORD", 0x20 + hks),
            "the C loader's cookie after its buffer",
        ),
        row(
            f!(HKS_LOADER_C_ROOT),
            rsp("lea", 0x20),
            "the root loader's buffer",
        ),
        row(
            f!(HKS_LOADER_C_ROOT),
            rsp("QWORD", 0x20 + hks),
            "the root loader's cookie after its buffer",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("lea", 0x20),
            "the Lua loader's name buffer",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("lea", 0x20 + hks),
            "the Lua loader's path buffer after it",
        ),
        row(
            f!(HKS_LOADER_LUA),
            rsp("QWORD", 0x20 + 2 * hks),
            "the Lua loader's cookie after both",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("lea", 0x40),
            "require's name buffer",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("lea", 0x40 + hks),
            "require's path buffer after it",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            rsp("QWORD", 0x40 + 2 * hks),
            "require's cookie after both",
        ),
        row(
            f!(HKS_REQUIRE_C_LOADER),
            imm("mov", hks),
            "the path buffer size passed to the expander",
        ),
        row(
            f!(CINEMATIC_START_PLAYBACK),
            Imm {
                mnemonic: "bts",
                imm: log2(cinematic::STREAM_FLAG as usize),
            },
            "the stream flag set for a URL",
        ),
        row(
            f!(PARAGON_ICON_LOOKUP),
            imm("imul", caps::PARAGON_ICON_MODE_STRIDE),
            "the paragon icon mode stride",
        ),
        row(
            CHARACTER_INDEX_SIBLING,
            LeaTimes(3),
            "the character-index slot stride over 8",
        ),
        row(
            f!(CG_PARSE_LUI_NOTIFY),
            imm("cmp", lui_notify::COUNT_TOKEN),
            "the count token's argc check",
        ),
        row(
            f!(CG_PARSE_LUI_NOTIFY),
            Via {
                op: "QWORD",
                base: "rcx",
                disp: lui_notify::COUNT_TOKEN * layout::cmd_args::ARGV_STRIDE,
            },
            "the count token's argv entry",
        ),
        row(
            f!(LOBBY_SESSION_GET_SESSION),
            imm("cmp", lobby_kind::TYPE_GAME as usize),
            "the highest lobby type",
        ),
        row(
            PLAYER_DATA_BYTE_GETTER,
            Rip {
                target: addr::S_PLAYER_DATA_PTR,
                plus: 0,
            },
            "the player data table",
        ),
        row(
            PLAYER_DATA_BYTE_GETTER,
            Shows::Access {
                width: "BYTE",
                disp: player::NEXT_FIELD,
                imm: None,
            },
            "the byte field after the name's room",
        ),
        row(
            USER_DATA_INIT,
            Rip {
                target: addr::USER_DATA,
                plus: 0,
            },
            "the user-data array",
        ),
        row(
            USER_DATA_INIT,
            imm("mov", layout::player_data::CONTROLLERS),
            "one user-data record per controller",
        ),
        row(
            f!(LIVE_BASE_USER_GET_NAME),
            Rip {
                target: addr::NAME_1,
                plus: 0,
            },
            "the persona-name copy",
        ),
        row(
            f!(LIVE_BASE_USER_GET_NAME),
            imm("mov", player::PERSONA_NAME_BUF),
            "the persona-name copy's size",
        ),
        row(
            FRIEND_NAME_GETTER,
            Rip {
                target: addr::NAME_2,
                plus: 0,
            },
            "the friend persona-name copy",
        ),
        row(
            FRIEND_NAME_GETTER,
            imm("mov", player::PERSONA_NAME_BUF),
            "the friend persona-name copy's size",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            Via {
                op: "DWORD",
                base: "rdx",
                disp: gsc::EXPORT_TABLE_OFFSET,
            },
            "the export table offset",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            Via {
                op: "WORD",
                base: "rdx",
                disp: gsc::EXPORT_COUNT,
            },
            "the export count",
        ),
        row(
            GSC_EXPORT_LOOKUP,
            imm("add", gsc::EXPORT_ENTRY_SIZE),
            "the export entry size",
        ),
    ];
    let bad = check(l, &img, &rows);
    assert!(
        bad.is_empty(),
        "{} rows off:\n{}",
        bad.len(),
        bad.join("\n")
    );

    use layout::character_index::{SLOT_BASE, SLOT_STRIDE};
    use layout::cmd_args::{ARGC, ARGC_STRIDE, ARGV, ARGV_STRIDE};
    assert_eq!(SLOT_STRIDE, 3 * 8, "the slot is `index * 3` scaled by 8");
    for func in [f!(FL_SOME_WEIRD_CHARACTER_INDEX), CHARACTER_INDEX_SIBLING] {
        assert!(
            shows_scaled(l, &img, func, 8, SLOT_BASE),
            "{}: no slot read at the slot base",
            func.0
        );
    }
    for func in [TLS_ARGS_READER, f!(CG_PARSE_LUI_NOTIFY)] {
        assert!(
            shows_scaled(l, &img, func, ARGC_STRIDE, ARGC),
            "{}: no argc read per nesting level",
            func.0
        );
        assert!(
            shows_scaled(l, &img, func, ARGV_STRIDE, ARGV),
            "{}: no argv read per nesting level",
            func.0
        );
    }

    let records = addr::DEMO_XANIM_COUNT.0 + 4;
    let end = records + caps::DEMO_XANIM_RECORDS as u32 * caps::DEMO_XANIM_RECORD as u32;
    assert!(
        end <= DEMO_XANIM_LIST_END.0,
        "the list runs into the next object"
    );
    assert!(
        end + caps::DEMO_XANIM_RECORD as u32 > DEMO_XANIM_LIST_END.0,
        "room for another record"
    );

    assert!(
        (lobby_kind::TYPE_PRIVATE..=lobby_kind::TYPE_GAME).contains(&lobby_kind::MODULE_CLIENT)
    );
    let base = img.image_base();
    let controlling = function_insns(l, &img, addr::LOBBY_SESSION_GET_CONTROLLING_LOBBY_SESSION.0)
        .expect("the controlling-session getter");
    assert!(
        controlling
            .iter()
            .any(|i| call_target(i, base) == Some(addr::LOBBY_SESSION_GET_SESSION.0)),
        "the controlling-session getter does not call the session getter"
    );

    let link = function_insns(l, &img, addr::SCR_GSC_OBJ_LINK.0).expect("the GSC linker");
    let header = link
        .iter()
        .filter(|i| i.mnemonic() == "cmp" && i.text.contains("QWORD PTR [rip"))
        .find_map(rip_target)
        .expect("the linker's header compare");
    let want: Vec<u8> = gsc::MAGIC
        .iter()
        .copied()
        .chain([gsc::LINK_VERSION])
        .collect();
    assert_eq!(gsc::MAGIC.len(), gsc::VERSION);
    let rva = u32::try_from(header - base).expect("in the image");
    assert!(
        img.bytes_at(rva, want.len()) == Some(&want[..]),
        "the linker's header constant is not MAGIC with LINK_VERSION"
    );
    assert!(
        game_data::campaign::patch_for_version(gsc::LINK_VERSION).is_some(),
        "no campaign patch for the version the linker accepts"
    );

    let off = |func, shows| Expect {
        func,
        shows,
        proves: "off by one",
    };
    let controls = [
        off(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::UI_STRING_INPUT_BUF + 1),
        ),
        off(
            f!(SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING),
            imm("cmp", caps::KEY_BINDING_NAME_BUF + 1),
        ),
        off(
            TEXT_GLYPH_PARSER,
            imm("cmp", caps::TEXT_BUTTON_NAME_BUF - 1),
        ),
        off(TEXT_WRAP_PARSER, imm("cmp", caps::TEXT_BUTTON_NAME_BUF - 1)),
        off(
            f!(UI_MODEL_ALLOCATE_NODE),
            imm("cmp", caps::UI_MODEL_KEY_BUF + 1),
        ),
        off(
            UI_MODEL_POOL_INIT,
            imm("mov", usize::from(caps::UI_MODEL_POOL_NODES) + 1),
        ),
        off(f!(DEMO_ADD_XANIM), imm("add", caps::DEMO_XANIM_RECORD + 1)),
        off(
            DEMO_XANIM_FIND,
            Rip {
                target: DEMO_XANIM_LIST_END,
                plus: 1,
            },
        ),
        off(f!(HKS_LOADER_C), rsp("QWORD", 0x20 + hks + 1)),
        off(f!(HKS_LOADER_LUA), rsp("QWORD", 0x20 + 2 * hks + 1)),
        off(f!(HKS_REQUIRE_C_LOADER), imm("mov", hks + 1)),
        off(
            f!(CINEMATIC_START_PLAYBACK),
            Imm {
                mnemonic: "bts",
                imm: log2(cinematic::STREAM_FLAG as usize) + 1,
            },
        ),
        off(
            f!(PARAGON_ICON_LOOKUP),
            imm("imul", caps::PARAGON_ICON_MODE_STRIDE + 1),
        ),
        off(
            f!(CG_PARSE_LUI_NOTIFY),
            imm("cmp", lui_notify::COUNT_TOKEN + 1),
        ),
        off(
            f!(LOBBY_SESSION_GET_SESSION),
            imm("cmp", lobby_kind::TYPE_GAME as usize + 1),
        ),
        off(
            PLAYER_DATA_BYTE_GETTER,
            Shows::Access {
                width: "BYTE",
                disp: player::NEXT_FIELD + 1,
                imm: None,
            },
        ),
        off(
            f!(LIVE_BASE_USER_GET_NAME),
            imm("mov", player::PERSONA_NAME_BUF + 1),
        ),
        off(
            GSC_EXPORT_LOOKUP,
            Via {
                op: "WORD",
                base: "rdx",
                disp: gsc::EXPORT_COUNT + 1,
            },
        ),
        off(GSC_EXPORT_LOOKUP, imm("add", gsc::EXPORT_ENTRY_SIZE + 1)),
    ];
    let missed = check(l, &img, &controls);
    assert_eq!(
        missed.len(),
        controls.len(),
        "a control row matched the image; unmatched:\n{}",
        missed.join("\n")
    );
    assert!(!shows_scaled(
        l,
        &img,
        CHARACTER_INDEX_SIBLING,
        8,
        SLOT_BASE + 1
    ));
    assert!(!shows_scaled(
        l,
        &img,
        TLS_ARGS_READER,
        ARGC_STRIDE,
        ARGC + 1
    ));
    assert!(!shows_scaled(
        l,
        &img,
        TLS_ARGS_READER,
        ARGV_STRIDE * 2,
        ARGV
    ));
}

const VCALL_WINDOW: usize = 40;

fn calls_slot_after_load(list: &[Insn], base: u64, iface: Rva, index: usize) -> bool {
    let global = base + u64::from(iface.0);
    list.iter().enumerate().any(|(at, i)| {
        rip_target(i) == Some(global)
            && list
                .iter()
                .skip(at + 1)
                .take(VCALL_WINDOW)
                .any(|c| shows(c, &Shows::VCall(index * 8), base))
    })
}

#[test]
fn swapped_steam_slots_match_the_game_call_sites() {
    use game_data::anchors::{FRIEND_BY_INDEX_CALLER, STEAM_SLOT_CALLERS};
    use game_data::steam::{FRIENDS_GET_BY_INDEX, FRIENDS_GET_COUNT, SWAP_ORDER};
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let insns =
        |rva: Rva| function_insns(l, &img, rva.0).unwrap_or_else(|w| panic!("0x{:X}: {w}", rva.0));
    let slot_of = |name: &str| match name {
        "GetFriendCount" => FRIENDS_GET_COUNT,
        _ => {
            SWAP_ORDER
                .iter()
                .find(|s| s.name == name)
                .unwrap_or_else(|| panic!("{name} is not swapped"))
                .index
        }
    };
    for (name, rva, iface) in STEAM_SLOT_CALLERS {
        if let Some(s) = SWAP_ORDER.iter().find(|s| s.name == name) {
            assert_eq!(s.iface, iface, "{name}: interface");
        }
        let list = insns(rva);
        let index = slot_of(name);
        assert!(
            calls_slot_after_load(&list, base, iface, index),
            "{name}: no call through slot {index} after the interface load"
        );
        assert!(
            index + 1 == FRIENDS_GET_BY_INDEX
                || !calls_slot_after_load(&list, base, iface, index + 1),
            "{name}: control: slot {} matched",
            index + 1
        );
    }
    assert!(calls_slot_after_load(
        &insns(FRIEND_BY_INDEX_CALLER),
        base,
        addr::STEAM_FRIENDS_IFACE,
        FRIENDS_GET_BY_INDEX
    ));
    assert!(
        STEAM_SLOT_CALLERS
            .iter()
            .any(|c| c.2 == addr::STEAM_APPS_IFACE),
        "no call-site row through the apps interface"
    );
    let checked: Vec<&str> = STEAM_SLOT_CALLERS.iter().map(|c| c.0).collect();
    for s in SWAP_ORDER {
        assert!(
            checked.contains(&s.name) || s.iface == addr::STEAM_NETWORKING_IFACE,
            "{} has no call-site row",
            s.name
        );
    }
}

fn script_records(
    img: &Image,
    stride: usize,
    len_at: usize,
    buffer_at: usize,
) -> Option<Vec<(u64, u32)>> {
    use layout::{gsc, xasset};
    let le = |b: &[u8], at: usize, n: usize| {
        b.get(at..at + n)
            .map(|v| v.iter().rev().fold(0u64, |a, &x| a << 8 | u64::from(x)))
    };
    let entry_at = addr::XASSET_POOLS.0 + (xasset::SCRIPT_PARSE_TREE * xasset::POOL_STRIDE) as u32;
    let entry = img.bytes_at(entry_at, xasset::ENTRY_READ_LEN)?;
    let array = le(entry, xasset::POOL_PTR, 8)?;
    if le(entry, xasset::ITEM_SIZE, 4)? != stride as u64 {
        return None;
    }
    let count = le(entry, xasset::ITEM_COUNT, 4)?;
    if count == 0 || count > u64::from(xasset::MAX_ITEMS) {
        return None;
    }
    let array = u32::try_from(array.checked_sub(img.image_base())?).ok()?;
    let recs = img.bytes_at(array, usize::try_from(count).ok()? * stride)?;
    let mut live = Vec::new();
    for r in recs.chunks_exact(stride) {
        let buffer = le(r, buffer_at, 8)?;
        if buffer == 0 {
            continue;
        }
        let len = u32::try_from(le(r, len_at, 4)?).ok()?;
        if len < gsc::MIN_SIZE {
            return None;
        }
        live.push((buffer, len));
    }
    live.sort_unstable();
    let apart = live
        .windows(2)
        .all(|w| w[0].0 + u64::from(w[0].1) <= w[1].0);
    (!live.is_empty() && apart).then_some(live)
}

#[test]
fn the_script_pool_matches_the_xasset_layout() {
    use layout::xasset::script_parse_tree::{BUFFER, LEN, SIZE};
    image_or_skip!(img);
    img.require_supported().expect("not the supported build");
    assert!(
        script_records(&img, SIZE, LEN, BUFFER).is_some(),
        "the script pool does not read as SIZE-byte records with LEN and BUFFER"
    );
    for (stride, len_at, buffer_at) in [
        (SIZE + 8, LEN, BUFFER),
        (SIZE, LEN + 4, BUFFER),
        (SIZE, LEN, BUFFER - 8),
    ] {
        assert!(
            script_records(&img, stride, len_at, buffer_at).is_none(),
            "control ({stride:#x}, {len_at:#x}, {buffer_at:#x}) read as a pool"
        );
    }
}

mod arxan_counts;
mod asset_stream_pins;
mod fastfile_chunk_pins;
mod identities;
mod layout_pins;
mod patch_pins;
mod redirect_rows;
mod runtime_layout;
mod shapes;
mod site_pins;

#[test]
fn the_address_check_windows_hold_every_game_address() {
    image_or_skip!(img);
    assert_eq!(img.image_base(), contracts::game_build::IMAGE_BASE);
    let image = crate::source_checks::address_image();
    for e in addr::ALL.iter().filter(|e| u128::from(e.rva.0) >= 0x1_0000) {
        let rva = u128::from(e.rva.0);
        assert!(image.holds(rva), "{}: RVA outside the window", e.name);
        assert!(
            image.holds(u128::from(img.image_base()) + rva),
            "{}: absolute address outside the window",
            e.name
        );
    }
    let size = u128::from(image.rva_end);
    assert!(
        image.holds(size - 1) && !image.holds(size),
        "window end is SizeOfImage"
    );
    let base = u128::from(img.image_base());
    assert!(
        image.holds(base) && !image.holds(base - 1),
        "window starts at the image base"
    );
    assert!(
        !image.holds(base + size),
        "window ends at the image base plus SizeOfImage"
    );
}

#[test]
fn the_runtime_error_redirect_target_accepts_a_foreign_return_address() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let chunks = img.chunks_by_root();
    let unwound = unwound_sections(&img, &chunks);
    let target = addr::SCRVM_RUNTIME_ERROR.0;
    let error = addr::SCRVM_ERROR.0;
    let tail_jumps_to = |to: u32| {
        function_insns(l, &img, target)
            .expect("the redirect target is a function")
            .iter()
            .any(|i| jmp_target(i, base) == Some(to))
    };
    assert!(tail_jumps_to(error), "no tail jump to the error routine");
    assert!(
        !tail_jumps_to(error + 1),
        "control: an off-by-one target matched"
    );
    for rva in [target, error] {
        assert!(
            matches!(
                checks_its_return_address(l, &img, &chunks, &unwound, rva),
                Scan::Checked(false)
            ),
            "0x{rva:X} checks its return address or cannot be scanned"
        );
    }
    let checked = addr::RETURN_CHECKED[0].0;
    assert!(
        matches!(
            checks_its_return_address(l, &img, &chunks, &unwound, checked),
            Scan::Checked(true)
        ),
        "control: a known return-checked function scanned clean"
    );
}

#[test]
fn sys_error_format_buffers_are_the_games() {
    image_or_skip!(l, img);
    img.require_supported().expect("not the supported build");
    let base = img.image_base();
    let passes = |list: &[Insn], target: Rva| {
        list.windows(2).any(|w| {
            w[0].mnemonic() == "lea"
                && w[0].text.contains("rcx,")
                && shows(&w[0], &Shows::Rip { target, plus: 0 }, base)
                && call_target(&w[1], base) == Some(addr::SYS_ERROR.0)
        })
    };
    let insns = function_insns(l, &img, addr::SYS_ERROR.0).expect("Sys_Error is a function");
    let reraises = |target: Rva| passes(&insns, target);
    assert!(
        reraises(addr::SYS_ERROR_REQUESTED_MESSAGE),
        "Sys_Error does not re-raise the requested message as its format"
    );
    assert!(
        !reraises(Rva(addr::SYS_ERROR_REQUESTED_MESSAGE.0 + 1)),
        "control: an off-by-one buffer matched"
    );
    assert!(
        !reraises(addr::COM_ERROR_MESSAGE),
        "control: the other buffer matched the re-raise"
    );
    let message = addr::COM_ERROR_MESSAGE;
    let readers: Vec<Vec<Insn>> = img
        .disp32_sites(&HashSet::from([message.0]))
        .into_values()
        .flatten()
        .filter_map(|site| img.function_of(site))
        .collect::<HashSet<_>>()
        .into_iter()
        .filter_map(|f| function_insns(l, &img, f).ok())
        .collect();
    let lands = |target: Rva| readers.iter().any(|list| passes(list, target));
    assert!(
        lands(message),
        "no function passes the Com_Error message to Sys_Error as its format"
    );
    assert!(
        !lands(Rva(message.0 + 1)),
        "control: an off-by-one message matched"
    );
}

mod gap_pins;
mod id_pins;
mod map_pins;

mod wire_pins;

mod dlc_pins;
mod live_pins;
mod type_pins;
