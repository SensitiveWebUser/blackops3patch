// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::ffi::{c_char, c_void};
use std::thread::LocalKey;

use game_data::caps::{FRAG_CAP_STOCK, LOBBY_TRANSPORT_CAP};
use game_data::layout::MsgT;
use netauth::addrbook::{AdrKey, Source};
use netauth::geometry::{CompactError, compact, expand};
use netauth::limits::{ASSEMBLE_SCRATCH, FRAG_CAP_KEYED, FRAG_MAX_COUNT, TRAILER};
use netauth_engine::adr::adr_key;
use netauth_engine::queue::NETADR_LEN;

use super::AuthMode;
use crate::hooks::Hook;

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

/// The assembler detour's body. Where the hook decides it returns a full 0 or 1, reading the
/// original's `bool` from its low byte; otherwise the original's value comes back unchanged.
/// `buffer` is the destination a message describes; `from` the completed transfer's source.
pub fn assemble_hook<'b>(
    mode: AuthMode,
    msg: Option<&mut MsgT>,
    original: impl FnOnce(*mut MsgT) -> u32,
    buffer: impl FnOnce(&MsgT) -> Option<&'b mut [u8]>,
    from: impl FnOnce() -> Option<[u8; NETADR_LEN]>,
) -> u32 {
    let Some(msg) = msg else {
        return original(core::ptr::null_mut());
    };
    let run = |m: &mut MsgT| super::original_bool(original(core::ptr::from_mut(m)));
    if mode.refuses_remote() {
        return with_scratch(&ASSEMBLE_BUF, |scratch| {
            assemble_local_only(msg, scratch, run, buffer, from)
        })
        .map_or(0, u32::from);
    }
    with_scratch(&ASSEMBLE_BUF, |scratch| {
        on_fragment_assemble_from(msg, scratch, run, buffer, || {
            super::dedicated::active() && from().is_some_and(|a| stock_endpoint(&a))
        })
    })
    .map_or(0, u32::from)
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

/// The assembler in a degraded install: delivers loopback only.
/// Other callers reach the assembler too, so this does not rely on the receive hook.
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
        if from().is_some_and(|a| netauth_engine::seal::is_loopback(&a)) {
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

/// Assembles into `scratch` (records land by wire index, unbounded per record), then lets
/// `copy` move the `e` assembled bytes to the message's own buffer.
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
    use crate::net::auth::{dedicated, diag};
    use netauth_engine::refusal::{Refusal, SizeClass};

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
                let _ = crate::net::auth::ENGINE.mark_join_target(p);
            }
        }
        fn note_over_cap(&self) {
            diag::note_refusal(Refusal::FragmentOverCap);
        }
        fn note_fragment_size(&self, n: usize) {
            diag::note_size(SizeClass::Fragment, n);
        }
    }

    fn dedicated_stock(adr: &[u8; NETADR_LEN]) -> bool {
        dedicated::active() && stock_endpoint(adr)
    }

    /// # Safety
    /// `m.data` is 0 or valid for writes of `m.maxsize` bytes for `'b`.
    unsafe fn msg_buffer<'b>(m: &MsgT) -> Option<&'b mut [u8]> {
        let cap = usize::try_from(m.maxsize).ok()?;
        // SAFETY: non-null and valid for `maxsize` bytes by the caller's contract.
        (m.data != 0).then(|| unsafe { core::slice::from_raw_parts_mut(m.data as *mut u8, cap) })
    }

    // NET-045: Forged traffic, password guessing and players posing as others.
    /// Forwards all nine arguments: a dropped ninth makes the game read a stale slot as its name.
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
                dedicated_stock,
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
            // SAFETY: the original with the game's arguments, the buffer and length aside.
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
        assemble_hook(
            mode,
            // SAFETY: the game's `msg_t`, exclusively ours for the call, or null.
            unsafe { out.cast::<MsgT>().as_mut() },
            // SAFETY: the original with the game's arguments, the message aside.
            |m| unsafe { f(a1, a2, m.cast(), src_id, from, seq) },
            // SAFETY: the game's message describes its own buffer.
            |m| unsafe { msg_buffer(m) },
            // SAFETY: the game's 16-byte netadr, or null.
            || unsafe { from.cast::<[u8; NETADR_LEN]>().as_ref().copied() },
        )
    }
}

fn stock_endpoint(adr: &[u8; NETADR_LEN]) -> bool {
    adr_key(adr).is_some_and(|k| super::dedicated::exempt(&k))
}

/// A game server is no peer; in the book it would refuse the next `connect` to it.
fn known_xuid(env: &impl FragEnv, x: u64) -> bool {
    !super::dedicated::is_game_server_id(x)
        && super::resolve::known_xuid(&super::ENGINE, |x| env.is_member(x), x)
}

fn learn_endpoint(a: AdrKey, x: u64, now_ms: u64) {
    if let Some(mut book) = super::ENGINE.addr.try_lock() {
        book.learn(a, x, Source::Fragmenter, now_ms);
    }
}

type Buf<const N: usize> = RefCell<Option<&'static mut [u8; N]>>;

fn alloc_buf<const N: usize>() -> Option<&'static mut [u8; N]> {
    let mut v = Vec::new();
    v.try_reserve_exact(N).ok()?;
    v.resize(N, 0u8);
    let b: Box<[u8; N]> = v.into_boxed_slice().try_into().ok()?;
    Some(Box::leak(b))
}

std::thread_local! {
    static SEND_SCRATCH: Buf<FRAG_CAP_STOCK> = const { RefCell::new(None) };
    static ASSEMBLE_BUF: Buf<ASSEMBLE_SCRATCH> = const { RefCell::new(None) };
}

fn with_scratch<const N: usize, R>(
    key: &'static LocalKey<Buf<N>>,
    run: impl FnOnce(&mut [u8; N]) -> R,
) -> Option<R> {
    key.try_with(|cell| {
        let mut slot = cell.try_borrow_mut().ok()?;
        if slot.is_none() {
            *slot = alloc_buf();
        }
        Some(run(&mut **slot.as_mut()?))
    })
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;
    use game_data::layout::netadr;
    use netauth::geometry::{SendFrame, Transport, send_frame};
    use netauth::limits::{FRAG_DATA, FRAG_HDR, FRAG_RECORD_CAP, FRAG_STOCK};
    use proptest::prelude::*;

    const MEMBER: u64 = 0x0110_0001_0000_0042;
    const JOIN_KEY: u64 = 0x0000_7FF6_1234_5678;
    const SEQ: u32 = 0x100;
    const PASSED: u32 = 0xFFFF_FF00;
    const NOW: u64 = 7_000;

    #[derive(Default)]
    struct FakeEnv {
        members: Vec<u64>,
        flushed: RefCell<Vec<u64>>,
        over_cap: Cell<u32>,
        sizes: RefCell<Vec<usize>>,
        joins: RefCell<Vec<(u64, u64)>>,
    }

    impl FragEnv for FakeEnv {
        fn now_ms(&self) -> u64 {
            NOW
        }
        fn flush(&self, now_ms: u64) {
            self.flushed.borrow_mut().push(now_ms);
        }
        fn is_member(&self, xuid: u64) -> bool {
            self.members.contains(&xuid)
        }
        fn joining(&self, key: u64, now_ms: u64) {
            self.joins.borrow_mut().push((key, now_ms));
        }
        fn note_over_cap(&self) {
            self.over_cap.set(self.over_cap.get() + 1);
        }
        fn note_fragment_size(&self, n: usize) {
            self.sizes.borrow_mut().push(n);
        }
    }

    fn ip_adr() -> [u8; NETADR_LEN] {
        let mut a = [0u8; NETADR_LEN];
        a[..4].copy_from_slice(&[10, 0, 0, 7]);
        a[4..6].copy_from_slice(&[0x6D, 0x0C]);
        a[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&netadr::TYPE_IP.to_le_bytes());
        a[6] = 0xAA;
        a[12] = 0xBB;
        a
    }

    fn with_type(mut a: [u8; NETADR_LEN], ty: u32) -> [u8; NETADR_LEN] {
        a[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&ty.to_le_bytes());
        a
    }

    fn message(t: usize) -> Vec<u8> {
        (0..t).map(|i| (i % 251) as u8 | 1).collect()
    }

    fn send_scratch() -> Box<[u8; FRAG_CAP_STOCK]> {
        vec![0u8; FRAG_CAP_STOCK]
            .into_boxed_slice()
            .try_into()
            .unwrap()
    }

    fn cut(b: &[u8]) -> Vec<Vec<u8>> {
        b.chunks(FRAG_STOCK).map(<[u8]>::to_vec).collect()
    }

    type Sent = (u32, Option<Vec<Vec<u8>>>, Vec<(AdrKey, u64)>);

    fn send(
        key: u64,
        adr: &[u8; NETADR_LEN],
        msg: &[u8],
        scratch: &mut [u8; FRAG_CAP_STOCK],
        known: impl Fn(u64) -> bool,
    ) -> Sent {
        let mut learned = Vec::new();
        let mut records = None;
        let r = on_fragment_send(
            key,
            adr,
            Some(msg),
            scratch,
            |a, x| learned.push((a, x)),
            known,
            || PASSED,
            |p, n| {
                assert_eq!(n, p.len() as i64);
                records = Some(cut(p));
                SEQ
            },
        );
        (r, records, learned)
    }

    #[derive(Debug, PartialEq)]
    enum Fwd {
        Pass,
        Spaced(Vec<Vec<u8>>, i64),
    }

    fn through(
        env: &FakeEnv,
        mode: AuthMode,
        key: u64,
        msg: &[u8],
        len: i64,
        to: Option<[u8; NETADR_LEN]>,
        stock: impl FnOnce(&[u8; NETADR_LEN]) -> bool,
    ) -> (u32, Vec<Fwd>) {
        let calls = RefCell::new(Vec::new());
        let r = send_hook(
            env,
            mode,
            key,
            len,
            || to,
            |n| msg.get(..n),
            stock,
            || {
                calls.borrow_mut().push(Fwd::Pass);
                PASSED
            },
            |p, n| {
                calls.borrow_mut().push(Fwd::Spaced(cut(p), n));
                SEQ
            },
        );
        (r, calls.into_inner())
    }

    fn spaced(calls: &[Fwd]) -> (&[Vec<u8>], i64) {
        match calls {
            [Fwd::Spaced(records, n)] => (records, *n),
            _ => panic!("{calls:?}"),
        }
    }

    fn never<R>() -> R {
        unreachable!()
    }
    fn never2<A, B, R>(_: A, _: B) -> R {
        unreachable!()
    }
    fn no_data(_: usize) -> Option<&'static [u8]> {
        unreachable!()
    }
    fn no_stock(_: &[u8; NETADR_LEN]) -> bool {
        unreachable!()
    }
    fn never_sent(_: &[u8], _: i64) -> u32 {
        unreachable!()
    }
    fn no_buffer(_: &MsgT) -> Option<&'static mut [u8]> {
        unreachable!()
    }
    fn no_original(_: &mut MsgT) -> bool {
        unreachable!()
    }

    #[test]
    fn unavailable_passes_exact_args() {
        for mode in [AuthMode::Starting, AuthMode::Unavailable] {
            for len in [3000, FRAG_CAP_STOCK as i64 + 1, -1] {
                let env = FakeEnv::default();
                let mut passed = false;
                let r = send_hook(
                    &env,
                    mode,
                    MEMBER,
                    len,
                    never,
                    no_data,
                    no_stock,
                    || {
                        passed = true;
                        PASSED
                    },
                    never_sent,
                );
                assert_eq!((r, passed), (PASSED, true));
                assert!(env.flushed.borrow().is_empty());
                assert!(env.sizes.borrow().is_empty());
                assert_eq!(env.over_cap.get(), 0);
            }
        }
    }

    fn assert_records_seal(records: &[Vec<u8>]) {
        let (last, full) = records.split_last().unwrap();
        for r in full {
            assert_eq!(r.len(), FRAG_STOCK);
            assert!(r[FRAG_DATA..].iter().all(|&b| b == 0));
        }
        assert!(last.len() <= FRAG_DATA);
        for r in records {
            let mut dg = vec![0xE0u8; FRAG_HDR];
            dg.extend_from_slice(r);
            for t in [Transport::Ip, Transport::Demonware] {
                assert_ne!(send_frame(&dg, t), SendFrame::Refuse);
            }
        }
    }

    const SIZES: [usize; 9] = [
        1,
        1205,
        1206,
        1207,
        2412,
        2413,
        0x1FFF0,
        0x20000,
        FRAG_CAP_KEYED,
    ];

    #[test]
    fn keyed_send_cuts_records_that_seal() {
        for t in SIZES {
            let msg = message(t);
            let mut s = send_scratch();
            let (r, records, _) = send(JOIN_KEY, &ip_adr(), &msg, &mut s, |_| false);
            assert_eq!(r, SEQ, "{t}");
            let records = records.unwrap();
            assert_eq!(records.len(), t.div_ceil(FRAG_DATA), "{t}");
            assert_records_seal(&records);
            let data: Vec<u8> = records
                .iter()
                .flat_map(|r| &r[..r.len().min(FRAG_DATA)])
                .copied()
                .collect();
            assert_eq!(data, msg, "{t}");
        }
    }

    #[test]
    fn over_cap_refused_without_calling_original() {
        let msg = message(FRAG_CAP_KEYED + 1);
        let mut s = send_scratch();
        let (r, records, learned) = send(MEMBER, &ip_adr(), &msg, &mut s, |_| true);
        assert_eq!(r, 0);
        assert!(records.is_none());
        assert!(learned.is_empty());
        for len in [(FRAG_CAP_KEYED + 1) as i64, i64::MAX, -1, i64::MIN] {
            let env = FakeEnv::default();
            let r = send_hook(
                &env,
                AuthMode::Ready,
                MEMBER,
                len,
                || Some(ip_adr()),
                no_data,
                |_| false,
                never,
                never_sent,
            );
            assert_eq!(r, 0);
            assert_eq!(env.over_cap.get(), 1);
            assert!(env.sizes.borrow().is_empty());
        }
    }

    #[test]
    fn zero_length_passes_through() {
        let mut s = send_scratch();
        for data in [None, Some(&[][..])] {
            let env = FakeEnv::default();
            let mut passed = false;
            let r = send_hook(
                &env,
                AuthMode::Ready,
                JOIN_KEY,
                0,
                || Some(ip_adr()),
                |n| {
                    assert_eq!(n, 0);
                    data
                },
                |_| false,
                || {
                    passed = true;
                    PASSED
                },
                never_sent,
            );
            assert_eq!((r, passed), (PASSED, true));
            assert_eq!(*env.sizes.borrow(), [0]);
            let r = on_fragment_send(
                JOIN_KEY,
                &ip_adr(),
                Some(&[]),
                &mut s,
                |_, _| {},
                |_| false,
                || PASSED,
                never_sent,
            );
            assert_eq!(r, PASSED);
        }
        let env = FakeEnv::default();
        let r = send_hook(
            &env,
            AuthMode::Ready,
            JOIN_KEY,
            5,
            || Some(ip_adr()),
            |_| None,
            |_| false,
            never,
            never_sent,
        );
        assert_eq!(r, 0);
        let r = on_fragment_send(
            JOIN_KEY,
            &ip_adr(),
            None,
            &mut s,
            never2,
            |_| true,
            never,
            never_sent,
        );
        assert_eq!(r, 0);
    }

    #[test]
    fn learns_only_known_xuid_keys() {
        let msg = message(40);
        let known = |x| x == MEMBER;
        let mut s = send_scratch();
        let (r, _, learned) = send(JOIN_KEY, &ip_adr(), &msg, &mut s, known);
        assert_eq!((r, learned.len()), (SEQ, 0));
        let (_, _, learned) = send(MEMBER, &ip_adr(), &msg, &mut s, known);
        let mut bytes = [0u8; 12];
        bytes[..6].copy_from_slice(&[10, 0, 0, 7, 0x6D, 0x0C]);
        let ip = AdrKey {
            kind: netadr::TYPE_IP,
            bytes,
        };
        assert_eq!(learned, [(ip, MEMBER)]);
        let dw = with_type(ip_adr(), netadr::TYPE_DEMONWARE);
        let (_, _, learned) = send(MEMBER, &dw, &msg, &mut s, known);
        let mut bytes = [0u8; 12];
        bytes[..4].copy_from_slice(&[10, 0, 0, 7]);
        let dw = AdrKey {
            kind: netadr::TYPE_DEMONWARE,
            bytes,
        };
        assert_eq!(learned, [(dw, MEMBER)]);
        let mut unset = ip_adr();
        unset[..4].fill(0);
        for a in [
            with_type(ip_adr(), netadr::TYPE_LOOPBACK),
            with_type(ip_adr(), 9),
            unset,
        ] {
            let (r, _, learned) = send(MEMBER, &a, &msg, &mut s, known);
            assert_eq!((r, learned.len()), (SEQ, 0));
        }
    }

    #[test]
    fn known_xuid_asks_the_environment() {
        let env = FakeEnv {
            members: vec![MEMBER, 0],
            ..FakeEnv::default()
        };
        assert!(known_xuid(&env, MEMBER));
        assert!(!known_xuid(&env, 0));
        assert!(!known_xuid(&FakeEnv::default(), JOIN_KEY));
    }

    #[test]
    fn member_send_learns_its_endpoint() {
        const X: u64 = 0x0110_0001_0000_F7A6;
        let _serial = super::super::testkit::global_engine();
        let env = FakeEnv {
            members: vec![X],
            ..FakeEnv::default()
        };
        let adr = dw_raw([10, 0, 0, 77]);
        let key = adr_key(&adr).unwrap();
        let msg = message(40);
        let learned = (0..200).any(|_| {
            let (r, calls) = through(&env, AuthMode::Ready, X, &msg, 40, Some(adr), |_| false);
            assert_eq!((r, calls.len()), (SEQ, 1));
            let known = super::super::ENGINE.addr.try_lock().map(|mut b| {
                let owned = b.owner(&key).xuid() == Some(X);
                b.forget(X);
                owned
            });
            known == Some(true)
        });
        assert!(learned);
    }

    #[test]
    fn a_join_record_send_learns_no_endpoint() {
        use crate::net::auth::resolve;
        const HOST: u64 = 0x0110_0001_0000_F7A7;
        const HOLDER: u64 = 0x0110_0001_0000_F7A8;
        let _serial = super::super::testkit::global_engine();
        let env = FakeEnv {
            members: vec![HOST],
            ..FakeEnv::default()
        };
        let adr = dw_raw([10, 0, 0, 78]);
        let key = adr_key(&adr).unwrap();
        let msg = message(40);
        let book = || super::super::ENGINE.addr.try_lock_bounded(1 << 20).unwrap();
        for ty in [
            resolve::MSG_TYPE_JOIN_LOBBY,
            resolve::MSG_TYPE_JOIN_MEMBER_INFO,
        ] {
            for _ in 0..50 {
                assert!(book().prove(key, HOLDER, NOW).bound());
                resolve::on_lobby_msg_write(ty);
                let (r, calls) =
                    through(&env, AuthMode::Ready, HOST, &msg, 40, Some(adr), |_| false);
                assert_eq!((r, calls.len()), (SEQ, 1));
                let owner = book().owner(&key).xuid();
                book().forget(HOST);
                assert_eq!(owner, Some(HOLDER), "{ty:#x}");
            }
        }
        book().forget(HOLDER);
    }

    #[test]
    fn a_game_server_host_is_never_learned() {
        use crate::net::auth::dedicated::ACCOUNT_GAME_SERVER;
        const SERVER: u64 = (1 << 56) | (ACCOUNT_GAME_SERVER << 52) | (1 << 32) | 0xF7A9;
        let _serial = super::super::testkit::global_engine();
        let env = FakeEnv {
            members: vec![SERVER],
            ..FakeEnv::default()
        };
        let adr = dw_raw([10, 0, 0, 79]);
        let key = adr_key(&adr).unwrap();
        for _ in 0..50 {
            let (r, _) = through(
                &env,
                AuthMode::Ready,
                SERVER,
                &message(40),
                40,
                Some(adr),
                |_| false,
            );
            assert_eq!(r, SEQ);
            let mut b = super::super::ENGINE.addr.try_lock_bounded(1 << 20).unwrap();
            let owner = b.owner(&key).xuid();
            b.forget(SERVER);
            assert_eq!(owner, None);
        }
    }

    struct Transfer {
        total: u32,
        records: Vec<(u8, Vec<u8>)>,
    }

    impl Transfer {
        fn of(records: Vec<Vec<u8>>) -> Self {
            let total = records.iter().map(Vec::len).sum::<usize>() as u32;
            let records = records
                .into_iter()
                .enumerate()
                .map(|(i, r)| (u8::try_from(i).unwrap(), r))
                .collect();
            Self { total, records }
        }
    }

    fn stock_assemble(t: Option<&Transfer>, m: &mut MsgT) -> bool {
        let Some(t) = t else {
            return false;
        };
        m.overflowed = 0;
        m.cursize = 0;
        if m.maxsize < t.total {
            m.overflowed = 1;
            return false;
        }
        // SAFETY: the caller's or the hook's buffer, valid for `maxsize` bytes.
        let buf = unsafe { core::slice::from_raw_parts_mut(m.data as *mut u8, m.maxsize as usize) };
        for (i, r) in &t.records {
            let at = usize::from(*i) * FRAG_STOCK;
            buf[at..at + r.len()].copy_from_slice(r);
            m.cursize += r.len() as u32;
        }
        true
    }

    fn buffer_of<'b>(m: &MsgT) -> Option<&'b mut [u8]> {
        // SAFETY: every test message's data is 0 or a live buffer of `maxsize` bytes.
        (m.data != 0).then(|| unsafe {
            core::slice::from_raw_parts_mut(m.data as *mut u8, m.maxsize as usize)
        })
    }

    fn asm_scratch() -> Box<[u8; ASSEMBLE_SCRATCH]> {
        vec![0u8; ASSEMBLE_SCRATCH]
            .into_boxed_slice()
            .try_into()
            .unwrap()
    }

    const GUARD: usize = 64;
    const SENTINEL: u8 = 0x5A;

    fn dest(maxsize: usize) -> (Vec<u8>, MsgT) {
        let mut buf = vec![SENTINEL; maxsize + GUARD];
        let m = MsgT {
            data: buf.as_mut_ptr() as usize,
            maxsize: maxsize as u32,
            readcount: 3,
            ..MsgT::default()
        };
        (buf, m)
    }

    fn assemble(t: Option<&Transfer>, m: &mut MsgT, scratch: &mut [u8; ASSEMBLE_SCRATCH]) -> bool {
        on_fragment_assemble_from(m, scratch, |m| stock_assemble(t, m), buffer_of, || false)
    }

    fn keyed_transfer(msg: &[u8]) -> Transfer {
        let mut s = send_scratch();
        let (r, records, _) = send(MEMBER, &ip_adr(), msg, &mut s, |_| false);
        assert_eq!(r, SEQ);
        Transfer::of(records.unwrap())
    }

    #[test]
    fn keyed_round_trip_through_models() {
        let mut scratch = asm_scratch();
        for t in SIZES {
            let msg = message(t);
            let tr = keyed_transfer(&msg);
            let (buf, mut m) = dest(t);
            let before = m;
            assert!(assemble(Some(&tr), &mut m, &mut scratch));
            assert_eq!(&buf[..t], &msg[..], "{t}");
            assert!(buf[t..].iter().all(|&b| b == SENTINEL), "{t}");
            assert_eq!(
                m,
                MsgT {
                    cursize: t as u32,
                    ..before
                },
                "{t}"
            );
            assert!(scratch.iter().all(|&b| b == 0), "{t}");
        }
    }

    #[test]
    fn workshop_sized_lobby_message() {
        let msg = message(LOBBY_TRANSPORT_CAP);
        let tr = keyed_transfer(&msg);
        assert!(tr.records.len() <= netauth::limits::FRAG_MAX_COUNT);
        let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
        let mut scratch = asm_scratch();
        assert!(assemble(Some(&tr), &mut m, &mut scratch));
        assert_eq!(m.cursize as usize, LOBBY_TRANSPORT_CAP);
        assert_eq!(m.overflowed, 0);
        assert_eq!(&buf[..LOBBY_TRANSPORT_CAP], &msg[..]);
    }

    #[test]
    fn no_record_outlives_its_message_in_the_scratch() {
        let mut scratch = asm_scratch();
        let far = Transfer {
            total: 8,
            records: vec![(0, vec![1; 4]), (9, vec![7; 4])],
        };
        let (_buf, mut m) = dest(64);
        assemble(Some(&far), &mut m, &mut scratch);
        assert!(scratch.iter().all(|b| *b == 0));
        let (_buf, mut m) = dest(64);
        let from = || Some(with_type(ip_adr(), netadr::TYPE_LOOPBACK));
        let run = |m: &mut MsgT| stock_assemble(Some(&far), m);
        assert!(assemble_local_only(
            &mut m,
            &mut scratch,
            run,
            buffer_of,
            from
        ));
        assert!(scratch.iter().all(|b| *b == 0));
    }

    #[test]
    fn assembler_overflow_semantics() {
        let mut scratch = asm_scratch();
        let msg = message(2413);
        let tr = keyed_transfer(&msg);
        let (buf, mut m) = dest(2412);
        let before = m;
        assert!(!assemble(Some(&tr), &mut m, &mut scratch));
        assert_eq!(
            m,
            MsgT {
                overflowed: 1,
                cursize: 0,
                ..before
            }
        );
        assert!(buf.iter().all(|&b| b == SENTINEL));
        assert!(scratch.iter().all(|&b| b == 0));

        let big = Transfer {
            total: ASSEMBLE_SCRATCH as u32 + 1,
            records: vec![(0, vec![1; 8])],
        };
        let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
        let before = m;
        assert!(!assemble(Some(&big), &mut m, &mut scratch));
        assert_eq!(
            m,
            MsgT {
                overflowed: 1,
                cursize: 0,
                ..before
            }
        );
        assert!(buf.iter().all(|&b| b == SENTINEL));

        let mut bad = keyed_transfer(&message(3000));
        bad.records[0].1[FRAG_DATA] = 1;
        let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
        let before = m;
        assert!(!assemble(Some(&bad), &mut m, &mut scratch));
        assert_eq!(
            m,
            MsgT {
                cursize: 0,
                ..before
            }
        );
        assert!(buf.iter().all(|&b| b == SENTINEL));
        assert!(scratch.iter().all(|&b| b == 0));
    }

    #[test]
    fn unavailable_assembler_drops_remote_transfers_and_keeps_loopback() {
        let adr = |ty: u32| {
            let mut a = [0u8; NETADR_LEN];
            a[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&ty.to_le_bytes());
            a
        };
        let mut scratch = asm_scratch();
        let mut run = |found: bool, len: usize, maxsize: usize, from: Option<[u8; NETADR_LEN]>| {
            let (buf, mut m) = dest(maxsize);
            m.cursize = 40;
            let mut seen = 0usize;
            let r = assemble_local_only(
                &mut m,
                &mut scratch,
                |mm| {
                    seen = mm.data;
                    if found {
                        // SAFETY: the scratch the hook lends the original, longer than `len`.
                        unsafe { core::ptr::write_bytes(mm.data as *mut u8, 0x5A, len) };
                        mm.cursize = len as u32;
                    }
                    found
                },
                buffer_of,
                || from,
            );
            assert_ne!(
                seen,
                buf.as_ptr() as usize,
                "the original never sees the caller's buffer"
            );
            (r, m.cursize, m.overflowed, buf)
        };
        for ty in [netadr::TYPE_IP, netadr::TYPE_DEMONWARE, 9] {
            let (r, n, _, buf) = run(true, 30, 64, Some(adr(ty)));
            assert_eq!((r, n), (false, 0), "type {ty}");
            assert!(buf.iter().all(|&b| b == SENTINEL), "type {ty}");
        }
        assert!(!run(true, 30, 64, None).0);
        let (r, n, _, buf) = run(true, 30, 64, Some(adr(netadr::TYPE_LOOPBACK)));
        assert_eq!((r, n), (true, 30));
        assert!(buf[..30].iter().all(|&b| b == 0x5A));
        assert!(buf[30..].iter().all(|&b| b == SENTINEL));
        let (r, n, o, buf) = run(true, 100, 64, Some(adr(netadr::TYPE_LOOPBACK)));
        assert_eq!((r, n, o), (false, 0, 1));
        assert!(buf.iter().all(|&b| b == SENTINEL));
        let (r, n, _, _) = run(false, 0, 64, Some(adr(netadr::TYPE_IP)));
        assert_eq!((r, n), (false, 40));
    }

    #[test]
    fn assembler_not_found_passthrough() {
        let (buf, mut m) = dest(64);
        m.overflowed = 7;
        m.cursize = 9;
        let before = m;
        assert!(!assemble(None, &mut m, &mut asm_scratch()));
        assert_eq!(m, before);
        assert!(buf.iter().all(|&b| b == SENTINEL));
    }

    #[test]
    fn scratch_bound_worst_index() {
        const { assert!(255 * FRAG_STOCK + FRAG_RECORD_CAP <= ASSEMBLE_SCRATCH) };
        let worst = Transfer {
            total: FRAG_RECORD_CAP as u32,
            records: vec![(255, vec![0xC3; FRAG_RECORD_CAP])],
        };
        let mut scratch = asm_scratch();
        let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
        let mut seen = 0;
        let r = on_fragment_assemble_from(
            &mut m,
            &mut scratch,
            |m| {
                seen = m.maxsize as usize;
                stock_assemble(Some(&worst), m)
            },
            buffer_of,
            || false,
        );
        assert_eq!(seen, ASSEMBLE_SCRATCH);
        assert_eq!(m.data, buf.as_ptr() as usize);
        assert_eq!(m.maxsize as usize, LOBBY_TRANSPORT_CAP);
        assert!(r);
        let n = m.cursize as usize;
        assert_eq!(n, FRAG_RECORD_CAP - TRAILER);
        assert!(buf[..n].iter().all(|&b| b == 0));
        assert!(buf[n..].iter().all(|&b| b == SENTINEL));

        let (buf, mut m) = dest(FRAG_RECORD_CAP - TRAILER - 1);
        assert!(!assemble(Some(&worst), &mut m, &mut scratch));
        assert_eq!((m.overflowed, m.cursize), (1, 0));
        assert!(buf.iter().all(|&b| b == SENTINEL));
    }

    #[test]
    fn ready_sends_the_spaced_copy() {
        let msg = message(2413);
        let env = FakeEnv::default();
        let (r, calls) = through(
            &env,
            AuthMode::Ready,
            JOIN_KEY,
            &msg,
            msg.len() as i64,
            Some(ip_adr()),
            |_| false,
        );
        assert_eq!(r, SEQ);
        let (records, n) = spaced(&calls);
        assert_eq!(n, (msg.len() + 2 * TRAILER) as i64);
        assert_records_seal(records);
        assert_eq!(*env.flushed.borrow(), [NOW]);
        assert_eq!(*env.sizes.borrow(), [msg.len()]);

        for (mode, len) in [
            (AuthMode::Unavailable, msg.len() as i64),
            (AuthMode::Starting, -1),
            (AuthMode::Starting, 0x1_0000_0001),
        ] {
            let env = FakeEnv::default();
            let (r, calls) = through(&env, mode, MEMBER, &msg, len, Some(ip_adr()), |_| false);
            assert_eq!((r, calls), (PASSED, vec![Fwd::Pass]));
            assert!(env.flushed.borrow().is_empty());
        }

        for len in [(FRAG_CAP_KEYED + 1) as i64, -1] {
            let env = FakeEnv::default();
            let (r, calls) = through(
                &env,
                AuthMode::Ready,
                JOIN_KEY,
                &msg,
                len,
                Some(ip_adr()),
                |_| false,
            );
            assert_eq!(r, 0);
            assert!(calls.is_empty());
            assert_eq!(env.over_cap.get(), 1);
        }
    }

    fn asm_original(t: Option<&Transfer>) -> impl FnOnce(*mut MsgT) -> u32 + '_ {
        move |m| {
            // SAFETY: the detour hands the original a live message.
            let m = unsafe { &mut *m };
            0xDEAD_BE00 | u32::from(stock_assemble(t, m))
        }
    }

    #[test]
    fn assemble_detour_compacts_and_reads_the_low_byte() {
        let msg = message(2413);
        let tr = keyed_transfer(&msg);
        let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
        let mut seen = 0;
        let r = assemble_hook(
            AuthMode::Ready,
            Some(&mut m),
            |p| {
                // SAFETY: the detour hands the original a live message.
                seen = unsafe { (*p).data };
                asm_original(Some(&tr))(p)
            },
            buffer_of,
            || None,
        );
        assert_eq!(r, 1);
        assert_eq!(m.cursize as usize, msg.len());
        assert_eq!(&buf[..msg.len()], &msg[..]);
        assert_ne!(seen, buf.as_ptr() as usize);

        for mode in [AuthMode::Starting, AuthMode::Unavailable, AuthMode::Ready] {
            let (_, mut m) = dest(16);
            let r = assemble_hook(mode, Some(&mut m), asm_original(None), buffer_of, || None);
            assert_eq!(r, 0, "{mode:?}");
        }
    }

    #[test]
    fn exempt_endpoint_sends_stock_geometry() {
        let adr = ip_adr();
        for n in [1207, 2412, FRAG_CAP_KEYED + 1] {
            let msg = message(n);
            let env = FakeEnv::default();
            let (r, calls) = through(
                &env,
                AuthMode::Ready,
                MEMBER,
                &msg,
                n as i64,
                Some(adr),
                |a| *a == adr,
            );
            assert_eq!((r, calls), (PASSED, vec![Fwd::Pass]), "{n}");
            assert!(env.sizes.borrow().is_empty());
        }
        let msg = message(2412);
        let (r, calls) = through(
            &FakeEnv::default(),
            AuthMode::Ready,
            MEMBER,
            &msg,
            msg.len() as i64,
            Some(adr),
            |_| false,
        );
        assert_eq!(r, SEQ);
        assert_eq!(spaced(&calls).1, (msg.len() + TRAILER) as i64);
    }

    #[test]
    fn exempt_source_assembles_stock_geometry() {
        let mut scratch = asm_scratch();
        for n in [1207, 2412, FRAG_CAP_KEYED + 1] {
            let msg = message(n);
            let stock = Transfer::of(msg.chunks(FRAG_STOCK).map(<[u8]>::to_vec).collect());
            let (buf, mut m) = dest(FRAG_CAP_STOCK);
            let ok = on_fragment_assemble_from(
                &mut m,
                &mut scratch,
                |m| stock_assemble(Some(&stock), m),
                buffer_of,
                || true,
            );
            assert!(ok, "{n}");
            assert_eq!(m.cursize as usize, n);
            assert_eq!(&buf[..n], &msg[..]);
            assert!(buf[FRAG_CAP_STOCK..].iter().all(|&b| b == SENTINEL));
            assert!(scratch.iter().all(|&b| b == 0), "the scratch is cleared");
            let (buf, mut m) = dest(FRAG_CAP_STOCK);
            let ok = on_fragment_assemble_from(
                &mut m,
                &mut scratch,
                |m| stock_assemble(Some(&stock), m),
                buffer_of,
                || false,
            );
            assert!(!ok, "{n}");
            assert_eq!(m.cursize, 0);
            assert!(buf.iter().all(|&b| b == SENTINEL));
        }
        let msg = message(2412);
        let stock = Transfer::of(msg.chunks(FRAG_STOCK).map(<[u8]>::to_vec).collect());
        let (buf, mut m) = dest(1300);
        let ok = on_fragment_assemble_from(
            &mut m,
            &mut scratch,
            |mm| {
                assert_eq!(mm.maxsize as usize, ASSEMBLE_SCRATCH);
                stock_assemble(Some(&stock), mm)
            },
            buffer_of,
            || true,
        );
        assert!(!ok);
        assert_eq!((m.overflowed, m.cursize, m.maxsize), (1, 0, 1300));
        assert!(buf.iter().all(|&b| b == SENTINEL));
    }

    #[test]
    fn null_buffers_are_left_to_the_original() {
        let mut scratch = asm_scratch();
        let mut m = MsgT {
            data: 0,
            maxsize: 100,
            ..MsgT::default()
        };
        let mut called = false;
        let ok = on_fragment_assemble_from(
            &mut m,
            &mut scratch,
            |mm| {
                called = true;
                assert_eq!((mm.data, mm.maxsize), (0, 100));
                true
            },
            no_buffer,
            never,
        );
        assert!(ok && called);
        assert_eq!((m.data, m.maxsize, m.cursize), (0, 100, 0));
        assert!(scratch.iter().all(|&b| b == 0));

        let ok = assemble_local_only(&mut m, &mut scratch, no_original, no_buffer, never);
        assert!(!ok);
        assert_eq!((m.data, m.maxsize, m.cursize, m.overflowed), (0, 100, 0, 0));

        for mode in [AuthMode::Ready, AuthMode::Unavailable] {
            let mut seen = None;
            let r = assemble_hook(
                mode,
                None,
                |p| {
                    seen = Some(p);
                    0xDEAD_BE01
                },
                no_buffer,
                never,
            );
            assert_eq!(r, 0xDEAD_BE01, "{mode:?}");
            assert_eq!(seen, Some(core::ptr::null_mut()));
        }
        let (buf, mut m) = dest(64);
        let tr = keyed_transfer(&message(40));
        let r = assemble_hook(
            AuthMode::Ready,
            Some(&mut m),
            asm_original(Some(&tr)),
            |_| None,
            || None,
        );
        assert_eq!(r, 0);
        assert!(buf.iter().all(|&b| b == SENTINEL));
    }

    #[test]
    fn null_destination_reads_as_an_unset_endpoint() {
        let msg = message(1207);
        let mut asked = None;
        let (r, calls) = through(
            &FakeEnv::default(),
            AuthMode::Ready,
            MEMBER,
            &msg,
            msg.len() as i64,
            None,
            |a| {
                asked = Some(*a);
                false
            },
        );
        assert_eq!(r, SEQ);
        assert_eq!(asked, Some([0u8; NETADR_LEN]));
        assert_eq!(spaced(&calls).1, (msg.len() + TRAILER) as i64, "spaced");
    }

    fn dw_raw(ip: [u8; 4]) -> [u8; NETADR_LEN] {
        let mut a = [0u8; NETADR_LEN];
        a[..4].copy_from_slice(&ip);
        with_type(a, netadr::TYPE_DEMONWARE)
    }

    #[test]
    fn recorded_dedicated_server_gets_stock_geometry_both_ways() {
        use super::super::{dedicated, resolve};
        let g = super::super::testkit::global_dedicated();
        let text = b"10.77.66.58:28960";
        let key = dedicated::parse_connect_text(text).unwrap();
        let msg = message(2412);
        let records = || Transfer::of(msg.chunks(FRAG_STOCK).map(<[u8]>::to_vec).collect());
        let stock = |a: &[u8; NETADR_LEN]| dedicated::active() && stock_endpoint(a);
        g.retry(|| {
            if !g.arm(text, 0) {
                return false;
            }
            for (from, delivered) in [([10, 77, 66, 58], true), ([10, 77, 66, 59], false)] {
                let from = dw_raw(from);
                let tr = records();
                let (buf, mut m) = dest(FRAG_CAP_STOCK);
                let r = assemble_hook(
                    AuthMode::Ready,
                    Some(&mut m),
                    asm_original(Some(&tr)),
                    buffer_of,
                    || Some(from),
                );
                if delivered && r != 1 {
                    return false;
                }
                assert_eq!(r, u32::from(delivered));
                if delivered {
                    assert_eq!(&buf[..msg.len()], &msg[..]);
                } else {
                    assert!(buf.iter().all(|&b| b == SENTINEL), "not a spaced message");
                }
            }

            let server = dw_raw([10, 77, 66, 58]);
            resolve::on_lobby_msg_write(resolve::MSG_TYPE_JOIN_LOBBY);
            let env = FakeEnv::default();
            let (r, calls) = through(
                &env,
                AuthMode::Ready,
                MEMBER,
                &msg,
                msg.len() as i64,
                Some(server),
                stock,
            );
            assert!(
                !resolve::take_join_lobby_write(),
                "the send took the JoinLobby"
            );
            if calls != [Fwd::Pass] {
                return false;
            }
            assert_eq!(r, PASSED, "unspaced");
            assert!(env.joins.borrow().is_empty(), "the server is no peer");
            dedicated::DEDICATED.expire(false, dedicated::PENDING_MS + 1);
            dedicated::exempt(&key)
        });
        drop(g);
        assert!(!dedicated::exempt(&key));
    }

    #[test]
    fn a_join_lobby_send_names_its_key() {
        use crate::net::auth::resolve;
        let env = FakeEnv::default();
        let send = || {
            let msg = [1u8, 2, 3];
            through(
                &env,
                AuthMode::Ready,
                MEMBER,
                &msg,
                3,
                Some(ip_adr()),
                |_| false,
            )
        };
        send();
        resolve::on_lobby_msg_write(0x7F00 | resolve::MSG_TYPE_JOIN_LOBBY);
        send();
        send();
        assert_eq!(*env.joins.borrow(), [(MEMBER, NOW)]);
    }

    #[test]
    fn scratch_is_per_thread_and_never_nested() {
        std::thread::spawn(|| {
            let first = with_scratch(&SEND_SCRATCH, |s| {
                assert!(s.iter().all(|&b| b == 0));
                s[0] = 1;
                assert!(with_scratch(&SEND_SCRATCH, |_| ()).is_none());
                s.as_ptr() as usize
            });
            let again = with_scratch(&SEND_SCRATCH, |s| (s.as_ptr() as usize, s[0]));
            assert_eq!(again, first.map(|p| (p, 1)));
        })
        .join()
        .unwrap();
    }

    proptest! {
        #[test]
        fn assemble_never_panics_or_overruns(
            records in proptest::collection::vec(
                (any::<u8>(), proptest::collection::vec(any::<u8>(), 0..=FRAG_RECORD_CAP)),
                0..4,
            ),
            total in 0u32..=(ASSEMBLE_SCRATCH as u32 + 2),
            maxsize in 0usize..=4096,
        ) {
            let tr = Transfer { total, records };
            let mut scratch = asm_scratch();
            let (buf, mut m) = dest(maxsize);
            let r = assemble(Some(&tr), &mut m, &mut scratch);
            prop_assert!(buf[maxsize..].iter().all(|&b| b == SENTINEL));
            prop_assert_eq!(m.data, buf.as_ptr() as usize);
            prop_assert_eq!(m.maxsize as usize, maxsize);
            if r {
                prop_assert!(m.cursize as usize <= maxsize);
            } else {
                prop_assert_eq!(m.cursize, 0);
            }
        }
    }

    #[cfg(windows)]
    mod sys_tests {
        use super::super::sys::{assemble_through, send_through};
        use super::*;

        type FragArgs = (i32, i32, i32, usize, i64, u64, usize, u64, usize);
        type AsmArgs = (i32, i32, usize, usize, usize, usize);

        std::thread_local! {
            static FRAG_SEEN: RefCell<Vec<FragArgs>> = const { RefCell::new(Vec::new()) };
            static FRAG_RECORDS: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
            static ASM_TRANSFER: RefCell<Option<Transfer>> = const { RefCell::new(None) };
            static ASM_SEEN: RefCell<Vec<AsmArgs>> = const { RefCell::new(Vec::new()) };
        }

        #[allow(clippy::too_many_arguments)]
        unsafe extern "system" fn fake_frag(
            a: i32,
            b: i32,
            c: i32,
            d: *const u8,
            e: i64,
            f: u64,
            g: *const c_void,
            h: u64,
            i: *const c_char,
        ) -> u32 {
            FRAG_SEEN.with(|s| {
                s.borrow_mut()
                    .push((a, b, c, d as usize, e, f, g as usize, h, i as usize))
            });
            if let Ok(n) = usize::try_from(e)
                && n <= FRAG_CAP_STOCK
                && !d.is_null()
            {
                // SAFETY: the detour hands the original a buffer valid for `n` bytes.
                let b = unsafe { core::slice::from_raw_parts(d, n) };
                FRAG_RECORDS.with(|r| *r.borrow_mut() = cut(b));
            }
            SEQ
        }

        unsafe extern "system" fn fake_asm(
            a: i32,
            b: i32,
            out: *mut c_void,
            src: *mut u64,
            from: *mut c_void,
            seq: *mut i32,
        ) -> u32 {
            let (src, from, seq) = (src as usize, from as usize, seq as usize);
            if out.is_null() {
                ASM_SEEN.with(|s| s.borrow_mut().push((a, b, 0, src, from, seq)));
                return 0xDEAD_BE01;
            }
            // SAFETY: the detour hands the original the caller's message.
            let m = unsafe { &mut *out.cast::<MsgT>() };
            ASM_SEEN.with(|s| s.borrow_mut().push((a, b, m.data, src, from, seq)));
            let r = ASM_TRANSFER.with(|t| stock_assemble(t.borrow().as_ref(), m));
            0xDEAD_BE00 | u32::from(r)
        }

        #[test]
        fn ninth_argument_forwarded() {
            let msg = message(2413);
            let adr = ip_adr();
            let to = adr.as_ptr().cast::<c_void>();
            let name = 0x9990usize as *const c_char;
            FRAG_SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: `msg` and `adr` outlive the call; the fake never dereferences `name`.
            let r = unsafe {
                send_through(
                    fake_frag,
                    AuthMode::Ready,
                    3,
                    5,
                    1,
                    msg.as_ptr(),
                    msg.len() as i64,
                    JOIN_KEY,
                    to,
                    0xFFFF_FFFF_FFFF_FFFE,
                    name,
                    |_| false,
                )
            };
            assert_eq!(r, SEQ);
            let seen = FRAG_SEEN.with(|s| s.borrow().clone());
            assert_eq!(seen.len(), 1);
            let (a, b, c, d, e, f, g, h, i) = seen[0];
            assert_eq!((a, b, c), (3, 5, 1));
            assert_ne!(d, msg.as_ptr() as usize);
            assert_eq!(e, (msg.len() + 2 * TRAILER) as i64);
            assert_eq!(
                (f, g, h, i),
                (JOIN_KEY, to as usize, 0xFFFF_FFFF_FFFF_FFFE, 0x9990)
            );
            assert_records_seal(&FRAG_RECORDS.with(|r| r.borrow().clone()));

            for (mode, len, to) in [
                (AuthMode::Starting, -1, to),
                (AuthMode::Starting, 0x1_0000_0001, core::ptr::null()),
            ] {
                FRAG_SEEN.with(|s| s.borrow_mut().clear());
                // SAFETY: as above; the fake reads only a length `msg` holds.
                let r = unsafe {
                    send_through(
                        fake_frag,
                        mode,
                        -1,
                        7,
                        0,
                        msg.as_ptr(),
                        len,
                        MEMBER,
                        to,
                        9,
                        name,
                        |_| false,
                    )
                };
                assert_eq!(r, SEQ);
                assert_eq!(
                    FRAG_SEEN.with(|s| s.borrow().clone()),
                    [(
                        -1,
                        7,
                        0,
                        msg.as_ptr() as usize,
                        len,
                        MEMBER,
                        to as usize,
                        9,
                        0x9990
                    )]
                );
            }
        }

        #[test]
        fn assemble_through_reads_the_low_byte() {
            let msg = message(2413);
            ASM_TRANSFER.with(|t| *t.borrow_mut() = Some(keyed_transfer(&msg)));
            let (buf, mut m) = dest(LOBBY_TRANSPORT_CAP);
            ASM_SEEN.with(|s| s.borrow_mut().clear());
            // SAFETY: `m` describes `buf`; the fake never dereferences the other pointers.
            let r = unsafe {
                assemble_through(
                    fake_asm,
                    AuthMode::Ready,
                    2,
                    -1,
                    (&raw mut m).cast(),
                    0xB0 as *mut u64,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            };
            assert_eq!(r, 1);
            assert_eq!(&buf[..msg.len()], &msg[..]);
            let seen = ASM_SEEN.with(|s| s.borrow().clone());
            let [(a, b, data, src, from, seq)] = seen[..] else {
                panic!("{seen:?}");
            };
            assert_eq!((a, b, src, from, seq), (2, -1, 0xB0, 0, 0));
            assert_ne!(data, buf.as_ptr() as usize);

            for mode in [AuthMode::Ready, AuthMode::Unavailable] {
                ASM_SEEN.with(|s| s.borrow_mut().clear());
                // SAFETY: the fake never dereferences its arguments.
                let r = unsafe {
                    assemble_through(
                        fake_asm,
                        mode,
                        0,
                        0,
                        core::ptr::null_mut(),
                        0xB0 as *mut u64,
                        0xC0 as *mut c_void,
                        core::ptr::null_mut(),
                    )
                };
                assert_eq!(r, 0xDEAD_BE01, "{mode:?}");
                assert_eq!(
                    ASM_SEEN.with(|s| s.borrow().clone()),
                    [(0, 0, 0, 0xB0, 0xC0, 0)]
                );
            }
        }

        #[test]
        fn pass_through_detours_forward_exact_args() {
            use crate::hooks::Slot;
            // SAFETY: each fake has its hook's exact signature; nothing else publishes these slots.
            unsafe {
                NET_FRAGMENT_SEND.publish(fake_frag as FragmentSendFn as *mut _);
                NET_FRAGMENT_ASSEMBLE.publish(fake_asm as FragmentAssembleFn as *mut _);
            }
            FRAG_SEEN.with(|s| s.borrow_mut().clear());
            ASM_SEEN.with(|s| s.borrow_mut().clear());
            let p = |v: usize| v as *mut c_void;
            // SAFETY: before `Ready` both detours forward to the fakes; no pointer is dereferenced.
            let (frag, asm) = unsafe {
                (
                    hk_net_fragment_send(
                        -1,
                        5,
                        1,
                        0x7770 as *const u8,
                        0x1_0000_0001,
                        MEMBER,
                        p(0x8880),
                        0xFFFF_FFFF_FFFF_FFFE,
                        0x9990 as *const c_char,
                    ),
                    hk_net_fragment_assemble(3, -4, p(0), 0xB0 as *mut u64, p(0xC0), p(0).cast()),
                )
            };
            assert_eq!((frag, asm), (SEQ, 0xDEAD_BE01));
            assert_eq!(
                FRAG_SEEN.with(|s| s.borrow().clone()),
                [(
                    -1,
                    5,
                    1,
                    0x7770,
                    0x1_0000_0001,
                    MEMBER,
                    0x8880,
                    0xFFFF_FFFF_FFFF_FFFE,
                    0x9990
                )]
            );
            assert_eq!(
                ASM_SEEN.with(|s| s.borrow().clone()),
                [(3, -4, 0, 0xB0, 0xC0, 0)]
            );
        }
    }
}
