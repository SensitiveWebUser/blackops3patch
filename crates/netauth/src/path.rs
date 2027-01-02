// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use crate::addrbook::AdrKey;
use crate::keys::{ClassKey, redacted_debug};
use crate::limits::{
    CTL_DG, CTL_MARKER, HOLD_ANSWER_MS, PATH_EPOCH_MS, PATH_GAP_MS, PATH_GLOBAL_PER_S,
    PATH_PER_PERIOD, PATH_PERIOD_MS, PATH_RESP_GAP_MS, PATH_TOKEN, TRAILER,
};
use crate::mac::{mac, tag_eq};
use crate::trailer::{self, Ad, OpenError, Trailer};

pub struct PathKey(ClassKey);

redacted_debug!(PathKey);

impl PathKey {
    pub fn from_bytes(b: [u8; 16]) -> Self {
        Self(ClassKey::from_bytes(b))
    }
}

pub type Token = [u8; PATH_TOKEN];

fn epoch(now_ms: u64) -> u64 {
    now_ms.checked_div(PATH_EPOCH_MS).unwrap_or(0)
}

fn token_at(key: &PathKey, peer: u64, adr: &AdrKey, epoch: u64) -> u64 {
    let [e @ .., _, _, _, _] = epoch.to_le_bytes();
    mac(
        &key.0,
        &[
            b"R",
            &peer.to_le_bytes(),
            &adr.kind.to_le_bytes(),
            &adr.bytes,
            &e,
        ],
    )
}

pub fn token(key: &PathKey, peer: u64, adr: &AdrKey, now_ms: u64) -> Token {
    token_at(key, peer, adr, epoch(now_ms)).to_le_bytes()
}

pub fn token_ok(key: &PathKey, peer: u64, adr: &AdrKey, now_ms: u64, t: &Token) -> bool {
    let got = u64::from_le_bytes(*t);
    let e = epoch(now_ms);
    let cur = tag_eq(token_at(key, peer, adr, e), got);
    let prev = e
        .checked_sub(1)
        .is_some_and(|p| tag_eq(token_at(key, peer, adr, p), got));
    cur | prev
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ctl {
    Challenge,
    Response,
}

impl Ctl {
    pub const fn byte(self) -> u8 {
        match self {
            Ctl::Challenge => 1,
            Ctl::Response => 2,
        }
    }

    fn from_byte(b: u8) -> Option<Ctl> {
        match b {
            1 => Some(Ctl::Challenge),
            2 => Some(Ctl::Response),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Control {
    pub ctl: Ctl,
    pub token: Token,
    pub trailer: Trailer,
}

pub fn classify(wire: &[u8]) -> Option<Control> {
    if wire.len() != CTL_DG {
        return None;
    }
    let rest = wire.strip_prefix(&CTL_MARKER)?;
    let (&ctl, rest) = rest.split_first()?;
    let (token, tail) = rest.split_first_chunk::<PATH_TOKEN>()?;
    let (trailer, _) = Trailer::from_tail(tail)?;
    Some(Control {
        ctl: Ctl::from_byte(ctl)?,
        token: *token,
        trailer,
    })
}

pub fn seal(
    key: &ClassKey,
    idx: u32,
    counter: u32,
    ctl: Ctl,
    token: &Token,
) -> Option<[u8; CTL_DG]> {
    let t = trailer::seal(key, Ad::Control { ctl: ctl.byte() }, idx, counter, token)?;
    let mut out = [0u8; CTL_DG];
    let (marker, rest) = out.split_first_chunk_mut::<{ CTL_MARKER.len() }>()?;
    *marker = CTL_MARKER;
    let (c, rest) = rest.split_first_mut()?;
    *c = ctl.byte();
    let (tok, tail) = rest.split_first_chunk_mut::<PATH_TOKEN>()?;
    *tok = *token;
    let tail: &mut [u8; TRAILER] = tail.try_into().ok()?;
    *tail = t.to_bytes();
    Some(out)
}

pub fn open(key: &ClassKey, c: &Control) -> Result<(), OpenError> {
    trailer::open(key, Ad::Control { ctl: c.ctl.byte() }, &c.trailer, &c.token)
}

#[allow(clippy::cast_possible_truncation)]
const RECENT: usize = HOLD_ANSWER_MS.div_ceil(PATH_GAP_MS) as usize;
const _: () = assert!(RECENT >= 1 && RECENT as u64 == HOLD_ANSWER_MS.div_ceil(PATH_GAP_MS));

#[derive(Clone, Copy, Default)]
pub struct PathGate {
    last_challenge: Option<u64>,
    period_start: u64,
    in_period: u32,
    last_response: Option<u64>,
    recent: [Option<(AdrKey, u64)>; RECENT],
}

impl PathGate {
    pub fn challenged(&self, adr: &AdrKey, now_ms: u64) -> Option<u64> {
        self.recent
            .iter()
            .flatten()
            .filter(|(a, at)| {
                a == adr && now_ms.checked_sub(*at).is_some_and(|d| d < HOLD_ANSWER_MS)
            })
            .map(|(_, at)| *at)
            .max()
    }

    fn period_over(&self, now_ms: u64) -> bool {
        now_ms
            .checked_sub(self.period_start)
            .is_some_and(|d| d >= PATH_PERIOD_MS)
    }

    pub fn challenge_due(&self, now_ms: u64) -> bool {
        let spaced = self
            .last_challenge
            .is_none_or(|t| now_ms.checked_sub(t).is_some_and(|d| d >= PATH_GAP_MS));
        spaced && (self.in_period < PATH_PER_PERIOD || self.period_over(now_ms))
    }

    pub fn take_challenge(&mut self, now_ms: u64, to: AdrKey) -> bool {
        if !self.challenge_due(now_ms) {
            return false;
        }
        if let Some(e) = self
            .recent
            .iter_mut()
            .min_by_key(|e| e.map_or(0, |(_, at)| at.saturating_add(1)))
        {
            *e = Some((to, now_ms));
        }
        if self.last_challenge.is_none() || self.period_over(now_ms) {
            self.period_start = now_ms;
            self.in_period = 0;
        }
        self.in_period = self.in_period.saturating_add(1);
        self.last_challenge = Some(now_ms);
        true
    }

    pub fn take_response(&mut self, now_ms: u64) -> bool {
        let ok = self
            .last_response
            .is_none_or(|t| now_ms.checked_sub(t).is_some_and(|d| d >= PATH_RESP_GAP_MS));
        if ok {
            self.last_response = Some(now_ms);
        }
        ok
    }
}

#[derive(Clone, Copy, Default)]
pub struct GlobalBucket {
    second: u64,
    n: u32,
}

impl GlobalBucket {
    pub const fn new() -> Self {
        Self { second: 0, n: 0 }
    }

    pub fn take(&mut self, now_ms: u64) -> bool {
        let s = now_ms.checked_div(1000).unwrap_or(0);
        if s != self.second {
            if s < self.second {
                return false;
            }
            self.second = s;
            self.n = 0;
        }
        if self.n >= PATH_GLOBAL_PER_S {
            return false;
        }
        self.n = self.n.saturating_add(1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::FLAG;
    use proptest::prelude::*;

    const TO: AdrKey = AdrKey {
        kind: 3,
        bytes: [1; 12],
    };

    const P: u64 = 0x0110_0001_0000_0001;
    const T0: u64 = 1_000_000;

    fn key() -> PathKey {
        PathKey::from_bytes([7; 16])
    }

    fn adr(n: u8) -> AdrKey {
        let mut bytes = [0; 12];
        bytes[0] = n;
        AdrKey { kind: 3, bytes }
    }

    #[test]
    fn token_round_trip_and_epochs() {
        let k = key();
        let t = token(&k, P, &adr(1), T0);
        let e = T0 / PATH_EPOCH_MS * PATH_EPOCH_MS;
        for now in [
            T0,
            e + PATH_EPOCH_MS - 1,
            e + PATH_EPOCH_MS,
            e + 2 * PATH_EPOCH_MS - 1,
        ] {
            assert!(token_ok(&k, P, &adr(1), now, &t), "{now}");
        }
        assert!(!token_ok(&k, P, &adr(1), e + 2 * PATH_EPOCH_MS, &t));
        assert!(!token_ok(&k, P, &adr(1), e - 1, &t));
        assert!(!token_ok(&PathKey::from_bytes([8; 16]), P, &adr(1), T0, &t));
        assert_eq!(format!("{:?}", k), "<redacted>");
    }

    #[test]
    fn token_binds_every_input() {
        let k = key();
        let base = token(&k, P, &adr(1), T0);
        assert_ne!(token(&k, P ^ 1, &adr(1), T0), base);
        assert_ne!(token(&k, P, &AdrKey { kind: 4, ..adr(1) }, T0), base);
        for i in 0..12 {
            let mut a = adr(1);
            a.bytes[i] ^= 1;
            assert_ne!(token(&k, P, &a, T0), base, "byte {i}");
            assert!(!token_ok(&k, P, &a, T0, &base));
        }
        assert_ne!(token(&k, P, &adr(1), T0 + PATH_EPOCH_MS), base);
        assert!(!token_ok(&k, P ^ 1, &adr(1), T0, &base));
    }

    #[test]
    fn control_seal_classify_open() {
        let k = ClassKey::from_bytes([3; 16]);
        let tok = [9; PATH_TOKEN];
        for ctl in [Ctl::Challenge, Ctl::Response] {
            let w = seal(&k, 0x1234, 5, ctl, &tok).unwrap();
            assert_eq!(w.len(), CTL_DG);
            assert_eq!(&w[..5], &CTL_MARKER);
            assert_eq!(w[5], ctl.byte());
            let c = classify(&w).unwrap();
            assert!(c.ctl == ctl && c.token == tok);
            assert!(c.trailer.idx == 0x1234 && c.trailer.value() == 5);
            assert_eq!(open(&k, &c), Ok(()));
            assert_eq!(
                open(&ClassKey::from_bytes([4; 16]), &c),
                Err(OpenError::Tag)
            );
            for i in 0..5 {
                let mut x = w;
                x[i] ^= 0x10;
                assert!(classify(&x).is_none(), "marker byte {i}");
            }
            for b in [0u8, 3, 0xff] {
                let mut x = w;
                x[5] = b;
                assert!(classify(&x).is_none());
            }
            assert!(classify(&w[..CTL_DG - 1]).is_none());
            let mut long = w.to_vec();
            long.push(0);
            assert!(classify(&long).is_none());
            let mut x = w;
            x[5] ^= 3;
            assert_eq!(open(&k, &classify(&x).unwrap()), Err(OpenError::Tag));
        }
        assert!(seal(&k, 1, FLAG | 1, Ctl::Challenge, &tok).is_none());
    }

    #[test]
    fn gate_spacing_and_period() {
        let mut g = PathGate::default();
        assert!(g.challenge_due(T0));
        assert!(g.take_challenge(T0, TO));
        assert!(!g.take_challenge(T0 + PATH_GAP_MS - 1, TO));
        let mut t = T0;
        for _ in 1..PATH_PER_PERIOD {
            t += PATH_GAP_MS;
            assert!(g.take_challenge(t, TO));
        }
        t += PATH_GAP_MS;
        assert!(!g.challenge_due(t));
        assert!(!g.take_challenge(t, TO));
        assert!(g.take_challenge(T0 + PATH_PERIOD_MS, TO));
        assert!(!g.take_challenge(T0, TO));
        assert!(g.take_response(T0));
        assert!(!g.take_response(T0 + PATH_RESP_GAP_MS - 1));
        assert!(g.take_response(T0 + PATH_RESP_GAP_MS));
    }

    #[test]
    fn gate_remembers_recent_challenges_for_an_answers_time() {
        let other = AdrKey {
            kind: 3,
            bytes: [2; 12],
        };
        let mut g = PathGate::default();
        assert_eq!(g.challenged(&TO, T0), None);
        assert!(g.take_challenge(T0, TO));
        let mut t = T0;
        for _ in 1..RECENT {
            t += PATH_GAP_MS;
            assert!(g.take_challenge(t, other));
        }
        assert_eq!(g.challenged(&TO, T0 + HOLD_ANSWER_MS - 1), Some(T0));
        assert_eq!(g.challenged(&TO, T0 + HOLD_ANSWER_MS), None);
        assert_eq!(
            g.challenged(&TO, T0 - 1),
            None,
            "a backwards clock reads as not asked"
        );
        assert_eq!(g.challenged(&other, t), Some(t));
        assert!(g.take_challenge(T0 + HOLD_ANSWER_MS, other));
        assert_eq!(g.challenged(&TO, T0 + 1), None);
    }

    #[test]
    fn global_bucket_per_second() {
        let mut b = GlobalBucket::new();
        for _ in 0..PATH_GLOBAL_PER_S {
            assert!(b.take(T0));
        }
        assert!(!b.take(T0 + 999));
        assert!(b.take(T0 + 1000));
        assert!(!b.take(T0));
    }

    proptest! {
        #[test]
        fn proptest_classify_never_panics(
            (at, byte) in (0..CTL_DG, prop_oneof![0u8..4, any::<u8>()]),
            len in prop_oneof![Just(CTL_DG), 0..CTL_DG + 8],
        ) {
            let k = ClassKey::from_bytes([3; 16]);
            let sealed = seal(&k, 1, 1, Ctl::Challenge, &[9; PATH_TOKEN]).unwrap();
            let mut w = sealed.to_vec();
            w[at] = byte;
            w.resize(len, 0);
            let c = classify(&w);
            let is_ctl = len == CTL_DG && w.starts_with(&CTL_MARKER) && matches!(w[5], 1 | 2);
            prop_assert_eq!(c.is_some(), is_ctl);
            if let Some(c) = c {
                prop_assert_eq!(open(&k, &c).is_ok(), w == sealed);
            }
        }

        #[test]
        fn proptest_gate_caps(steps in proptest::collection::vec(0u64..300, 0..200)) {
            let mut g = PathGate::default();
            let mut now = T0;
            let mut taken: Vec<u64> = Vec::new();
            for d in steps {
                now += d;
                if g.take_challenge(now, TO) {
                    if let Some(l) = taken.last() {
                        prop_assert!(now - l >= PATH_GAP_MS);
                    }
                    taken.push(now);
                }
            }
            let mut rest = &taken[..];
            while let Some(start) = rest.first() {
                let n = rest.iter().take_while(|t| **t < start + PATH_PERIOD_MS).count();
                prop_assert!(n <= PATH_PER_PERIOD as usize);
                rest = &rest[n..];
            }
        }
    }
}
