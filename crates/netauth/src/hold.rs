// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::addrbook::AdrKey;
use crate::limits::{
    DG_RECV_MAX, HOLD_ANSWER_MS, HOLD_BYTES_PER_PEER, HOLD_MS, HOLD_PER_PEER, HOLD_SLOTS,
    HOLD_SOURCES,
};

#[derive(Clone, Copy)]
struct Src<M> {
    adr: AdrKey,
    meta: M,
    asked: Option<u64>,
}

impl<M> Src<M> {
    fn unanswered(&self, now_ms: u64) -> bool {
        self.asked
            .is_some_and(|a| now_ms.saturating_sub(a) >= HOLD_ANSWER_MS)
    }

    fn pending(&self, now_ms: u64) -> bool {
        self.asked.is_some() && !self.unanswered(now_ms)
    }
}

#[derive(Clone, Copy)]
struct Slot<M> {
    peer: u64,
    srcs: [Option<Src<M>>; HOLD_SOURCES],
    at_ms: u64,
    seq: u64,
    len: u16,
    bytes: [u8; DG_RECV_MAX],
}

impl<M: Copy> Slot<M> {
    fn data(&self) -> &[u8] {
        self.bytes.get(..usize::from(self.len)).unwrap_or(&[])
    }

    /// The source a newcomer replaces when all are taken: one whose challenge went unanswered
    /// (oldest first), else an unchallenged one picked by `pick` (the attacker cannot predict
    /// it), else, for a newcomer being challenged itself, the oldest pending one. A source with a
    /// challenge out is never replaced by one without.
    fn victim(&self, asked: bool, now_ms: u64, pick: u32) -> Option<usize> {
        let srcs = || {
            self.srcs
                .iter()
                .enumerate()
                .filter_map(|(i, s)| Some((i, s.as_ref()?)))
        };
        if let Some((i, _)) = srcs()
            .filter(|(_, s)| s.unanswered(now_ms))
            .min_by_key(|(_, s)| s.asked)
        {
            return Some(i);
        }
        let fresh = srcs().filter(|(_, s)| s.asked.is_none()).count();
        if let Some(n) = u32::try_from(fresh).ok().filter(|n| *n > 0) {
            let k = usize::try_from((pick >> 1).checked_rem(n).unwrap_or(0)).unwrap_or(0);
            return srcs()
                .filter(|(_, s)| s.asked.is_none())
                .nth(k)
                .map(|(i, _)| i);
        }
        if asked {
            return srcs()
                .filter(|(_, s)| s.pending(now_ms))
                .min_by_key(|(_, s)| s.asked)
                .map(|(i, _)| i);
        }
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Push {
    Held,
    Copy,
    Replaced,
    Evicted,
    Full,
}

pub struct HoldBuf<M: Copy> {
    slots: [Option<Slot<M>>; HOLD_SLOTS],
    seq: u64,
}

impl<M: Copy> Default for HoldBuf<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: Copy> HoldBuf<M> {
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; HOLD_SLOTS],
            seq: 0,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    fn usage(&self, peer: u64) -> (usize, usize) {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.peer == peer)
            .fold((0, 0), |(n, b), s| {
                (n.saturating_add(1), b.saturating_add(usize::from(s.len)))
            })
    }

    /// The newest slot of the peer holding the most, if that is over one more than `held`: a
    /// newcomer always gets a share, and nobody's first datagrams are dropped for another's.
    fn victim(&self, held: usize) -> Option<usize> {
        let (top, n) = self
            .slots
            .iter()
            .flatten()
            .map(|s| (s.peer, self.usage(s.peer).0))
            .max_by_key(|(_, n)| *n)?;
        if n <= held.saturating_add(1) {
            return None;
        }
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().filter(|s| s.peer == top).map(|s| (i, s.seq)))
            .max_by_key(|(_, q)| *q)
            .map(|(i, _)| i)
    }

    fn copy_of(&self, peer: u64, bytes: &[u8]) -> Option<usize> {
        self.slots.iter().position(|s| {
            s.as_ref()
                .is_some_and(|s| s.peer == peer && s.data() == bytes)
        })
    }

    pub fn holds(&self, peer: u64, bytes: &[u8]) -> bool {
        self.copy_of(peer, bytes).is_some()
    }

    pub fn admits(&self, peer: u64, len: usize) -> bool {
        let (n, b) = self.usage(peer);
        len <= DG_RECV_MAX
            && n < HOLD_PER_PEER
            && b.saturating_add(len) <= HOLD_BYTES_PER_PEER
            && (self.slots.iter().any(Option::is_none) || self.victim(n).is_some())
    }

    /// As [`Self::push`], but only adds a source to a datagram held already: bytes handed back or
    /// expired meanwhile are refused, never given a slot of their own.
    #[allow(clippy::too_many_arguments)]
    pub fn push_copy_only(
        &mut self,
        peer: u64,
        adr: AdrKey,
        bytes: &[u8],
        meta: M,
        now_ms: u64,
        asked: bool,
        pick: u32,
    ) -> Push {
        if self.copy_of(peer, bytes).is_none() {
            return Push::Full;
        }
        self.push(peer, adr, bytes, meta, now_ms, asked, pick)
    }

    /// `asked`: a challenge to `adr` was just queued. `pick` chooses among unchallenged sources
    /// when a copy finds every source slot taken; the caller makes it unpredictable.
    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &mut self,
        peer: u64,
        adr: AdrKey,
        bytes: &[u8],
        meta: M,
        now_ms: u64,
        asked: bool,
        pick: u32,
    ) -> Push {
        let src = Src {
            adr,
            meta,
            asked: asked.then_some(now_ms),
        };
        if let Some(i) = self.copy_of(peer, bytes) {
            let Some(s) = self.slots.get_mut(i).and_then(Option::as_mut) else {
                return Push::Full;
            };
            if let Some(e) = s.srcs.iter_mut().flatten().find(|e| e.adr == adr) {
                if asked {
                    e.asked = Some(now_ms);
                }
                return Push::Copy;
            }
            if let Some(x) = s.srcs.iter_mut().find(|x| x.is_none()) {
                *x = Some(src);
                return Push::Copy;
            }
            let Some(v) = s.victim(asked, now_ms, pick) else {
                return Push::Full;
            };
            if let Some(x) = s.srcs.get_mut(v) {
                *x = Some(src);
            }
            return Push::Replaced;
        }
        let Ok(len) = u16::try_from(bytes.len()) else {
            return Push::Full;
        };
        if !self.admits(peer, bytes.len()) {
            return Push::Full;
        }
        let (i, out) = match self.slots.iter().position(Option::is_none) {
            Some(i) => (i, Push::Held),
            None => match self.victim(self.usage(peer).0) {
                Some(i) => (i, Push::Evicted),
                None => return Push::Full,
            },
        };
        self.seq = self.seq.saturating_add(1);
        let Some(slot) = self.slots.get_mut(i) else {
            return Push::Full;
        };
        let mut srcs = [None; HOLD_SOURCES];
        if let Some(f) = srcs.first_mut() {
            *f = Some(src);
        }
        let s = slot.insert(Slot {
            peer,
            srcs,
            at_ms: now_ms,
            seq: self.seq,
            len,
            bytes: [0; DG_RECV_MAX],
        });
        if let Some(d) = s.bytes.get_mut(..bytes.len()) {
            d.copy_from_slice(bytes);
        }
        out
    }

    pub fn asked(&mut self, peer: u64, adr: &AdrKey, now_ms: u64) {
        for s in self.slots.iter_mut().flatten().filter(|s| s.peer == peer) {
            for e in s.srcs.iter_mut().flatten().filter(|e| e.adr == *adr) {
                e.asked = Some(now_ms);
            }
        }
    }

    /// The source of `peer`'s to challenge next among those still `unproven`: one never
    /// challenged (picked by `pick`), else the one challenged longest ago. An odd `pick` retries
    /// the oldest challenged first, so copies from fresh spoofed sources cannot starve its retry.
    pub fn next_ask(
        &self,
        peer: u64,
        unproven: impl Fn(&AdrKey) -> bool,
        pick: u32,
    ) -> Option<(AdrKey, M)> {
        let all = || {
            self.slots
                .iter()
                .flatten()
                .filter(move |s| s.peer == peer)
                .flat_map(|s| s.srcs.iter().flatten())
                .filter(|e| unproven(&e.adr))
        };
        let fresh = all().filter(|e| e.asked.is_none()).count();
        let retry = || all().filter(|e| e.asked.is_some()).min_by_key(|e| e.asked);
        let e = match u32::try_from(fresh).ok().filter(|n| *n > 0) {
            Some(_) if pick % 2 == 1 && retry().is_some() => retry(),
            Some(n) => {
                let k = usize::try_from((pick >> 1).checked_rem(n).unwrap_or(0)).unwrap_or(0);
                all().filter(|e| e.asked.is_none()).nth(k)
            }
            None => all().min_by_key(|e| e.asked),
        }?;
        Some((e.adr, e.meta))
    }

    pub fn waiting(&self, unproven: impl Fn(u64, &AdrKey) -> bool) -> [Option<u64>; HOLD_SLOTS] {
        let mut out = [None; HOLD_SLOTS];
        for s in self.slots.iter().flatten() {
            if s.srcs.iter().flatten().any(|e| unproven(s.peer, &e.adr))
                && !out.contains(&Some(s.peer))
                && let Some(o) = out.iter_mut().find(|o| o.is_none())
            {
                *o = Some(s.peer);
            }
        }
        out
    }

    pub fn expire(&mut self, now_ms: u64) -> usize {
        let mut n = 0usize;
        for s in &mut self.slots {
            if s.as_ref()
                .is_some_and(|s| now_ms.saturating_sub(s.at_ms) >= HOLD_MS)
            {
                *s = None;
                n = n.saturating_add(1);
            }
        }
        n
    }

    pub fn oldest_ready(&self, ready: impl Fn(u64, &AdrKey) -> bool) -> Option<(u64, M)> {
        self.slots
            .iter()
            .flatten()
            .filter_map(|s| {
                let e = s.srcs.iter().flatten().find(|e| ready(s.peer, &e.adr))?;
                Some((s.seq, e.meta))
            })
            .min_by_key(|(id, _)| *id)
    }

    pub fn copy_out(&self, id: u64, out: Option<&mut [u8]>) -> Option<usize> {
        let s = self.slots.iter().flatten().find(|s| s.seq == id)?;
        let n = usize::from(s.len);
        out?.get_mut(..n)?.copy_from_slice(s.data());
        Some(n)
    }

    pub fn remove(&mut self, id: u64) {
        for s in &mut self.slots {
            if s.as_ref().is_some_and(|s| s.seq == id) {
                *s = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const T0: u64 = 1_000_000;

    fn adr(n: u8) -> AdrKey {
        let mut bytes = [0; 12];
        bytes[0] = n;
        AdrKey { kind: 3, bytes }
    }

    fn dg(len: usize, tag: u16) -> Vec<u8> {
        let mut v: Vec<u8> = (0..len).map(|i| i as u8).collect();
        let t = tag.to_le_bytes();
        for (d, b) in v.iter_mut().zip(t) {
            *d = b;
        }
        v
    }

    fn drain(h: &mut HoldBuf<u32>, peer: u64, a: AdrKey) -> Vec<(u32, Vec<u8>)> {
        let mut v = Vec::new();
        while let Some((i, m)) = h.oldest_ready(|p, k| p == peer && *k == a) {
            let mut out = [0u8; DG_RECV_MAX];
            let n = h.copy_out(i, Some(&mut out)).unwrap();
            h.remove(i);
            v.push((m, out[..n].to_vec()));
        }
        v
    }

    #[test]
    fn a_peers_share_keeps_its_oldest() {
        let mut h = HoldBuf::<u32>::new();
        for i in 0..HOLD_PER_PEER as u32 {
            assert_eq!(
                h.push(1, adr(1), &dg(100, i as u16), i, T0, false, 0),
                Push::Held
            );
        }
        assert_eq!(
            h.push(1, adr(1), &dg(100, 99), 99, T0, false, 0),
            Push::Full
        );
        assert!(!h.admits(1, 1));
        let got = drain(&mut h, 1, adr(1));
        assert!(got.iter().map(|g| g.0).eq(0..8));
        assert_eq!(got[3].1, dg(100, 3));
        let mut h = HoldBuf::<u32>::new();
        let full = HOLD_BYTES_PER_PEER / DG_RECV_MAX;
        for i in 0..full as u32 {
            assert_eq!(
                h.push(2, adr(2), &dg(DG_RECV_MAX, i as u16), i, T0, false, 0),
                Push::Held
            );
        }
        let left = HOLD_BYTES_PER_PEER - full * DG_RECV_MAX;
        assert_eq!(
            h.push(2, adr(2), &dg(left + 1, 50), 50, T0, false, 0),
            Push::Full
        );
        assert_eq!(
            h.push(2, adr(2), &dg(left, 51), 51, T0, false, 0),
            Push::Held
        );
        assert_eq!(
            h.push(3, adr(3), &dg(DG_RECV_MAX + 1, 0), 0, T0, false, 0),
            Push::Full
        );
    }

    #[test]
    fn copies_from_other_sources_take_no_room() {
        let mut h = HoldBuf::<u32>::new();
        let first = dg(100, 0);
        assert_eq!(h.push(1, adr(10), &first, 10, T0, false, 0), Push::Held);
        for x in 11..10 + HOLD_SOURCES as u8 - 1 {
            assert_eq!(
                h.push(1, adr(x), &first, u32::from(x), T0, false, 0),
                Push::Copy
            );
        }
        assert_eq!(h.push(1, adr(1), &first, 1, T0, false, 0), Push::Copy);
        assert_eq!(
            h.push(1, adr(1), &first, 1, T0, false, 0),
            Push::Copy,
            "the same source twice"
        );
        for i in 1..HOLD_PER_PEER as u16 {
            for x in [1, 10, 11] {
                let _ = h.push(1, adr(x), &dg(100, i), u32::from(x), T0, false, 0);
            }
        }
        assert_eq!(h.len(), HOLD_PER_PEER);
        let got = drain(&mut h, 1, adr(1));
        assert_eq!(got.len(), HOLD_PER_PEER);
        assert_eq!(got[0], (1, first));
        assert!(got.iter().all(|g| g.0 == 1));
        assert!(h.is_empty());
    }

    #[test]
    fn a_full_buffer_takes_the_largest_shares_newest() {
        let mut h = HoldBuf::<u32>::new();
        for i in 0..8 {
            assert_eq!(
                h.push(1, adr(1), &dg(10, i), u32::from(i), T0, false, 0),
                Push::Held
            );
            assert_eq!(
                h.push(
                    2,
                    adr(2),
                    &dg(10, 100 + i),
                    100 + u32::from(i),
                    T0,
                    false,
                    0
                ),
                Push::Held
            );
        }
        assert_eq!(h.len(), HOLD_SLOTS);
        assert_eq!(
            h.push(3, adr(3), &dg(10, 300), 300, T0, false, 0),
            Push::Evicted
        );
        let one = drain(&mut h, 1, adr(1));
        let two = drain(&mut h, 2, adr(2));
        assert_eq!(one.len() + two.len(), 15);
        assert!(one.iter().map(|g| g.0).eq(0..one.len() as u32));
        assert!(two.iter().map(|g| g.0).eq(100..100 + two.len() as u32));
        let mut h = HoldBuf::<u32>::new();
        for p in 0..HOLD_SLOTS as u64 {
            assert_eq!(
                h.push(p, adr(p as u8), &dg(10, 0), 0, T0, false, 0),
                Push::Held
            );
        }
        assert!(!h.admits(99, 10));
        assert_eq!(h.push(99, adr(99), &dg(10, 0), 0, T0, false, 0), Push::Full);
        let mut h = HoldBuf::<u32>::new();
        for p in 0..HOLD_SLOTS as u64 / 2 {
            for i in 0..2 {
                assert_eq!(
                    h.push(p, adr(p as u8), &dg(10, i), 0, T0, false, 0),
                    Push::Held
                );
            }
        }
        assert_eq!(
            h.push(99, adr(99), &dg(10, 0), 0, T0, false, 0),
            Push::Evicted
        );
        assert_eq!(h.push(99, adr(99), &dg(10, 1), 0, T0, false, 0), Push::Full);
    }

    #[test]
    fn a_copy_only_push_never_takes_a_slot() {
        let mut h = HoldBuf::<u32>::new();
        let d = dg(10, 0);
        assert_eq!(h.push_copy_only(1, adr(1), &d, 1, T0, false, 0), Push::Full);
        assert!(h.is_empty());
        assert_eq!(h.push(1, adr(1), &d, 1, T0, false, 0), Push::Held);
        assert_eq!(h.push_copy_only(1, adr(2), &d, 2, T0, false, 0), Push::Copy);
        assert_eq!(sources(&h, &d), [1, 2]);
        assert_eq!(
            h.push_copy_only(2, adr(2), &d, 2, T0, false, 0),
            Push::Full,
            "another peer"
        );
        assert_eq!(drain(&mut h, 1, adr(1)).len(), 1);
        assert_eq!(h.push_copy_only(1, adr(3), &d, 3, T0, false, 0), Push::Full);
        assert!(h.is_empty());
    }

    #[test]
    fn expiry_drops_what_waited_hold_ms() {
        let mut h = HoldBuf::<u32>::new();
        h.push(1, adr(1), &dg(10, 0), 0, T0, false, 0);
        h.push(1, adr(1), &dg(10, 1), 1, T0 + 10, false, 0);
        assert_eq!(h.expire(T0 + HOLD_MS - 1), 0);
        assert_eq!(h.expire(T0 + HOLD_MS), 1);
        assert_eq!(drain(&mut h, 1, adr(1)).len(), 1);
        h.push(1, adr(1), &dg(10, 2), 2, T0 + 5000, false, 0);
        assert_eq!(h.expire(T0), 0);
        assert!(!h.is_empty());
    }

    #[test]
    fn only_the_proven_source_of_that_peer_is_handed_back() {
        let mut h = HoldBuf::<u32>::new();
        h.push(1, adr(1), &dg(10, 0), 10, T0, false, 0);
        h.push(1, adr(9), &dg(10, 1), 19, T0, false, 0);
        h.push(2, adr(1), &dg(10, 2), 21, T0, false, 0);
        h.push(1, adr(1), &dg(10, 3), 11, T0, false, 0);
        assert!(drain(&mut h, 1, adr(1)).iter().map(|g| g.0).eq([10, 11]));
        assert_eq!(h.len(), 2);
        assert_eq!(h.oldest_ready(|p, k| p == 1 && *k == adr(2)), None);
        assert_eq!(h.oldest_ready(|_, _| true).map(|r| r.1), Some(19));
        assert_eq!(h.oldest_ready(|p, _| p == 2).map(|r| r.1), Some(21));
    }

    #[test]
    fn copy_out_never_truncates_nor_removes() {
        let mut h = HoldBuf::<u32>::new();
        h.push(1, adr(1), &dg(100, 0), 0, T0, false, 0);
        let (i, _) = h.oldest_ready(|_, _| true).unwrap();
        let mut small = [0u8; 99];
        assert_eq!(h.copy_out(i, Some(&mut small)), None);
        assert_eq!(small, [0u8; 99]);
        assert_eq!(h.copy_out(i, None), None);
        let mut fits = [0u8; 100];
        assert_eq!(h.copy_out(i, Some(&mut fits)), Some(100));
        assert_eq!(fits[..], dg(100, 0)[..]);
        assert_eq!(h.len(), 1);
        h.remove(i);
        assert!(h.is_empty());
        h.push(1, adr(1), &dg(100, 1), 1, T0, false, 0);
        h.remove(i);
        assert_eq!(h.len(), 1);
        assert_eq!(h.copy_out(i, Some(&mut fits)), None);
    }

    fn sources(h: &HoldBuf<u32>, bytes: &[u8]) -> Vec<u8> {
        let s = h
            .slots
            .iter()
            .flatten()
            .find(|s| s.data() == bytes)
            .unwrap();
        s.srcs.iter().flatten().map(|e| e.adr.bytes[0]).collect()
    }

    #[test]
    fn a_full_source_list_is_decided_by_challenges() {
        let d = dg(50, 7);
        let mut h = HoldBuf::<u32>::new();
        assert_eq!(h.push(1, adr(10), &d, 10, T0, true, 0), Push::Held);
        for x in 11..10 + HOLD_SOURCES as u8 {
            assert_eq!(
                h.push(1, adr(x), &d, u32::from(x), T0, false, 0),
                Push::Copy
            );
        }
        for pick in 0..3 {
            let mut g = HoldBuf::<u32>::new();
            g.slots = h.slots;
            assert_eq!(g.push(1, adr(1), &d, 1, T0, false, pick), Push::Replaced);
            let srcs = sources(&g, &d);
            assert!(srcs.contains(&1) && srcs.contains(&10), "{srcs:?}");
        }
        assert_eq!(h.push(1, adr(1), &d, 1, T0, false, 5), Push::Replaced);
        h.asked(1, &adr(1), T0 + 1);
        for x in 20..40 {
            let _ = h.push(1, adr(x), &d, u32::from(x), T0 + 2, false, u32::from(x));
        }
        assert!(sources(&h, &d).contains(&1));
        let t = T0 + HOLD_ANSWER_MS;
        assert!(sources(&h, &d).contains(&10));
        let _ = h.push(1, adr(50), &d, 50, t, false, 0);
        let srcs = sources(&h, &d);
        assert!(
            srcs.contains(&50) && !srcs.contains(&10) && srcs.contains(&1),
            "{srcs:?}"
        );
        let mut h = HoldBuf::<u32>::new();
        for x in 0..HOLD_SOURCES as u8 {
            let _ = h.push(1, adr(x), &d, 0, T0 + u64::from(x), true, 0);
        }
        assert_eq!(h.push(1, adr(60), &d, 0, T0 + 10, false, 0), Push::Full);
        assert_eq!(h.push(1, adr(61), &d, 0, T0 + 10, true, 0), Push::Replaced);
        assert!(!sources(&h, &d).contains(&0));
    }

    #[test]
    fn next_ask_prefers_the_unchallenged_then_the_oldest() {
        let d = dg(50, 7);
        let mut h = HoldBuf::<u32>::new();
        let _ = h.push(1, adr(1), &d, 1, T0, true, 0);
        let _ = h.push(1, adr(2), &d, 2, T0, false, 0);
        let _ = h.push(1, adr(3), &d, 3, T0, false, 0);
        let all = |_: &AdrKey| true;
        assert_eq!(h.next_ask(1, all, 0).map(|a| a.1), Some(2));
        assert_eq!(h.next_ask(1, all, 1).map(|a| a.1), Some(1));
        assert_eq!(h.next_ask(1, all, 2).map(|a| a.1), Some(3));
        assert_eq!(h.next_ask(1, |a| *a != adr(2), 0).map(|a| a.1), Some(3));
        h.asked(1, &adr(2), T0 + 5);
        h.asked(1, &adr(3), T0 + 3);
        assert_eq!(h.next_ask(1, all, 9).map(|a| a.1), Some(1));
        assert_eq!(h.next_ask(2, all, 0), None);
        let _ = h.push(1, adr(4), &d, 4, T0, false, 0);
        assert_eq!(h.next_ask(1, all, 0).map(|a| a.1), Some(4));
        assert_eq!(h.next_ask(1, all, 1).map(|a| a.1), Some(1));
        assert_eq!(h.waiting(|p, _| p == 1), {
            let mut w = [None; HOLD_SLOTS];
            w[0] = Some(1);
            w
        });
    }

    #[derive(Clone, Debug)]
    enum Op {
        Push(u64, u8, u16, usize, bool, u32),
        Take(u64, u8),
        Wait(u64),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            4 => (0u64..4, 0u8..6, 0u16..12, 1usize..=DG_RECV_MAX, any::<bool>(), any::<u32>())
                .prop_map(|(p, a, t, l, k, r)| Op::Push(p, a, t, l, k, r)),
            2 => (0u64..4, 0u8..6).prop_map(|(p, a)| Op::Take(p, a)),
            1 => (0u64..3000).prop_map(Op::Wait),
        ]
    }

    fn shape(h: &HoldBuf<u32>) -> Vec<Option<(u64, Vec<u8>, usize)>> {
        h.slots
            .iter()
            .map(|s| {
                s.as_ref()
                    .map(|s| (s.peer, s.data().to_vec(), s.srcs.iter().flatten().count()))
            })
            .collect()
    }

    proptest! {
        #[test]
        fn proptest_hold_bounds_and_order(ops in proptest::collection::vec(op(), 0..300)) {
            let mut h = HoldBuf::<u32>::new();
            let mut now = T0;
            let len_of = |t: u16, l: usize| (l / 64).max(1) * 64 + usize::from(t) % 64;
            for o in ops {
                match o {
                    Op::Push(p, a, t, l, asked, pick) => {
                        let bytes = dg(len_of(t, l).min(DG_RECV_MAX), t);
                        let before = shape(&h);
                        let seqs: Vec<_> = h.slots.iter().map(|s| s.as_ref().map(|s| (s.peer, s.seq))).collect();
                        match h.push(p, adr(a), &bytes, u32::from(a), now, asked, pick) {
                            Push::Full => prop_assert_eq!(shape(&h), before),
                            Push::Copy | Push::Replaced => prop_assert_eq!(h.len(), before.iter().flatten().count()),
                            Push::Held => prop_assert_eq!(h.len(), before.iter().flatten().count() + 1),
                            Push::Evicted => {
                                let gone: Vec<_> = seqs.iter().zip(&h.slots)
                                    .filter_map(|(o, n)| o.filter(|_| n.as_ref().map(|n| (n.peer, n.seq)) != *o))
                                    .collect();
                                prop_assert_eq!(gone.len(), 1);
                                let (vp, vs) = gone[0];
                                prop_assert!(vp != p);
                                prop_assert!(seqs.iter().flatten().all(|(q, s)| *q != vp || *s <= vs));
                            }
                        }
                    }
                    Op::Take(p, a) => {
                        let mut last = 0;
                        while let Some((i, m)) = h.oldest_ready(|q, k| q == p && *k == adr(a)) {
                            prop_assert_eq!(m, u32::from(a));
                            let s = h.slots.iter().flatten().find(|s| s.seq == i).copied().unwrap();
                            prop_assert!(s.seq > last);
                            last = s.seq;
                            let want = s.data().to_vec();
                            let mut out = [0u8; DG_RECV_MAX];
                            let n = h.copy_out(i, Some(&mut out)).unwrap();
                            h.remove(i);
                            prop_assert_eq!(&out[..n], &want[..]);
                        }
                    }
                    Op::Wait(d) => {
                        now += d;
                        let old = h.slots.iter().flatten().filter(|s| now - s.at_ms >= HOLD_MS).count();
                        prop_assert_eq!(h.expire(now), old);
                    }
                }
                prop_assert!(h.len() <= HOLD_SLOTS);
                let live: Vec<_> = h.slots.iter().flatten().collect();
                for (i, s) in live.iter().enumerate() {
                    prop_assert!(live[i + 1..].iter().all(|o| o.peer != s.peer || o.data() != s.data()));
                    let srcs: Vec<_> = s.srcs.iter().flatten().map(|x| x.adr).collect();
                    prop_assert!(!srcs.is_empty() && srcs.len() <= HOLD_SOURCES);
                    prop_assert!(srcs.iter().enumerate().all(|(j, x)| !srcs[..j].contains(x)));
                }
                for p in 0..4 {
                    let (n, b) = h.usage(p);
                    prop_assert!(n <= HOLD_PER_PEER && b <= HOLD_BYTES_PER_PEER);
                }
            }
        }
    }
}
