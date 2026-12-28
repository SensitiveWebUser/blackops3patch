// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::{CStr, c_char};
use core::sync::atomic::Ordering;

use game_data::{MemoryExt, addr};

use super::*;
use crate::hooks::game_fn;
use crate::protections::LiveTelemetry;

fn b(v: bool) -> u8 {
    u8::from(v)
}

/// # Safety
/// `p` is null or a NUL-terminated string the game handed us.
unsafe fn c_bytes<'a>(p: *const c_char) -> Option<&'a [u8]> {
    if p.is_null() {
        return None;
    }
    // SAFETY: forwarded from this function's contract.
    Some(unsafe { CStr::from_ptr(p) }.to_bytes())
}

pub unsafe extern "system" fn hk_build_title() -> *const c_char {
    WINDOW_TEXT.as_ptr()
}

// STEAM-016: Version text that overflows its buffer.
pub unsafe extern "system" fn hk_system_info(
    ctrl: i32,
    info_type: i32,
    out: *mut c_char,
    out_len: i32,
) -> u8 {
    if info_type != game_data::live::system_info::VERSION {
        return match SYSTEM_INFO.original() {
            // SAFETY: trampoline call with the game's own arguments.
            Some(original) => unsafe { original(ctrl, info_type, out, out_len) },
            None => 0,
        };
    }
    let Ok(len) = usize::try_from(out_len) else {
        return 0;
    };
    if out.is_null() || len == 0 {
        report_system_info(0, &LiveTelemetry);
        return 0;
    }
    report_system_info(len, &LiveTelemetry);
    // SAFETY: the game's writable `out_len`-byte buffer, possibly uninitialised: write-only.
    let buf =
        unsafe { core::slice::from_raw_parts_mut(out.cast::<core::mem::MaybeUninit<u8>>(), len) };
    b(system_info_copy(buf))
}

// STEAM-012: A negative or huge size reaching a memory copy.
pub unsafe extern "system" fn hk_qmemcpy(dest: *mut c_char, src: *mut c_char, size: i64) -> i64 {
    let action = qmemcpy_action(size, dest.is_null());
    report_qmemcpy(action != QmemcpyAction::Forward, &LiveTelemetry);
    match action {
        QmemcpyAction::Forward => match QMEMCPY.original() {
            // SAFETY: trampoline call with the game's own arguments, the size's full width included.
            Some(original) => unsafe { original(dest, src, size) },
            None => 0,
        },
        QmemcpyAction::Refuse => {
            // SAFETY: `dest` is the game's non-null, writable buffer; the source is never touched.
            qmemcpy_refuse(unsafe { &mut *dest });
            0
        }
        QmemcpyAction::Fault => {
            crate::mem::raise_access_violation("qmemcpy: negative size with a null destination")
        }
    }
}

// STEAM-011: Character index outside its table.
pub unsafe extern "system" fn hk_character_index(a1: i64, a2: i32, a3: i32) -> f32 {
    let decision = character_index(
        usize::try_from(a1.cast_unsigned()).unwrap_or(0),
        a2,
        crate::mem::is_bad_read_ptr,
        &crate::mem::ProbedMemory,
    );
    report_character_index(decision, &LiveTelemetry);
    match (decision, CHARACTER_INDEX.original()) {
        // SAFETY: trampoline call with the game's own arguments.
        (CharacterIndex::CallOriginal, Some(original)) => unsafe { original(a1, a2, a3) },
        _ => CHARACTER_INDEX_REJECT,
    }
}

struct GameText<F> {
    run: F,
    out: *mut c_char,
    cap: usize,
}

impl<F: FnMut(*const c_char) -> bool> TextCall for GameText<F> {
    fn original(&mut self, input: &[u8]) -> bool {
        (self.run)(input.as_ptr().cast())
    }

    fn fill(&mut self, text: &[u8]) {
        let out = self.out.cast::<core::mem::MaybeUninit<u8>>();
        // SAFETY: the game's writable `cap`-byte buffer, possibly uninitialised: write-only.
        copy_truncated(
            unsafe { core::slice::from_raw_parts_mut(out, self.cap) },
            text,
        );
    }

    fn filled(&mut self) -> &mut [u8] {
        let out = self.out.cast::<u8>();
        let mut len = 0usize;
        // SAFETY: called on a filled buffer: every byte up to its NUL is initialised and in bounds.
        while len < self.cap && unsafe { out.add(len).read() } != 0 {
            len = len.wrapping_add(1);
        }
        // SAFETY: the `len` bytes just read, which only the hook uses until it returns.
        unsafe { core::slice::from_raw_parts_mut(out, len) }
    }
}

// STEAM-007: Broken, missing or over-long on-screen text.
pub unsafe extern "system" fn hk_replace_directive(
    lc: i32,
    translated: *const c_char,
    final_string: *mut c_char,
) -> *const c_char {
    // SAFETY: the game's string or null.
    let src = unsafe { c_bytes(translated) }.unwrap_or_default();
    let mut result = core::ptr::null();
    let run = |input: *const c_char| {
        if let (false, Some(original)) = (final_string.is_null(), REPLACE_DIRECTIVE.original()) {
            // SAFETY: trampoline call; `input` is NUL-terminated and outlives the call.
            result = unsafe { original(lc, input, final_string) };
        }
        !result.is_null()
    };
    let mut call = GameText {
        run,
        out: final_string,
        cap: INPUT_CAP,
    };
    replace_directive_text(src, &mut call, &LiveTelemetry);
    result
}

// STEAM-008: Broken, missing or over-long menu model text.
pub unsafe extern "system" fn hk_do_model_string(
    ctrl: i32,
    elem: *mut c_char,
    source: *const c_char,
    dest: *mut c_char,
    dest_size: u32,
) -> u8 {
    if dest.is_null() || dest_size == 0 {
        return 0;
    }
    // SAFETY: the game's string or null.
    let src = unsafe { c_bytes(source) }.unwrap_or_default();
    let run = |input: *const c_char| match DO_MODEL_STRING.original() {
        // SAFETY: trampoline call; `input` is NUL-terminated and outlives the call.
        Some(original) => unsafe { original(ctrl, elem, input, dest, dest_size) != 0 },
        None => false,
    };
    let mut call = GameText {
        run,
        out: dest,
        cap: dest_size as usize,
    };
    b(model_string_text(src, &mut call, &LiveTelemetry))
}

/// # Safety
/// `text` is null or the game's NUL-terminated string.
unsafe fn with_clean_text<R>(
    text: *const c_char,
    class: WrappedTextClass,
    original: impl FnOnce(*const c_char) -> R,
) -> R {
    // SAFETY: forwarded.
    let clean = unsafe { c_bytes(text) }.and_then(|t| clean_wrapped_text(t, class));
    report_wrapped_text(class, clean.is_some(), &LiveTelemetry);
    original(clean.as_ref().map_or(text, |c| c.as_ptr().cast()))
}

// STEAM-041: Broken text codes that hang or crash the text reader.
pub unsafe extern "system" fn hk_con_print_text(
    lc: i32,
    channel: i32,
    text: *const c_char,
    a4: i32,
    width: i32,
    color: c_char,
    flags: i32,
) -> c_char {
    let Some(original) = CON_PRINT_TEXT.original() else {
        return color;
    };
    // SAFETY: the game's string; the original copies what it prints before it returns.
    unsafe {
        with_clean_text(text, WrappedTextClass::Console, |text| {
            original(lc, channel, text, a4, width, color, flags)
        })
    }
}

// STEAM-041: Broken text codes that hang or crash the text reader.
pub unsafe extern "system" fn hk_count_text_lines(
    lc: i32,
    text: *const c_char,
    font: *mut c_char,
    width: f32,
    scale: f32,
    a6: f32,
) -> u32 {
    let Some(original) = COUNT_TEXT_LINES.original() else {
        return 1;
    };
    // SAFETY: the game's string or null; the original only counts and keeps no pointer to it.
    unsafe {
        with_clean_text(text, WrappedTextClass::CountedLines, |text| {
            original(lc, text, font, width, scale, a6)
        })
    }
}

/// # Safety
/// `path` is null or the game's NUL-terminated string.
unsafe fn model_path(hook: &Hook<ModelPathFn>, parent: i64, path: *const c_char) -> i32 {
    // SAFETY: forwarded.
    let Some(bytes) = (unsafe { c_bytes(path) }) else {
        return 0;
    };
    let allowed = model_path_allowed(bytes);
    report_model_path(allowed, &LiveTelemetry);
    if !allowed {
        return 0;
    }
    match hook.original() {
        // SAFETY: trampoline call with the game's own arguments.
        Some(original) => unsafe { original(parent, path) },
        None => 0,
    }
}

pub unsafe extern "system" fn hk_get_model_from_path_0(parent: i64, path: *const c_char) -> i32 {
    // SAFETY: the game's arguments.
    unsafe { model_path(&GET_MODEL_FROM_PATH_0, parent, path) }
}

pub unsafe extern "system" fn hk_get_model_from_path(parent: i64, path: *const c_char) -> i32 {
    // SAFETY: the game's arguments.
    unsafe { model_path(&GET_MODEL_FROM_PATH, parent, path) }
}

pub unsafe extern "system" fn hk_create_model_from_path(parent: i64, path: *const c_char) -> i32 {
    // SAFETY: the game's arguments.
    unsafe { model_path(&CREATE_MODEL_FROM_PATH, parent, path) }
}

// STEAM-010: Reads past the menu node pool.
pub unsafe extern "system" fn hk_allocate_node(
    ancestor: i32,
    path: *const c_char,
    persistent: u8,
) -> i32 {
    // SAFETY: the game's string or null.
    let bytes = unsafe { c_bytes(path) };
    let free_head = || {
        let Some(game) = crate::state::GAME.get() else {
            return 0;
        };
        // SAFETY: a u16 global inside the game image, read directly.
        let mem = unsafe { crate::mem::DirectMemory::trusting() };
        mem.u16(game.addr(addr::UI_MODEL_FREE_HEAD)).unwrap_or(0)
    };
    let v = allocate_node_verdict(bytes, free_head);
    report_allocate_node(v, &LiveTelemetry);
    if v != Verdict::Passed {
        return 0;
    }
    match ALLOCATE_NODE.original() {
        // SAFETY: trampoline call with the game's own arguments.
        Some(original) => unsafe { original(ancestor, path, persistent) },
        None => 0,
    }
}

/// Bypasses the original: `Memset` then `Live_Base_UserGetName`, capped as the original caps it.
/// No null check on `buf` (the game's functions handle it). The split-screen suffix is not added.
pub unsafe extern "system" fn hk_user_get_name(_ctrl: i32, buf: *mut c_char, size: i32) -> u8 {
    type MemsetFn = unsafe extern "system" fn(*mut c_char, i64, u64) -> i32;
    type BaseUserGetNameFn = unsafe extern "system" fn(*mut u8, i32, c_char) -> u8;
    // SAFETY: these signatures match, and neither function is hooked.
    let (memset, base) = unsafe {
        (
            game_fn::<MemsetFn>(addr::MEMSET),
            game_fn::<BaseUserGetNameFn>(addr::LIVE_BASE_USER_GET_NAME),
        )
    };
    if let (Some(memset), Some(base)) = (memset, base) {
        // SAFETY: the game's buffer and size, passed on (size sign-extended).
        unsafe {
            memset(buf, 0, i64::from(size).cast_unsigned());
            base(
                buf.cast(),
                user_name_len(size),
                game_data::live::USER_NAME_ASCII_ONLY.cast_signed(),
            );
        }
    }
    1
}

// STEAM-013: A server subscribing you to Workshop items.
pub unsafe extern "system" fn hk_subscribe_ugc(a1: i64) -> u8 {
    let on = crate::state::SETTINGS
        .auto_install_mods
        .load(Ordering::Relaxed);
    let allowed = subscribe_ugc_allowed(on);
    report_subscribe_ugc(allowed, &LiveTelemetry);
    if !allowed {
        return 0;
    }
    match SUBSCRIBE_UGC.original() {
        // SAFETY: trampoline call with the game's own argument.
        Some(original) => unsafe { original(a1) },
        None => 0,
    }
}

pub unsafe extern "system" fn cl_switch_state_idle_update(sw: i64) -> i32 {
    type ModeNameFn = unsafe extern "system" fn() -> *const c_char;
    type IdleUpdateFn = unsafe extern "system" fn(i64) -> i32;
    // SAFETY: Com_SessionMode_GetModeName takes nothing and returns a C string or null.
    let Some(mode_name) = (unsafe { game_fn::<ModeNameFn>(addr::COM_SESSION_MODE_GET_MODE_NAME) })
    else {
        return 0;
    };
    // SAFETY: the game's mode name, NUL-terminated or null.
    let mode = unsafe { c_bytes(mode_name()) };
    if !idle_update_runs(mode) {
        return 0;
    }
    // SAFETY: only a data pointer to it was replaced, so the raw address is unhooked.
    match unsafe { game_fn::<IdleUpdateFn>(addr::CL_SWITCH_STATE_IDLE_UPDATE) } {
        // SAFETY: the game's own argument.
        Some(f) => unsafe { f(sw) },
        None => 0,
    }
}

pub fn set_idle_update_fn() {
    let Some(game) = crate::state::GAME.get() else {
        return;
    };
    let slot = game.addr(addr::UPDATE_PRELOAD_IDLE_FN) as *mut usize;
    // SAFETY: a writable function-pointer global in the game's data section.
    unsafe { slot.write_unaligned(cl_switch_state_idle_update as *const () as usize) };
}

pub fn apply_memory_patches(mut done: impl FnMut(&'static str, bool)) {
    let Some(game) = crate::state::GAME.get() else {
        return;
    };
    for w in memory_patch_writes(game, game_data::patches::MEMORY_PATCHES) {
        let ok = apply_patch(&w, &crate::mem::ProbedMemory, |w| {
            // SAFETY: a code site inside the game image; the code around it was just checked.
            unsafe {
                crate::mem::patch_bytes_ignoring_protect(w.at, w.protect_at, w.protect_len, w.bytes)
            };
        });
        if !ok {
            logging::warn!("install: byte patch {} not applied", w.name);
        }
        done(w.name, ok);
    }
}
