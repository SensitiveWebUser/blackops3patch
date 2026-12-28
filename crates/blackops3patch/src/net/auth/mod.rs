// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU8, Ordering};

pub mod datagram;
pub mod dedicated;
pub mod diag;
pub mod fragment;
pub mod im;
pub mod notice;
pub mod resolve;
pub mod sender;
pub mod story;

#[cfg(test)]
mod sim;
#[cfg(test)]
mod testkit;

pub use crate::protections::net::peer_auth::fire;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum AuthMode {
    Starting,
    Ready,
    Unavailable,
}

impl AuthMode {
    pub const fn refuses_remote(self) -> bool {
        !matches!(self, AuthMode::Ready)
    }

    const fn from_u8(v: u8) -> Self {
        match v {
            0 => AuthMode::Starting,
            1 => AuthMode::Ready,
            _ => AuthMode::Unavailable,
        }
    }
}

pub struct AuthState {
    mode: AtomicU8,
}

impl AuthState {
    pub const fn new() -> Self {
        Self {
            mode: AtomicU8::new(AuthMode::Starting as u8),
        }
    }

    pub fn mode(&self) -> AuthMode {
        AuthMode::from_u8(self.mode.load(Ordering::Acquire))
    }

    /// False from any mode but `Starting`, so a degraded install can never be turned back on.
    pub fn mark_ready(&self) -> bool {
        self.mode
            .compare_exchange(
                AuthMode::Starting as u8,
                AuthMode::Ready as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
    }

    pub fn mark_unavailable(&self) {
        self.mode
            .store(AuthMode::Unavailable as u8, Ordering::Release);
    }
}

impl Default for AuthState {
    fn default() -> Self {
        Self::new()
    }
}

pub static AUTH: AuthState = AuthState::new();

pub fn mode() -> AuthMode {
    AUTH.mode()
}

pub static ENGINE: netauth_engine::engine::Engine =
    netauth_engine::engine::Engine::new(&netauth_engine::prs::PRS);

static WORKER: std::sync::Mutex<Option<netauth_engine::worker::HsWorker>> =
    std::sync::Mutex::new(None);

fn worker_slot() -> std::sync::MutexGuard<'static, Option<netauth_engine::worker::HsWorker>> {
    WORKER
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn start() -> bool {
    if mode() == AuthMode::Ready {
        return true;
    }
    match netauth_engine::worker::HsWorker::spawn(&ENGINE.rings) {
        Ok(w) => {
            #[cfg(windows)]
            datagram::live::warm();
            if AUTH.mark_ready() {
                *worker_slot() = Some(w);
            } else {
                w.stop();
            }
            true
        }
        Err(e) => {
            logging::warn!("auth: handshake worker thread not started ({e})");
            mark_unavailable();
            false
        }
    }
}

pub fn mark_unavailable() {
    AUTH.mark_unavailable();
    netauth_engine::prs::PRS.mark_unavailable();
}

/// Every send hook calls this first. Never waits: a step whose lock is busy is left for later.
#[cfg(windows)]
pub fn flush_from_send_hook(now_ms: u64) {
    if mode() == AuthMode::Ready
        && let Some(local) = crate::net::live::local_xuid()
    {
        ENGINE.flush(local, now_ms, &live::LiveEnv);
    }
}

#[cfg(windows)]
pub mod live {
    use netauth_engine::class::PeerAuthClass;
    use netauth_engine::driver::FailKind;
    use netauth_engine::engine::Env;
    use netauth_engine::event::{Event, Nick, PacketCount};
    use netauth_engine::locks;
    use netauth_engine::queue::NETADR_LEN;
    use netauth_engine::refusal::Refusal;
    use netauth_engine::worker::Rng;

    use super::story;

    use super::{datagram, diag, im, notice, original_bool};

    pub struct SystemRng;

    impl Rng for SystemRng {
        fn fill(&self, out: &mut [u8]) -> bool {
            use windows_sys::Win32::Security::Cryptography::{
                BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
            };
            let Ok(n) = u32::try_from(out.len()) else {
                return false;
            };
            // SAFETY: `out` is writable for `n` bytes; the system-preferred flag takes a null handle.
            let st = unsafe {
                BCryptGenRandom(
                    core::ptr::null_mut(),
                    out.as_mut_ptr(),
                    n,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                )
            };
            st >= 0
        }
    }

    pub struct LiveEnv;

    impl Rng for LiveEnv {
        fn fill(&self, out: &mut [u8]) -> bool {
            SystemRng.fill(out)
        }
    }

    /// A send with an auth lock held is a bug: refused rather than risk re-entering that state.
    fn unlocked() -> bool {
        let n = locks::held_count();
        debug_assert_eq!(n, 0, "transport send with an auth lock held");
        n == 0
    }

    impl Env for LiveEnv {
        fn send_im(&self, peer: u64, im_type: u8, data: &[u8]) -> bool {
            let n = super::im_send_len(unlocked(), data.len());
            n.zip(im::P2P_SEND_INSTANT.original())
                .is_some_and(|(n, f)| {
                    // SAFETY: the P2P sender's trampoline, with a buffer valid for `n` bytes.
                    original_bool(unsafe { f(peer, im_type, data.as_ptr(), n) })
                })
        }

        fn send_dg(&self, netsrc: i32, adr: &[u8; NETADR_LEN], data: &[u8]) -> bool {
            let (true, Some(f), Ok(n)) = (
                unlocked(),
                datagram::NET_SEND_PACKET.original(),
                i32::try_from(data.len()),
            ) else {
                return false;
            };
            // SAFETY: the trampoline, with an `n`-byte payload and a full address structure.
            original_bool(unsafe { f(netsrc, n, data.as_ptr(), adr.as_ptr().cast()) })
        }

        // A plain read of game tables: it runs under auth locks.
        fn is_member(&self, peer: u64) -> bool {
            datagram::live::is_member_or_host(peer)
        }

        fn session_nick(&self, peer: u64) -> netauth_engine::event::Nick {
            crate::net::auth::story::nick_for_session(peer)
        }

        fn retire(&self, peer: u64) {
            crate::net::auth::story::retire(peer);
        }

        fn forget_exempt(&self, adr: &netauth::addrbook::AdrKey) {
            crate::net::auth::dedicated::forget_if_peer(adr);
        }

        fn fire(&self, class: PeerAuthClass, _now_ms: u64) {
            let _ = super::fire(class, &crate::protections::LiveTelemetry);
        }

        fn opened(&self, peer: Nick, _now_ms: u64) {
            if !story::enabled() {
                return;
            }
            crate::protections::net::peer_auth::opened(&crate::protections::LiveTelemetry);
            story::count(peer, PacketCount::Opened);
        }

        fn refusal(&self, r: Refusal, _now_ms: u64) {
            diag::note_refusal(r);
        }

        fn story(&self, peer: u64, e: Event, _now_ms: u64) {
            if story::enabled() {
                story::record(story::nick_for(peer), e);
            }
            if matches!(e, Event::Expired | Event::Evicted) {
                story::forget(peer);
            }
        }

        fn story_lost(&self, n: u32) {
            story::lost(n);
        }

        fn count(&self, peer: Nick, c: PacketCount) {
            story::count(peer, c);
        }

        fn failed(&self, why: FailKind, join_target: bool, now_ms: u64) {
            if join_target {
                super::resolve::JOIN_HINT.clear();
            }
            notice::on_failed(why, join_target, now_ms);
        }

        fn password_changed(&self) {
            notice::on_password_changed();
        }
    }
}

pub fn im_send_len(unlocked: bool, len: usize) -> Option<u32> {
    u32::try_from(len).ok().filter(|_| unlocked)
}

/// Several originals set only `al` on some paths, so a detour that decides on the result reads
/// only the low byte. A pass-through returns the original's value unchanged.
pub fn original_bool(r: u32) -> bool {
    r & 0xFF != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Slot;
    use core::ffi::c_void;
    use std::cell::RefCell;

    #[test]
    fn mode_starts_then_ready_or_unavailable_and_unavailable_is_final() {
        let s = AuthState::new();
        assert_eq!(s.mode(), AuthMode::Starting);
        assert!(s.mark_ready());
        assert_eq!(s.mode(), AuthMode::Ready);
        assert!(!s.mark_ready());

        let s = AuthState::new();
        s.mark_unavailable();
        assert_eq!(s.mode(), AuthMode::Unavailable);
        assert!(!s.mark_ready());
        assert_eq!(s.mode(), AuthMode::Unavailable);

        let s = AuthState::new();
        assert!(s.mark_ready());
        s.mark_unavailable();
        assert_eq!(s.mode(), AuthMode::Unavailable);
    }

    #[test]
    fn only_ready_accepts_remote() {
        assert!(!AuthMode::Ready.refuses_remote());
        for m in [AuthMode::Starting, AuthMode::Unavailable] {
            assert!(m.refuses_remote(), "{m:?}");
        }
    }

    #[test]
    fn original_bool_reads_the_low_byte_only() {
        assert!(!original_bool(0));
        assert!(original_bool(1));
        assert!(original_bool(0xFF));
        assert!(!original_bool(0x100));
        assert!(!original_bool(0xDEAD_BE00));
        assert!(original_bool(0xDEAD_BE01));
    }

    #[test]
    fn im_send_len_refuses_with_a_lock_held_or_an_oversized_buffer() {
        assert_eq!(im_send_len(true, 0), Some(0));
        assert_eq!(im_send_len(true, 1022), Some(1022));
        let max = usize::try_from(u32::MAX).unwrap();
        assert_eq!(im_send_len(true, max), Some(u32::MAX));
        assert_eq!(im_send_len(true, max + 1), None);
        assert_eq!(im_send_len(false, 0), None);
        assert_eq!(im_send_len(false, 1022), None);
    }

    thread_local! {
        static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn seen(s: String) {
        SEEN.with(|v| v.borrow_mut().push(s));
    }

    fn take_seen() -> Vec<String> {
        SEEN.with(|v| core::mem::take(&mut *v.borrow_mut()))
    }

    unsafe extern "system" fn fake_send(a: i32, b: i32, c: *const u8, d: *const c_void) -> u32 {
        seen(format!("send {a} {b} {c:p} {d:p}"));
        0xABCD_EF00
    }
    unsafe extern "system" fn fake_get(a: *mut c_void, b: *mut c_void) -> u32 {
        seen(format!("get {a:p} {b:p}"));
        0x1234_5601
    }
    unsafe extern "system" fn fake_bundle(a: i32, b: *mut c_void, c: *const c_void) -> u32 {
        seen(format!("bundle {a} {b:p} {c:p}"));
        0x0000_0200
    }
    unsafe extern "system" fn fake_dw(
        a: i32,
        b: *const u64,
        c: u32,
        d: u8,
        e: *const u8,
        f: u32,
    ) -> usize {
        seen(format!("dw {a} {b:p} {c} {d:#x} {e:p} {f}"));
        0xFEED_F00D_0000_1234
    }
    unsafe extern "system" fn fake_p2p(a: u64, b: u8, c: *const u8, d: u32) -> u32 {
        seen(format!("p2p {a:#x} {b:#x} {c:p} {d}"));
        0xFFFF_FF00
    }

    fn p<T>(v: usize) -> *mut T {
        v as *mut T
    }

    #[test]
    fn pass_through_detours_forward_exact_args() {
        // SAFETY: each fake has its hook's exact signature; nothing else publishes these slots.
        unsafe {
            datagram::NET_SEND_PACKET.publish(fake_send as datagram::NetSendPacketFn as *mut _);
            datagram::NET_GET_PACKET.publish(fake_get as datagram::NetGetPacketFn as *mut _);
            datagram::NET_BUNDLE_SEND.publish(fake_bundle as datagram::BundleSendFn as *mut _);
            im::DW_INSTANT_SEND.publish(fake_dw as im::InstantSendFn as *mut _);
            im::P2P_SEND_INSTANT.publish(fake_p2p as im::P2pSendInstantFn as *mut _);
        }
        // SAFETY: every detour forwards to the fake just published; no pointer is dereferenced.
        let (send, get, bundle, dw, p2p) = unsafe {
            (
                datagram::hk_net_send_packet(2, -7, p(0x1110), p(0x2220)),
                datagram::hk_net_get_packet(p(0x3330), p(0)),
                datagram::hk_net_bundle_send(1, p(0x5550), p(0x6660)),
                im::hk_dw_instant_send_message(1, p(0xD0), 18, 0x68, p(0xE0), 0xFFE),
                im::hk_p2p_send_instant(0x0110_0001_0000_0007, 0x7B, p(0xF0), 0x3FE),
            )
        };
        assert_eq!(
            take_seen(),
            [
                "send 2 -7 0x1110 0x2220",
                "get 0x3330 0x0",
                "bundle 1 0x5550 0x6660",
                "dw 1 0xd0 18 0x68 0xe0 4094",
                "p2p 0x110000100000007 0x7b 0xf0 1022",
            ]
        );
        assert_eq!(
            (send, get, bundle, p2p),
            (0xABCD_EF00, 0x1234_5601, 0x0000_0200, 0xFFFF_FF00)
        );
        assert_eq!(dw, 0xFEED_F00D_0000_1234);
    }
}
