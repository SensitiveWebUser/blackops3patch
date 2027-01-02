// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::ops::Range;
use std::path::{Path, PathBuf};

use game_data::addr::{self, Kind, Rva};

use super::matcher::jmp_target;
use super::{Image, Loaded, chunks_by_root, insns_around, none_off};
use crate::source_checks::{is_ident, strip_test_items, whole_ident_at};

const MAX_THUNK_HOPS: usize = 4;
const UNFOLLOWED_THUNKS: &[&str] = &["CBUF_ADD_TEXT"];

pub(super) enum Scan {
    Checked(bool),
    Unfollowed,
}

pub(super) fn unwound_sections(img: &Image) -> Vec<u32> {
    let mut out: Vec<u32> = chunks_by_root(img)
        .keys()
        .filter_map(|&root| img.section_at(root).map(|(s, _)| s.virtual_address))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// A `lea` of base + `addr::RETURN_CHECK_BOUND` anywhere in the code at `rva`: every `.pdata`
/// chunk of its function, or a leaf up to its `int3` padding; in-image `jmp` thunks are followed.
pub(super) fn checks_its_return_address(
    l: &Loaded,
    img: &Image,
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
        let Ok(insns) = insns_around(l, img, at) else {
            return Scan::Unfollowed;
        };
        found |= insns
            .iter()
            .any(|i| i.mnemonic() == "lea" && i.text.ends_with(&tail));
        let first = insns.iter().find(|i| i.rva == at);
        match first.and_then(|i| jmp_target(i, base)) {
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

impl PatchSources {
    fn load() -> Self {
        let files = crate::Workspace::locate()
            .and_then(|ws| ws.runtime_sources(&["crates/blackops3patch/src"]))
            .expect("the patch sources");
        Self::of(files.into_iter().map(|(p, t)| (p.into(), t)).collect())
    }

    /// The sources in `files` without their test code, and the hook slots they declare.
    fn of(mut files: Vec<(PathBuf, String)>) -> Self {
        for (_, text) in &mut files {
            *text = strip_test_items(text);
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
                let name: String = rest.chars().take_while(|&c| is_ident(c)).collect();
                let decl = rest[name.len()..].split(';').next()?;
                if !decl.starts_with(": Hook<") {
                    return None;
                }
                let target = decl.split("addr::").nth(1)?;
                Some((name, target.chars().take_while(|&c| is_ident(c)).collect()))
            })
            .collect()
    }

    fn slots_for<'a>(&'a self, target: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.slots
            .iter()
            .filter(move |(_, t)| t == target)
            .map(|(s, _)| s.as_str())
    }

    /// The detour that the hook table gives the slot `slot` declared in the file `path`.
    fn detour_of(&self, path: &Path, slot: &str) -> Option<&str> {
        let (_, table) = self
            .files
            .iter()
            .find(|(p, _)| p.ends_with("hooks/table.rs"))?;
        table.split("row!(").skip(1).find_map(|row| {
            let mut args = row.split([',', ')']).map(str::trim);
            let module = args.next()?.strip_prefix("crate::")?.replace("::", "/");
            let declares = path.ends_with(format!("{module}.rs"))
                || path.ends_with(format!("{module}/mod.rs"));
            (declares && args.next()? == slot).then(|| args.next())?
        })
    }

    /// Whether `target` is hooked, and only by detours that `tail_jump_detour!` declares.
    fn tail_jumped(&self, target: &str) -> bool {
        let mut detours = self.files.iter().flat_map(|(path, text)| {
            Self::slots_in(text)
                .into_iter()
                .filter(|(_, t)| t == target)
                .map(move |(slot, _)| (text, self.detour_of(path, &slot)))
        });
        let tail_jumps = |(text, detour): (&String, Option<&str>)| {
            detour.is_some_and(|d| {
                text.split("tail_jump_detour! {")
                    .skip(1)
                    .filter_map(|block| block.split('}').next())
                    .any(|block| block.contains(&format!("fn {d}(")))
            })
        };
        detours.next().is_some_and(tail_jumps) && detours.all(tail_jumps)
    }

    fn in_slot_decl(text: &str, at: usize) -> bool {
        let before = &text[..at];
        before.rfind("static ").is_some_and(|s| {
            let decl = &before[s + "static ".len()..];
            let name_len = decl.chars().take_while(|&c| is_ident(c)).count();
            decl[name_len..].starts_with(": Hook<") && !decl.contains(';')
        })
    }

    fn slot_shadows(&self, target: &str) -> bool {
        self.slots_for(target).any(|slot| slot == target)
    }

    fn raw_called(&self, target: &str) -> bool {
        self.files
            .iter()
            .any(|(_, text)| whole_ident_at(text, target).any(|at| !Self::in_slot_decl(text, at)))
    }

    /// The uses of `slot` but its declaration and its row in the hook table.
    fn slot_uses<'a>(&'a self, slot: &'a str) -> impl Iterator<Item = (&'a Path, &'a str, usize)> {
        self.files.iter().flat_map(move |(path, text)| {
            let table = path.ends_with("hooks/table.rs");
            whole_ident_at(text, slot)
                .filter(move |&at| {
                    let declared = text[..at].ends_with("static ")
                        && text[at + slot.len()..].starts_with(": Hook<");
                    let row = table
                        && text[..at].rfind("row!(").is_some_and(|r| {
                            !text[r + "row!(".len()..at].contains(['(', ')', ';'])
                        });
                    !declared && !row
                })
                .map(move |at| (path.as_path(), text.as_str(), at))
        })
    }

    fn replaced_slot_escapes(&self, target: &str) -> Vec<String> {
        let named = self.files.iter().flat_map(|(path, text)| {
            whole_ident_at(text, target)
                .filter(|&at| !Self::in_slot_decl(text, at))
                .map(move |_| format!("{target} named in {}", path.display()))
        });
        let used = self.slots_for(target).flat_map(|slot| {
            self.slot_uses(slot)
                .map(move |(path, ..)| format!("slot {slot} used in {}", path.display()))
        });
        named.chain(used).collect()
    }

    /// The uses of the slots for `target` that could call the original: all but the one in which
    /// the gate of its tail-jump detour takes the original and returns it as an address.
    fn kept_slot_escapes(&self, target: &str) -> Vec<String> {
        self.slots_for(target)
            .flat_map(|slot| {
                self.slot_uses(slot)
                    .filter(move |&(path, text, at)| {
                        let gate = self.detour_of(path, slot).and_then(|d| gate_body(text, d));
                        !gate.is_some_and(|g| {
                            g.contains(&at)
                                && only_returns(&text[g.start..at], &text[at + slot.len()..g.end])
                        })
                    })
                    .map(move |(path, text, at)| {
                        let line = text[..at].lines().count();
                        format!("slot {slot} used in {}:{line}", path.display())
                    })
            })
            .collect()
    }
}

/// Where the body of the gate lies that `tail_jump_detour!` gives `detour` in `text`.
fn gate_body(text: &str, detour: &str) -> Option<Range<usize>> {
    let (_, after) = text.split_once(&format!("fn {detour}("))?;
    let (_, gate) = after.split_once('}')?.0.split_once("=>")?;
    let name = text.find(&format!("fn {}(", gate.trim()))?;
    let line = text[..name].rfind('\n')? + 1;
    let indent = text[line..].chars().take_while(|c| *c == ' ').count();
    let len = text[name..].find(&format!("\n{}}}\n", " ".repeat(indent)))?;
    Some(name..name + len)
}

/// Whether a gate, cut in two at the name of the slot, takes the original there and only returns
/// its address.
fn only_returns(before: &str, after: &str) -> bool {
    let bound = before.strip_suffix(") = ");
    let bound = bound.and_then(|b| b.rsplit_once("let Some("));
    let (Some((_, name)), Some(after)) = (bound, after.strip_prefix(".original()")) else {
        return false;
    };
    let last = after.lines().last().map(str::trim);
    whole_ident_at(after, name).count() == 1 && last == Some(&format!("{name} as usize"))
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
        PatchSources::of(files).replaced_slot_escapes("MENU_F")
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
fn kept_return_checked_originals_are_only_jumped_to() {
    let src = PatchSources::load();
    for name in names(addr::RETURN_CHECKED) {
        assert!(src.slots_for(name).next().is_some(), "{name}: no hook slot");
        assert_eq!(src.kept_slot_escapes(name), Vec::<String>::new());
    }
    let called = src.kept_slot_escapes("CINEMATIC_START_PLAYBACK");
    assert!(!called.is_empty(), "a detour that calls its original");
}

#[test]
fn kept_slot_escapes_catch_every_way_to_call_the_original() {
    let escapes = |gate: &str, elsewhere: &str| {
        let film = format!(
            "static JUMPS: Hook<F> = Hook::new(\"a\", addr::JUMPS_F);\n\
             crate::hooks::tail_jump_detour! {{\n    pub fn hk_jumps(n: i32) => gate\n}}\n\
             extern \"system\" fn gate(n: i32) -> usize {{\n{gate}\n}}\n"
        );
        PatchSources::of(vec![
            ("src/game/film.rs".into(), film),
            ("src/net/other.rs".into(), elsewhere.to_owned()),
            (
                "src/hooks/table.rs".into(),
                "row!(crate::game::film, JUMPS, hk_jumps),".to_owned(),
            ),
        ])
        .kept_slot_escapes("JUMPS_F")
        .len()
    };
    const TAKEN: &str = "    let Some(f) = JUMPS.original() else {\n        return 0;\n    };\n";
    let jumps = format!("{TAKEN}    f as usize");
    assert_eq!(escapes(&jumps, ""), 0);
    for called in [
        format!("{TAKEN}    f(n);\n    0"),
        format!("{TAKEN}    f(n);\n    f as usize"),
        format!("{TAKEN}    let g = f;\n    g(n);\n    0"),
        "    forward(&JUMPS, n)".to_owned(),
        "    JUMPS.original().map_or(0, |f| f(n))".to_owned(),
    ] {
        assert_eq!(escapes(&called, ""), 1, "{called}");
    }
    assert_eq!(escapes(&jumps, "fn g() { JUMPS.original(); }"), 1);
}

#[test]
fn only_runtime_code_is_searched() {
    let tested = "mod sys {\n    #[cfg(test)]\n    mod tests {\n        static IN_TEST: Hook<F> = \
                  Hook::new(\"a\", addr::IN_TEST_F);\n    }\n}\n\
                  #[cfg(test)]\nmod tests {}\nfn late() { call(addr::LATE_F); }\n";
    let src = PatchSources::of(vec![("src/a.rs".into(), tested.to_owned())]);
    assert_eq!(src.slots_for("IN_TEST_F").count(), 0);
    assert!(src.raw_called("LATE_F"));
}

#[test]
fn a_slot_is_tail_jumped_only_by_its_own_detour() {
    let module = "static JUMPS: Hook<F> = Hook::new(\"a\", addr::JUMPS_F);\n\
                  static CALLS: Hook<F> = Hook::new(\"b\", addr::CALLS_F);\n\
                  static LOOSE: Hook<F> = Hook::new(\"c\", addr::LOOSE_F);\n\
                  crate::hooks::tail_jump_detour! {\n    pub fn hk_jumps(n: i32) => gate\n}\n\
                  pub extern \"system\" fn hk_calls(n: i32) { CALLS.original(); }\n";
    let with = |path: &str, table: &str| {
        PatchSources::of(vec![
            (PathBuf::from(path), module.to_owned()),
            (PathBuf::from("src/hooks/table.rs"), table.to_owned()),
        ])
    };
    let table = "row!(crate::game::film, CALLS, hk_calls),\n\
                 row!(\n    crate::game::film,\n    JUMPS,\n    hk_jumps\n),";
    for path in ["src/game/film.rs", "src/game/film/mod.rs"] {
        let src = with(path, table);
        assert!(src.tail_jumped("JUMPS_F"), "{path}");
        assert!(!src.tail_jumped("CALLS_F"), "{path}");
        assert!(!src.tail_jumped("LOOSE_F"), "a slot with no row");
        assert!(!src.tail_jumped("NO_F"), "an address with no slot");
    }
    assert!(!with("src/net/film.rs", table).tail_jumped("JUMPS_F"));
    let swapped = "row!(crate::game::film, JUMPS, hk_calls),";
    assert!(!with("src/game/film.rs", swapped).tail_jumped("JUMPS_F"));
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

#[test]
fn return_checked_functions_are_exactly_the_tail_jump_detours() {
    image_or_skip!(l, img);
    let unwound = unwound_sections(&img);
    assert!(!unwound.is_empty(), "no .pdata functions");
    let src = PatchSources::load();
    let kept = names(addr::RETURN_CHECKED);
    let replaced = names(addr::REPLACED_RETURN_CHECKED);
    let mut bad = Vec::new();
    let mut unfollowed = Vec::new();
    for e in addr::ALL.iter() {
        let checked = match e.kind {
            Kind::Hook | Kind::Function => {
                match checks_its_return_address(l, &img, &unwound, e.rva.0) {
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
    none_off(&bad, "functions");
    unfollowed.sort_unstable();
    let mut want = UNFOLLOWED_THUNKS.to_vec();
    want.sort_unstable();
    assert_eq!(unfollowed, want, "entries the scan cannot follow");
}
