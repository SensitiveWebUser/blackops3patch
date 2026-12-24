// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use game_data::caps::{KEY_BINDING_NAME_BUF, TEXT_BUTTON_NAME_BUF};

use super::{INPUT_CAP, WrappedTextClass, report_directive, report_model_string};
use crate::protections::Telemetry;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Directive {
    Reject,
    Forward { len: usize },
}

pub fn replace_directive_changed(translated: &[u8], out: &mut [u8]) -> (Directive, bool) {
    let len = strlen(translated);
    if len >= INPUT_CAP || out.len() <= len {
        return (Directive::Reject, false);
    }
    let (Some(dst), Some(src)) = (out.get_mut(..len), translated.get(..len)) else {
        return (Directive::Reject, false);
    };
    dst.copy_from_slice(src);
    set(out, len, 0);
    let mut changed = false;
    if let Some(buf) = out.get_mut(..len) {
        changed |= escape_pass(buf);
        changed |= brace_pass(buf);
    }
    (Directive::Forward { len }, changed)
}

/// Neutralises each `^` escape that would send one of the game's text readers past the end of the
/// text or of its button-name buffer. Carets stay: each may close a button for some reader.
pub(super) fn escape_pass(buf: &mut [u8]) -> bool {
    let mut changed = false;
    let mut in_step = true;
    let mut i = 0usize;
    while i < buf.len() {
        let next = i.wrapping_add(1);
        let mut step = 1usize;
        if at(buf, i) == b'^' {
            match escape_end(buf, next) {
                None if next < buf.len() => {
                    changed = true;
                    set(buf, next, b'.');
                    step = 2;
                }
                Some(end) if in_step && at(buf, next) == b'B' => step = end.wrapping_sub(i),
                Some(end) => {
                    in_step &=
                        (next..end).all(|j| at(buf, j) != b'^' && whole_char(buf, j) == Some(true));
                }
                None => {}
            }
        } else if let Some(whole) = whole_char(buf, i) {
            in_step &= whole;
        } else {
            changed = true;
            set(buf, i, b'.');
        }
        i = i.wrapping_add(step);
    }
    changed
}

pub fn clean_wrapped_text(text: &[u8], class: WrappedTextClass) -> Option<Vec<u8>> {
    if !text.iter().any(|&c| c == b'^' || !c.is_ascii()) {
        return None;
    }
    let mut copy = text.to_vec();
    let mut changed = false;
    if class == WrappedTextClass::Console {
        changed |= icon_pass(&mut copy);
    }
    changed |= escape_pass(&mut copy);
    copy.push(0);
    changed.then_some(copy)
}

/// The console reads an icon's name length as signed, knows no button, and may take any `^` as an
/// opener: every `^H` and `^I` must hold a name of at most 127 bytes that fits, every character fit.
fn icon_pass(buf: &mut [u8]) -> bool {
    let mut changed = false;
    for i in 0..buf.len() {
        let letter = i.wrapping_add(1);
        let icon = at(buf, i) == b'^' && matches!(at(buf, letter), b'H' | b'I');
        let bad = if icon {
            let len = at(buf, letter.wrapping_add(3));
            (i8::try_from(len).is_err() || escape_end(buf, letter).is_none()).then_some(letter)
        } else {
            whole_char(buf, i).is_none().then_some(i)
        };
        if let Some(bad) = bad {
            changed = true;
            set(buf, bad, b'.');
        }
    }
    changed
}

fn escape_end(buf: &[u8], letter: usize) -> Option<usize> {
    let end = match at(buf, letter) {
        b'B' => {
            let name = letter.wrapping_add(1);
            let close = find_byte(buf, name, b'^')?;
            if close.wrapping_sub(name) >= TEXT_BUTTON_NAME_BUF {
                return None;
            }
            close.wrapping_add(1)
        }
        b'A' => letter.wrapping_add(2),
        b'H' | b'I' => {
            let len = letter.wrapping_add(3);
            len.wrapping_add(1)
                .wrapping_add(usize::from(*buf.get(len)?))
        }
        _ => letter.wrapping_add(1),
    };
    (end <= buf.len()).then_some(end)
}

fn whole_char(buf: &[u8], i: usize) -> Option<bool> {
    let width = match at(buf, i).leading_ones() {
        2 => 2,
        3 => 3,
        _ => 1,
    };
    let rest = buf.get(i.wrapping_add(1)..i.wrapping_add(width))?;
    Some(rest.iter().all(|b| b.leading_ones() == 1))
}

/// An unterminated `[{` binding, or one whose `}]` is [`KEY_BINDING_NAME_BUF`]+ bytes on, loses
/// its opening pair.
/// The first `}]` is cached (the pass never moves one), avoiding a quadratic rescan.
pub(super) fn brace_pass(buf: &mut [u8]) -> bool {
    let mut changed = false;
    let mut close: Option<Option<usize>> = None;
    let mut token = find(buf, 0, b"[{");
    while let Some(t) = token {
        let after = t.wrapping_add(2);
        let first_close = match close {
            Some(Some(c)) if c >= after => Some(c),
            Some(None) => None,
            _ => {
                let c = find(buf, after, b"}]");
                close = Some(c);
                c
            }
        };
        let close_ok = first_close.is_some_and(|e| e.wrapping_sub(t) < KEY_BINDING_NAME_BUF);
        if !close_ok {
            changed = true;
            set(buf, t, b'.');
            set(buf, t.wrapping_add(1), b'.');
        }
        token = find(buf, after, b"[{");
    }
    changed
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModelString {
    Forward { len: usize },
    Replaced { len: usize },
}

/// Copies `source` into `input` (truncating), then neutralises every `$(` with no later `)`.
pub fn model_string_replacement(source: &[u8], input: &mut [u8; INPUT_CAP]) -> ModelString {
    let len = strlen(source).min(INPUT_CAP.wrapping_sub(1));
    if let (Some(dst), Some(src)) = (input.get_mut(..len), source.get(..len)) {
        dst.copy_from_slice(src);
    }
    set(input, len, 0);
    let mut replaced = false;
    if let Some(buf) = input.get_mut(..len) {
        let last_close = buf.iter().rposition(|&c| c == b')');
        let max = buf.len();
        let mut i = 0usize;
        while i < max {
            if at(buf, i) == b'$' && i.wrapping_add(1) < max && at(buf, i.wrapping_add(1)) == b'(' {
                let from = i.wrapping_add(2);
                let close = match last_close {
                    Some(last) if last >= from => find_byte(buf, from, b')'),
                    _ => None,
                };
                match close {
                    Some(j) => i = j,
                    None => {
                        replaced = true;
                        set(buf, i, b'.');
                        set(buf, i.wrapping_add(1), b'.');
                        i = i.wrapping_add(1);
                    }
                }
            }
            i = i.wrapping_add(1);
        }
    }
    if replaced {
        ModelString::Replaced { len }
    } else {
        ModelString::Forward { len }
    }
}

pub trait TextCall {
    fn original(&mut self, input: &[u8]) -> bool;
    fn fill(&mut self, text: &[u8]);
    fn filled(&mut self) -> &mut [u8];
}

pub fn replace_directive_text(
    translated: &[u8],
    call: &mut impl TextCall,
    t: &impl Telemetry,
) -> bool {
    let mut input = [0u8; INPUT_CAP];
    let (directive, mut changed) = replace_directive_changed(translated, &mut input);
    let done = directive != Directive::Reject && call.original(&input);
    if done {
        changed |= escape_pass(call.filled());
    }
    report_directive(directive, changed, t);
    done
}

/// The whole model-string hook: true when the buffer holds the text to draw. On false the game
/// draws its own source text, so a broken source is replaced even with nothing to expand.
pub fn model_string_text(source: &[u8], call: &mut impl TextCall, t: &impl Telemetry) -> bool {
    let mut input = [0u8; INPUT_CAP];
    let m = model_string_replacement(source, &mut input);
    let (len, replaced) = match m {
        ModelString::Forward { len } => (len, false),
        ModelString::Replaced { len } => (len, true),
    };
    let mut done = !replaced && call.original(&input);
    let mut broken = false;
    if !done {
        let text = input.get_mut(..len).unwrap_or_default();
        broken = if source.len() > len {
            escape_pass(&mut source.to_vec())
        } else {
            escape_pass(text)
        };
        if broken || replaced {
            call.fill(text);
            done = true;
        }
    }
    if done {
        broken |= escape_pass(call.filled());
    }
    report_model_string(m, broken, t);
    done
}

pub trait OutBytes {
    fn out_len(&self) -> usize;
    fn put(&mut self, i: usize, v: u8);
}

impl OutBytes for [u8] {
    fn out_len(&self) -> usize {
        self.len()
    }
    fn put(&mut self, i: usize, v: u8) {
        set(self, i, v);
    }
}

impl OutBytes for [core::mem::MaybeUninit<u8>] {
    fn out_len(&self) -> usize {
        self.len()
    }
    fn put(&mut self, i: usize, v: u8) {
        if let Some(b) = self.get_mut(i) {
            b.write(v);
        }
    }
}

pub fn copy_truncated<D: OutBytes + ?Sized>(dest: &mut D, src: &[u8]) -> usize {
    let Some(room) = dest.out_len().checked_sub(1) else {
        return 0;
    };
    let n = strlen(src).min(room);
    for (i, &b) in src.iter().take(n).enumerate() {
        dest.put(i, b);
    }
    dest.put(n, 0);
    n
}

pub(super) fn strlen(s: &[u8]) -> usize {
    CStr::from_bytes_until_nul(s).map_or(s.len(), CStr::count_bytes)
}

pub(super) fn at(buf: &[u8], i: usize) -> u8 {
    buf.get(i).copied().unwrap_or(0)
}

pub(super) fn set(buf: &mut [u8], i: usize, v: u8) {
    if let Some(b) = buf.get_mut(i) {
        *b = v;
    }
}

pub(super) fn find(buf: &[u8], from: usize, pat: &[u8; 2]) -> Option<usize> {
    buf.get(from..)?
        .windows(2)
        .position(|w| w == pat)
        .map(|p| p.wrapping_add(from))
}

pub(super) fn find_byte(buf: &[u8], from: usize, b: u8) -> Option<usize> {
    buf.get(from..)?
        .iter()
        .position(|&c| c == b)
        .map(|p| p.wrapping_add(from))
}
