// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use core::fmt;
use std::cell::{Cell, RefCell};
use std::sync::mpsc;
use std::time::Duration;

use proptest::prelude::*;

struct Capture {
    lines: RefCell<Vec<String>>,
    on: Cell<bool>,
    now: Cell<u64>,
}

impl Capture {
    fn new() -> Self {
        Self {
            lines: RefCell::new(Vec::new()),
            on: Cell::new(true),
            now: Cell::new(netauth_engine::testkit::T0),
        }
    }

    fn take(&self) -> Vec<String> {
        core::mem::take(&mut *self.lines.borrow_mut())
    }

    fn advance(&self, ms: u64) {
        self.now.set(self.now.get() + ms);
    }
}

impl Telemetry for Capture {
    fn now_ms(&self) -> u64 {
        self.now.get()
    }
    fn log(&self, _level: Level, args: fmt::Arguments<'_>) {
        self.lines.borrow_mut().push(args.to_string());
    }
    fn may_log(&self) -> bool {
        self.on.get()
    }
}

fn started(t: &Capture) -> Story {
    let s = Story::new();
    s.emit(t);
    assert!(t.take().is_empty());
    s
}

use netauth_engine::testkit::{A as XA, B as XB};

#[test]
fn nicknames_are_monotonic_and_never_reused() {
    let s = Story::new();
    let a = s.nick_for(XA);
    let b = s.nick_for(XB);
    assert_eq!((a, b), (Nick::from_label(1), Nick::from_label(2)));
    assert_eq!(s.nick_for(XA), a);
    s.forget(XA);
    let again = s.nick_for(XA);
    assert_eq!(again, Nick::from_label(3));
    assert_ne!(again, a);
    let mut last = again.label();
    for i in 0..(2 * ADDRBOOK_MAX as u64) {
        let n = s.nick_for(0x0110_0001_1000_0000 + i);
        assert!(n.label() > last, "{n:?} after {last}");
        last = n.label();
    }
    assert!(s.nick_for(XB).label() > last);
    assert_eq!(s.nick_for(0), Nick::UNKNOWN);
    assert_eq!(Nick::UNKNOWN.to_string(), "peer ?");
    assert_eq!(Nick::from_label(7).to_string(), "peer 7");
}

#[test]
fn rejected_strangers_never_renumber_a_live_peer() {
    let t = Capture::new();
    let s = started(&t);
    let live = s.nick_for_session(XA);
    for i in 0..200u64 {
        let n = s.nick_for(0x0110_0001_2000_0000 + i);
        s.record(n, Event::Rejected(RejectWhy::WrongPassword), &t);
    }
    assert_eq!(s.nick_for(XA), live);
    let _ = s.ring.lock().unwrap().take();
    s.record(s.nick_for(XA), Event::Rekeyed, &t);
    let events = s.ring.lock().unwrap().take();
    assert!(
        events
            .iter()
            .flatten()
            .any(|(n, e, _)| *n == live && *e == Event::Rekeyed)
    );
}

#[test]
fn a_session_labelled_between_end_and_forget_keeps_its_name() {
    let s = Story::new();
    let first = s.nick_for_session(XA);
    s.retire(XA);
    let relabelled = s.nick_for_session(XA);
    assert_eq!(relabelled, first);
    s.forget(XA);
    assert_eq!(s.nick_for(XA), first, "the live session's name was dropped");
    s.retire(XA);
    s.forget(XA);
    assert_ne!(s.nick_for(XA), first);
}

#[test]
fn a_busy_nickname_map_answers_unknown() {
    let s = Story::new();
    let held = s.nicks.lock().unwrap();
    let got = std::thread::scope(|sc| sc.spawn(|| s.nick_for(XA)).join().unwrap());
    assert_eq!(got, Nick::UNKNOWN);
    drop(held);
    assert_eq!(s.nick_for(XA), Nick::from_label(1));
}

#[test]
fn the_shared_map_waits_for_a_busy_lock_in_tests() {
    let s = Story::shared();
    let (locked, held) = mpsc::channel();
    let got = std::thread::scope(|sc| {
        sc.spawn(|| {
            let _m = s.nicks.lock().unwrap();
            locked.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(50));
        });
        held.recv().unwrap();
        (s.nick_for(XA), s.nick_for_session(XB))
    });
    assert_eq!(got, (Nick::from_label(1), Nick::from_label(2)));
}

#[test]
fn event_queue_overflow_is_counted_and_reported() {
    let t = Capture::new();
    let s = started(&t);
    let n = u32::try_from(EVENTS_MAX).unwrap() + 5;
    for i in 1..=n {
        s.record(Nick::from_label(i), Event::Established, &t);
    }
    s.lost(2, &t);
    s.emit(&t);
    let lines = t.take();
    let expect: Vec<String> = (1..=TICK_LINES)
        .map(|i| format!("PEER peer {i} connected: has the patch, identity checked"))
        .collect();
    assert_eq!(lines, expect);
    t.advance(LOG_PERIOD_MS);
    s.emit(&t);
    let hidden = EVENTS_MAX - TICK_LINES;
    assert_eq!(
        t.take(),
        [format!(
            "auth: {} events not shown (established x{hidden}, queue full x7)",
            hidden + 7
        )]
    );
    s.record(Nick::from_label(1), Event::TimedOut, &t);
    s.emit(&t);
    assert_eq!(
        t.take(),
        ["PEER peer 1 did not answer: no patch, an old version, or no connection"]
    );
    let held = s.ring.lock().unwrap();
    std::thread::scope(|sc| {
        sc.spawn(|| s.record(Nick::from_label(2), Event::Expired, &Capture::new()))
            .join()
            .unwrap();
    });
    drop(held);
    s.emit(&t);
    assert!(t.take().is_empty());
    t.advance(LOG_PERIOD_MS);
    s.emit(&t);
    assert_eq!(t.take(), ["auth: 1 events not shown (queue full x1)"]);
}

fn stands_for(line: &str) -> u64 {
    if let Some(rest) = line.strip_prefix("auth: ")
        && let Some((n, _)) = rest.split_once(" events not shown")
    {
        return n.parse().unwrap();
    }
    line.rsplit_once("(x")
        .map_or(1, |(_, n)| n.trim_end_matches(')').parse().unwrap())
}

fn windows(s: &Story, t: &Capture, n: usize, feed: impl Fn(usize)) -> Vec<Vec<String>> {
    let mut out = vec![Vec::new()];
    for i in 0..n {
        feed(i);
        t.advance(1_000);
        s.emit(t);
        let mut lines = t.take().into_iter().peekable();
        if i % 5 == 4 {
            if let Some(l) = lines.next_if(|l| l.contains("not shown")) {
                out.last_mut().unwrap().push(l);
            }
            out.push(Vec::new());
        }
        out.last_mut().unwrap().extend(lines);
    }
    out
}

fn event_lines(w: &[String]) -> usize {
    w.iter().filter(|l| !l.contains("not shown")).count()
}

#[test]
fn an_event_flood_is_held_to_the_window_budget() {
    let t = Capture::new();
    let s = started(&t);
    let out = windows(&s, &t, 20, |i| {
        if i < 5 {
            for k in 0..200u32 {
                s.record(
                    Nick::from_label(k + 1),
                    Event::Rejected(RejectWhy::LockedOut),
                    &t,
                );
            }
        }
    });
    let mut total = 0;
    for (w, lines) in out.iter().enumerate() {
        let hidden: Vec<&String> = lines.iter().filter(|l| l.contains("not shown")).collect();
        assert!(hidden.len() <= 1, "window {w}: {lines:#?}");
        assert!(hidden.iter().all(|l| !l.contains("peer")), "{hidden:?}");
        assert!(event_lines(lines) <= 16, "window {w}: {lines:#?}");
        total += lines.iter().map(|l| stands_for(l)).sum::<u64>();
    }
    assert_eq!(total, 1000);
}

#[test]
fn a_persistently_locked_out_peer_costs_one_line_per_window() {
    let t = Capture::new();
    let s = started(&t);
    let out = windows(&s, &t, 40, |i| {
        if i < 30 {
            for _ in 0..60 {
                s.record(Nick::from_label(5), Event::LocalLockout, &t);
            }
        }
    });
    for (w, lines) in out.iter().enumerate() {
        assert!(lines.len() <= 1, "window {w}: {lines:#?}");
    }
    let all: Vec<&String> = out.iter().flatten().collect();
    assert!(
        all.iter()
            .all(|l| l.starts_with("PEER peer 5 not contacted"))
    );
    assert_eq!(all.iter().map(|l| stands_for(l)).sum::<u64>(), 30 * 60);
}

#[test]
fn repeated_events_share_one_line() {
    let t = Capture::new();
    let s = started(&t);
    for _ in 0..600 {
        s.record(Nick::from_label(2), Event::LocalLockout, &t);
    }
    s.record(Nick::from_label(3), Event::LocalLockout, &t);
    s.emit(&t);
    assert_eq!(
        t.take(),
        [
            "PEER peer 2 not contacted: too many failed attempts (x600)",
            "PEER peer 3 not contacted: too many failed attempts",
        ]
    );
}

#[test]
fn events_render_in_plain_words() {
    let t = Capture::new();
    let s = started(&t);
    let n = Nick::from_label(3);
    for e in [
        Event::Contact { inbound: false },
        Event::HsStarted { initiator: true },
        Event::HsStarted { initiator: false },
        Event::Established,
        Event::Rejected(RejectWhy::WrongPassword),
        Event::Rejected(RejectWhy::LockedOut),
        Event::Rejected(RejectWhy::Malformed),
        Event::Rejected(RejectWhy::TableFull),
        Event::Rejected(RejectWhy::Other),
        Event::Rejected(RejectWhy::LocalLimit),
        Event::TimedOut,
        Event::Rekeyed,
        Event::Expired,
        Event::Evicted,
        Event::LocalLockout,
        Event::ExemptArmed,
        Event::ExemptUsed,
        Event::ExemptEnded,
        Event::AddressVerified,
    ] {
        s.record(n, e, &t);
    }
    s.record(Nick::UNKNOWN, Event::Contact { inbound: true }, &t);
    let events = s.ring.lock().unwrap().take();
    let lines: Vec<String> = events
        .iter()
        .flatten()
        .map(|(n, e, _)| {
            let mut l = String::new();
            render_event(*n, *e, &mut l);
            l
        })
        .collect();
    assert_eq!(
        lines,
        [
            "auth: peer 3 contact (we started)",
            "auth: peer 3 key exchange started (we started it)",
            "auth: peer 3 key exchange started (they started it)",
            "PEER peer 3 connected: has the patch, identity checked",
            "PEER peer 3 failed the identity check: wrong password",
            "PEER peer 3 failed the identity check: locked out",
            "PEER peer 3 failed the identity check: malformed",
            "PEER peer 3 failed the identity check: session table full",
            "PEER peer 3 failed the identity check: other",
            "auth: peer 3 not started: local limit",
            "PEER peer 3 did not answer: no patch, an old version, or no connection",
            "auth: peer 3 rekeyed",
            "auth: peer 3 session expired",
            "auth: peer 3 session evicted",
            "PEER peer 3 not contacted: too many failed attempts",
            "auth: dedicated server exemption armed",
            "auth: dedicated server exemption in use",
            "auth: dedicated server exemption ended",
            "auth: peer 3 address verified",
            "auth: peer ? contact (they started)",
        ]
    );
}

#[test]
fn nothing_is_kept_while_logging_is_off() {
    let t = Capture::new();
    let s = started(&t);
    s.record(Nick::from_label(1), Event::Established, &t);
    s.count(Nick::from_label(1), PacketCount::Sealed, &t);
    s.lost(2, &t);
    t.on.set(false);
    s.record(Nick::from_label(1), Event::Established, &t);
    s.count(Nick::from_label(1), PacketCount::Sealed, &t);
    s.lost(3, &t);
    t.advance(10_000);
    s.emit(&t);
    t.on.set(true);
    s.emit(&t);
    assert!(t.take().is_empty());
    s.count(Nick::from_label(1), PacketCount::Opened, &t);
    t.advance(SUMMARY_PERIOD_MS);
    s.emit(&t);
    assert_eq!(
        t.take(),
        ["auth: peer 1 last 60s: sealed 0, opened 1, dropped 0 \
             (counting since logging was turned on)"]
    );
}

#[test]
fn a_drop_writes_peer_lines_on_the_next_tick_with_the_real_window() {
    let t = Capture::new();
    let s = started(&t);
    for _ in 0..3 {
        s.count(Nick::from_label(3), PacketCount::Sealed, &t);
    }
    s.count(Nick::from_label(3), PacketCount::Opened, &t);
    s.count(
        Nick::from_label(3),
        PacketCount::Dropped(DropWhy::Replay),
        &t,
    );
    s.count(
        Nick::from_label(3),
        PacketCount::Dropped(DropWhy::Replay),
        &t,
    );
    s.count(Nick::from_label(3), PacketCount::Dropped(DropWhy::Tag), &t);
    t.advance(4_000);
    s.emit(&t);
    assert!(t.take().is_empty());
    t.advance(1_800);
    s.emit(&t);
    assert_eq!(
        t.take(),
        ["auth: peer 3 last 6s: sealed 3, opened 1, dropped 3 (tag x1, replay x2)"]
    );
    t.advance(SUMMARY_PERIOD_MS);
    s.emit(&t);
    assert!(t.take().is_empty());
    assert!(s.peers.iter().all(|p| p.nick.load(Relaxed) == 0));
    s.count(Nick::from_label(4), PacketCount::Opened, &t);
    t.advance(300);
    s.flush(&t);
    assert_eq!(
        t.take(),
        ["auth: peer 4 last 1s: sealed 0, opened 1, dropped 0"]
    );
}

#[test]
fn clean_peer_lines_wait_for_the_minute_and_keep_their_counts() {
    let t = Capture::new();
    let s = started(&t);
    for _ in 0..11 {
        s.count(Nick::from_label(2), PacketCount::Sealed, &t);
        s.count(Nick::from_label(2), PacketCount::Opened, &t);
        t.advance(LOG_PERIOD_MS);
        s.emit(&t);
        assert!(t.take().is_empty());
    }
    s.count(Nick::from_label(2), PacketCount::Opened, &t);
    t.advance(LOG_PERIOD_MS);
    s.emit(&t);
    assert_eq!(
        t.take(),
        ["auth: peer 2 last 60s: sealed 11, opened 12, dropped 0"]
    );
    s.count(Nick::from_label(2), PacketCount::Opened, &t);
    t.advance(LOG_PERIOD_MS);
    s.emit(&t);
    assert!(t.take().is_empty());
    s.count(Nick::UNKNOWN, PacketCount::Dropped(DropWhy::Tag), &t);
    t.advance(LOG_PERIOD_MS);
    s.emit(&t);
    assert_eq!(
        t.take(),
        [
            "auth: peer 2 last 10s: sealed 0, opened 1, dropped 0",
            "auth: other peers last 10s: sealed 0, opened 0, dropped 1 (tag x1)",
        ]
    );
}

#[test]
fn per_peer_lines_capped_at_8_plus_other() {
    let t = Capture::new();
    let s = started(&t);
    for n in 1..=12u32 {
        for _ in 0..n {
            s.count(Nick::from_label(n), PacketCount::Sealed, &t);
        }
    }
    s.count(Nick::UNKNOWN, PacketCount::Dropped(DropWhy::Identity), &t);
    t.advance(5_000);
    s.emit(&t);
    let lines = t.take();
    assert_eq!(lines.len(), LINES_MAX + 1, "{lines:#?}");
    let expect: Vec<String> = (5..=12u32)
        .map(|n| format!("auth: peer {n} last 5s: sealed {n}, opened 0, dropped 0"))
        .collect();
    assert_eq!(lines[..LINES_MAX], expect[..]);
    assert_eq!(
        lines[LINES_MAX],
        "auth: other peers last 5s: sealed 10, opened 0, dropped 1 (identity x1)"
    );
}

#[test]
fn peers_past_the_slots_count_with_the_others() {
    let t = Capture::new();
    let s = started(&t);
    let n = u32::try_from(PEERS_MAX).unwrap() + 3;
    for i in 1..=n {
        s.count(Nick::from_label(i), PacketCount::Opened, &t);
    }
    t.advance(SUMMARY_PERIOD_MS);
    s.emit(&t);
    let lines = t.take();
    assert_eq!(lines.len(), LINES_MAX + 1);
    assert_eq!(
        lines[LINES_MAX],
        format!(
            "auth: other peers last 60s: sealed 0, opened {}, dropped 0",
            n - u32::try_from(LINES_MAX).unwrap()
        )
    );
}

#[test]
fn packet_counts_saturate() {
    let t = Capture::new();
    let s = started(&t);
    s.count(Nick::from_label(1), PacketCount::Sealed, &t);
    s.slot(Nick::from_label(1)).sealed.store(u32::MAX, Relaxed);
    s.count(Nick::from_label(1), PacketCount::Sealed, &t);
    t.advance(SUMMARY_PERIOD_MS);
    s.emit(&t);
    assert_eq!(
        t.take(),
        [format!(
            "auth: peer 1 last 60s: sealed {}, opened 0, dropped 0",
            u32::MAX
        )]
    );
}

#[test]
fn emit_never_runs_under_an_auth_lock() {
    use crate::net::auth::ENGINE;
    let _serial = crate::net::auth::testkit::global_engine();
    let (held_tx, held_rx) = mpsc::channel();
    let (done_tx, done_rx) = mpsc::channel::<()>();
    let holder = std::thread::spawn(move || {
        let _d = ENGINE.driver.lock_for_test();
        let _s = ENGINE.sessions.lock_for_test();
        let _a = ENGINE.addr.lock_for_test();
        let _q = ENGINE.dgq.lock_for_test();
        let _i = ENGINE.imq.lock_for_test();
        let _c = ENGINE.ctl.lock_for_test();
        let _h = ENGINE.hold.lock_for_test();
        held_tx.send(()).unwrap();
        let _ = done_rx.recv_timeout(Duration::from_secs(10));
    });
    held_rx.recv().unwrap();
    let (out_tx, out_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let t = Capture::new();
        let s = started(&t);
        s.record(Nick::from_label(2), Event::Established, &t);
        s.count(Nick::from_label(2), PacketCount::Opened, &t);
        t.advance(5_000);
        s.emit(&t);
        s.flush(&t);
        out_tx.send(t.take()).unwrap();
    });
    let lines = out_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the story writer waited on an auth lock");
    done_tx.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(
        lines,
        [
            "PEER peer 2 connected: has the patch, identity checked",
            "auth: peer 2 last 5s: sealed 0, opened 1, dropped 0",
        ]
    );
}

#[test]
#[should_panic(expected = "auth lock held")]
fn emit_with_an_auth_lock_held_is_caught() {
    let _p = netauth_engine::locks::leaf(netauth_engine::locks::LockId::Prs);
    let t = Capture::new();
    Story::new().emit(&t);
}

proptest! {
    #[test]
    fn lines_carry_no_identity(
        xuids in proptest::collection::vec(1u64..u64::MAX, 1..20),
    ) {
        let t = Capture::new();
        let s = started(&t);
        for (i, x) in xuids.iter().enumerate() {
            let n = s.nick_for(*x);
            for e in [
                Event::Contact { inbound: i % 2 == 0 },
                Event::HsStarted { initiator: i % 2 == 1 },
                Event::Established,
                Event::Rejected(RejectWhy::WrongPassword),
                Event::Expired,
            ] {
                s.record(n, e, &t);
            }
            s.count(n, PacketCount::Sealed, &t);
            s.count(n, PacketCount::Dropped(DropWhy::Tag), &t);
        }
        t.advance(5_000);
        s.emit(&t);
        s.flush(&t);
        let text = t.take().join("\n");
        prop_assert!(!text.is_empty());
        for x in &xuids {
            for form in [x.to_string(), format!("{x:x}"), format!("{x:X}"),
                         (x & 0xFFFF_FFFF).to_string()] {
                if form.len() >= 6 {
                    prop_assert!(!text.contains(&form), "{form} in {text}");
                }
            }
        }
        for line in text.lines() {
            let line = line.strip_prefix("PEER ").unwrap_or(line);
            prop_assert!(line.starts_with("auth: ") || line.starts_with("peer "));
            prop_assert!(line.bytes().all(|b| b.is_ascii_lowercase()
                || b.is_ascii_digit()
                || b" :,()?".contains(&b)), "{line}");
        }
    }
}
