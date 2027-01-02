// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::limits::{
    DG_QUEUE_PER_PEER, DG_QUEUE_SLOTS, DG_SEND_BUF, HS_TIMEOUT_MS, IM_BUF, IM_DATA_MAX,
    IM_QUEUE_SLOTS,
};

use crate::adr::NETADR_LEN;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QueuePush {
    Queued,
    DroppedOldest,
    Full,
    TooLong,
}

pub struct DgSlot {
    pub peer: u64,
    pub netsrc: i32,
    pub adr: [u8; NETADR_LEN],
    pub owner: Option<u64>,
    pub len: usize,
    pub buf: [u8; DG_SEND_BUF],
    at_ms: u64,
    seq: u64,
}

impl DgSlot {
    pub fn payload(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or_default()
    }
}

pub struct ImSlot {
    pub peer: u64,
    pub im_type: u8,
    pub len: usize,
    pub buf: [u8; IM_BUF],
    pub sent_under: Option<u32>,
    pub resend: bool,
    at_ms: u64,
    seq: u64,
}

impl ImSlot {
    pub fn data(&self) -> &[u8] {
        self.buf.get(..self.len).unwrap_or_default()
    }
}

pub trait Entry {
    fn peer(&self) -> u64;
    fn seq(&self) -> u64;
    fn at_ms(&self) -> u64;
    fn waiting(&self) -> bool {
        true
    }
}

impl Entry for DgSlot {
    fn peer(&self) -> u64 {
        self.peer
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn at_ms(&self) -> u64 {
        self.at_ms
    }
}

impl Entry for ImSlot {
    fn waiting(&self) -> bool {
        self.sent_under.is_none()
    }
    fn peer(&self) -> u64 {
        self.peer
    }
    fn seq(&self) -> u64 {
        self.seq
    }
    fn at_ms(&self) -> u64 {
        self.at_ms
    }
}

pub struct Queue<E, const N: usize> {
    slots: [Option<E>; N],
    next_seq: u64,
}

pub type DgQueue = Queue<DgSlot, DG_QUEUE_SLOTS>;
pub type ImQueue = Queue<ImSlot, IM_QUEUE_SLOTS>;

impl<E: Entry, const N: usize> Queue<E, N> {
    pub const fn new() -> Self {
        Self {
            slots: [const { None }; N],
            next_seq: 0,
        }
    }

    fn alloc_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    fn oldest(&self, pred: impl Fn(&E) -> bool) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().filter(|e| pred(e)).map(|e| (i, e.seq())))
            .min_by_key(|(_, q)| *q)
            .map(|(i, _)| i)
    }

    fn take_oldest(&mut self, pred: impl Fn(&E) -> bool) -> Option<E> {
        let i = self.oldest(pred)?;
        self.slots.get_mut(i)?.take()
    }

    pub fn pop_peer(&mut self, peer: u64) -> Option<E> {
        self.take_oldest(|s| s.peer() == peer && s.waiting())
    }

    pub fn drop_peer(&mut self, peer: u64) {
        for s in &mut self.slots {
            if s.as_ref().is_some_and(|e| e.peer() == peer) {
                *s = None;
            }
        }
    }

    pub fn peers(&self) -> impl Iterator<Item = u64> + '_ {
        self.slots
            .iter()
            .flatten()
            .filter(|e| e.waiting())
            .map(Entry::peer)
    }

    pub fn has_peer(&self, peer: u64) -> bool {
        self.peers().any(|p| p == peer)
    }

    pub fn expire(&mut self, now_ms: u64) {
        for s in &mut self.slots {
            if s.as_ref()
                .is_some_and(|e| now_ms.saturating_sub(e.at_ms()) > HS_TIMEOUT_MS)
            {
                *s = None;
            }
        }
    }

    pub fn none_waiting(&self) -> bool {
        self.peers().next().is_none()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }
}

impl<E: Entry, const N: usize> Default for Queue<E, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl Queue<DgSlot, DG_QUEUE_SLOTS> {
    /// A peer at its own limit loses its oldest entry; a full queue its oldest overall.
    pub fn push(
        &mut self,
        peer: u64,
        netsrc: i32,
        adr: &[u8; NETADR_LEN],
        owner: Option<u64>,
        payload: &[u8],
        now_ms: u64,
    ) -> QueuePush {
        let mut buf = [0u8; DG_SEND_BUF];
        let Some(dst) = buf.get_mut(..payload.len()) else {
            return QueuePush::TooLong;
        };
        dst.copy_from_slice(payload);
        let per_peer = self
            .slots
            .iter()
            .flatten()
            .filter(|s| s.peer == peer)
            .count();
        let (at, verdict) = if per_peer >= DG_QUEUE_PER_PEER {
            (self.oldest(|s| s.peer == peer), QueuePush::DroppedOldest)
        } else if let Some(free) = self.slots.iter().position(Option::is_none) {
            (Some(free), QueuePush::Queued)
        } else {
            (self.oldest(|_| true), QueuePush::DroppedOldest)
        };
        let Some(at) = at else {
            return QueuePush::Full;
        };
        let seq = self.alloc_seq();
        match self.slots.get_mut(at) {
            Some(s) => {
                *s = Some(DgSlot {
                    peer,
                    netsrc,
                    adr: *adr,
                    owner,
                    len: payload.len(),
                    buf,
                    at_ms: now_ms,
                    seq,
                });
                verdict
            }
            None => QueuePush::Full,
        }
    }
}

impl Queue<ImSlot, IM_QUEUE_SLOTS> {
    /// Never drops a waiting entry to make room: the push is refused.
    pub fn push(&mut self, peer: u64, im_type: u8, data: &[u8], now_ms: u64) -> QueuePush {
        self.put(peer, im_type, data, None, now_ms)
    }

    pub fn push_copy(&mut self, peer: u64, im_type: u8, data: &[u8], idx: u32, now_ms: u64) {
        let _ = self.put(peer, im_type, data, Some(idx), now_ms);
    }

    pub fn settle_copies(&mut self, judge: impl Fn(u64, u32, u64) -> Option<bool>) {
        for s in &mut self.slots {
            let Some((e, idx)) = s.as_mut().and_then(|e| e.sent_under.map(|i| (e, i))) else {
                continue;
            };
            match judge(e.peer, idx, e.at_ms) {
                Some(true) => {
                    e.sent_under = None;
                    e.resend = true;
                }
                Some(false) => *s = None,
                None => {}
            }
        }
    }

    pub fn copies(&self) -> impl Iterator<Item = u64> + '_ {
        self.slots
            .iter()
            .flatten()
            .filter(|e| !e.waiting())
            .map(|e| e.peer)
    }

    fn put(
        &mut self,
        peer: u64,
        im_type: u8,
        data: &[u8],
        sent_under: Option<u32>,
        now_ms: u64,
    ) -> QueuePush {
        if data.len() > IM_DATA_MAX {
            return QueuePush::TooLong;
        }
        let mut buf = [0u8; IM_BUF];
        let Some(dst) = buf.get_mut(..data.len()) else {
            return QueuePush::TooLong;
        };
        dst.copy_from_slice(data);
        let free = self.slots.iter().position(Option::is_none);
        let Some(at) = free.or_else(|| self.oldest(|e| !e.waiting())) else {
            return QueuePush::Full;
        };
        let seq = self.alloc_seq();
        if let Some(s) = self.slots.get_mut(at) {
            *s = Some(ImSlot {
                peer,
                im_type,
                len: data.len(),
                buf,
                sent_under,
                resend: false,
                at_ms: now_ms,
                seq,
            });
        }
        QueuePush::Queued
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ADR: [u8; NETADR_LEN] = [1; NETADR_LEN];

    #[test]
    fn datagrams_fifo_per_peer_and_capped_per_peer() {
        let mut q = DgQueue::new();
        for i in 0..DG_QUEUE_PER_PEER as u8 {
            assert_eq!(q.push(7, 0, &ADR, None, &[i], 0), QueuePush::Queued);
        }
        assert_eq!(q.push(8, 1, &ADR, None, &[0xAA], 0), QueuePush::Queued);
        assert_eq!(q.push(7, 0, &ADR, None, &[99], 0), QueuePush::DroppedOldest);
        assert_eq!(q.len(), DG_QUEUE_PER_PEER + 1);
        let first = q.pop_peer(7).unwrap();
        assert_eq!(first.payload(), &[1]);
        assert_eq!(q.pop_peer(8).unwrap().payload(), &[0xAA]);
        let rest: Vec<u8> = std::iter::from_fn(|| q.pop_peer(7))
            .map(|s| s.payload()[0])
            .collect();
        assert_eq!(rest.len(), DG_QUEUE_PER_PEER - 1);
        assert_eq!(rest.last(), Some(&99));
        assert!(q.is_empty());
    }

    #[test]
    fn a_full_datagram_queue_drops_its_oldest_overall() {
        let mut q = DgQueue::new();
        for p in 0..(DG_QUEUE_SLOTS / DG_QUEUE_PER_PEER) as u64 {
            for _ in 0..DG_QUEUE_PER_PEER {
                assert_eq!(q.push(p, 0, &ADR, None, &[p as u8], 0), QueuePush::Queued);
            }
        }
        assert_eq!(
            q.push(100, 0, &ADR, None, &[0xEE], 1),
            QueuePush::DroppedOldest
        );
        assert_eq!(q.len(), DG_QUEUE_SLOTS);
        assert_eq!(q.pop_peer(100).unwrap().payload(), &[0xEE]);
        assert_eq!(
            std::iter::from_fn(|| q.pop_peer(0)).count(),
            DG_QUEUE_PER_PEER - 1
        );
    }

    #[test]
    fn oversize_entries_are_refused() {
        let mut q = DgQueue::new();
        assert_eq!(
            q.push(1, 0, &ADR, None, &[0; DG_SEND_BUF + 1], 0),
            QueuePush::TooLong
        );
        assert_eq!(
            q.push(1, 0, &ADR, None, &[0; DG_SEND_BUF], 0),
            QueuePush::Queued
        );
        let mut m = ImQueue::new();
        assert_eq!(
            m.push(1, 0x68, &[0; IM_DATA_MAX + 1], 0),
            QueuePush::TooLong
        );
        assert_eq!(m.push(1, 0x68, &[0; IM_DATA_MAX], 0), QueuePush::Queued);
    }

    #[test]
    fn instant_messages_are_never_dropped_for_room() {
        let mut q = ImQueue::new();
        for i in 0..IM_QUEUE_SLOTS as u8 {
            assert_eq!(q.push(5, 0x68, &[i], 0), QueuePush::Queued);
        }
        assert_eq!(q.push(5, 0x68, &[0xFF], 0), QueuePush::Full);
        assert_eq!(q.pop_peer(5).unwrap().data(), &[0]);
        assert_eq!(q.pop_peer(5).unwrap().data(), &[1]);
        assert!(q.pop_peer(6).is_none());
    }

    #[test]
    fn a_waiting_message_takes_the_oldest_copys_slot() {
        let mut q = ImQueue::new();
        for i in 0..IM_QUEUE_SLOTS as u8 {
            q.push_copy(5, 0x68, &[i], 1, 0);
        }
        assert_eq!(q.push(6, 0x68, &[0xEE], 0), QueuePush::Queued);
        assert_eq!(q.copies().count(), IM_QUEUE_SLOTS - 1);
        assert_eq!(q.pop_peer(6).unwrap().data(), &[0xEE]);
        assert!(q.none_waiting());
        q.settle_copies(|_, _, _| Some(true));
        assert_eq!(q.pop_peer(5).unwrap().data(), &[1], "copy 0 made room");
    }

    #[test]
    fn a_copy_never_takes_a_waiting_messages_slot() {
        let mut q = ImQueue::new();
        for i in 0..IM_QUEUE_SLOTS as u8 {
            assert_eq!(q.push(5, 0x68, &[i], 0), QueuePush::Queued);
        }
        q.push_copy(5, 0x68, &[0xFF], 1, 0);
        assert_eq!(q.copies().count(), 0);
        let held: Vec<u8> = std::iter::from_fn(|| q.pop_peer(5))
            .map(|s| s.data()[0])
            .collect();
        assert!(held.into_iter().eq(0..IM_QUEUE_SLOTS as u8));
    }

    #[test]
    fn a_copy_is_resent_dropped_or_kept_as_judged() {
        let mut q = ImQueue::new();
        for idx in 1..=3 {
            q.push_copy(5, 0x68, &[idx as u8], idx, 100);
        }
        q.settle_copies(|peer, idx, at_ms| {
            assert_eq!((peer, at_ms), (5, 100));
            match idx {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            }
        });
        let again = q.pop_peer(5).unwrap();
        assert_eq!((again.data(), again.resend), (&[1][..], true));
        assert!(q.pop_peer(5).is_none());
        assert_eq!(q.copies().count(), 1);
        assert_eq!(q.len(), 1);
    }

    #[test]
    fn entries_expire_after_a_handshake_lifetime_and_per_peer_drop() {
        let mut q = DgQueue::new();
        let mut m = ImQueue::new();
        q.push(1, 0, &ADR, None, &[1], 1000);
        q.push(2, 0, &ADR, None, &[2], 1000);
        m.push(1, 0x68, &[1], 1000);
        q.expire(1000 + HS_TIMEOUT_MS);
        m.expire(1000 + HS_TIMEOUT_MS);
        assert_eq!((q.len(), m.len()), (2, 1));
        q.drop_peer(2);
        assert_eq!(q.len(), 1);
        q.expire(1001 + HS_TIMEOUT_MS);
        m.expire(1001 + HS_TIMEOUT_MS);
        assert!(q.is_empty() && m.is_empty());
    }
}
