// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, TryLockError};

use logging::Level;
use netauth::limits::{ADDRBOOK_MAX, SESSIONS_MAX};

use netauth_engine::event::{DropWhy, Event, Nick, PacketCount, RejectWhy};

use super::diag::{self, TraceLog};
use crate::protections::{LOG_PERIOD_MS, SUMMARY_PERIOD_MS, Telemetry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
enum Kind {
    Contact,
    HsStarted,
    Established,
    Rejected,
    TimedOut,
    Rekeyed,
    Expired,
    Evicted,
    ExemptArmed,
    ExemptUsed,
    ExemptEnded,
    LocalLockout,
    AddressVerified,
}

impl Kind {
    const ALL: [Kind; 13] = [
        Kind::Contact,
        Kind::HsStarted,
        Kind::Established,
        Kind::Rejected,
        Kind::TimedOut,
        Kind::Rekeyed,
        Kind::Expired,
        Kind::Evicted,
        Kind::ExemptArmed,
        Kind::ExemptUsed,
        Kind::ExemptEnded,
        Kind::LocalLockout,
        Kind::AddressVerified,
    ];

    const fn index(self) -> usize {
        self as usize
    }

    fn word(self) -> &'static str {
        match self {
            Kind::Contact => "contact",
            Kind::HsStarted => "key exchange started",
            Kind::Established => "established",
            Kind::Rejected => "rejected",
            Kind::TimedOut => "timed out",
            Kind::Rekeyed => "rekeyed",
            Kind::Expired => "expired",
            Kind::Evicted => "evicted",
            Kind::ExemptArmed => "exemption armed",
            Kind::ExemptUsed => "exemption in use",
            Kind::ExemptEnded => "exemption ended",
            Kind::LocalLockout => "not contacted",
            Kind::AddressVerified => "address verified",
        }
    }
}

const _: () = assert!(Kind::AddressVerified.index() + 1 == Kind::ALL.len());

fn kind_of(e: Event) -> Kind {
    match e {
        Event::Contact { .. } => Kind::Contact,
        Event::HsStarted { .. } => Kind::HsStarted,
        Event::Established => Kind::Established,
        Event::Rejected(_) => Kind::Rejected,
        Event::TimedOut => Kind::TimedOut,
        Event::Rekeyed => Kind::Rekeyed,
        Event::Expired => Kind::Expired,
        Event::Evicted => Kind::Evicted,
        Event::ExemptArmed => Kind::ExemptArmed,
        Event::ExemptUsed => Kind::ExemptUsed,
        Event::ExemptEnded => Kind::ExemptEnded,
        Event::LocalLockout => Kind::LocalLockout,
        Event::AddressVerified => Kind::AddressVerified,
    }
}

const PEER_LEAD: &str = "PEER ";

fn write_line(t: &impl Telemetry, line: &str) {
    match line.strip_prefix(PEER_LEAD) {
        Some(rest) => t.event(crate::journal::PEER, format_args!("{rest}")),
        None => t.log(Level::Info, format_args!("{line}")),
    }
}

fn render_event(n: Nick, e: Event, out: &mut String) {
    let _ = match e {
        Event::Contact { inbound: true } => write!(out, "auth: {n} contact (they started)"),
        Event::Contact { inbound: false } => write!(out, "auth: {n} contact (we started)"),
        Event::HsStarted { initiator: true } => {
            write!(out, "auth: {n} key exchange started (we started it)")
        }
        Event::HsStarted { initiator: false } => {
            write!(out, "auth: {n} key exchange started (they started it)")
        }
        Event::Established => {
            write!(
                out,
                "{PEER_LEAD}{n} connected: has the patch, identity checked"
            )
        }
        Event::Rejected(RejectWhy::LocalLimit) => {
            write!(out, "auth: {n} {}", RejectWhy::LocalLimit.word())
        }
        Event::Rejected(w) => {
            write!(
                out,
                "{PEER_LEAD}{n} failed the identity check: {}",
                w.word()
            )
        }
        Event::TimedOut => write!(
            out,
            "{PEER_LEAD}{n} did not answer: no patch, an old version, or no connection"
        ),
        Event::Rekeyed => write!(out, "auth: {n} rekeyed"),
        Event::Expired => write!(out, "auth: {n} session expired"),
        Event::Evicted => write!(out, "auth: {n} session evicted"),
        Event::ExemptArmed => write!(out, "auth: dedicated server exemption armed"),
        Event::ExemptUsed => write!(out, "auth: dedicated server exemption in use"),
        Event::ExemptEnded => write!(out, "auth: dedicated server exemption ended"),
        Event::LocalLockout => {
            write!(
                out,
                "{PEER_LEAD}{n} not contacted: too many failed attempts"
            )
        }
        Event::AddressVerified => write!(out, "auth: {n} address verified"),
    };
}

pub const EVENTS_MAX: usize = 64;
pub const PEERS_MAX: usize = SESSIONS_MAX;
pub const LINES_MAX: usize = 8;
pub const TICK_LINES: usize = 8;
pub const WINDOW_LINES: usize = 16;

#[inline]
fn bump(c: &AtomicU32) {
    let _ = c.try_update(Relaxed, Relaxed, |n| n.checked_add(1));
}

#[derive(Clone, Copy)]
struct NickEntry {
    xuid: u64,
    nick: u32,
    session: bool,
    ending: bool,
    revived: bool,
}

struct Nicks {
    entries: [Option<NickEntry>; ADDRBOOK_MAX],
    next: u32,
}

impl Nicks {
    const fn new() -> Self {
        Self {
            entries: [None; ADDRBOOK_MAX],
            next: 1,
        }
    }

    fn get_or_assign(&mut self, xuid: u64, session: bool) -> Nick {
        if let Some(e) = self.entries.iter_mut().flatten().find(|e| e.xuid == xuid) {
            e.session |= session;
            if session && e.ending {
                e.ending = false;
                e.revived = true;
            }
            return Nick::from_label(e.nick);
        }
        let n = self.next;
        let Some(next) = n.checked_add(1) else {
            return Nick::UNKNOWN;
        };
        self.next = next;
        let oldest = |pred: &dyn Fn(&NickEntry) -> bool| {
            self.entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.filter(|e| pred(e)).map(|e| (i, e.nick)))
                .min_by_key(|(_, n)| *n)
                .map(|(i, _)| i)
        };
        let at = self
            .entries
            .iter()
            .position(Option::is_none)
            .or_else(|| oldest(&|e| !e.session))
            .or_else(|| oldest(&|_| true));
        if let Some(e) = at.and_then(|i| self.entries.get_mut(i)) {
            *e = Some(NickEntry {
                xuid,
                nick: n,
                session,
                ending: false,
                revived: false,
            });
        }
        Nick::from_label(n)
    }

    fn retire(&mut self, xuid: u64) {
        for e in self.entries.iter_mut().flatten().filter(|e| e.xuid == xuid) {
            e.ending = true;
            e.revived = false;
        }
    }

    fn forget(&mut self, xuid: u64) {
        for e in &mut self.entries {
            match e {
                Some(n) if n.xuid == xuid && n.revived => n.revived = false,
                Some(n) if n.xuid == xuid => *e = None,
                _ => {}
            }
        }
    }
}

type Queued = (Nick, Event, u32);

struct Ring {
    slots: [Option<Queued>; EVENTS_MAX],
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Self {
            slots: [None; EVENTS_MAX],
            len: 0,
        }
    }

    fn push(&mut self, n: Nick, e: Event) -> bool {
        if let Some((_, _, times)) = self
            .slots
            .iter_mut()
            .flatten()
            .find(|q| q.0 == n && q.1 == e)
        {
            *times = times.saturating_add(1);
            return true;
        }
        match self.slots.get_mut(self.len) {
            Some(s) => {
                *s = Some((n, e, 1));
                self.len = self.len.saturating_add(1);
                true
            }
            None => false,
        }
    }

    fn take(&mut self) -> [Option<Queued>; EVENTS_MAX] {
        self.len = 0;
        core::mem::replace(&mut self.slots, [None; EVENTS_MAX])
    }
}

struct Shown {
    lines: [Option<(Nick, Event, u32)>; WINDOW_LINES],
    written: usize,
    hidden: [u32; Kind::ALL.len()],
    queue_full: u32,
}

impl Shown {
    const fn new() -> Self {
        Self {
            lines: [None; WINDOW_LINES],
            written: 0,
            hidden: [0; Kind::ALL.len()],
            queue_full: 0,
        }
    }

    fn offer(&mut self, n: Nick, e: Event, times: u32, tick: &mut usize, out: &mut Vec<String>) {
        if let Some((_, _, more)) = self
            .lines
            .iter_mut()
            .flatten()
            .find(|l| l.0 == n && l.1 == e)
        {
            *more = more.saturating_add(times);
            return;
        }
        let slot = self.lines.get_mut(self.written);
        match slot {
            Some(slot) if *tick < TICK_LINES => {
                *slot = Some((n, e, 0));
                self.written = self.written.saturating_add(1);
                *tick = tick.saturating_add(1);
                let mut line = String::new();
                render_event(n, e, &mut line);
                if times > 1 {
                    let _ = write!(line, " (x{times})");
                }
                out.push(line);
            }
            _ => {
                if let Some(h) = self.hidden.get_mut(kind_of(e).index()) {
                    *h = h.saturating_add(times);
                }
            }
        }
    }

    fn close(&mut self, tick: &mut usize, out: &mut Vec<String>) {
        let mut kinds = Kind::ALL.map(|k| (k, self.hidden.get(k.index()).copied().unwrap_or(0)));
        kinds.sort_by_key(|(_, n)| core::cmp::Reverse(*n));
        let total = self
            .hidden
            .iter()
            .fold(self.queue_full, |a, h| a.saturating_add(*h));
        if total != 0 {
            let mut line = String::new();
            let _ = write!(line, "auth: {total} events not shown (");
            let mut first = true;
            let parts = kinds
                .iter()
                .filter(|(_, n)| *n != 0)
                .map(|(k, n)| (k.word(), *n))
                .chain((self.queue_full != 0).then_some(("queue full", self.queue_full)));
            for (w, n) in parts {
                let _ = write!(line, "{}{w} x{n}", if first { "" } else { ", " });
                first = false;
            }
            line.push(')');
            out.push(line);
        }
        let carried = core::mem::replace(&mut self.lines, [None; WINDOW_LINES]);
        *self = Self::new();
        for (n, e, more) in carried.iter().flatten() {
            if *more != 0 {
                self.offer(*n, *e, *more, tick, out);
            }
        }
    }
}

struct PeerCounts {
    nick: AtomicU32,
    sealed: AtomicU32,
    opened: AtomicU32,
    dropped: AtomicU32,
    why: [AtomicU32; DropWhy::ALL.len()],
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Taken {
    nick: u32,
    sealed: u32,
    opened: u32,
    dropped: u32,
    why: [u32; DropWhy::ALL.len()],
}

impl Taken {
    fn total(&self) -> u64 {
        u64::from(self.sealed)
            .saturating_add(u64::from(self.opened))
            .saturating_add(u64::from(self.dropped))
    }

    fn is_quiet(&self) -> bool {
        self.total() == 0
    }

    fn add(&mut self, o: &Taken) {
        self.sealed = self.sealed.saturating_add(o.sealed);
        self.opened = self.opened.saturating_add(o.opened);
        self.dropped = self.dropped.saturating_add(o.dropped);
        for (a, b) in self.why.iter_mut().zip(o.why) {
            *a = a.saturating_add(b);
        }
    }

    fn render(&self, out: &mut String) {
        let _ = write!(
            out,
            "sealed {}, opened {}, dropped {}",
            self.sealed, self.opened, self.dropped
        );
        let mut first = true;
        for (w, n) in DropWhy::ALL.iter().zip(self.why) {
            if n == 0 {
                continue;
            }
            out.push_str(if first { " (" } else { ", " });
            first = false;
            let _ = write!(out, "{} x{n}", w.word());
        }
        if !first {
            out.push(')');
        }
    }
}

impl PeerCounts {
    const fn new() -> Self {
        Self {
            nick: AtomicU32::new(0),
            sealed: AtomicU32::new(0),
            opened: AtomicU32::new(0),
            dropped: AtomicU32::new(0),
            why: [const { AtomicU32::new(0) }; DropWhy::ALL.len()],
        }
    }

    fn bump(&self, c: PacketCount) {
        match c {
            PacketCount::Sealed => bump(&self.sealed),
            PacketCount::Opened => bump(&self.opened),
            PacketCount::Dropped(w) => {
                if let Some(r) = self.why.get(w.index()) {
                    bump(r);
                }
                bump(&self.dropped);
            }
        }
    }

    fn take(&self) -> Taken {
        let mut t = Taken {
            nick: self.nick.load(Relaxed),
            sealed: self.sealed.swap(0, Relaxed),
            opened: self.opened.swap(0, Relaxed),
            dropped: self.dropped.swap(0, Relaxed),
            ..Taken::default()
        };
        for (o, w) in t.why.iter_mut().zip(&self.why) {
            *o = w.swap(0, Relaxed);
        }
        t
    }
}

const SEEN_NONE: u8 = 0;
const SEEN_OFF: u8 = 1;
const SEEN_ON: u8 = 2;

pub struct Story {
    nicks: Mutex<Nicks>,
    ring: Mutex<Ring>,
    dropped: AtomicU32,
    peers: [PeerCounts; PEERS_MAX],
    rest: PeerCounts,
    last_emit_ms: AtomicU64,
    last_peers_ms: AtomicU64,
    seen: AtomicU8,
    since_toggle: AtomicBool,
    shown: Mutex<Shown>,
    wait_for_nicks: bool,
}

fn try_lock<T>(m: &Mutex<T>) -> Option<std::sync::MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

impl Story {
    pub const fn new() -> Self {
        Self {
            nicks: Mutex::new(Nicks::new()),
            ring: Mutex::new(Ring::new()),
            dropped: AtomicU32::new(0),
            peers: [const { PeerCounts::new() }; PEERS_MAX],
            rest: PeerCounts::new(),
            last_emit_ms: AtomicU64::new(0),
            last_peers_ms: AtomicU64::new(0),
            seen: AtomicU8::new(SEEN_NONE),
            since_toggle: AtomicBool::new(false),
            shown: Mutex::new(Shown::new()),
            wait_for_nicks: false,
        }
    }

    const fn shared() -> Self {
        let mut s = Self::new();
        s.wait_for_nicks = cfg!(test);
        s
    }

    fn nicks(&self) -> Option<std::sync::MutexGuard<'_, Nicks>> {
        if self.wait_for_nicks {
            return Some(
                self.nicks
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }
        try_lock(&self.nicks)
    }

    pub fn nick_for(&self, xuid: u64) -> Nick {
        if xuid == 0 {
            return Nick::UNKNOWN;
        }
        self.nicks()
            .map_or(Nick::UNKNOWN, |mut m| m.get_or_assign(xuid, false))
    }

    pub fn nick_for_session(&self, xuid: u64) -> Nick {
        if xuid == 0 {
            return Nick::UNKNOWN;
        }
        self.nicks()
            .map_or(Nick::UNKNOWN, |mut m| m.get_or_assign(xuid, true))
    }

    /// Called under the driver lock so a session labelled before the `forget` keeps the name.
    pub fn retire(&self, xuid: u64) {
        if let Some(mut m) = self.nicks() {
            m.retire(xuid);
        }
    }

    pub fn forget(&self, xuid: u64) {
        if let Some(mut m) = self.nicks() {
            m.forget(xuid);
        }
    }

    pub fn record(&self, n: Nick, e: Event, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        if !try_lock(&self.ring).is_some_and(|mut r| r.push(n, e)) {
            bump(&self.dropped);
        }
    }

    pub fn lost(&self, count: u32, t: &impl Telemetry) {
        if count != 0 && t.may_log() {
            let _ = self
                .dropped
                .try_update(Relaxed, Relaxed, |d| Some(d.saturating_add(count)));
        }
    }

    #[inline]
    pub fn count(&self, n: Nick, c: PacketCount, t: &impl Telemetry) {
        if !t.may_log() {
            return;
        }
        self.slot(n).bump(c);
    }

    fn slot(&self, n: Nick) -> &PeerCounts {
        if n.label() == 0 {
            return &self.rest;
        }
        let start = usize::try_from(n.label()).unwrap_or(0) % PEERS_MAX;
        for i in 0..PEERS_MAX {
            let Some(p) = self.peers.get(start.wrapping_add(i) % PEERS_MAX) else {
                continue;
            };
            let v = p.nick.load(Relaxed);
            if v == n.label() {
                return p;
            }
            if v == 0 {
                match p.nick.compare_exchange(0, n.label(), Relaxed, Relaxed) {
                    Ok(_) => return p,
                    Err(won) if won == n.label() => return p,
                    Err(_) => {}
                }
            }
        }
        &self.rest
    }

    fn track(&self, t: &impl Telemetry, now_ms: u64) -> bool {
        let on = t.may_log();
        let prev = self.seen.swap(if on { SEEN_ON } else { SEEN_OFF }, Relaxed);
        if on && prev != SEEN_ON {
            if prev == SEEN_OFF {
                if let Some(mut r) = try_lock(&self.ring) {
                    let _ = r.take();
                }
                if let Some(mut w) = try_lock(&self.shown) {
                    *w = Shown::new();
                }
                self.dropped.store(0, Relaxed);
                for p in &self.peers {
                    let _ = p.take();
                }
                let _ = self.rest.take();
                diag::DIAG.reset();
                self.since_toggle.store(true, Relaxed);
            }
            self.last_emit_ms.store(now_ms, Relaxed);
            self.last_peers_ms.store(now_ms, Relaxed);
        }
        on
    }

    pub fn emit(&self, t: &impl Telemetry) {
        self.emit_at(t, false);
    }

    #[cfg(test)]
    pub fn flush(&self, t: &impl Telemetry) {
        self.emit_at(t, true);
    }

    fn emit_at(&self, t: &impl Telemetry, force: bool) {
        debug_assert_eq!(
            netauth_engine::locks::held_count(),
            0,
            "auth story written with an auth lock held"
        );
        let now = t.now_ms();
        if !self.track(t, now) {
            return;
        }
        let Some(mut shown) = try_lock(&self.shown) else {
            return;
        };
        let mut lines = Vec::new();
        let mut tick = 0usize;
        let last = self.last_emit_ms.load(Relaxed);
        let window = now.saturating_sub(last);
        if force {
            self.last_emit_ms.store(now, Relaxed);
            self.take_events(&mut shown, &mut tick, &mut lines);
            shown.close(&mut tick, &mut lines);
        }
        let close = force
            || (window >= LOG_PERIOD_MS
                && self
                    .last_emit_ms
                    .compare_exchange(last, now, Relaxed, Relaxed)
                    .is_ok());
        if !force {
            if close {
                shown.close(&mut tick, &mut lines);
            }
            self.take_events(&mut shown, &mut tick, &mut lines);
        }
        drop(shown);
        for l in &lines {
            write_line(t, l);
        }
        if !close {
            return;
        }
        let since_peers = now.saturating_sub(self.last_peers_ms.load(Relaxed));
        if force || since_peers >= SUMMARY_PERIOD_MS || self.any_dropped() {
            self.last_peers_ms.store(now, Relaxed);
            let since_toggle = self.since_toggle.swap(false, Relaxed);
            self.write_peers(t, since_peers, since_toggle);
        }
        diag::DIAG.write(t, window);
    }

    fn any_dropped(&self) -> bool {
        self.peers
            .iter()
            .chain(core::iter::once(&self.rest))
            .any(|p| p.dropped.load(Relaxed) != 0)
    }

    fn take_events(&self, shown: &mut Shown, tick: &mut usize, out: &mut Vec<String>) {
        if let Some(events) = try_lock(&self.ring).map(|mut r| r.take()) {
            for (n, e, times) in events.iter().flatten() {
                shown.offer(*n, *e, *times, tick, out);
            }
        }
        shown.queue_full = shown
            .queue_full
            .saturating_add(self.dropped.swap(0, Relaxed));
    }

    fn write_peers(&self, t: &impl Telemetry, window_ms: u64, since_toggle: bool) {
        let mut all = [Taken::default(); PEERS_MAX];
        for (o, p) in all.iter_mut().zip(&self.peers) {
            *o = p.take();
            if o.is_quiet() && o.nick != 0 {
                let _ = p.nick.compare_exchange(o.nick, 0, Relaxed, Relaxed);
            }
        }
        let mut rest = self.rest.take();
        all.sort_by_key(|p| (core::cmp::Reverse(p.total()), p.nick));
        let (own, others) = all.split_at_mut(LINES_MAX.min(PEERS_MAX));
        for o in others.iter() {
            rest.add(o);
        }
        own.sort_by_key(|p| p.nick);
        let secs = window_ms.saturating_add(500).saturating_div(1000).max(1);
        let suffix = if since_toggle {
            " (counting since logging was turned on)"
        } else {
            ""
        };
        let mut line = String::new();
        for p in own.iter().filter(|p| !p.is_quiet()) {
            line.clear();
            let _ = write!(line, "auth: {} last {secs}s: ", Nick::from_label(p.nick));
            p.render(&mut line);
            t.log(Level::Info, format_args!("{line}{suffix}"));
        }
        if !rest.is_quiet() {
            line.clear();
            let _ = write!(line, "auth: other peers last {secs}s: ");
            rest.render(&mut line);
            t.log(Level::Info, format_args!("{line}{suffix}"));
        }
    }
}

impl Default for Story {
    fn default() -> Self {
        Self::new()
    }
}

static STORY: Story = Story::shared();

pub fn nick_for(xuid: u64) -> Nick {
    STORY.nick_for(xuid)
}

pub fn nick_for_session(xuid: u64) -> Nick {
    STORY.nick_for_session(xuid)
}

pub fn retire(xuid: u64) {
    STORY.retire(xuid);
}

pub fn forget(xuid: u64) {
    STORY.forget(xuid);
}

pub fn record(n: Nick, e: Event) {
    STORY.record(n, e, &TraceLog);
}

pub fn lost(count: u32) {
    STORY.lost(count, &TraceLog);
}

#[inline]
pub fn count(n: Nick, c: PacketCount) {
    STORY.count(n, c, &TraceLog);
}

#[inline]
pub fn enabled() -> bool {
    logging::enabled()
}

pub fn emit(t: &impl Telemetry) {
    STORY.emit(t);
}

#[cfg(test)]
mod tests;
