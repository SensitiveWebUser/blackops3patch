// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::limits::{HS_RESEND_MS, HS_TIMEOUT_MS};

pub const CONFIRM_WAIT_MS: u64 = HS_RESEND_MS[0] + HS_RESEND_MS[1];
const _: () = assert!(CONFIRM_WAIT_MS <= HS_TIMEOUT_MS);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RespView {
    pub peer: u64,
    pub arrived_ms: u64,
    pub replied_ms: Option<u64>,
}

impl RespView {
    pub fn protected(&self, now_ms: u64) -> bool {
        self.replied_ms.is_some_and(|t| {
            now_ms < t.saturating_add(CONFIRM_WAIT_MS)
                && now_ms < self.arrived_ms.saturating_add(HS_TIMEOUT_MS)
        })
    }

    pub fn expired(&self, now_ms: u64) -> bool {
        self.replied_ms
            .is_some_and(|t| now_ms >= t.saturating_add(CONFIRM_WAIT_MS))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RespPick {
    Same(usize),
    Free(usize),
    Evict(usize),
    Full,
}

fn keeps_protection(slots: &[Option<RespView>], i: usize, cap: usize, now_ms: u64) -> bool {
    let Some(me) = slots
        .get(i)
        .copied()
        .flatten()
        .filter(|s| s.protected(now_ms))
    else {
        return false;
    };
    let newer = slots
        .iter()
        .enumerate()
        .filter(|&(j, s)| {
            j != i
                && s.is_some_and(|s| {
                    s.protected(now_ms)
                        && (s.replied_ms > me.replied_ms
                            || (s.replied_ms == me.replied_ms && j < i))
                })
        })
        .count();
    newer < cap
}

/// The slot a new `Init` from `sender` takes: its own, a free one, else the oldest unprotected.
pub fn pick_resp_slot(slots: &[Option<RespView>], sender: u64, now_ms: u64) -> RespPick {
    if let Some(i) = slots
        .iter()
        .position(|s| s.is_some_and(|s| s.peer == sender))
    {
        return RespPick::Same(i);
    }
    if let Some(i) = slots.iter().position(Option::is_none) {
        return RespPick::Free(i);
    }
    let cap = slots.len() / 2;
    slots
        .iter()
        .enumerate()
        .filter(|&(i, _)| !keeps_protection(slots, i, cap, now_ms))
        .filter_map(|(i, s)| s.map(|s| (i, s.arrived_ms)))
        .min_by_key(|&(_, at)| at)
        .map_or(RespPick::Full, |(i, _)| RespPick::Evict(i))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::HS_PENDING_RESP;

    fn replied(peer: u64, at: u64) -> Option<RespView> {
        Some(RespView {
            peer,
            arrived_ms: at,
            replied_ms: Some(at + 5),
        })
    }

    #[test]
    fn pool_protection_capped_at_half() {
        let t = 10_000;
        let mut slots: Vec<_> = (0..HS_PENDING_RESP as u64)
            .map(|i| replied(i + 1, t + i))
            .collect();
        let now = t + 100;
        let cap = HS_PENDING_RESP / 2;
        let kept = (0..slots.len())
            .filter(|&i| keeps_protection(&slots, i, cap, now))
            .count();
        assert_eq!(kept, cap);
        for n in 0..(HS_PENDING_RESP - cap) {
            assert_eq!(pick_resp_slot(&slots, 999, now), RespPick::Evict(n));
            slots[n] = Some(RespView {
                peer: 500 + n as u64,
                arrived_ms: now,
                replied_ms: None,
            });
        }
        assert_eq!(pick_resp_slot(&slots, 16, now), RespPick::Same(15));
        assert_eq!(pick_resp_slot(&[], 1, now), RespPick::Full);
    }

    #[test]
    fn expired_slot_is_evicted_first() {
        let t = 10_000;
        let mut slots: Vec<_> = (0..HS_PENDING_RESP as u64)
            .map(|i| replied(i + 1, t + 1000 + i))
            .collect();
        slots[5] = replied(6, t - CONFIRM_WAIT_MS);
        assert_eq!(pick_resp_slot(&slots, 999, t + 1100), RespPick::Evict(5));
        assert!(slots[5].unwrap().expired(t + 1100));
        slots[9] = Some(RespView {
            peer: 10,
            arrived_ms: t - 5000,
            replied_ms: None,
        });
        assert_eq!(pick_resp_slot(&slots, 999, t + 1100), RespPick::Evict(9));
        assert!(!slots[9].unwrap().expired(t + 1100));
    }

    #[test]
    fn protection_is_bounded() {
        let v = replied(1, 0).unwrap();
        assert!(v.protected(5) && v.protected(4 + CONFIRM_WAIT_MS));
        assert!(!v.protected(5 + CONFIRM_WAIT_MS) && v.expired(5 + CONFIRM_WAIT_MS));
        let late = RespView {
            peer: 1,
            arrived_ms: 0,
            replied_ms: Some(HS_TIMEOUT_MS - 1),
        };
        assert!(!late.protected(HS_TIMEOUT_MS));
        assert_eq!(
            pick_resp_slot(&[None, replied(1, 0)], 2, 1),
            RespPick::Free(0)
        );
    }
}
