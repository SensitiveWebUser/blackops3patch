// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::sync::atomic::{AtomicU8, Ordering};

pub mod datagram;
pub mod dedicated;
pub mod diag;
pub mod fragment;
pub mod im;
pub mod notice;
pub mod published;
pub mod resolve;
pub mod sender;
pub mod story;

#[cfg(test)]
mod sim;
#[cfg(test)]
pub(crate) mod testkit;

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

    /// False, changing nothing, from any mode but `Starting`.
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

/// Starts the handshake worker. With `open` false, remote traffic stays refused until [`open`].
pub fn start(open: bool) -> bool {
    if mode() == AuthMode::Ready {
        return true;
    }
    match netauth_engine::worker::HsWorker::spawn(&ENGINE.rings) {
        Ok(w) => {
            #[cfg(windows)]
            datagram::live::warm();
            ready_or_stop(&AUTH, w, open)
        }
        Err(e) => {
            logging::warn!("auth: handshake worker thread not started ({e})");
            mark_unavailable();
            false
        }
    }
}

/// Lets remote traffic through to the checks. Does nothing once peer authentication is unavailable.
pub fn open() {
    let _ = AUTH.mark_ready();
}

fn ready_or_stop(auth: &AuthState, w: netauth_engine::worker::HsWorker, open: bool) -> bool {
    let ready = if open {
        auth.mark_ready()
    } else {
        auth.mode() == AuthMode::Starting
    };
    if !ready {
        w.stop();
    }
    ready
}

pub fn mark_unavailable() {
    AUTH.mark_unavailable();
    netauth_engine::prs::PRS.mark_unavailable();
}

/// Runs the engine's pending work for the fragment send hook. Never waits: a step whose
/// lock is busy is left for later.
#[cfg(windows)]
pub fn flush_from_send_hook(now_ms: u64) {
    if mode() == AuthMode::Ready
        && let Some(local) = datagram::live::locals(now_ms).identity()
    {
        ENGINE.flush(local, now_ms, &live::LiveEnv);
    }
}

#[cfg(windows)]
pub mod live {
    use netauth_engine::adr::NETADR_LEN;
    use netauth_engine::class::PeerAuthClass;
    use netauth_engine::driver::FailKind;
    use netauth_engine::engine::Env;
    use netauth_engine::event::{Event, Nick, PacketCount};
    use netauth_engine::locks;
    use netauth_engine::refusal::Refusal;
    use netauth_engine::worker::Rng;

    use super::story;

    use super::{datagram, diag, im, notice, original_bool, published};

    pub struct LiveEnv;

    impl Rng for LiveEnv {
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

    /// Whether this thread holds no auth lock. Never send while it holds one.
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
                    original_bool(published::without(|| {
                        // SAFETY: the P2P sender's trampoline, with a buffer valid for `n` bytes.
                        unsafe { f(peer, im_type, data.as_ptr(), n) }
                    }))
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
            original_bool(published::without(|| {
                // SAFETY: the trampoline, with an `n`-byte payload and a full address structure.
                unsafe { f(netsrc, n, data.as_ptr(), adr.as_ptr().cast()) }
            }))
        }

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

        fn failed(&self, peer: u64, why: FailKind, join_target: bool, current: bool, now_ms: u64) {
            if join_target {
                super::resolve::JOIN_HINT.forget(peer);
            }
            notice::on_failed(why, join_target && current, now_ms);
        }

        fn password_changed(&self) {
            notice::on_password_changed();
        }
    }
}

pub fn im_send_len(unlocked: bool, len: usize) -> Option<u32> {
    u32::try_from(len).ok().filter(|_| unlocked)
}

/// The `bool` a game function returned: only the low byte counts.
pub fn original_bool(r: u32) -> bool {
    r & 0xFF != 0
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn an_unavailable_install_stops_the_worker_and_reports_failure() {
        let engines = [
            (true, netauth_engine::test_engine!(with_prs)),
            (false, netauth_engine::test_engine!(with_prs)),
        ];
        for (open, (e, _)) in engines {
            let auth = AuthState::new();
            auth.mark_unavailable();
            let w = netauth_engine::worker::HsWorker::spawn(&e.rings).unwrap();
            assert!(!ready_or_stop(&auth, w, open));
            assert_eq!(auth.mode(), AuthMode::Unavailable);
            assert!(e.rings.stopped());
        }
    }

    #[test]
    fn a_start_that_waits_for_the_settings_runs_the_worker_and_stays_closed() {
        let (e, _) = netauth_engine::test_engine!(with_prs);
        let auth = AuthState::new();
        let w = netauth_engine::worker::HsWorker::spawn(&e.rings).unwrap();
        assert!(ready_or_stop(&auth, w, false));
        assert!(auth.mode().refuses_remote());
        assert!(!e.rings.stopped());
        assert!(auth.mark_ready());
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
        let _originals = (
            datagram::NET_SEND_PACKET.stand_in(fake_send),
            datagram::NET_GET_PACKET.stand_in(fake_get),
            datagram::NET_BUNDLE_SEND.stand_in(fake_bundle),
            im::DW_INSTANT_SEND.stand_in(fake_dw),
            im::P2P_SEND_INSTANT.stand_in(fake_p2p),
        );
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
        #[cfg(windows)]
        our_own_sends_publish_no_snapshot();
    }

    #[cfg(windows)]
    fn our_own_sends_publish_no_snapshot() {
        use netauth_engine::engine::Env as _;
        fn published() -> bool {
            published::is_member_or_host(5).is_some()
        }
        unsafe extern "system" fn send(_: i32, _: i32, _: *const u8, _: *const c_void) -> u32 {
            u32::from(!published())
        }
        unsafe extern "system" fn p2p(_: u64, _: u8, _: *const u8, _: u32) -> u32 {
            u32::from(!published())
        }
        let _originals = (
            datagram::NET_SEND_PACKET.stand_in(send),
            im::P2P_SEND_INSTANT.stand_in(p2p),
        );
        published::set(Some(resolve::TableSnapshot::from_rows(&[(5, None)])));
        let adr = [0u8; netauth_engine::adr::NETADR_LEN];
        assert!(live::LiveEnv.send_im(7, 0x7B, &[1, 2]), "withdrawn");
        assert!(live::LiveEnv.send_dg(0, &adr, &[1, 2]), "withdrawn");
        assert!(published(), "and put back");
        published::set(None);
    }

    #[cfg(windows)]
    #[test]
    fn a_failed_join_forgets_its_lobby_and_another_failure_does_not() {
        use netauth_engine::driver::FailKind;
        use netauth_engine::engine::Env as _;
        const PEER: u64 = 0x0110_0001_0000_7001;
        const NOW: u64 = 9_000_000;
        assert!(notice::claim_for_test(NOW));
        resolve::JOIN_HINT.note_request(PEER, NOW);
        for (join_target, kept) in [(false, true), (true, false)] {
            live::LiveEnv.failed(PEER, FailKind::NoAnswer, join_target, false, NOW);
            assert_eq!(resolve::JOIN_HINT.expects(PEER, NOW), Some(kept));
        }
        let later = NOW + netauth::limits::NOTICE_PERIOD_MS;
        live::LiveEnv.failed(PEER, FailKind::NoAnswer, true, false, later);
        assert!(notice::claim_for_test(later), "no box for an earlier join");
    }
}
