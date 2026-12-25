// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::AtomicU64;

use netauth::limits::*;
use netauth::session::Kind;

use crate::driver::FailKind;
use crate::engine::Sent;
use crate::event::Event;
use crate::test_engine;
use crate::testkit::fixture::*;
use crate::testkit::{A, B, T0, drain_jobs, splitmix_fill};

const STEP: u64 = 10;

struct Net {
    links: BTreeMap<(u32, u32), VecDeque<(u64, Packet)>>,
    lat: u64,
    loss: u64,
    rng: AtomicU64,
    stalls: Vec<(u64, u64, u64)>,
}

impl Net {
    fn new(lat: u64) -> Self {
        Net {
            links: BTreeMap::new(),
            lat,
            loss: 0,
            rng: AtomicU64::new(0x5EED),
            stalls: Vec::new(),
        }
    }

    fn rand(&self, below: u64) -> u64 {
        let mut b = [0u8; 8];
        splitmix_fill(&self.rng, &mut b);
        u64::from_le_bytes(b) % below.max(1)
    }

    fn stalled(&self, who: u64, now: u64) -> bool {
        self.stalls
            .iter()
            .any(|(w, a, b)| *w as u32 == who as u32 && (*a..*b).contains(&now))
    }

    fn run(&mut self, sides: &[&Side], from: u64, to: u64, mut game: impl FnMut(u64)) {
        for now in (from..to).step_by(STEP as usize) {
            game(now);
            for s in sides.iter().filter(|s| !self.stalled(s.local(), now)) {
                drain_jobs(s.e);
                s.flush(now);
                s.replay_held(now);
            }
            for s in sides {
                for p in s.env.take_out() {
                    if matches!(p, Packet::Dg { .. }) && self.rand(100) < self.loss {
                        continue;
                    }
                    let jitter = if self.loss == 0 { 0 } else { self.rand(40) };
                    self.links
                        .entry((s.local() as u32, to_of(&p) as u32))
                        .or_default()
                        .push_back((now + self.lat + jitter, p));
                }
            }
            for d in sides {
                if self.stalled(d.local(), now) {
                    continue;
                }
                for ((_, to), q) in &mut self.links {
                    while *to == d.local() as u32 && q.front().is_some_and(|(at, _)| *at <= now) {
                        d.receive(q.pop_front().unwrap().1, now);
                    }
                }
            }
        }
    }
}

macro_rules! pair {
    ($f:expr) => {
        $f(
            &Side::new(test_engine!(with_prs), A),
            &Side::new(test_engine!(with_prs), B),
        )
    };
}

fn say(s: &Side, to: u64, body: &[u8], now: u64) -> Sent {
    s.flush(now);
    s.send_im(to, body, now)
}

fn ims(s: &Side) -> Vec<Vec<u8>> {
    s.env
        .got_im
        .lock()
        .unwrap()
        .drain(..)
        .map(|x| x.2)
        .collect()
}

fn agreed(a: &Side, b: &Side) -> bool {
    match (a.live(b.local()), b.live(a.local())) {
        (Some(x), Some(y)) => (x.0, x.1) == (y.1, y.0),
        _ => false,
    }
}

fn once_each(got: &[Vec<u8>], sent: &[Vec<u8>], what: &str) {
    let n = |v: &[Vec<u8>], m: &Vec<u8>| v.iter().filter(|x| **x == *m).count();
    let twice = sent.iter().filter(|m| n(got, m) > 1).count();
    let lost = sent.iter().filter(|m| n(got, m) == 0).count();
    assert_eq!(
        (twice, lost),
        (0, 0),
        "(twice, lost) of {}: {what}",
        sent.len()
    );
    assert!(got == sent, "out of order: {what}");
}

fn one_way(h: &Side, j: &Side, lat: u64, gap: u64) {
    established(h, j, T0);
    let end = T0 + 10 * 60_000;
    let mut sent = Vec::new();
    Net::new(lat).run(&[h, j], T0 + STEP, end, |now| {
        if (now - T0).is_multiple_of(gap) && now < end - 5_000 {
            let body = (sent.len() as u32).to_le_bytes().to_vec();
            assert_eq!(say(j, A, &body, now), Sent::Sent(true));
            sent.push(body);
        }
    });
    once_each(&ims(h), &sent, &format!("lat {lat} gap {gap}"));
    assert!(j.env.started(true) > 5 && agreed(h, j));
}

macro_rules! one_way {
    ($($name:ident: $lat:expr, $gap:expr;)*) => {$(
        #[test]
        fn $name() {
            pair!(|h: &Side, j: &Side| one_way(h, j, $lat, $gap));
        }
    )*};
}

one_way! {
    one_way_0ms_every_20: 0, 20;
    one_way_0ms_every_1000: 0, 1_000;
    one_way_50ms_every_50: 50, 50;
    one_way_50ms_every_1000: 50, 1_000;
    one_way_100ms_every_20: 100, 20;
    one_way_100ms_every_100: 100, 100;
    one_way_100ms_every_730: 100, 730;
    one_way_200ms_every_250: 200, 250;
    one_way_300ms_every_20: 300, 20;
    one_way_300ms_every_100: 300, 100;
    one_way_300ms_every_1000: 300, 1_000;
}

fn stall(h: &Side, j: &Side, lat: u64, len: u64, gap: u64) {
    established(h, j, T0);
    let (from, to) = (T0 + 5_000, T0 + 5_000 + len);
    let mut net = Net::new(lat);
    net.stalls.push((A, from, to));
    let mut n = 0u32;
    let mut from_h = Vec::new();
    net.run(&[h, j], T0 + STEP, to + 60_000, |now| {
        if (now - T0).is_multiple_of(gap) && now < to + 50_000 {
            n += 1;
            let _ = say(j, A, &n.to_le_bytes(), now);
            if !(from..to).contains(&now) {
                assert!(matches!(
                    say(h, B, &n.to_le_bytes(), now),
                    Sent::Sent(true) | Sent::Queued
                ));
                from_h.push(n.to_le_bytes().to_vec());
            }
        }
    });
    let want: Vec<_> = (1..=n).map(|k| k.to_le_bytes().to_vec()).collect();
    once_each(&ims(h), &want, &format!("lat {lat} stall {len} gap {gap}"));
    once_each(
        &ims(j),
        &from_h,
        &format!("lat {lat} stalled {len} gap {gap}"),
    );
    assert!(agreed(h, j));
    for s in [h, j] {
        assert_eq!(s.env.told(Event::LocalLockout), 0);
        assert!(s.env.failed.lock().unwrap().is_empty());
    }
}

#[test]
fn a_15s_stall_doubles_and_loses_nothing() {
    pair!(|h: &Side, j: &Side| stall(h, j, 50, 15_000, 1_000));
}

#[test]
fn a_15s_stall_under_a_fast_sender_doubles_and_loses_nothing() {
    pair!(|h: &Side, j: &Side| stall(h, j, 300, 15_000, 100));
}

#[test]
fn a_5min_stall_is_harmless() {
    pair!(|h: &Side, j: &Side| stall(h, j, 50, 300_000, 1_000));
}

#[test]
fn an_identical_message_is_not_a_resend() {
    pair!(|h: &Side, j: &Side| {
        established(h, j, T0);
        let base = T0 + 30_000;
        let mut asked = 0;
        Net::new(300).run(&[h, j], base, base + 9_000, |now| {
            if [0, 1_200, 1_900, 3_000, 6_000].contains(&(now - base)) {
                assert_eq!(say(j, A, b"same", now), Sent::Sent(true));
                asked += 1;
            }
        });
        assert_eq!(ims(h).len(), asked);
    });
}

#[test]
fn the_newest_copies_are_kept() {
    let h = Side::new(test_engine!(with_prs), A);
    let j = Side::new(test_engine!(with_prs), B);
    established(&h, &j, T0);
    let h = Side::new(test_engine!(with_prs), A);
    let base = T0 + 30_000;
    Net::new(50).run(&[&h, &j], base, base + 5_000, |now| {
        if now < base + 400 {
            let _ = say(&j, A, &((now - base) / STEP).to_le_bytes(), now);
        }
    });
    let want: Vec<_> = (40 - IM_QUEUE_SLOTS as u64..40)
        .map(|k| k.to_le_bytes().to_vec())
        .collect();
    assert_eq!(ims(&h), want);
}

fn both_at_once(h: &Side, j: &Side, lat: u64, skew: u64) {
    established(h, j, T0);
    let mut net = Net::new(lat);
    let mut now0 = T0;
    for round in 1..=4u32 {
        let start = now0 + 90_000;
        let mut sent = (Vec::new(), Vec::new());
        net.run(&[h, j], now0 + STEP, start + 6_000, |now| {
            if now >= start && now < start + 4_000 && (now - start).is_multiple_of(250) {
                let b = [round.to_le_bytes(), (now as u32).to_le_bytes()].concat();
                let _ = say(h, B, &b, now);
                sent.0.push(b);
            }
            if now >= start + skew
                && now < start + 4_000
                && (now - start - skew).is_multiple_of(250)
            {
                let b = [round.to_le_bytes(), (now as u32).to_le_bytes()].concat();
                let _ = say(j, A, &b, now);
                sent.1.push(b);
            }
        });
        assert_eq!(ims(j), sent.0, "lat {lat} skew {skew} round {round}");
        assert_eq!(ims(h), sent.1, "lat {lat} skew {skew} round {round}");
        assert!(agreed(h, j));
        now0 = start + 6_000;
    }
    for s in [h, j] {
        assert_eq!(s.env.told(Event::LocalLockout), 0);
        no_alarms(s);
    }
}

#[test]
fn both_replace_at_once_over_100ms() {
    pair!(|h: &Side, j: &Side| both_at_once(h, j, 100, 0));
}

#[test]
fn both_replace_at_once_over_300ms() {
    pair!(|h: &Side, j: &Side| both_at_once(h, j, 300, 0));
    pair!(|h: &Side, j: &Side| both_at_once(h, j, 300, 250));
}

#[test]
fn both_replace_at_once_over_600ms() {
    pair!(|h: &Side, j: &Side| both_at_once(h, j, 600, 100));
}

fn told_after(h: &Side, j: &Side, before: bool) -> u64 {
    if before {
        established(h, j, T0);
        bind(h, j, T0);
    }
    h.password(b"new");
    h.flush(T0 + 100);
    assert!(j.e.mark_join_target(A));
    let mut first = None;
    Net::new(30).run(&[h, j], T0 + 200, T0 + 30_000, |now| {
        if (now - T0 - 200).is_multiple_of(100) {
            let _ = j.send_dg(A, &[0x10; 40], now);
        }
        if first.is_none() && !j.env.failed.lock().unwrap().is_empty() {
            first = Some(now - T0 - 200);
        }
    });
    let f = j.env.failed.lock().unwrap();
    assert!(matches!(
        f[0],
        (FailKind::BadAccept | FailKind::Rejected(_), true)
    ));
    first.unwrap()
}

#[test]
fn a_joiner_with_an_old_session_hears_of_the_password_as_fast() {
    pair!(|h: &Side, j: &Side| assert!(told_after(h, j, false) < 1_000));
    pair!(|h: &Side, j: &Side| assert!(told_after(h, j, true) < 1_000));
}

#[test]
fn a_joiner_answering_the_host_hears_of_the_password() {
    pair!(|h: &Side, j: &Side| {
        established(h, j, T0);
        assert!(j.e.mark_join_target(A));
        h.password(b"new");
        Net::new(30).run(&[h, j], T0 + 1_000, T0 + 2_000, |now| {
            if now == T0 + 1_100 {
                assert_eq!(say(h, B, b"hello", now), Sent::Queued);
            }
        });
        let f = j.env.failed.lock().unwrap();
        assert_eq!(*f, [(FailKind::BadAccept, true)]);
    });
}

fn former_host(me: &Side, x: &Side, wait: u64) {
    established(me, x, T0);
    assert!(me.e.mark_join_target(B));
    me.env.members.lock().unwrap().push(B);
    me.flush(T0 + 1_000);
    me.env.members.lock().unwrap().clear();
    let mut net = Net::new(20);
    let change = T0 + 1_010 + wait;
    let ask = |now: u64| {
        if now.is_multiple_of(5_000) {
            let _ = say(x, A, &now.to_le_bytes(), now);
        }
    };
    net.run(&[me, x], T0 + 1_010, change, ask);
    me.password_at(b"secret", change);
    let end = change + 2 * MEMBER_GRACE_MS + 5_000;
    net.run(&[me, x], change, end, ask);
    let _ = ims(me);
    net.run(&[me, x], end, end + 60_000, ask);
    assert!(ims(me).is_empty(), "wait {wait}");
    assert!(me.live(B).is_none_or(|l| l.2 == Kind::Query));
}

#[test]
fn a_former_host_needs_the_new_password() {
    pair!(|h: &Side, j: &Side| former_host(h, j, 5_000));
    pair!(|h: &Side, j: &Side| former_host(h, j, 40_000));
    pair!(|h: &Side, j: &Side| former_host(h, j, 300_000));
}

#[test]
fn eighteen_players_with_delay_and_loss() {
    const N: usize = LOBBY_MEMBERS_MAX;
    let id = |i: usize| A + i as u64;
    macro_rules! engines {
        ($($n:literal)*) => { [$({ let _ = $n; test_engine!(with_prs) }),*] };
    }
    let engines = engines!(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17);
    let sides: [Side; N] = std::array::from_fn(|i| Side::new(engines[i], id(i)));
    for (i, s) in sides.iter().enumerate() {
        s.password(b"pw");
        let others = (0..N).filter(|k| *k != i).map(id);
        s.env.members.lock().unwrap().extend(others);
    }
    let all: Vec<&Side> = sides.iter().collect();
    let mut net = Net::new(60);
    net.loss = 10;
    let mut sent = BTreeMap::<(usize, usize), usize>::new();
    let talk =
        |t: u64| t < 10_000 || (35_000..45_000).contains(&t) || (70_000..80_000).contains(&t);
    net.run(&all, T0, T0 + 90_000, |now| {
        let t = now - T0;
        let here = |i: usize| t >= 250 * i as u64;
        for (i, from) in sides.iter().enumerate() {
            let due = |every: u64| (t + 37 * i as u64 / 10 * STEP).is_multiple_of(every);
            if talk(t) && due(2_000) {
                for k in (0..N).filter(|k| here(i.max(*k)) && *k != i && (i == 0 || *k == 0)) {
                    let n = sent.entry((i, k)).or_default();
                    let r = say(from, id(k), &(*n as u32).to_le_bytes(), now);
                    assert!(
                        matches!(r, Sent::Sent(true) | Sent::Queued),
                        "{i} to {k}: {r:?}"
                    );
                    *n += 1;
                }
            }
            if talk(t) && due(200) {
                for k in (0..N).filter(|k| here(i.max(*k)) && *k != i) {
                    let _ = from.send_dg(id(k), &[i as u8; 60], now);
                }
            }
        }
    });
    for (i, a) in sides.iter().enumerate() {
        for b in &sides[i + 1..] {
            assert!(agreed(a, b), "{i}");
        }
        assert_eq!(a.env.told(Event::LocalLockout), 0);
        if i > 0 {
            for (s, peer) in [(a, id(0)), (&sides[0], id(i))] {
                assert!(!s.env.story_of(peer).contains(&Event::TimedOut), "{i}");
            }
        }
        let heard = a.env.got_dg.lock().unwrap();
        for k in (0..N).filter(|k| *k != i) {
            assert!(heard.iter().any(|d| d[0] == k as u8), "{k} to {i}");
        }
        let got = a.env.got_im.lock().unwrap();
        for k in (0..N).filter(|k| sent.contains_key(&(*k, i))) {
            let from: Vec<_> = got.iter().filter(|g| g.0 == id(k)).map(|g| &g.2).collect();
            let want: Vec<_> = (0..sent[&(k, i)] as u32)
                .map(|n| n.to_le_bytes().to_vec())
                .collect();
            assert!(from.iter().copied().eq(want.iter()), "{k} to {i}: {from:?}");
        }
    }
    let inits: usize = sides.iter().map(|s| s.env.started(true)).sum();
    println!("18 players: {inits} handshakes started for 153 pairs in 90 s");
    assert!(inits <= 153 * 5, "{inits}");
}
