// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![deny(clippy::arithmetic_side_effects)]
#![warn(clippy::cast_possible_truncation)]
#![cfg_attr(
    test,
    allow(clippy::arithmetic_side_effects, clippy::cast_possible_truncation)
)]

use core::ffi::{CStr, c_char};

use game_data::patches::{Around, BytePatch};
use game_data::{Game, Memory};

use crate::hooks::Hook;
use crate::protections::activity::{self, Verdict};

mod report;
mod strings;

pub use report::*;
use strings::strlen;
pub use strings::{
    Directive, ModelString, OutBytes, TextCall, clean_wrapped_text, copy_truncated,
    model_string_replacement, model_string_text, replace_directive_changed, replace_directive_text,
};
#[cfg(test)]
use strings::{at, brace_pass, find, find_byte, set};

pub const WINDOW_TEXT: &CStr = c"Call of Duty: Black Ops III (BlackOps3Patch)";

pub const INPUT_CAP: usize = game_data::caps::UI_STRING_INPUT_BUF;

pub const CHARACTER_INDEX_REJECT: f32 = -1.0;

pub const MODEL_KEY_LIMIT: usize = game_data::caps::UI_MODEL_KEY_BUF;

// STEAM-009: Over-long menu model paths.
pub fn model_path_allowed(path: &[u8]) -> bool {
    path.get(..strlen(path))
        .unwrap_or_default()
        .split(|&b| b == b'.')
        .all(|key| key.len() < MODEL_KEY_LIMIT)
}

pub const MODEL_POOL_NODES: u16 = game_data::caps::UI_MODEL_POOL_NODES;

pub fn model_pool_exhausted(free_head: u16) -> bool {
    free_head == 0 || free_head >= MODEL_POOL_NODES
}

pub fn allocate_node_verdict(path: Option<&[u8]>, free_head: impl FnOnce() -> u16) -> Verdict {
    let Some(path) = path else {
        return Verdict::Acted(0);
    };
    if model_pool_exhausted(free_head()) {
        return Verdict::Acted(1);
    }
    activity::verdict(strlen(path) < MODEL_KEY_LIMIT, 2)
}

pub fn character_index_slot(a1: usize, a2: i32) -> Option<usize> {
    if a1 == 0 || a2 < 0 {
        return None;
    }
    let index = usize::try_from(a2).ok()?;
    use game_data::layout::character_index::{SLOT_BASE, SLOT_STRIDE};
    Some(
        a1.wrapping_add(index.wrapping_mul(SLOT_STRIDE))
            .wrapping_add(SLOT_BASE),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CharacterIndex {
    CallOriginal,
    Reject,
}

pub fn character_index(
    a1: usize,
    a2: i32,
    is_bad_read_ptr: impl Fn(usize) -> bool,
    mem: &impl game_data::Memory,
) -> CharacterIndex {
    use game_data::MemoryExt as _;
    let Some(slot) = character_index_slot(a1, a2) else {
        return CharacterIndex::Reject;
    };
    if is_bad_read_ptr(slot)
        || is_bad_read_ptr(slot.wrapping_add(size_of::<u64>().saturating_sub(1)))
        || mem.u64(slot).unwrap_or(0) == 0
    {
        return CharacterIndex::Reject;
    }
    CharacterIndex::CallOriginal
}

/// The copy takes a 64-bit size, but every caller passes an `int`: anything outside it is refused.
pub fn qmemcpy_rejects(size: i64) -> bool {
    !(0..=i64::from(i32::MAX)).contains(&size)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QmemcpyAction {
    Forward,
    Refuse,
    Fault,
}

pub fn qmemcpy_action(size: i64, dest_null: bool) -> QmemcpyAction {
    match (qmemcpy_rejects(size), dest_null) {
        (false, _) => QmemcpyAction::Forward,
        (true, false) => QmemcpyAction::Refuse,
        (true, true) => QmemcpyAction::Fault,
    }
}

pub fn qmemcpy_refuse(dest: &mut c_char) {
    *dest = 0;
}

pub fn system_info_copy<D: OutBytes + ?Sized>(out: &mut D) -> bool {
    if out.out_len() == 0 {
        return false;
    }
    copy_truncated(out, contracts::version::VERSION_FULL.as_bytes());
    true
}

pub fn user_name_len(size: i32) -> i32 {
    size.min(game_data::caps::USER_NAME_CAP)
}

pub fn subscribe_ugc_allowed(auto_install_mods: bool) -> bool {
    auto_install_mods
}

pub fn idle_update_runs(mode: Option<&[u8]>) -> bool {
    mode == Some(game_data::netproto::session_mode::CAMPAIGN.to_bytes())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PatchWrite {
    pub name: &'static str,
    pub at: usize,
    pub protect_at: usize,
    pub protect_len: usize,
    pub bytes: &'static [u8],
    pub around: Around,
}

pub fn memory_patch_writes<'a>(
    game: &'a Game,
    patches: &'a [BytePatch],
) -> impl Iterator<Item = PatchWrite> + 'a {
    patches.iter().map(|p| PatchWrite {
        name: p.name,
        at: game.addr(p.write_at),
        protect_at: game.addr(p.protect_at),
        protect_len: p.protect_len,
        bytes: p.bytes,
        around: p.around,
    })
}

/// Writes a patch only where the code around it is the game's own, then reads it back.
pub fn apply_patch(w: &PatchWrite, mem: &impl Memory, write: impl FnOnce(&PatchWrite)) -> bool {
    if !w.around.matches(mem, w.at, w.bytes.len()) {
        return false;
    }
    write(w);
    let mut now = vec![0u8; w.bytes.len()];
    mem.read(w.at, &mut now).is_ok() && now == w.bytes
}

pub fn apply_memory_patches(done: impl FnMut(&'static str, bool)) {
    #[cfg(windows)]
    sys::apply_memory_patches(done);
    #[cfg(not(windows))]
    let _ = done;
}

pub type BuildTitleFn = unsafe extern "system" fn() -> *const c_char;
pub type SystemInfoFn = unsafe extern "system" fn(i32, i32, *mut c_char, i32) -> u8;
pub type QmemcpyFn = unsafe extern "system" fn(*mut c_char, *mut c_char, i64) -> i64;
pub type CharacterIndexFn = unsafe extern "system" fn(i64, i32, i32) -> f32;
pub type ReplaceDirectiveFn =
    unsafe extern "system" fn(i32, *const c_char, *mut c_char) -> *const c_char;
pub type DoModelStringFn =
    unsafe extern "system" fn(i32, *mut c_char, *const c_char, *mut c_char, u32) -> u8;
pub type ModelPathFn = unsafe extern "system" fn(i64, *const c_char) -> i32;
pub type AllocateNodeFn = unsafe extern "system" fn(i32, *const c_char, u8) -> i32;
pub type ConPrintTextFn =
    unsafe extern "system" fn(i32, i32, *const c_char, i32, i32, c_char, i32) -> c_char;
pub type CountTextLinesFn =
    unsafe extern "system" fn(i32, *const c_char, *mut c_char, f32, f32, f32) -> u32;
pub type ExecLuaCmdFn = unsafe extern "system" fn();
pub type UserGetNameFn = unsafe extern "system" fn(i32, *mut c_char, i32) -> u8;
pub type SubscribeUgcFn = unsafe extern "system" fn(i64) -> u8;
pub type BrowserOpenFn = unsafe extern "system" fn(i64) -> c_char;

macro_rules! hooks {
    ($( $stat:ident: $ty:ty = $name:literal, $addr:ident $(, $prot:ident)?; )*) => {
        $( pub static $stat: Hook<$ty> =
            Hook::new($name, game_data::addr::$addr)$(.$prot())?; )*
    };
}

hooks! {
    BUILD_TITLE: BuildTitleFn = "hkCOD_GetBuildTitle", COD_GET_BUILD_TITLE;
    SYSTEM_INFO: SystemInfoFn = "hkLive_SystemInfo", LIVE_SYSTEM_INFO;
    QMEMCPY: QmemcpyFn = "hkqmemcpy", QMEMCPY, protective;
    CHARACTER_INDEX: CharacterIndexFn = "hkflsomeWeirdCharacterIndex", FL_SOME_WEIRD_CHARACTER_INDEX, protective;
    REPLACE_DIRECTIVE: ReplaceDirectiveFn =
        "hkSEH_ReplaceDirectiveInStringWithBinding", SEH_REPLACE_DIRECTIVE_IN_STRING_WITH_BINDING, protective;
    DO_MODEL_STRING: DoModelStringFn = "hkUI_DoModelStringReplacement", UI_DO_MODEL_STRING_REPLACEMENT, protective;
    CON_PRINT_TEXT: ConPrintTextFn = "hkCon_PrintText", CON_PRINT_TEXT, protective;
    COUNT_TEXT_LINES: CountTextLinesFn = "hkUI_CountTextLines", UI_COUNT_TEXT_LINES, protective;
    GET_MODEL_FROM_PATH_0: ModelPathFn = "hkUI_Model_GetModelFromPath_0", UI_MODEL_GET_MODEL_FROM_PATH_0, protective;
    GET_MODEL_FROM_PATH: ModelPathFn = "hkUI_Model_GetModelFromPath", UI_MODEL_GET_MODEL_FROM_PATH, protective;
    CREATE_MODEL_FROM_PATH: ModelPathFn = "hkUI_Model_CreateModelFromPath", UI_MODEL_CREATE_MODEL_FROM_PATH, protective;
    ALLOCATE_NODE: AllocateNodeFn = "hkUI_Model_AllocateNode", UI_MODEL_ALLOCATE_NODE, protective;
    EXEC_LUA_CMD: ExecLuaCmdFn = "hkExecLuaCMD", EXEC_LUA_CMD, protective;
    USER_GET_NAME: UserGetNameFn = "hkLive_UserGetName", LIVE_USER_GET_NAME;
    SUBSCRIBE_UGC: SubscribeUgcFn = "hkMods_SubscribeUGC", MODS_SUBSCRIBE_UGC, protective;
    BROWSER_OPEN: BrowserOpenFn = "hkUI_BrowserOpen", UI_BROWSER_OPEN, protective;
}

// STEAM-014: A server running Lua commands on your PC.
pub unsafe extern "system" fn hk_exec_lua_cmd() {
    #[cfg(windows)]
    report_refused(
        &activity::STEAM_014,
        "ExecLuaCMD",
        &crate::protections::LiveTelemetry,
    );
}

// STEAM-015: A server opening your browser.
pub unsafe extern "system" fn hk_browser_open(_a1: i64) -> c_char {
    #[cfg(windows)]
    report_refused(
        &activity::STEAM_015,
        "browser open",
        &crate::protections::LiveTelemetry,
    );
    0
}

#[cfg(windows)]
pub use sys::{
    hk_allocate_node, hk_build_title, hk_character_index, hk_con_print_text, hk_count_text_lines,
    hk_create_model_from_path, hk_do_model_string, hk_get_model_from_path,
    hk_get_model_from_path_0, hk_qmemcpy, hk_replace_directive, hk_subscribe_ugc, hk_system_info,
    hk_user_get_name, set_idle_update_fn,
};

#[cfg(windows)]
#[allow(clippy::missing_safety_doc)]
mod sys;

#[cfg(test)]
mod tests;
