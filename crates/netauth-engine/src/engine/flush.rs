// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;

impl Engine {
    pub(super) fn flush_due(&self, now_ms: u64) -> bool {
        self.work.load(Ordering::Acquire)
            || self.want_ensure.load(Ordering::Acquire)
            || !self.rings.done.is_empty()
            || now_ms >= self.next_tick_ms.load(Ordering::Acquire)
    }

    /// Called from every send hook. With nothing due it takes no lock; busy steps skip and the
    /// next hook catches up. Sends happen only after every lock is released.
    pub fn flush(&self, local: u64, now_ms: u64, env: &impl Env) {
        let mut out = Outbox::new();
        let mut taken = Taken::default();
        if self.flush_due(now_ms)
            && let Some(mut d) = self.driver.try_lock()
        {
            #[cfg(any(test, feature = "test-support"))]
            self.locked_flushes.fetch_add(1, Ordering::Relaxed);
            self.work.store(false, Ordering::Release);
            for _ in 0..DONE_RING {
                match self.rings.done.try_pop() {
                    Some(r) => d.on_done(r, now_ms),
                    None => break,
                }
            }
            let tick = now_ms >= self.next_tick_ms.load(Ordering::Acquire);
            if tick {
                d.tick(now_ms);
            }
            if let Some(mut t) = self.sessions.try_lock() {
                self.sync(&mut d, &mut t, now_ms, env);
                if let Some(p) = d.take_member_upgrade() {
                    t.note_join(p);
                }
                if tick {
                    d.expire_join(now_ms, |p| env.is_member(p));
                    t.sync_members(|p| env.is_member(p) || d.is_join_target(p), now_ms);
                    expire(&mut d, &mut t, now_ms);
                }
                if self.want_ensure.swap(false, Ordering::AcqRel) {
                    self.ensure_queued(local, now_ms, &mut d, &t, env);
                }
                self.ensure_unanswered(local, now_ms, &mut d, &t, env);
                if tick || d.take_table_changed() {
                    self.forget_closed(&mut d, &t, env);
                }
            }
            out = d.take_outbox(now_ms);
            let idle = if tick {
                now_ms.saturating_add(IDLE_TICK_MS)
            } else {
                self.next_tick_ms.load(Ordering::Acquire)
            };
            let idle = if self.im_copies.load(Ordering::Acquire) {
                idle.min(now_ms.saturating_add(ANSWER_MS))
            } else {
                idle
            };
            let next = d.next_deadline().map_or(idle, |dl| dl.min(idle));
            self.next_tick_ms.store(next, Ordering::Release);
            if d.has_due() {
                self.work.store(true, Ordering::Release);
            }
            taken = Taken::from(&mut d);
        }
        for s in out.sends() {
            let _ = env.send_im(s.peer, HS_IM_TYPE, s.bytes());
        }
        self.settle(&taken, now_ms, env);
        self.apply_pending_drops();
        self.flush_datagrams(now_ms, env);
        self.flush_ims(now_ms, env);
        self.flush_ctl(env);
    }

    pub(super) fn ensure_queued(
        &self,
        local: u64,
        now_ms: u64,
        d: &mut Driver,
        t: &SessionTable,
        env: &impl Env,
    ) {
        let mut peers: QueuedPeers = [None; DG_QUEUE_SLOTS + IM_QUEUE_SLOTS];
        match (self.dgq.try_lock(), self.imq.try_lock()) {
            (Some(dq), Some(iq)) => {
                for p in dq.peers().chain(iq.peers()) {
                    add_peer(&mut peers, p);
                }
            }
            _ => {
                self.want_ensure.store(true, Ordering::Release);
                return;
            }
        }
        for p in peers.iter().flatten() {
            if t.live_for(*p).is_some() || d.initiating(*p) {
                continue;
            }
            match d.ensure(local, *p, now_ms, self.prs, t, &self.rings, env) {
                Ensure::Live | Ensure::Pending | Ensure::Started => {}
                Ensure::Refused(Refusal::LockBusy) => {
                    self.want_ensure.store(true, Ordering::Release);
                }
                Ensure::Refused(Refusal::LocalLockout) => {}
                Ensure::Refused(_) => d.refused(*p, FailKind::LocalBusy),
            }
        }
    }

    fn ensure_unanswered(
        &self,
        local: u64,
        now_ms: u64,
        d: &mut Driver,
        t: &SessionTable,
        env: &impl Env,
    ) {
        if !self.im_copies.load(Ordering::Acquire) {
            return;
        }
        let mut peers: Peers = [None; DG_QUEUE_SLOTS];
        if let Some(q) = self.imq.try_lock() {
            for p in q.copies() {
                add_peer(&mut peers, p);
            }
        }
        for p in peers.iter().flatten() {
            if t.live_for(*p).is_some_and(|(_, s)| s.refresh_due(now_ms)) {
                let _ = d.ensure(local, *p, now_ms, self.prs, t, &self.rings, env);
            }
        }
    }

    pub(super) fn forget_closed(&self, d: &mut Driver, t: &SessionTable, env: &impl Env) {
        let closed = d.closed_peers(t);
        if closed.iter().any(Option::is_some) {
            let Some(mut a) = self.addr.try_lock() else {
                d.mark_table_changed();
                return;
            };
            for p in closed.iter().flatten() {
                a.forget(*p);
            }
        }
        for p in closed.iter().flatten() {
            env.retire(*p);
        }
        d.tell_closed(&closed);
        d.commit_peers(t);
    }

    pub(super) fn flush_datagrams(&self, now_ms: u64, env: &impl Env) {
        if !self.dg_queued.load(Ordering::Acquire) {
            return;
        }
        let mut ready: Peers = [None; DG_QUEUE_SLOTS];
        {
            let Some(t) = self.sessions.try_read() else {
                return;
            };
            let Some(mut q) = self.dgq.try_lock() else {
                return;
            };
            q.expire(now_ms);
            if q.is_empty() {
                self.dg_queued.store(false, Ordering::Release);
                return;
            }
            for p in q.peers() {
                if t.live_for(p).is_some() {
                    add_peer(&mut ready, p);
                }
            }
        }
        let mut buf = [0u8; DG_SEND_BUF];
        let mut peers = ready.iter().flatten().peekable();
        let mut sent = 0;
        while let Some(&peer) = peers.peek() {
            if sent >= FLUSH_MAX {
                break;
            }
            let Some(t) = self.sessions.try_read() else {
                return;
            };
            let slot = match self.dgq.try_lock() {
                Some(mut q) => q.pop_peer(*peer),
                None => return,
            };
            let Some(slot) = slot else {
                peers.next();
                continue;
            };
            let mut nick = Nick::UNKNOWN;
            let n = t.live_for(slot.peer).and_then(|(_, s)| {
                nick = Nick::from_label(s.label());
                let tr = seal::transport_of(&slot.adr)?;
                seal::seal_datagram(s, slot.payload(), tr, now_ms, &mut buf)
            });
            drop(t);
            sent = sent.saturating_add(1);
            match n.and_then(|n| buf.get(..n)) {
                Some(b) => {
                    env.count(nick, PacketCount::Sealed);
                    let _ = env.send_dg(slot.netsrc, &slot.adr, b);
                    self.pre_challenge(slot.peer, slot.netsrc, &slot.adr, slot.owner, now_ms, env);
                }
                None => env.refusal(Refusal::DatagramNoRoom, now_ms),
            }
        }
        if let Some(q) = self.dgq.try_lock()
            && q.is_empty()
        {
            self.dg_queued.store(false, Ordering::Release);
        }
    }

    pub(super) fn flush_ims(&self, now_ms: u64, env: &impl Env) {
        if !self.im_queued.load(Ordering::Acquire) && !self.im_copies.load(Ordering::Acquire) {
            return;
        }
        let mut ready: Peers = [None; DG_QUEUE_SLOTS];
        {
            let Some(t) = self.sessions.try_read() else {
                return;
            };
            let Some(mut q) = self.imq.try_lock() else {
                return;
            };
            q.expire(now_ms);
            q.settle_copies(|peer, idx, at_ms| {
                if t.by_index(idx)
                    .is_some_and(|(_, s)| s.answered_since(at_ms))
                {
                    return Some(false);
                }
                t.live_for(peer)
                    .is_some_and(|(_, s)| s.idx_local() != idx)
                    .then_some(true)
            });
            self.im_copies
                .store(q.copies().next().is_some(), Ordering::Release);
            if q.none_waiting() {
                self.im_queued.store(false, Ordering::Release);
                return;
            }
            self.im_queued.store(true, Ordering::Release);
            for p in q.peers() {
                if t.live_for(p).is_some() {
                    add_peer(&mut ready, p);
                }
            }
        }
        let mut buf = [0u8; IM_BUF];
        let mut peers = ready.iter().flatten().peekable();
        let mut sent = 0;
        while let Some(&peer) = peers.peek() {
            if sent >= FLUSH_MAX {
                break;
            }
            let Some(t) = self.sessions.try_read() else {
                return;
            };
            let slot = match self.imq.try_lock() {
                Some(mut q) => q.pop_peer(*peer),
                None => return,
            };
            let Some(slot) = slot else {
                peers.next();
                continue;
            };
            let mut nick = Nick::UNKNOWN;
            let n = t.live_for(slot.peer).and_then(|(_, s)| {
                nick = Nick::from_label(s.label());
                seal::seal_im(s, slot.im_type, slot.data(), slot.resend, now_ms, &mut buf)
            });
            drop(t);
            sent = sent.saturating_add(1);
            match n.and_then(|n| buf.get(..n)) {
                Some(b) => {
                    env.count(nick, PacketCount::Sealed);
                    let _ = env.send_im(slot.peer, slot.im_type, b);
                }
                None => env.refusal(Refusal::ImNoRoom, now_ms),
            }
        }
        if let Some(q) = self.imq.try_lock()
            && q.none_waiting()
        {
            self.im_queued.store(false, Ordering::Release);
        }
    }
}
