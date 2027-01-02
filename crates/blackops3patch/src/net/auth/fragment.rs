// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::Cell;
use core::ffi::{c_char, c_void};
use std::thread::LocalKey;

use game_data::caps::{FRAG_CAP_STOCK, LOBBY_TRANSPORT_CAP};
use game_data::layout::MsgT;
use netauth::addrbook::{AdrKey, Source};
use netauth::geometry::{CompactError, compact, expand};
use netauth::limits::{ASSEMBLE_SCRATCH, FRAG_CAP_KEYED, FRAG_MAX_COUNT, TRAILER};
use netauth_engine::adr::{NETADR_LEN, adr_key, is_loopback, transport_of};

use super::AuthMode;
use super::datagram::OOB_MARKER;
use super::sender::{self, Sender};
use crate::hooks::Hook;
use crate::net::scratch::{Lent, Scratch, lend};
use crate::net::steam_id::is_individual_xuid;

const _: () = assert!(FRAG_CAP_KEYED + (FRAG_MAX_COUNT - 1) * TRAILER <= FRAG_CAP_STOCK);
const _: () = assert!(LOBBY_TRANSPORT_CAP <= FRAG_CAP_KEYED);

pub trait FragEnv {
    fn now_ms(&self) -> u64;
    fn flush(&self, now_ms: u64);
    fn is_member(&self, xuid: u64) -> bool;
    fn joining(&self, key: u64, now_ms: u64);
    fn note_over_cap(&self);
    fn note_fragment_size(&self, n: usize);
}

#[allow(clippy::too_many_arguments)]
pub fn send_hook<'d>(
    env: &impl FragEnv,
    mode: AuthMode,
    key: u64,
    len: i64,
    to: impl FnOnce() -> Option<[u8; NETADR_LEN]>,
    data: impl FnOnce(usize) -> Option<&'d [u8]>,
    stock: impl FnOnce(&[u8; NETADR_LEN]) -> bool,
    pass: impl FnOnce() -> u32,
    send: impl FnOnce(&[u8], i64) -> u32,
) -> u32 {
    if mode != AuthMode::Ready {
        return pass();
    }
    let now_ms = env.now_ms();
    env.flush(now_ms);
    let adr = to().unwrap_or([0u8; NETADR_LEN]);
    let join = super::resolve::take_join_lobby_write();
    if join {
        super::dedicated::on_join_lobby_send(&adr, now_ms);
    }
    let host_named = join || super::resolve::take_join_member_info_write();
    if stock(&adr) {
        return pass();
    }
    if join {
        env.joining(key, now_ms);
    }
    let n = match usize::try_from(len) {
        Ok(n) if n <= FRAG_CAP_KEYED => n,
        _ => {
            env.note_over_cap();
            return 0;
        }
    };
    env.note_fragment_size(n);
    let src = match data(n) {
        None if n == 0 => Some(&[][..]),
        d => d,
    };
    with_scratch(&SEND_SCRATCH, |scratch| {
        on_fragment_send(
            key,
            &adr,
            src,
            scratch,
            |a, x| learn_endpoint(a, x, now_ms),
            |x| !host_named && known_xuid(env, x),
            pass,
            send,
        )
    })
    .unwrap_or(0)
}

#[allow(clippy::too_many_arguments)]
pub fn on_fragment_send(
    key: u64,
    adr: &[u8; NETADR_LEN],
    data: Option<&[u8]>,
    scratch: &mut [u8; FRAG_CAP_STOCK],
    learn: impl FnOnce(AdrKey, u64),
    known_xuid: impl Fn(u64) -> bool,
    pass: impl FnOnce() -> u32,
    send: impl FnOnce(&[u8], i64) -> u32,
) -> u32 {
    let Some(src) = data.filter(|d| d.len() <= FRAG_CAP_KEYED) else {
        return 0;
    };
    if known_xuid(key)
        && let Some(a) = adr_key(adr)
    {
        learn(a, key);
    }
    if src.is_empty() {
        return pass();
    }
    let spaced =
        expand(src, scratch).and_then(|e| Some((scratch.get(..e)?, i64::try_from(e).ok()?)));
    match spaced {
        Some((s, e)) => send(s, e),
        None => 0,
    }
}

#[allow(clippy::cast_possible_truncation)]
const SCRATCH_MAXSIZE: u32 = ASSEMBLE_SCRATCH as u32;
const _: () = assert!(SCRATCH_MAXSIZE as usize == ASSEMBLE_SCRATCH);

const SERVER_CHANNEL: i32 = 1;

const REFUSED_COMMANDS_MAX: usize = 16;

// NET-045: Forged traffic, password guessing and players posing as others.
pub fn refused_command(channel: i32, loopback: bool, text: &[u8]) -> bool {
    channel == SERVER_CHANNEL && !loopback && text.starts_with(&OOB_MARKER)
}

/// Who sent a completed transfer. The receive hook must already have matched `src` to the peer.
pub fn assembled_sender(from: Option<[u8; NETADR_LEN]>, src: Option<u64>) -> Sender {
    match (from, src) {
        (Some(a), _) if is_loopback(&a) => Sender::Local,
        (Some(a), Some(id)) if transport_of(&a).is_some() && is_individual_xuid(id) => {
            Sender::Peer(id)
        }
        _ => Sender::Unknown,
    }
}

/// Returns 0 or 1; with no `msg`, the original's own value. `buffer` is where a message's bytes go,
/// `from` and `src` the source address and sender ID of the transfer just completed. Skips refused
/// commands and sets this thread's sender on every return.
#[allow(clippy::too_many_arguments)]
pub fn assemble_hook<'b>(
    mode: AuthMode,
    channel: i32,
    msg: Option<&mut MsgT>,
    mut original: impl FnMut(*mut MsgT) -> u32,
    buffer: impl Fn(&MsgT) -> Option<&'b mut [u8]>,
    from: impl Fn() -> Option<[u8; NETADR_LEN]>,
    src: impl Fn() -> Option<u64>,
    refused: impl Fn(),
) -> u32 {
    sender::set(Sender::Unknown);
    let Some(msg) = msg else {
        return original(core::ptr::null_mut());
    };
    let mut run = |m: &mut MsgT| super::original_bool(original(core::ptr::from_mut(m)));
    let asked = *msg;
    for _ in 0..REFUSED_COMMANDS_MAX {
        let found = with_scratch(&ASSEMBLE_BUF, |scratch| {
            if mode.refuses_remote() {
                return assemble_local_only(msg, scratch, &mut run, &buffer, &from);
            }
            on_fragment_assemble_from(msg, scratch, &mut run, &buffer, || {
                from().is_some_and(|a| super::dedicated::exempt_raw(&a))
            })
        });
        if found != Some(true) {
            return 0;
        }
        let who = assembled_sender(from(), src());
        let text = buffer(msg).and_then(|b| b.get(..usize::try_from(msg.cursize).ok()?));
        if !refused_command(channel, who == Sender::Local, text.unwrap_or_default()) {
            sender::set(who);
            return 1;
        }
        refused();
        *msg = asked;
    }
    0
}

pub fn on_fragment_assemble_from<'b>(
    out: &mut MsgT,
    scratch: &mut [u8; ASSEMBLE_SCRATCH],
    original: impl FnOnce(&mut MsgT) -> bool,
    buffer: impl FnOnce(&MsgT) -> Option<&'b mut [u8]>,
    stock_source: impl FnOnce() -> bool,
) -> bool {
    if out.data == 0 {
        return original(out);
    }
    assemble_via(out, scratch, original, buffer, |src, e, dst| {
        if stock_source() {
            copy_unspaced(src, e, dst)
        } else {
            compact(src, e, dst)
        }
    })
}

/// The assembler while remote traffic is refused: delivers loopback messages only.
/// Must check the source itself, never rely on the receive hook.
pub fn assemble_local_only<'b>(
    out: &mut MsgT,
    scratch: &mut [u8; ASSEMBLE_SCRATCH],
    original: impl FnOnce(&mut MsgT) -> bool,
    buffer: impl FnOnce(&MsgT) -> Option<&'b mut [u8]>,
    from: impl FnOnce() -> Option<[u8; NETADR_LEN]>,
) -> bool {
    if out.data == 0 {
        return false;
    }
    assemble_via(out, scratch, original, buffer, |src, e, dst| {
        if from().is_some_and(|a| is_loopback(&a)) {
            copy_unspaced(src, e, dst)
        } else {
            Err(CompactError::Malformed)
        }
    })
}

fn copy_unspaced(scratch: &[u8], e: usize, dst: &mut [u8]) -> Result<usize, CompactError> {
    let (Some(src), Some(d)) = (scratch.get(..e), dst.get_mut(..e)) else {
        return Err(CompactError::Overflow);
    };
    d.copy_from_slice(src);
    Ok(e)
}

/// The original writes only into `scratch`, never the message's own buffer; `copy` then fills that.
fn assemble_via<'b>(
    out: &mut MsgT,
    scratch: &mut [u8; ASSEMBLE_SCRATCH],
    original: impl FnOnce(&mut MsgT) -> bool,
    buffer: impl FnOnce(&MsgT) -> Option<&'b mut [u8]>,
    copy: impl FnOnce(&[u8], usize, &mut [u8]) -> Result<usize, CompactError>,
) -> bool {
    let (data, maxsize) = (out.data, out.maxsize);
    out.data = scratch.as_mut_ptr() as usize;
    out.maxsize = SCRATCH_MAXSIZE;
    let found = original(out);
    out.data = data;
    out.maxsize = maxsize;
    if !found {
        return false;
    }
    let e = usize::try_from(out.cursize).unwrap_or(usize::MAX);
    let r = copy(scratch, e, buffer(out).unwrap_or_default());
    scratch.fill(0);
    if r == Err(CompactError::Overflow) {
        out.overflowed = 1;
    }
    let len = r.ok().and_then(|t| u32::try_from(t).ok());
    out.cursize = len.unwrap_or(0);
    len.is_some()
}

pub type FragmentSendFn = unsafe extern "system" fn(
    i32,
    i32,
    i32,
    *const u8,
    i64,
    u64,
    *const c_void,
    u64,
    *const c_char,
) -> u32;
pub type FragmentAssembleFn =
    unsafe extern "system" fn(i32, i32, *mut c_void, *mut u64, *mut c_void, *mut i32) -> u32;

pub static NET_FRAGMENT_SEND: Hook<FragmentSendFn> =
    Hook::new("hkNET_FragmentSend", game_data::addr::NET_FRAGMENT_SEND).protective();

pub static NET_FRAGMENT_ASSEMBLE: Hook<FragmentAssembleFn> = Hook::new(
    "hkNET_FragmentAssemble",
    game_data::addr::NET_FRAGMENT_ASSEMBLE,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_net_fragment_assemble, hk_net_fragment_send};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::net::auth::{dedicated, diag, fire};
    use crate::protections::LiveTelemetry;
    use netauth_engine::class::PeerAuthClass;
    use netauth_engine::refusal::Refusal;

    pub struct LiveFrag;

    impl FragEnv for LiveFrag {
        fn now_ms(&self) -> u64 {
            crate::net::live::now_ms()
        }
        fn flush(&self, now_ms: u64) {
            crate::net::auth::flush_from_send_hook(now_ms);
        }
        fn is_member(&self, xuid: u64) -> bool {
            use netauth_engine::engine::Env;
            crate::net::auth::live::LiveEnv.is_member(xuid)
        }
        fn joining(&self, key: u64, now_ms: u64) {
            if let Some(p) = crate::net::auth::resolve::JOIN_HINT.target(key, now_ms) {
                crate::net::auth::ENGINE.mark_join_target(p);
            }
        }
        fn note_over_cap(&self) {
            diag::note_refusal(Refusal::FragmentOverCap);
        }
        fn note_fragment_size(&self, n: usize) {
            diag::note_fragment_size(n);
        }
    }

    /// # Safety
    /// `m.data` is 0 or valid for writes of `m.maxsize` bytes for `'b`.
    unsafe fn msg_buffer<'b>(m: &MsgT) -> Option<&'b mut [u8]> {
        let cap = usize::try_from(m.maxsize).ok()?;
        // SAFETY: non-null and valid for `maxsize` bytes by the caller's contract.
        (m.data != 0).then(|| unsafe { core::slice::from_raw_parts_mut(m.data as *mut u8, cap) })
    }

    // NET-045: Forged traffic, password guessing and players posing as others.
    /// Every call to the original must pass all nine arguments.
    #[allow(clippy::too_many_arguments)]
    pub unsafe extern "system" fn hk_net_fragment_send(
        controller: i32,
        a2: i32,
        send_now: i32,
        data: *const u8,
        len: i64,
        key: u64,
        to: *const c_void,
        a8: u64,
        name: *const c_char,
    ) -> u32 {
        let Some(f) = NET_FRAGMENT_SEND.original() else {
            return 0;
        };
        // SAFETY: the trampoline for this hook, with the arguments the game passed.
        unsafe {
            send_through(
                f,
                crate::net::auth::mode(),
                controller,
                a2,
                send_now,
                data,
                len,
                key,
                to,
                a8,
                name,
                dedicated::exempt_raw,
            )
        }
    }

    /// # Safety
    /// `f` is the fragmenter (or its trampoline); the rest are the game's arguments.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn send_through(
        f: FragmentSendFn,
        mode: AuthMode,
        controller: i32,
        a2: i32,
        send_now: i32,
        data: *const u8,
        len: i64,
        key: u64,
        to: *const c_void,
        a8: u64,
        name: *const c_char,
        stock: impl FnOnce(&[u8; NETADR_LEN]) -> bool,
    ) -> u32 {
        send_hook(
            &LiveFrag,
            mode,
            key,
            len,
            // SAFETY: the game's netadr, which the fragmenter itself reads whole, or null.
            || unsafe { to.cast::<[u8; NETADR_LEN]>().as_ref().copied() },
            // SAFETY: the game's buffer for `len` bytes, of which `n` is that length checked.
            |n| (!data.is_null()).then(|| unsafe { core::slice::from_raw_parts(data, n) }),
            stock,
            // SAFETY: the original with the game's own arguments.
            || unsafe { f(controller, a2, send_now, data, len, key, to, a8, name) },
            // SAFETY: the game's arguments, with a live slice and its own length as the buffer.
            |p, n| unsafe { f(controller, a2, send_now, p.as_ptr(), n, key, to, a8, name) },
        )
    }

    // NET-045: Forged traffic, password guessing and players posing as others.
    pub unsafe extern "system" fn hk_net_fragment_assemble(
        a1: i32,
        a2: i32,
        out: *mut c_void,
        src_id: *mut u64,
        from: *mut c_void,
        seq: *mut i32,
    ) -> u32 {
        match NET_FRAGMENT_ASSEMBLE.original() {
            // SAFETY: the trampoline for this hook, with the arguments the game passed.
            Some(f) => unsafe {
                assemble_through(f, crate::net::auth::mode(), a1, a2, out, src_id, from, seq)
            },
            None => 0,
        }
    }

    /// # Safety
    /// `f` is the assembler (or its trampoline); the rest are the game's arguments.
    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn assemble_through(
        f: FragmentAssembleFn,
        mode: AuthMode,
        a1: i32,
        a2: i32,
        out: *mut c_void,
        src_id: *mut u64,
        from: *mut c_void,
        seq: *mut i32,
    ) -> u32 {
        // SAFETY: the game's 64-bit sender of the message just assembled, or null.
        let sender_id = || unsafe { src_id.as_ref().copied() };
        assemble_hook(
            mode,
            a2,
            // SAFETY: the game's `msg_t`, exclusively ours for the call, or null.
            unsafe { out.cast::<MsgT>().as_mut() },
            // SAFETY: the game's arguments; `m` is null, unbuffered or lent the scratch, `maxsize` bytes.
            |m| unsafe { f(a1, a2, m.cast(), src_id, from, seq) },
            // SAFETY: the game's message describes its own buffer.
            |m| unsafe { msg_buffer(m) },
            // SAFETY: the game's 16-byte netadr, or null.
            || unsafe { from.cast::<[u8; NETADR_LEN]>().as_ref().copied() },
            sender_id,
            || {
                let _ = fire(PeerAuthClass::FragmentCommand, &LiveTelemetry);
                crate::journal::live::refused_command(sender_id().unwrap_or(0));
            },
        )
    }
}

/// False for a game server, which must never enter the address book.
fn known_xuid(env: &impl FragEnv, x: u64) -> bool {
    !crate::net::steam_id::is_game_server_id(x)
        && super::resolve::known_xuid(&super::ENGINE, |x| env.is_member(x), x)
}

fn learn_endpoint(a: AdrKey, x: u64, now_ms: u64) {
    if let Some(mut book) = super::ENGINE.addr.try_lock() {
        book.learn(a, x, Source::Fragmenter, now_ms);
    }
}

std::thread_local! {
    static SEND_SCRATCH: Lent<FRAG_CAP_STOCK> = const { Cell::new(None) };
    static ASSEMBLE_BUF: Lent<ASSEMBLE_SCRATCH> = const { Cell::new(None) };
}

fn with_scratch<const N: usize, R>(
    key: &'static LocalKey<Lent<N>>,
    run: impl FnOnce(&mut [u8; N]) -> R,
) -> Option<R> {
    key.try_with(|cell| lend(cell, Scratch::alloc, run))
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests;
