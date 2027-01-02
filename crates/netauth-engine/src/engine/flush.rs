// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::slot::put_new;

use super::*;

impl Engine {
    pub(super) fn flush_due(&self, now_ms: u64) -> bool {
        self.work.load(Ordering::Acquire)
            || self.want_ensure.load(Ordering::Acquire)
            || self.pending_join.load(Ordering::Acquire) != 0
            || !self.rings.done.is_empty()
            || now_ms >= self.next_tick_ms.load(Ordering::Acquire)
    }

    /// Called from every send hook. With nothing due it takes no lock; busy steps skip and the
    /// next hook catches up. Sends happen only after every lock is released.
    pub fn flush(&self, local: u64, now_ms: u64, env: &impl Env) {
        if self.flush_due(now_ms)
            && let Some((out, taken)) = self.flush_locked(local, now_ms, env)
        {
            for s in out.sends() {
                let _ = env.send_im(s.peer, HS_IM_TYPE, s.bytes());
            }
            self.settle(&taken, now_ms, env);
        }
        self.apply_pending_drops();
        self.flush_datagrams(now_ms, env);
        self.flush_ims(now_ms, env);
        self.flush_ctl(env);
    }

    /// `None` if the driver is busy. A step that met another busy lock leaves its work due.
    fn flush_locked(&self, local: u64, now_ms: u64, env: &impl Env) -> Option<(Outbox, Taken)> {
        let mut d = self.lock_driver(1)?;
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
        let finished = self.sessions.try_lock().map(|mut t| {
            self.sync(&mut d, &mut t, now_ms, env);
            if tick {
                d.expire_join(now_ms, |p| env.is_member(p));
                t.sync_members(|p| env.is_member(p) || d.is_join_target(p), now_ms);
                expire(&mut d, &mut t, now_ms);
                if let Some(mut a) = self.addr.try_lock() {
                    a.expire(now_ms, |p| {
                        t.has_peer(p) || d.initiating(p) || env.is_member(p)
                    });
                }
            }
            let cx = self.cx(local, now_ms, env);
            if self.want_ensure.swap(false, Ordering::AcqRel) {
                self.ensure_queued(&cx, &mut d, &t);
            }
            self.ensure_unanswered(&cx, &mut d, &t);
            !(tick || d.take_table_changed()) || self.forget_closed(&mut d, &t, env)
        });
        let out = d.take_outbox(now_ms);
        let idle = if tick && finished.is_some() {
            now_ms.saturating_add(IDLE_TICK_MS)
        } else {
            self.next_tick_ms.load(Ordering::Acquire)
        };
        let next = d.next_deadline().map_or(idle, |dl| dl.min(idle));
        #[cfg(any(test, feature = "test-support"))]
        crate::testkit::reach(crate::testkit::Step::NextTick);
        self.next_tick_ms.store(next, Ordering::SeqCst);
        if self.im_copies.load(Ordering::SeqCst) {
            self.next_tick_ms
                .fetch_min(now_ms.saturating_add(ANSWER_MS), Ordering::SeqCst);
        }
        if finished != Some(true) || d.has_due() {
            self.work.store(true, Ordering::Release);
        }
        Some((out, Taken::from(&mut d)))
    }

    fn ensure_queued(&self, cx: &Cx<'_>, d: &mut Driver, t: &SessionTable) {
        let mut peers: QueuedPeers = [None; DG_QUEUE_SLOTS + IM_QUEUE_SLOTS];
        match (self.dgq.try_lock(), self.imq.try_lock()) {
            (Some(dq), Some(iq)) => {
                for p in dq.peers().chain(iq.peers()) {
                    put_new(&mut peers, p);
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
            match d.ensure(cx, *p, t) {
                Ensure::Live | Ensure::Pending | Ensure::Started => {}
                Ensure::Refused(Refusal::LockBusy) => {
                    self.want_ensure.store(true, Ordering::Release);
                }
                Ensure::Refused(Refusal::LocalLockout) => {}
                Ensure::Refused(_) => d.refused(*p, FailKind::LocalBusy),
            }
        }
    }

    fn ensure_unanswered(&self, cx: &Cx<'_>, d: &mut Driver, t: &SessionTable) {
        if !self.im_copies.load(Ordering::Acquire) {
            return;
        }
        let mut peers: Peers = [None; DG_QUEUE_SLOTS];
        if let Some(q) = self.imq.try_lock() {
            for p in q.copies() {
                put_new(&mut peers, p);
            }
        }
        for p in peers.iter().flatten() {
            if t.live_for(*p)
                .is_some_and(|(_, s)| s.refresh_due(cx.now_ms))
            {
                let _ = d.ensure(cx, *p, t);
            }
        }
    }

    /// False if the address book was busy, with everything left for the next flush.
    fn forget_closed(&self, d: &mut Driver, t: &SessionTable, env: &impl Env) -> bool {
        let closed = d.closed_peers(t);
        if closed.iter().any(Option::is_some) {
            let Some(mut a) = self.addr.try_lock() else {
                d.mark_table_changed();
                return false;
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
        true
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
                    put_new(&mut ready, p);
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
            let Some((_, s)) = t.live_for(*peer) else {
                self.want_ensure.store(true, Ordering::Release);
                peers.next();
                continue;
            };
            let slot = match self.dgq.try_lock() {
                Some(mut q) => q.pop_peer(*peer),
                None => return,
            };
            let Some(slot) = slot else {
                peers.next();
                continue;
            };
            let nick = Nick::from_label(s.label());
            let n = transport_of(&slot.adr)
                .and_then(|tr| seal::seal_datagram(s, slot.payload(), tr, now_ms, &mut buf));
            drop(t);
            sent = sent.saturating_add(1);
            match n.and_then(|n| buf.get(..n)) {
                Some(b) => {
                    env.count(nick, PacketCount::Sealed);
                    if !env.send_dg(slot.netsrc, &slot.adr, b) {
                        env.refusal(Refusal::DatagramSendFailed, now_ms);
                    }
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
                    put_new(&mut ready, p);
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
            let Some((_, s)) = t.live_for(*peer) else {
                self.want_ensure.store(true, Ordering::Release);
                peers.next();
                continue;
            };
            let slot = match self.imq.try_lock() {
                Some(mut q) => q.pop_peer(*peer),
                None => return,
            };
            let Some(slot) = slot else {
                peers.next();
                continue;
            };
            let nick = Nick::from_label(s.label());
            let n = seal::seal_im(s, slot.im_type, slot.data(), slot.resend, now_ms, &mut buf);
            drop(t);
            sent = sent.saturating_add(1);
            match n.and_then(|n| buf.get(..n)) {
                Some(b) => {
                    env.count(nick, PacketCount::Sealed);
                    if !env.send_im(slot.peer, slot.im_type, b) {
                        env.refusal(Refusal::ImSendFailed, now_ms);
                    }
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
