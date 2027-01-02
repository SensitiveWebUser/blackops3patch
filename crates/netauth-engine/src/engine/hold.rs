// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::MsgT;
use netauth::hold::Push;
use netauth::limits::HOLD_SLOTS;

use super::*;

pub const LEAD_MAX: usize = 4;

#[derive(Clone, Copy)]
pub struct Arrival {
    pub from: [u8; NETADR_LEN],
    pub lead: [u8; LEAD_MAX],
    pub lead_len: u8,
    pub msg: MsgT,
}

impl Arrival {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bare(from: [u8; NETADR_LEN], netsrc: i32) -> Self {
        Self {
            from,
            lead: [0; LEAD_MAX],
            lead_len: 0,
            msg: MsgT {
                target_local_net_id: netsrc,
                ..MsgT::default()
            },
        }
    }

    pub fn netsrc(&self) -> i32 {
        self.msg.target_local_net_id
    }

    pub fn lead(&self) -> Option<&[u8]> {
        self.lead.get(..usize::from(self.lead_len))
    }
}

pub struct Held {
    pub id: u64,
    pub arrival: Arrival,
    pub len: usize,
}

pub type HoldBuf = netauth::hold::HoldBuf<Arrival>;

type Waiting = (u64, AdrKey, [u8; NETADR_LEN], i32);

fn at(now_ms: u64) -> AdrKey {
    let mut bytes = [0; 12];
    bytes[..8].copy_from_slice(&now_ms.to_le_bytes());
    AdrKey { kind: 0, bytes }
}

/// The pick for a held datagram. It must never be a token that a challenge to `adr` carries, and it
/// must differ per `wire`.
pub(super) fn pick(key: &PathKey, peer: u64, adr: &AdrKey, wire: &[u8], now_ms: u64) -> u32 {
    let mut hidden = AdrKey {
        kind: !adr.kind,
        bytes: adr.bytes,
    };
    for (b, w) in hidden.bytes.iter_mut().rev().zip(wire.iter().rev().take(6)) {
        *b ^= w;
    }
    let t = netauth::path::token(key, peer, &hidden, now_ms);
    u32::from_le_bytes([t[0], t[1], t[2], t[3]])
}

impl Engine {
    pub(super) fn hold_room(&self, peer: u64, wire: &[u8]) -> bool {
        self.hold
            .try_lock_bounded(LOCK_TRY_MAX)
            .is_some_and(|h| h.admits(peer, wire.len()))
    }

    pub(super) fn holds(&self, peer: u64, wire: &[u8]) -> bool {
        self.hold
            .try_lock_bounded(LOCK_TRY_MAX)
            .is_some_and(|h| h.holds(peer, wire))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn hold(
        &self,
        peer: u64,
        from: &AdrKey,
        wire: &[u8],
        arrival: &Arrival,
        now_ms: u64,
        asked: Option<u64>,
        pick: u32,
        copy_only: bool,
    ) -> Option<Refusal> {
        let Some(mut h) = self.hold.try_lock_bounded(LOCK_TRY_MAX) else {
            return Some(Refusal::LockBusy);
        };
        let just_asked = asked == Some(now_ms);
        let r = if copy_only {
            h.push_copy_only(peer, *from, wire, *arrival, now_ms, just_asked, pick)
        } else {
            h.push(peer, *from, wire, *arrival, now_ms, just_asked, pick)
        };
        if let Some(at_ms) = asked {
            h.asked(peer, from, at_ms);
        }
        self.held.store(!h.is_empty(), Ordering::Release);
        match r {
            Push::Held | Push::Copy => None,
            Push::Replaced | Push::Evicted | Push::Full => Some(Refusal::HeldFull),
        }
    }

    pub fn proofs(&self) -> u32 {
        self.proofs.load(Ordering::Acquire)
    }

    pub fn holding(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    /// The oldest held datagram whose source now counts as its peer's, copied into `buf` behind its
    /// lead bytes; never fills `buf`. Judge it again, then call [`Self::drop_held`] unless a lock
    /// was busy.
    pub fn next_held(
        &self,
        buf: &mut [u8],
        now_ms: u64,
        env: &impl Env,
        owner: &dyn Fn(&AdrKey) -> Option<u64>,
    ) -> Option<Held> {
        if !self.holding() {
            return None;
        }
        let ready = |a: &AddrBook, p: u64, k: &AdrKey| {
            check_source(a, owner(k), k, p, now_ms) == AdrCheck::Ok
        };
        let key = self.path_key(env);
        let mut asks: [Option<Waiting>; HOLD_SLOTS] = [None; HOLD_SLOTS];
        let (got, expired, stale) = {
            let a = self.addr.try_read();
            let mut h = self.hold.try_lock()?;
            let expired = h.expire(now_ms);
            let mut stale = 0usize;
            let mut got = None;
            if let Some(a) = a {
                let peers = h.waiting(|p, k| !ready(&a, p, k));
                for (o, p) in asks.iter_mut().zip(peers.into_iter().flatten()) {
                    let pk = key.map_or(0, |k| pick(k, p, &at(now_ms), &[], now_ms));
                    *o = h
                        .next_ask(p, |k| !ready(&a, p, k), pk)
                        .map(|(k, arr)| (p, k, arr.from, arr.netsrc()));
                }
                let end = buf.len().saturating_sub(1);
                while let Some((id, arrival)) = h.oldest_ready(|p, k| ready(&a, p, k)) {
                    let lead = usize::from(arrival.lead_len);
                    if let Some(len) = h.copy_out(id, buf.get_mut(lead..end)) {
                        if let (Some(d), Some(l)) = (buf.get_mut(..lead), arrival.lead()) {
                            d.copy_from_slice(l);
                        }
                        got = Some(Held { id, arrival, len });
                        break;
                    }
                    h.remove(id);
                    stale = stale.saturating_add(1);
                }
            }
            self.held.store(!h.is_empty(), Ordering::Release);
            (got, expired, stale)
        };
        for _ in 0..expired {
            env.refusal(Refusal::HeldExpired, now_ms);
        }
        for _ in 0..stale {
            env.refusal(Refusal::HeldStale, now_ms);
        }
        for (p, k, raw, netsrc) in asks.into_iter().flatten() {
            let netsrc = crate::adr::answer_netsrc(netsrc);
            self.pre_challenge(p, netsrc, &raw, owner(&k), now_ms, env);
        }
        got
    }

    pub fn drop_held(&self, id: u64) -> bool {
        let Some(mut h) = self.hold.try_lock() else {
            return false;
        };
        h.remove(id);
        self.held.store(!h.is_empty(), Ordering::Release);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::fixture::{DW, adr_key};
    use crate::testkit::{A, T0};

    #[test]
    fn a_challenge_to_an_address_does_not_tell_its_pick() {
        for (n, key) in [[1; 16], [7; 16]]
            .map(PathKey::from_bytes)
            .iter()
            .enumerate()
        {
            for from in [adr_key(A), adr_key(A | DW), at(T0)] {
                let sent = netauth::path::token(key, A, &from, T0);
                for wire in [&[][..], &[3; 40], &[0; 2]] {
                    let pick = pick(key, A, &from, wire, T0).to_le_bytes();
                    assert!(!sent.windows(4).any(|w| w == pick), "{n}: {from:?}");
                }
            }
        }
    }
}
