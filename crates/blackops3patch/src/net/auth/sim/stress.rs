// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use netauth::limits::{HS_TIMEOUT_MS, LOCK_TRY_MAX};
use netauth_engine::driver::FailKind;
use netauth_engine::engine::IDLE_TICK_MS;
use netauth_engine::locks;
use netauth_engine::refusal::Refusal;
use netauth_engine::testkit::fixture::init_bytes;

use super::*;
use crate::net::P2pVerdict;
use crate::net::gs_p2p::{GS_P2P_BUF, GsP2pQueue, MAX_DRAINS_PER_CALL, Pending, PumpEnd, pump};
use crate::protections::CountOnly;
use crate::protections::sites::{GsP2pInput, gs_p2p_pending};

fn tries<R>(f: impl FnOnce() -> R) -> (R, u32) {
    let before = locks::acquired();
    let r = f();
    (r, locks::acquired() - before)
}

#[test]
fn sim_failed_handshake_never_blocks_game_thread() {
    let mut net = Net::new();
    let j = net.add(xuid(1), None);
    let m = net.add(xuid(2), None);
    let h = net.add(xuid(3), None);
    net.connect(m, j);
    net.lobby(&[j, m, h]);
    net.peers[j].stalled.store(true, Ordering::Relaxed);
    net.tap = Box::new(|w, _| match w {
        Wire::Im { from, to, .. } if *from == xuid(3) || *to == xuid(3) => Tap::Drop,
        _ => Tap::Pass,
    });
    net.p(j).e().mark_join_target(xuid(3));
    let (ah, am, aj) = (net.p(h).adr, net.p(m).adr, net.p(j).adr);
    let start = net.now;
    let frames = ms(30_000);
    let mut worst = 0u32;
    let mut failed_at = None;
    for f in 0..frames {
        let now = net.now;
        let jp = net.p(j);
        let game = locks::game_thread();
        for n in [
            tries(|| jp.send_im(xuid(3), LOBBY_IM, b"join", now)).1,
            tries(|| jp.send_dg(&ah, &e0(xuid(3), xuid(1), &[1; 40]), now)).1,
            tries(|| jp.send_dg(&am, &game_dg(60, f as u8), now)).1,
            tries(|| jp.tick(now)).1,
        ] {
            worst = worst.max(n);
        }
        drop(game);
        net.send_dg(m, &aj, &game_dg(60, f as u8));
        net.frame();
        if failed_at.is_none() && net.p(j).has_failed() {
            failed_at = Some(net.now - start);
        }
    }
    net.frames(6);
    assert!(
        worst < LOCK_TRY_MAX as u32,
        "{worst} lock tries in one call"
    );
    let at = failed_at.expect("the join failed");
    assert!(
        (HS_TIMEOUT_MS..=HS_TIMEOUT_MS + IDLE_TICK_MS + FRAME_MS).contains(&at),
        "{at}"
    );
    assert_eq!(
        net.p(j).env().failed.lock().unwrap()[0],
        (FailKind::NoAnswer, true)
    );
    assert!(!net.p(j).live(xuid(3)));
    assert_eq!(net.p(m).take_got().len(), frames);
    assert_eq!(net.p(j).take_got().len(), frames);
    assert!(
        drain_jobs(net.p(j).e()) >= 1,
        "no handshake job was left for the worker"
    );
}

fn load(peers: &[Peer], me: usize, clock: &AtomicU64, run: &dyn Fn(usize) -> bool) -> usize {
    let p = &peers[me];
    let other = &peers[1 - me];
    let mut i = 0usize;
    while run(i) {
        let now = clock.fetch_add(1, Ordering::Relaxed);
        match i % 8 {
            0 => {
                p.send_dg(&other.adr, &game_dg(80, i as u8), now);
            }
            1 => {
                p.send_im(other.local, LOBBY_IM, &[i as u8; 40], now);
            }
            2 => {
                let _ = p.send_im(xuid(0x5000 + (i as u64 % 64)), LOBBY_IM, b"x", now);
            }
            3 => {
                let _ = p.recv_im(
                    xuid(0x6000 + (i as u64 % 512)),
                    HS_IM_TYPE,
                    &init_bytes(1 + i as u32),
                    now,
                );
            }
            4 => {
                let mut d = game_dg(40, 0);
                d.extend_from_slice(&[0xEE; 16]);
                let _ = p.recv_dg(other.local, &other.adr, d, now);
            }
            5 => {
                drain_jobs(p.e());
            }
            _ => p.tick(now),
        }
        for pk in p.env().take_out() {
            match pk {
                Packet::Im {
                    from,
                    to,
                    im_type,
                    data,
                } if to == other.local => {
                    let _ = other.recv_im(from, im_type, &data, now);
                }
                Packet::Dg { adr, data, .. } if adr == other.adr => {
                    let _ = other.recv_dg(p.local, &p.adr, data, now);
                }
                _ => {}
            }
        }
        assert_eq!(locks::held_count(), 0);
        i += 1;
    }
    i
}

fn lock_order_under_load(run: &'static (dyn Fn(usize) -> bool + Sync), deadline: Duration) {
    let mut net = Net::new();
    let a = net.add(xuid(1), Some(b"pw"));
    let b = net.add(xuid(2), Some(b"pw"));
    net.connect(a, b);
    net.lobby(&[a, b]);
    let peers: &'static [Peer] = Box::leak(std::mem::take(&mut net.peers).into_boxed_slice());
    let clock: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(net.now)));
    let threads: Vec<_> = (0..4)
        .map(|t| std::thread::spawn(move || load(peers, t % 2, clock, run)))
        .collect();
    let until = Instant::now() + deadline;
    while threads.iter().any(|t| !t.is_finished()) {
        assert!(Instant::now() < until, "a hook thread is stuck: deadlock");
        std::thread::sleep(Duration::from_millis(5));
    }
    let ops: usize = threads.into_iter().map(|t| t.join().unwrap()).sum();
    assert!(ops >= 4);
    assert!(peers[0].live(peers[1].local) && peers[1].live(peers[0].local));
}

#[test]
fn sim_lock_order_under_load() {
    static RUN: fn(usize) -> bool = |i| i < 4000;
    lock_order_under_load(&RUN, Duration::from_secs(120));
}

#[test]
#[ignore = "real time: ten seconds of wall clock on four threads"]
fn sim_lock_order_under_load_10s() {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now);
    static RUN: fn(usize) -> bool = |_| START.get().unwrap().elapsed() < Duration::from_secs(10);
    lock_order_under_load(&RUN, Duration::from_secs(60));
}

#[derive(Default)]
struct GsQueue {
    packets: VecDeque<(u64, Vec<u8>)>,
    queries: usize,
    handled: Vec<(u64, usize)>,
}

impl GsP2pQueue for GsQueue {
    fn available(&mut self) -> Pending {
        self.queries += 1;
        match self.packets.front() {
            None => Pending::Empty,
            Some((_, p)) => Pending::Packet(p.len() as u32),
        }
    }
    fn read(&mut self, dest: &mut [u8], cub: u32, size: &mut u32, remote: &mut u64) -> bool {
        let Some((who, p)) = self.packets.pop_front() else {
            return false;
        };
        let n = p.len().min(cub as usize).min(dest.len());
        dest[..n].copy_from_slice(&p[..n]);
        *size = n as u32;
        *remote = who;
        true
    }
    fn filter(&mut self, _data: &[u8], _size: u32, _remote: u64) -> P2pVerdict {
        P2pVerdict::Pass
    }
    fn dispatch(&mut self, remote: u64, _first: u32, _buf: &[u8; GS_P2P_BUF], size: u32) {
        self.handled.push((remote, size as usize));
    }
}

fn stock_pump(q: &mut GsQueue, spins: usize) -> Option<usize> {
    let mut buf = [0u8; GS_P2P_BUF];
    for _ in 0..spins {
        match q.available() {
            Pending::Packet(n) if (n as usize) < GS_P2P_BUF => {
                let (mut got, mut who) = (0, 0);
                q.read(&mut buf, n, &mut got, &mut who);
                q.dispatch(who, 0, &buf, got);
            }
            Pending::Packet(_) => {}
            _ => return Some(q.handled.len()),
        }
    }
    None
}

#[test]
fn sim_freeze_scenario() {
    let mut net = Net::new();
    let h = net.add(xuid(1), Some(b"private"));
    let m = net.add(xuid(2), Some(b"private"));
    let j = net.add(xuid(3), Some(b"private"));
    net.connect(m, h);
    net.connect(j, h);
    net.lobby(&[h, m, j]);
    let frames_with = |q: &mut GsQueue| {
        q.packets.push_back((xuid(2), vec![1; 200]));
        q.packets.push_back((xuid(3), vec![2; 0x1000 + 0x400]));
        q.packets.push_back((xuid(2), vec![3; 300]));
        q.packets.push_back((xuid(3), vec![4; 0xFFF]));
    };

    let mut q = GsQueue::default();
    frames_with(&mut q);
    assert_eq!(stock_pump(&mut q, 100_000), None);
    assert_eq!(q.handled.len(), 1);

    let mut q = GsQueue::default();
    let (ah, am, aj) = (net.p(h).adr, net.p(m).adr, net.p(j).adr);
    let inits = net.hs_count(fixture::INIT);
    let frames = 120usize;
    for f in 0..frames {
        if f % 10 == 0 {
            frames_with(&mut q);
        }
        let before = q.queries;
        let mut buf = [0u8; GS_P2P_BUF];
        let end = pump(&mut q, &mut buf, |i: &GsP2pInput| {
            gs_p2p_pending(i, &CountOnly)
        });
        assert_eq!(end, PumpEnd::Empty);
        assert!(q.queries - before <= 4 * 2 + MAX_DRAINS_PER_CALL as usize + 1);
        net.send_dg(h, &am, &e0(xuid(2), xuid(1), &[f as u8; 900]));
        net.send_dg(h, &aj, &e0(xuid(3), xuid(1), &[f as u8; 900]));
        net.send_dg(m, &ah, &e0(xuid(1), xuid(2), &[f as u8; 60]));
        net.send_dg(j, &ah, &e0(xuid(1), xuid(3), &[f as u8; 60]));
        net.frame();
    }
    net.frames(6);
    assert_eq!(q.handled.len(), frames / 10 * 3);
    assert!(q.handled.iter().all(|(_, n)| *n < GS_P2P_BUF));
    assert_eq!(net.p(h).take_got().len(), 2 * frames);
    assert_eq!(net.p(m).take_got().len(), frames);
    assert_eq!(net.p(j).take_got().len(), frames);
    assert_eq!(net.hs_count(fixture::INIT), inits);
    for p in [h, m, j] {
        assert_eq!(net.p(p).refused(Refusal::DatagramUnresolved), 0);
        assert!(net.p(p).fires().is_empty());
    }
}
