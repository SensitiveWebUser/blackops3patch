// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::limits::{IM_DATA_MAX, IM_HDR, IM_P2P_CAP, LOBBY_MEMBERS_MAX, TRAILER};

use crate::hooks::Hook;
use crate::net::vouch::{self, VOUCH_IM_TYPE};

pub use netauth_engine::engine::HS_IM_TYPE;

pub use game_data::layout::instant_message::MARKER as IM_MARKER;
use netauth_engine::class::PeerAuthClass;
use netauth_engine::engine::{Engine, Env, OpenFail, Sent};
use netauth_engine::event::{DropWhy, Nick, PacketCount};

pub const LOCAL_RECIPIENTS_MAX: usize = LOBBY_MEMBERS_MAX;

const _: () = assert!(crate::net::instant::P2P_PAYLOAD_CAPACITY as usize == IM_P2P_CAP);
const _: () = assert!(IM_HDR + IM_DATA_MAX + TRAILER == IM_P2P_CAP);

pub type P2pSendInstantFn = unsafe extern "system" fn(u64, u8, *const u8, u32) -> u32;
pub type InstantSendFn =
    unsafe extern "system" fn(i32, *const u64, u32, u8, *const u8, u32) -> usize;

pub static DW_INSTANT_SEND: Hook<InstantSendFn> = Hook::new(
    "hkdwInstantSendMessage",
    game_data::addr::DW_INSTANT_SEND_MESSAGE,
)
.protective();

pub static P2P_SEND_INSTANT: Hook<P2pSendInstantFn> =
    Hook::new("hkP2PSendInstant", game_data::addr::P2P_SEND_INSTANT).protective();

pub const LOCAL_CONTROLLERS: usize = game_data::layout::player_data::CONTROLLERS;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct LocalSet([u64; LOCAL_CONTROLLERS]);

impl LocalSet {
    pub const fn new(xuids: [u64; LOCAL_CONTROLLERS]) -> Self {
        Self(xuids)
    }

    pub fn contains(&self, x: u64) -> bool {
        x != 0 && self.0.contains(&x)
    }

    pub fn identity(&self) -> Option<u64> {
        self.0.first().copied().filter(|&x| x != 0)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Route {
    PassThrough,
    Refuse,
    Auth(u64),
}

pub fn route(mode: super::AuthMode, locals: &LocalSet) -> Route {
    match mode {
        super::AuthMode::Ready => locals.identity().map_or(Route::Refuse, Route::Auth),
        _ => Route::PassThrough,
    }
}

/// Before `Ready` only a local player's message is delivered, whole; the rest drop unopened.
pub fn dispatch_len_for(
    mode: super::AuthMode,
    locals: &LocalSet,
    sender: u64,
    len: usize,
    open: impl FnOnce(u64) -> ImOpen,
) -> Option<usize> {
    if mode.refuses_remote() {
        return locals.contains(sender).then_some(len);
    }
    dispatch_len(route(mode, locals), len, open)
}

pub fn p2p_len(size: u32, data_null: bool) -> Option<usize> {
    let n = usize::try_from(size).ok()?;
    if n.saturating_add(IM_HDR) > IM_P2P_CAP || (data_null && n != 0) {
        return None;
    }
    Some(n)
}

pub fn dw_count(count: u32, recipients_null: bool) -> Option<usize> {
    let n = usize::try_from(count).ok()?;
    if n > LOCAL_RECIPIENTS_MAX {
        return None;
    }
    Some(if recipients_null { 0 } else { n })
}

pub fn dispatch_len(route: Route, len: usize, open: impl FnOnce(u64) -> ImOpen) -> Option<usize> {
    match route {
        Route::PassThrough => Some(len),
        Route::Refuse => None,
        Route::Auth(local) => match open(local) {
            ImOpen::Local => Some(len),
            ImOpen::Deliver { len: n } => Some(n.min(len)),
            ImOpen::Handshake | ImOpen::Vouch(_) | ImOpen::Drop(_) | ImOpen::Busy => None,
        },
    }
}

/// A queued message is a success to the game; this patch's own types are never accepted from it.
#[allow(clippy::too_many_arguments)]
pub fn send_p2p_instant(
    e: &Engine,
    env: &impl Env,
    local: u64,
    locals: &LocalSet,
    target: u64,
    im_type: u8,
    data: &[u8],
    now_ms: u64,
) -> bool {
    e.flush(local, now_ms, env);
    if target == local || locals.contains(target) {
        return env.send_im(target, im_type, data);
    }
    if target == 0 || matches!(im_type, HS_IM_TYPE | VOUCH_IM_TYPE) {
        return false;
    }
    if super::dedicated::im_send_exempt(target, |x| e.knows_peer_patient(x)) {
        return env.send_im(target, im_type, data);
    }
    match e.send_im(local, target, im_type, data, now_ms, env) {
        Sent::Sent(ok) => ok,
        Sent::Queued => true,
        Sent::Refused(_) => false,
    }
}

/// Only `is_local` recipients reach `original`; with none left the result is 0 ("nothing queued").
pub fn send_instant(
    recipients: &[u64],
    is_local: impl Fn(u64) -> bool,
    original: impl FnOnce(&[u64]) -> usize,
    stripped: impl FnOnce(),
) -> usize {
    let mut kept = [0u64; LOCAL_RECIPIENTS_MAX];
    let mut n = 0usize;
    let mut dropped = false;
    for &r in recipients {
        match kept.get_mut(n) {
            Some(slot) if is_local(r) => {
                *slot = r;
                n = n.saturating_add(1);
            }
            _ => dropped = true,
        }
    }
    if dropped {
        stripped();
    }
    match kept.get(..n) {
        Some(k) if !k.is_empty() => original(k),
        _ => 0,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImOpen {
    Handshake,
    Local,
    /// The sender's authenticated word for one player.
    Vouch(u64),
    Deliver {
        len: usize,
    },
    Drop(PeerAuthClass),
    Busy,
}

/// A handshake from a local player, or an unframed remote message, is dropped.
pub fn open_im(
    e: &Engine,
    env: &impl Env,
    local: u64,
    locals: &LocalSet,
    sender: u64,
    message: &[u8],
    now_ms: u64,
) -> ImOpen {
    let framed = match message {
        [IM_MARKER, ty, data @ ..] => Some((*ty, data)),
        _ => None,
    };
    let from_local = sender == local || locals.contains(sender);
    if let Some((HS_IM_TYPE, data)) = framed {
        if from_local {
            return fired(env, PeerAuthClass::HandshakeMalformed, now_ms);
        }
        return match e.on_handshake(local, sender, data, now_ms, env) {
            Ok(()) => ImOpen::Handshake,
            Err(f) => failed(env, f, now_ms),
        };
    }
    if from_local {
        return ImOpen::Local;
    }
    let Some((im_type, data)) = framed else {
        return fired(env, PeerAuthClass::ImTrailerMissing, now_ms);
    };
    if super::dedicated::im_recv_exempt(sender, |x| e.knows_peer_patient(x)) {
        return ImOpen::Deliver { len: message.len() };
    }
    let who = core::cell::Cell::new(Nick::UNKNOWN);
    match e.open_im_from(sender, im_type, data, now_ms, env, &who) {
        Ok(n) if im_type == VOUCH_IM_TYPE => {
            env.opened(who.get(), now_ms);
            ImOpen::Vouch(vouch::parse(data.get(..n).unwrap_or(&[])))
        }
        Ok(n) => {
            env.opened(who.get(), now_ms);
            ImOpen::Deliver {
                len: n.saturating_add(IM_HDR),
            }
        }
        Err(f) => {
            if let OpenFail::Fire(c) = f
                && who.get() != Nick::UNKNOWN
            {
                env.count(who.get(), PacketCount::Dropped(DropWhy::of(c)));
            }
            failed(env, f, now_ms)
        }
    }
}

fn fired(env: &impl Env, class: PeerAuthClass, now_ms: u64) -> ImOpen {
    env.fire(class, now_ms);
    ImOpen::Drop(class)
}

fn failed(env: &impl Env, f: OpenFail, now_ms: u64) -> ImOpen {
    match f {
        OpenFail::Fire(c) => fired(env, c, now_ms),
        OpenFail::LockBusy | OpenFail::Quiet(_) => ImOpen::Busy,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DwAction {
    Forward,
    Refuse,
    Filter(usize),
}

pub fn decide_dw(mode: super::AuthMode, count: u32, recipients_null: bool) -> DwAction {
    if mode != super::AuthMode::Ready {
        return DwAction::Forward;
    }
    match dw_count(count, recipients_null) {
        Some(n) if n > 0 => DwAction::Filter(n),
        _ => DwAction::Refuse,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum P2pAction {
    Forward,
    Refuse,
    Send { local: u64, len: usize },
}

pub fn decide_p2p(route: Route, size: u32, data_null: bool) -> P2pAction {
    match route {
        Route::PassThrough => P2pAction::Forward,
        Route::Refuse => P2pAction::Refuse,
        Route::Auth(local) => {
            p2p_len(size, data_null).map_or(P2pAction::Refuse, |len| P2pAction::Send { local, len })
        }
    }
}

// NET-045: Forged traffic, password guessing and players posing as others.
pub unsafe extern "system" fn hk_dw_instant_send_message(
    controller: i32,
    recipients: *const u64,
    count: u32,
    im_type: u8,
    data: *const u8,
    size: u32,
) -> usize {
    let Some(f) = DW_INSTANT_SEND.original() else {
        return 0;
    };
    #[cfg(windows)]
    match decide_dw(super::mode(), count, recipients.is_null()) {
        DwAction::Forward => {}
        DwAction::Refuse => return 0,
        DwAction::Filter(n) => {
            // SAFETY: the game's non-null recipient array, readable for `count >= n` entries.
            return unsafe { live::dw_filter(f, controller, recipients, n, im_type, data, size) };
        }
    }
    // SAFETY: the trampoline for this hook, called with the arguments the game passed.
    unsafe { f(controller, recipients, count, im_type, data, size) }
}

// NET-045: Forged traffic, password guessing and players posing as others.
pub unsafe extern "system" fn hk_p2p_send_instant(
    target: u64,
    im_type: u8,
    data: *const u8,
    size: u32,
) -> u32 {
    super::resolve::on_p2p_lobby_im_live(target, im_type);
    #[cfg(windows)]
    {
        let locals = live::locals();
        match decide_p2p(route(super::mode(), &locals), size, data.is_null()) {
            P2pAction::Forward => {}
            P2pAction::Refuse => return 0,
            P2pAction::Send { local, len } => {
                // SAFETY: the game's own message, non-null and `size >= len` bytes when `len > 0`.
                let ok = unsafe { live::p2p_send(local, &locals, target, im_type, data, len) };
                return u32::from(ok);
            }
        }
    }
    match P2P_SEND_INSTANT.original() {
        // SAFETY: the trampoline for this hook, called with the arguments the game passed.
        Some(f) => unsafe { f(target, im_type, data, size) },
        None => 0,
    }
}

#[cfg(windows)]
pub fn open_from_dispatch(sender: u64, payload: &[u8]) -> Option<usize> {
    let locals = live::locals();
    dispatch_len_for(super::mode(), &locals, sender, payload.len(), |local| {
        let opened = open_im(
            &super::ENGINE,
            &super::live::LiveEnv,
            local,
            &locals,
            sender,
            payload,
            live::now(),
        );
        if let ImOpen::Vouch(id) = opened {
            vouch::on_vouch_live(sender, id);
        }
        opened
    })
}

#[cfg(windows)]
mod live {
    use super::*;

    pub fn now() -> u64 {
        crate::net::live::now_ms()
    }

    pub fn locals() -> LocalSet {
        LocalSet::new(crate::net::live::local_xuids())
    }

    /// # Safety
    /// When `n > 0`, `p` is non-null and readable for `n` entries for `'a`.
    unsafe fn slice<'a, T>(p: *const T, n: usize) -> &'a [T] {
        if n == 0 {
            return &[];
        }
        // SAFETY: the caller's guarantee.
        unsafe { core::slice::from_raw_parts(p, n) }
    }

    /// # Safety
    /// `recipients` is non-null and readable for `n` entries; the rest are the game's arguments.
    pub unsafe fn dw_filter(
        f: InstantSendFn,
        controller: i32,
        recipients: *const u64,
        n: usize,
        im_type: u8,
        data: *const u8,
        size: u32,
    ) -> usize {
        let locals = locals();
        // SAFETY: the caller's guarantee.
        let list = unsafe { slice(recipients, n) };
        send_instant(
            list,
            |x| locals.contains(x),
            |kept| {
                let n = u32::try_from(kept.len()).unwrap_or(0);
                // SAFETY: the trampoline, with an `n`-entry recipient array that outlives the call.
                unsafe { f(controller, kept.as_ptr(), n, im_type, data, size) }
            },
            || super::super::diag::note_refusal(netauth_engine::refusal::Refusal::ImDemonwareRoute),
        )
    }

    /// # Safety
    /// When `len > 0`, `data` is non-null and readable for `len` bytes.
    pub unsafe fn p2p_send(
        local: u64,
        locals: &LocalSet,
        target: u64,
        im_type: u8,
        data: *const u8,
        len: usize,
    ) -> bool {
        // SAFETY: the caller's guarantee, for `len <= IM_P2P_CAP` bytes.
        let msg = unsafe { slice(data, len) };
        send_p2p_instant(
            &super::super::ENGINE,
            &super::super::live::LiveEnv,
            local,
            locals,
            target,
            im_type,
            msg,
            now(),
        )
    }
}

#[cfg(test)]
mod tests;
