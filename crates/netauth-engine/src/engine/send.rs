// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;

impl Engine {
    pub(super) fn refuse(r: Refusal, now_ms: u64, env: &impl Env) -> Sent {
        env.refusal(r, now_ms);
        Sent::Refused(r)
    }

    pub(super) fn queued(p: QueuePush, now_ms: u64, env: &impl Env, too_long: Refusal) -> Sent {
        match p {
            QueuePush::Queued | QueuePush::DroppedOldest => Sent::Queued,
            QueuePush::Full => Self::refuse(Refusal::QueueFull, now_ms, env),
            QueuePush::TooLong => Self::refuse(too_long, now_ms, env),
        }
    }

    pub(super) fn after_ensure(&self, e: Ensure) -> Result<(), Refusal> {
        match e {
            Ensure::Refused(Refusal::LockBusy) => {
                self.want_ensure.store(true, Ordering::Release);
                Ok(())
            }
            Ensure::Refused(r) => Err(r),
            Ensure::Live | Ensure::Pending | Ensure::Started => Ok(()),
        }
    }

    pub fn send_im(
        &self,
        local: u64,
        target: u64,
        im_type: u8,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Sent {
        if data.len() > IM_DATA_MAX {
            return Self::refuse(Refusal::ImNoRoom, now_ms, env);
        }
        if self.im_queued.load(Ordering::Acquire) {
            match self.imq.try_lock() {
                Some(mut q) if q.has_peer(target) => {
                    let pushed = q.push(target, im_type, data, now_ms);
                    drop(q);
                    self.want_ensure.store(true, Ordering::Release);
                    return Self::queued(pushed, now_ms, env, Refusal::ImNoRoom);
                }
                Some(_) => {}
                None => return Self::refuse(Refusal::LockBusy, now_ms, env),
            }
        }
        let mut buf = [0u8; IM_BUF];
        let (n, rekey, nick, unsure) = {
            let Some(t) = self.sessions.try_read() else {
                let sent = self.queue_im(target, im_type, data, now_ms, env);
                self.want_ensure.store(true, Ordering::Release);
                return sent;
            };
            match t.live_for(target) {
                Some((_, s)) => (
                    seal::seal_im(s, im_type, data, false, now_ms, &mut buf),
                    s.needs_rekey() || s.refresh_due(now_ms),
                    Nick::from_label(s.label()),
                    s.unanswered().then(|| s.idx_local()),
                ),
                None => (None, false, Nick::UNKNOWN, None),
            }
        };
        let ensured = (rekey || n.is_none()).then(|| self.ensure(local, target, now_ms, env));
        if let Some(b) = n.and_then(|n| buf.get(..n)) {
            if let Some(e) = ensured {
                let _ = self.after_ensure(e);
            }
            if let Some(idx) = unsure
                && let Some(mut q) = self.imq.try_lock()
            {
                q.push_copy(target, im_type, data, idx, now_ms);
                self.im_copies.store(true, Ordering::Release);
                self.next_tick_ms
                    .fetch_min(now_ms.saturating_add(ANSWER_MS), Ordering::AcqRel);
            }
            env.count(nick, PacketCount::Sealed);
            return Sent::Sent(env.send_im(target, im_type, b));
        }
        match ensured.map(|e| self.after_ensure(e)) {
            Some(Err(r)) => Self::refuse(r, now_ms, env),
            _ => self.queue_im(target, im_type, data, now_ms, env),
        }
    }

    pub(super) fn queue_im(
        &self,
        peer: u64,
        im_type: u8,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Sent {
        let pushed = match self.imq.try_lock() {
            Some(mut q) => {
                let p = q.push(peer, im_type, data, now_ms);
                if matches!(p, QueuePush::Queued | QueuePush::DroppedOldest) {
                    self.im_queued.store(true, Ordering::Release);
                }
                p
            }
            None => return Self::refuse(Refusal::LockBusy, now_ms, env),
        };
        Self::queued(pushed, now_ms, env, Refusal::ImNoRoom)
    }

    /// Queues behind any already-queued datagrams for the peer. `game_owner` is who the game's
    /// tables give `adr` to; any other unproven address is challenged right behind the send.
    #[allow(clippy::too_many_arguments)]
    pub fn send_datagram(
        &self,
        local: u64,
        peer: u64,
        netsrc: i32,
        adr: &[u8; NETADR_LEN],
        game_owner: Option<u64>,
        payload: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Sent {
        let Some(tr) = seal::transport_of(adr) else {
            return Self::refuse(Refusal::DatagramUnresolved, now_ms, env);
        };
        if send_frame(payload, tr) == SendFrame::Refuse || payload.is_empty() {
            return Self::refuse(Refusal::DatagramNoRoom, now_ms, env);
        }
        if self.dg_queued.load(Ordering::Acquire) {
            match self.dgq.try_lock() {
                Some(mut q) if q.has_peer(peer) => {
                    let pushed = q.push(peer, netsrc, adr, game_owner, payload, now_ms);
                    drop(q);
                    self.want_ensure.store(true, Ordering::Release);
                    return Self::queued(pushed, now_ms, env, Refusal::DatagramNoRoom);
                }
                Some(_) => {}
                None => return Self::refuse(Refusal::LockBusy, now_ms, env),
            }
        }
        let mut buf = [0u8; DG_SEND_BUF];
        let (n, rekey, nick) = {
            let Some(t) = self.sessions.try_read() else {
                let sent = self.queue_datagram(peer, netsrc, adr, game_owner, payload, now_ms, env);
                self.want_ensure.store(true, Ordering::Release);
                return sent;
            };
            match t.live_for(peer) {
                Some((_, s)) => (
                    seal::seal_datagram(s, payload, tr, now_ms, &mut buf),
                    s.needs_rekey() || s.refresh_due(now_ms),
                    Nick::from_label(s.label()),
                ),
                None => (None, false, Nick::UNKNOWN),
            }
        };
        let ensured = (rekey || n.is_none()).then(|| self.ensure(local, peer, now_ms, env));
        if let Some(b) = n.and_then(|n| buf.get(..n)) {
            if let Some(e) = ensured {
                let _ = self.after_ensure(e);
            }
            env.count(nick, PacketCount::Sealed);
            let sent = env.send_dg(netsrc, adr, b);
            self.pre_challenge(peer, netsrc, adr, game_owner, now_ms, env);
            self.flush_ctl(env);
            return Sent::Sent(sent);
        }
        match ensured.map(|e| self.after_ensure(e)) {
            Some(Err(r)) => Self::refuse(r, now_ms, env),
            _ => self.queue_datagram(peer, netsrc, adr, game_owner, payload, now_ms, env),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn queue_datagram(
        &self,
        peer: u64,
        netsrc: i32,
        adr: &[u8; NETADR_LEN],
        game_owner: Option<u64>,
        payload: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Sent {
        let pushed = match self.dgq.try_lock() {
            Some(mut q) => {
                let p = q.push(peer, netsrc, adr, game_owner, payload, now_ms);
                if matches!(p, QueuePush::Queued | QueuePush::DroppedOldest) {
                    self.dg_queued.store(true, Ordering::Release);
                }
                p
            }
            None => return Self::refuse(Refusal::LockBusy, now_ms, env),
        };
        Self::queued(pushed, now_ms, env, Refusal::DatagramNoRoom)
    }
}
