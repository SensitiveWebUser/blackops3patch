// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::hooks::Hook;
use crate::net::P2pVerdict;
use crate::protections::Decision;
use crate::protections::sites::GsP2pInput;
pub use crate::protections::steam::gs_p2p_oversize::{GS_P2P_BUF, fits_gs_p2p_buffer};

pub type GsP2pPumpFn = unsafe extern "system" fn(*mut core::ffi::c_void);

pub static GS_P2P_PUMP: Hook<GsP2pPumpFn> =
    Hook::new("hkLiveSteam_GsP2pPump", game_data::addr::STEAM_GS_P2P_PUMP).protective();

pub const MAX_DRAINS_PER_CALL: u32 = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Pending {
    NoInterface,
    Empty,
    Packet(u32),
}

pub trait GsP2pQueue {
    fn available(&mut self) -> Pending;
    fn read(&mut self, dest: &mut [u8], cub: u32, size: &mut u32, remote: &mut u64) -> bool;
    fn filter(&mut self, data: &[u8], size: u32, remote: u64) -> P2pVerdict;
    fn dispatch(&mut self, remote: u64, first: u32, buf: &[u8; GS_P2P_BUF], size: u32);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PumpEnd {
    NoInterface,
    Empty,
    ReadFailed,
    OversizeLeft,
    DrainCap,
    NoContext,
}

pub const fn dispatchable(requested: u32, got: u32) -> bool {
    got <= requested && (got as usize) <= GS_P2P_BUF && got >= 4
}

/// The stock pump with the oversize branch replaced: every pass reads a packet (handled, dropped
/// or drained with a buffer-sized read, which dequeues it) or returns.
pub fn pump(
    q: &mut impl GsP2pQueue,
    buf: &mut [u8; GS_P2P_BUF],
    mut gate: impl FnMut(&GsP2pInput) -> Decision,
) -> PumpEnd {
    let mut remote = 0u64;
    let mut drains = 0u32;
    loop {
        let size = match q.available() {
            Pending::NoInterface => return PumpEnd::NoInterface,
            Pending::Empty => return PumpEnd::Empty,
            Pending::Packet(size) => size,
        };
        if fits_gs_p2p_buffer(size) {
            let mut got = size;
            if !q.read(&mut buf[..], size, &mut got, &mut remote) {
                return PumpEnd::ReadFailed;
            }
            if !dispatchable(size, got)
                || q.filter(buf.get(..got as usize).unwrap_or(&[]), got, remote) == P2pVerdict::Drop
            {
                drains = drains.saturating_add(1);
                if drains >= MAX_DRAINS_PER_CALL {
                    return PumpEnd::DrainCap;
                }
                continue;
            }
            let first = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
            q.dispatch(remote, first, buf, got);
            continue;
        }
        if gate(&GsP2pInput { size }) == Decision::Continue {
            return PumpEnd::OversizeLeft;
        }
        if drains >= MAX_DRAINS_PER_CALL {
            return PumpEnd::DrainCap;
        }
        drains = drains.saturating_add(1);
        let mut got = 0u32;
        let mut sender = 0u64;
        #[allow(clippy::cast_possible_truncation)]
        let cub = GS_P2P_BUF as u32;
        if !q.read(&mut buf[..], cub, &mut got, &mut sender) {
            return PumpEnd::ReadFailed;
        }
    }
}

/// Without a live context it pumps nothing: falling back to the stock pump would bring back the
/// spin and skip every filter.
pub fn pump_or_refuse<Q: GsP2pQueue>(
    q: Option<Q>,
    buf: &mut [u8; GS_P2P_BUF],
    gate: impl FnMut(&GsP2pInput) -> Decision,
) -> PumpEnd {
    match q {
        Some(mut q) => pump(&mut q, buf, gate),
        None => PumpEnd::NoContext,
    }
}

/// A context that did not resolve counts as the hook not running, so online play is refused.
pub fn require_context(report: &mut crate::hooks::Report, resolves: bool) {
    let name = crate::hooks::Slot::name(&GS_P2P_PUMP);
    if !resolves && report.mark_not_live(name) {
        logging::warn!("hook: {name} has no live context - counted as not running");
    }
}

#[cfg(windows)]
pub use sys::{context_resolves, hk_gs_p2p_pump};

#[cfg(windows)]
mod sys {
    use super::*;
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicBool, Ordering};

    use crate::hooks::{FnPtr, game_fn, game_ptr};
    use crate::protections::LiveTelemetry;
    use crate::protections::sites;
    use game_data::addr;

    type GetPipeFn = unsafe extern "system" fn() -> i32;
    type ContextInitFn = unsafe extern "system" fn(*mut c_void) -> u8;
    type DispatchFn = unsafe extern "system" fn(u64, u32, *const u8, u32);
    type IsAvailableFn = unsafe extern "system" fn(usize, *mut u32, i32) -> u8;
    type ReadFn = unsafe extern "system" fn(usize, *mut u8, u32, *mut u32, *mut u64, i32) -> u8;

    struct Live {
        pipe: GetPipeFn,
        init: ContextInitFn,
        dispatch: DispatchFn,
        context: *mut c_void,
        networking: *const usize,
    }

    impl Live {
        fn resolve() -> Option<Self> {
            let slot = game_ptr(addr::STEAM_GS_GET_HSTEAMPIPE_IAT)?;
            // SAFETY: the game's import slot for SteamGameServer_GetHSteamPipe, loader-filled.
            let pipe = unsafe { slot.cast::<usize>().as_ptr().read() };
            let pipe = core::ptr::NonNull::new(pipe as *mut c_void)?;
            // SAFETY: `pipe` is SteamGameServer_GetHSteamPipe, `i32()`.
            let pipe = unsafe { GetPipeFn::from_raw(pipe) };
            // SAFETY: the context filler, `bool(void*)`.
            let init = unsafe { game_fn::<ContextInitFn>(addr::STEAM_GS_CONTEXT_INIT) }?;
            // SAFETY: the packet handler, `void(u64, u32, const u8*, u32)`.
            let dispatch = unsafe { game_fn::<DispatchFn>(addr::STEAM_P2P_DISPATCH) }?;
            Some(Self {
                pipe,
                init,
                dispatch,
                context: game_ptr(addr::STEAM_GS_CONTEXT)?.as_ptr(),
                networking: game_ptr(addr::STEAM_GS_NETWORKING_IFACE)?.as_ptr().cast(),
            })
        }

        fn interface(&self) -> Option<usize> {
            // SAFETY: SteamGameServer_GetHSteamPipe takes nothing and only reads.
            if unsafe { (self.pipe)() } == 0 {
                return None;
            }
            // SAFETY: a pointer-sized `.data` word of the game's context global.
            let mut p = unsafe { self.networking.read_volatile() };
            if p == 0 {
                // SAFETY: the context filler with the context global, as the stock pump calls it.
                let _ = unsafe { (self.init)(self.context) };
                // SAFETY: as above.
                p = unsafe { self.networking.read_volatile() };
            }
            (p != 0).then_some(p)
        }

        /// # Safety
        /// `iface` is a live `ISteamNetworking*` and `F` the signature of its slot `index`.
        unsafe fn method<F: FnPtr>(iface: usize, index: usize) -> Option<F> {
            // SAFETY: word 0 of a Steam interface object is its vtable, of at least three slots.
            let vtable = unsafe { (iface as *const *const usize).read() };
            // SAFETY: as above.
            let f = unsafe { vtable.add(index).read() };
            let f = core::ptr::NonNull::new(f as *mut c_void)?;
            // SAFETY: forwarded from this function's contract.
            Some(unsafe { F::from_raw(f) })
        }
    }

    impl GsP2pQueue for Live {
        fn available(&mut self) -> Pending {
            let Some(iface) = self.interface() else {
                return Pending::NoInterface;
            };
            // SAFETY: slot 1 of ISteamNetworking is IsP2PPacketAvailable.
            let Some(f) = (unsafe {
                Self::method::<IsAvailableFn>(
                    iface,
                    game_data::steam::NETWORKING_IS_P2P_PACKET_AVAILABLE,
                )
            }) else {
                return Pending::NoInterface;
            };
            let mut size = 0u32;
            // SAFETY: a local out-parameter and channel 0.
            if unsafe { f(iface, &mut size, 0) } == 0 {
                return Pending::Empty;
            }
            Pending::Packet(size)
        }

        fn read(&mut self, dest: &mut [u8], cub: u32, size: &mut u32, remote: &mut u64) -> bool {
            let cub = cub.min(u32::try_from(dest.len()).unwrap_or(u32::MAX));
            let Some(iface) = self.interface() else {
                return false;
            };
            // SAFETY: slot 2 of ISteamNetworking is ReadP2PPacket.
            let Some(f) = (unsafe {
                Self::method::<ReadFn>(iface, game_data::steam::NETWORKING_READ_P2P_PACKET)
            }) else {
                return false;
            };
            // SAFETY: `dest` is writable for `cub` bytes; the out-parameters are locals.
            unsafe { f(iface, dest.as_mut_ptr(), cub, size, remote, 0) != 0 }
        }

        fn filter(&mut self, data: &[u8], size: u32, remote: u64) -> P2pVerdict {
            crate::steam::classify_peer_packet(data, size, remote)
        }

        fn dispatch(&mut self, remote: u64, first: u32, buf: &[u8; GS_P2P_BUF], size: u32) {
            // SAFETY: the stock pump's call, with its arguments in its order.
            unsafe { (self.dispatch)(remote, first, buf.as_ptr(), size) }
        }
    }

    pub fn context_resolves() -> bool {
        Live::resolve().is_some()
    }

    static NO_CONTEXT_SAID: AtomicBool = AtomicBool::new(false);

    // STEAM-032: Oversized P2P packets that freeze a host.
    pub unsafe extern "system" fn hk_gs_p2p_pump(_server: *mut c_void) {
        let mut buf = [0u8; GS_P2P_BUF];
        let end = pump_or_refuse(Live::resolve(), &mut buf, |i| {
            sites::gs_p2p_pending(i, &LiveTelemetry)
        });
        if end == PumpEnd::NoContext && !NO_CONTEXT_SAID.swap(true, Ordering::Relaxed) {
            logging::warn!("p2p: game-server pump has no live context - packets left pending");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::VecDeque;

    #[derive(Default)]
    struct FakeQueue {
        packets: VecDeque<(u64, Vec<u8>)>,
        no_interface: bool,
        fail_reads: bool,
        drain_keeps_packet: bool,
        reported_size: Option<u32>,
        interface_gone_on_read: bool,
        filter_with: Option<(bool, bool)>,
        handled: Vec<(u64, u32, Vec<u8>)>,
        reads: u32,
        max_cub_over_len: bool,
    }

    impl FakeQueue {
        fn from_packets(packets: Vec<Vec<u8>>) -> Self {
            Self {
                packets: packets
                    .into_iter()
                    .enumerate()
                    .map(|(i, p)| (i as u64 + 1, p))
                    .collect(),
                ..Self::default()
            }
        }
        fn with(sizes: &[usize]) -> Self {
            Self::from_packets(
                sizes
                    .iter()
                    .enumerate()
                    .map(|(i, &n)| (0..n).map(|j| (i + j) as u8).collect())
                    .collect(),
            )
        }
    }

    impl GsP2pQueue for FakeQueue {
        fn available(&mut self) -> Pending {
            if self.no_interface {
                return Pending::NoInterface;
            }
            match self.packets.front() {
                None => Pending::Empty,
                Some((_, p)) => Pending::Packet(u32::try_from(p.len()).unwrap_or(u32::MAX)),
            }
        }

        fn read(&mut self, dest: &mut [u8], cub: u32, size: &mut u32, remote: &mut u64) -> bool {
            self.reads += 1;
            if cub as usize > dest.len() {
                self.max_cub_over_len = true;
            }
            if self.fail_reads {
                return false;
            }
            if self.interface_gone_on_read {
                self.no_interface = true;
                return false;
            }
            let Some((who, p)) = self.packets.front().cloned() else {
                return false;
            };
            let n = p.len().min(cub as usize).min(dest.len());
            dest[..n].copy_from_slice(&p[..n]);
            *size = self.reported_size.unwrap_or(n as u32);
            *remote = who;
            let oversize = p.len() >= GS_P2P_BUF;
            if !(oversize && self.drain_keeps_packet) {
                self.packets.pop_front();
            }
            true
        }

        fn filter(&mut self, data: &[u8], size: u32, _remote: u64) -> P2pVerdict {
            match self.filter_with {
                None => P2pVerdict::Pass,
                Some((friends_only, friend)) => client_verdict(data, size, friends_only, friend),
            }
        }

        fn dispatch(&mut self, remote: u64, first: u32, buf: &[u8; GS_P2P_BUF], size: u32) {
            self.handled
                .push((remote, first, buf[..size as usize].to_vec()));
        }
    }

    fn client_verdict(data: &[u8], size: u32, friends_only: bool, friend: bool) -> P2pVerdict {
        crate::net::p2p::classify_and_report_p2p(
            data,
            size,
            friends_only,
            || friend,
            |_| Decision::Continue,
            &crate::protections::CountOnly,
        )
    }

    fn typed(t: u8, len: usize) -> Vec<u8> {
        let mut p: Vec<u8> = (0..len).map(|j| (j as u8).wrapping_add(0x40)).collect();
        if let Some(b) = p.get_mut(5) {
            *b = t;
        }
        p
    }

    fn block_oversize(i: &GsP2pInput) -> Decision {
        if fits_gs_p2p_buffer(i.size) {
            Decision::Continue
        } else {
            Decision::Block
        }
    }

    #[test]
    fn small_packets_are_handled_as_the_stock_pump_does() {
        let mut q = FakeQueue::with(&[8, 0xFFF, 4]);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        let sizes: Vec<usize> = q.handled.iter().map(|h| h.2.len()).collect();
        assert_eq!(sizes, [8, 0xFFF, 4]);
        assert_eq!(q.handled[0].0, 1);
        assert_eq!(q.handled[0].1, u32::from_le_bytes([0, 1, 2, 3]));
        assert_eq!(q.handled[2].0, 3);
    }

    #[test]
    fn boundary_sizes_are_read_or_drained() {
        let mut q = FakeQueue::with(&[0xFFF, 0x1000, 0x10_0000, 16]);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        let sizes: Vec<usize> = q.handled.iter().map(|h| h.2.len()).collect();
        assert_eq!(sizes, [0xFFF, 16]);
        assert!(q.packets.is_empty());
        assert_eq!(q.reads, 4);
        assert!(!q.max_cub_over_len);
    }

    #[test]
    fn drains_are_capped_per_call() {
        let n = MAX_DRAINS_PER_CALL as usize + 5;
        let mut q = FakeQueue::with(&vec![0x2000; n]);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::DrainCap);
        assert_eq!(q.packets.len(), 5);
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        assert!(q.handled.is_empty());
    }

    #[test]
    fn a_drain_that_dequeues_nothing_still_returns() {
        let mut q = FakeQueue::with(&[0x1000]);
        q.drain_keeps_packet = true;
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::DrainCap);
        assert_eq!(q.reads, MAX_DRAINS_PER_CALL);
    }

    #[test]
    fn the_stock_exits_and_an_ungated_oversize_packet_return() {
        let mut buf = [0u8; GS_P2P_BUF];
        let mut q = FakeQueue::with(&[8]);
        q.no_interface = true;
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::NoInterface);
        assert_eq!(q.reads, 0);

        let mut q = FakeQueue::with(&[8]);
        q.fail_reads = true;
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::ReadFailed);
        assert!(q.handled.is_empty());

        let mut q = FakeQueue::with(&[0x1000]);
        q.fail_reads = true;
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::ReadFailed);

        let mut q = FakeQueue::with(&[0x1000, 8]);
        let r = pump(&mut q, &mut buf, |_| Decision::Continue);
        assert_eq!(r, PumpEnd::OversizeLeft);
        assert_eq!(q.reads, 0);
    }

    #[test]
    fn dispatchable_table() {
        let table: [(u32, u32, bool); 10] = [
            (8, 8, true),
            (8, 4, true),
            (8, 9, false),
            (8, 3, false),
            (4, 4, true),
            (3, 3, false),
            (0, 0, false),
            (0xFFF, 0xFFF, true),
            (0xFFF, 0x1000, false),
            (u32::MAX, 0x1001, false),
        ];
        for (requested, got, ok) in table {
            assert_eq!(dispatchable(requested, got), ok, "{requested:#x} {got:#x}");
        }
    }

    #[test]
    fn a_read_reporting_more_than_requested_is_dropped() {
        let mut q = FakeQueue::with(&[8, 16]);
        q.reported_size = Some(17);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        assert!(q.handled.is_empty());
        assert_eq!(q.reads, 2);
    }

    #[test]
    fn a_read_reporting_more_than_the_buffer_is_dropped() {
        let mut q = FakeQueue::with(&[0xFFF]);
        q.reported_size = Some(0x2000);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        assert!(q.handled.is_empty());
    }

    #[test]
    fn a_packet_shorter_than_a_dword_is_dropped() {
        let mut q = FakeQueue::with(&[0, 1, 3, 4]);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        let sizes: Vec<usize> = q.handled.iter().map(|h| h.2.len()).collect();
        assert_eq!(sizes, [4]);
        assert_eq!(q.reads, 4);
    }

    #[test]
    fn dropped_reads_count_against_the_drain_cap() {
        let n = MAX_DRAINS_PER_CALL as usize + 3;
        let mut q = FakeQueue::with(&vec![8; n]);
        q.reported_size = Some(9);
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::DrainCap);
        assert_eq!(q.packets.len(), 3);
        assert!(q.handled.is_empty());
    }

    #[test]
    fn an_interface_lost_before_the_read_ends_the_call() {
        for size in [8, 0x1000] {
            let mut q = FakeQueue::with(&[size]);
            q.interface_gone_on_read = true;
            let mut buf = [0u8; GS_P2P_BUF];
            assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::ReadFailed);
            assert!(q.handled.is_empty());
            assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::NoInterface);
        }
    }

    fn filter_mix() -> Vec<Vec<u8>> {
        use crate::net::p2p::{IM_CBUF_A, IM_DW_CONNECTED, IM_JOIN_REQUEST, IM_LOBBY_MESSAGE};
        vec![
            typed(IM_JOIN_REQUEST, 32),
            typed(IM_CBUF_A, 32),
            typed(IM_DW_CONNECTED, 32),
            typed(IM_LOBBY_MESSAGE, 32),
            typed(50, 32),
            typed(IM_JOIN_REQUEST, 5),
        ]
    }

    #[test]
    fn packets_the_client_filter_drops_are_dropped_here_too() {
        let packets = filter_mix();
        for (friends_only, friend) in [(true, false), (true, true), (false, false)] {
            let mut q = FakeQueue::from_packets(packets.clone());
            q.filter_with = Some((friends_only, friend));
            let mut buf = [0u8; GS_P2P_BUF];
            assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
            let want: Vec<Vec<u8>> = packets
                .iter()
                .filter(|p| {
                    client_verdict(p, p.len() as u32, friends_only, friend) == P2pVerdict::Pass
                })
                .cloned()
                .collect();
            let got: Vec<Vec<u8>> = q.handled.iter().map(|h| h.2.clone()).collect();
            assert_eq!(got, want, "friends_only={friends_only} friend={friend}");
            assert_eq!(q.reads as usize, packets.len());
        }
    }

    #[test]
    fn friends_only_from_a_stranger_keeps_only_the_ordinary_type() {
        let mut q = FakeQueue::from_packets(filter_mix());
        q.filter_with = Some((true, false));
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        let types: Vec<Option<u8>> = q.handled.iter().map(|h| h.2.get(5).copied()).collect();
        assert_eq!(types, [Some(50)]);
    }

    #[test]
    fn an_accepted_packet_is_dispatched_unchanged() {
        use crate::net::p2p::IM_LOBBY_MESSAGE;
        let p = typed(IM_LOBBY_MESSAGE, 0x80);
        let mut q = FakeQueue::from_packets(vec![p.clone()]);
        q.filter_with = Some((true, true));
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::Empty);
        assert_eq!(q.handled.len(), 1);
        let (remote, first, data) = &q.handled[0];
        assert_eq!(*remote, 1);
        assert_eq!(*first, u32::from_le_bytes([p[0], p[1], p[2], p[3]]));
        assert_eq!(data, &p);
    }

    #[test]
    fn filter_drops_count_against_the_drain_cap() {
        use crate::net::p2p::IM_JOIN_REQUEST;
        let n = MAX_DRAINS_PER_CALL as usize + 2;
        let mut q = FakeQueue::from_packets(vec![typed(IM_JOIN_REQUEST, 16); n]);
        q.filter_with = Some((false, false));
        let mut buf = [0u8; GS_P2P_BUF];
        assert_eq!(pump(&mut q, &mut buf, block_oversize), PumpEnd::DrainCap);
        assert_eq!(q.packets.len(), 2);
        assert!(q.handled.is_empty());
    }

    #[test]
    fn no_context_pumps_nothing() {
        let mut buf = [0u8; GS_P2P_BUF];
        let mut asked = false;
        let end = pump_or_refuse(None::<FakeQueue>, &mut buf, |_| {
            asked = true;
            Decision::Block
        });
        assert_eq!(end, PumpEnd::NoContext);
        assert!(!asked);
        assert_eq!(buf, [0u8; GS_P2P_BUF]);
        let q = FakeQueue::with(&[8, 0x1000]);
        let end = pump_or_refuse(Some(q), &mut buf, block_oversize);
        assert_eq!(end, PumpEnd::Empty);
    }

    #[test]
    fn an_unresolved_context_counts_the_hook_as_missing() {
        let name = crate::hooks::Slot::name(&GS_P2P_PUMP);
        let mut r = crate::hooks::Report::with_protective(1, 0, &[(name, true)]);
        require_context(&mut r, true);
        assert!(r.is_live(name));
        require_context(&mut r, false);
        assert!(!r.is_live(name));
        assert_eq!(
            crate::hooks::online_extras_missing(|n| n != name || r.is_live(n)),
            1
        );
    }

    #[test]
    fn the_gate_sees_only_oversize_packets() {
        let mut q = FakeQueue::with(&[1, 0xFFF, 0x1000, 0x1234_5678]);
        let mut buf = [0u8; GS_P2P_BUF];
        let mut seen = Vec::new();
        let _ = pump(&mut q, &mut buf, |i| {
            seen.push(i.size);
            Decision::Block
        });
        assert_eq!(seen, [0x1000, 0x1234_5678]);
    }

    proptest! {
        #[test]
        fn always_makes_progress_and_never_overruns_the_buffer(
            sizes in proptest::collection::vec(
                prop_oneof![0usize..0x1000, 0x1000usize..0x2_0000, Just(0xFFF), Just(0x1000)],
                0..40,
            ),
        ) {
            let mut q = FakeQueue::with(&sizes);
            let mut buf = [0u8; GS_P2P_BUF];
            let dropped = sizes.iter().filter(|&&n| !(4..GS_P2P_BUF).contains(&n)).count();
            let mut calls = 0;
            while !q.packets.is_empty() {
                let end = pump(&mut q, &mut buf, block_oversize);
                prop_assert!(matches!(end, PumpEnd::Empty | PumpEnd::DrainCap));
                calls += 1;
                prop_assert!(calls <= 1 + dropped / MAX_DRAINS_PER_CALL as usize);
            }
            prop_assert!(!q.max_cub_over_len);
            prop_assert_eq!(q.reads as usize, sizes.len());
            let handled: Vec<usize> = q.handled.iter().map(|h| h.2.len()).collect();
            let want: Vec<usize> = sizes
                .iter()
                .copied()
                .filter(|&n| (4..GS_P2P_BUF).contains(&n))
                .collect();
            prop_assert_eq!(handled, want);
        }
    }
}
