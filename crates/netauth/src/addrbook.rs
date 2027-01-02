// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use crate::limits::{ADDRBOOK_MAX, SESSION_IDLE_MS};

pub const VERIFIED_FRESH_MS: u64 = 10_000;
pub const VERIFIED_PER_ID: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AdrKey {
    pub kind: u32,
    pub bytes: [u8; 12],
}

impl fmt::Debug for AdrKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AdrKey(..)")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    GameTable,
    Fragmenter,
    Verified,
}

impl Source {
    fn rank(self) -> u8 {
        match self {
            Source::GameTable => 2,
            Source::Fragmenter => 1,
            Source::Verified => 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    None,
    Xuid(u64, Source),
}

impl Owner {
    pub fn xuid(self) -> Option<u64> {
        match self {
            Owner::Xuid(x, _) => Some(x),
            Owner::None => None,
        }
    }
}

impl fmt::Debug for Owner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Owner::None => f.write_str("None"),
            Owner::Xuid(_, s) => write!(f, "Xuid(.., {s:?})"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bind {
    New,
    Held,
    InUse,
    Taken,
}

impl Bind {
    pub fn bound(self) -> bool {
        matches!(self, Bind::New | Bind::Held)
    }
}

#[derive(Clone, Copy)]
struct Entry {
    adr: AdrKey,
    xuid: u64,
    src: Source,
    last_ms: u64,
    used_ms: Option<u64>,
    lead: u64,
}

impl Entry {
    fn quiet(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.last_ms) >= VERIFIED_FRESH_MS
    }

    fn in_use(&self, now_ms: u64) -> bool {
        self.used_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < VERIFIED_FRESH_MS)
    }
}

pub struct AddrBook {
    entries: [Option<Entry>; ADDRBOOK_MAX],
    lead: u64,
}

impl Default for AddrBook {
    fn default() -> Self {
        Self::new()
    }
}

impl AddrBook {
    pub const fn new() -> Self {
        Self {
            entries: [None; ADDRBOOK_MAX],
            lead: 0,
        }
    }

    fn at(&self, adr: &AdrKey) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.is_some_and(|e| e.adr == *adr))
    }

    fn held(&self, adr: &AdrKey) -> Option<&Entry> {
        self.entries.iter().flatten().find(|e| e.adr == *adr)
    }

    fn held_mut(&mut self, adr: &AdrKey) -> Option<&mut Entry> {
        self.entries.iter_mut().flatten().find(|e| e.adr == *adr)
    }

    fn next_lead(&mut self) -> u64 {
        self.lead = self.lead.saturating_add(1);
        self.lead
    }

    pub fn learn(&mut self, adr: AdrKey, xuid: u64, src: Source, now_ms: u64) {
        debug_assert!(src != Source::Verified, "a proof goes through prove");
        let new = Entry {
            adr,
            xuid,
            src,
            last_ms: now_ms,
            used_ms: None,
            lead: 0,
        };
        if let Some(e) = self.held_mut(&adr) {
            if e.xuid == xuid {
                if src.rank() > e.src.rank() {
                    e.src = src;
                }
                e.last_ms = e.last_ms.max(now_ms);
            } else if src.rank() >= e.src.rank() {
                *e = new;
            }
            return;
        }
        if let Some(slot) = self.slot_for(src, now_ms) {
            *slot = Some(new);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn learn_verified(&mut self, adr: AdrKey, xuid: u64, now_ms: u64) -> bool {
        self.prove(adr, xuid, now_ms).bound()
    }

    /// `xuid` answered a challenge at `adr`; check the game's live tables first. `Taken`: another
    /// identity held it within `VERIFIED_FRESH_MS`, or the book has no room. `InUse`: `xuid` is
    /// sending from another address of that kind, or from both its proven ones.
    pub fn prove(&mut self, adr: AdrKey, xuid: u64, now_ms: u64) -> Bind {
        if let Some(e) = self.held_mut(&adr) {
            if e.xuid == xuid {
                e.last_ms = e.last_ms.max(now_ms);
                e.used_ms = e.used_ms.map(|t| t.max(now_ms));
                return Bind::Held;
            }
            if !e.quiet(now_ms) {
                return Bind::Taken;
            }
        }
        let mine = |e: &Entry| e.xuid == xuid && e.src == Source::Verified && e.adr != adr;
        if self
            .entries
            .iter()
            .flatten()
            .any(|e| e.xuid == xuid && e.adr != adr && e.adr.kind == adr.kind && e.in_use(now_ms))
        {
            return Bind::InUse;
        }
        let others = self.entries.iter().flatten().filter(|e| mine(e)).count();
        if others >= VERIFIED_PER_ID {
            let Some(i) = self
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| {
                    e.filter(|e| mine(e) && !e.in_use(now_ms))
                        .map(|e| (i, (e.lead, e.last_ms)))
                })
                .min_by_key(|(_, k)| *k)
                .map(|(i, _)| i)
            else {
                return Bind::InUse;
            };
            if let Some(e) = self.entries.get_mut(i) {
                *e = None;
            }
        }
        let new = Entry {
            adr,
            xuid,
            src: Source::Verified,
            last_ms: now_ms,
            used_ms: None,
            lead: if others == 0 { self.next_lead() } else { 0 },
        };
        let slot = match self.at(&adr) {
            Some(i) => self.entries.get_mut(i),
            None => self.slot_for(Source::Verified, now_ms),
        };
        match slot {
            Some(s) => {
                *s = Some(new);
                Bind::New
            }
            None => Bind::Taken,
        }
    }

    /// A free slot, or the oldest entry of the weakest source no stronger than `src`; only game
    /// state replaces a proven address used or proven within `VERIFIED_FRESH_MS`.
    fn slot_for(&mut self, src: Source, now_ms: u64) -> Option<&mut Option<Entry>> {
        let eligible = |e: &Entry| {
            e.src.rank() <= src.rank()
                && (src == Source::GameTable || e.src != Source::Verified || e.quiet(now_ms))
        };
        let victim = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                None => Some((i, None)),
                Some(e) if eligible(e) => Some((i, Some((e.src.rank(), e.last_ms)))),
                Some(_) => None,
            })
            .min_by_key(|(_, k)| *k)
            .map(|(i, _)| i)?;
        self.entries.get_mut(victim)
    }

    /// After a datagram from `adr` committed for `xuid`; `newest` if it carried the highest counter
    /// yet, which makes a proven `adr` its identity's leading address (or leading again).
    pub fn used(&mut self, adr: &AdrKey, xuid: u64, now_ms: u64, newest: bool) {
        let Some(e) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|e| e.adr == *adr && e.xuid == xuid)
        else {
            return;
        };
        e.last_ms = e.last_ms.max(now_ms);
        e.used_ms = e.used_ms.max(Some(now_ms));
        if newest {
            self.lead = self.lead.saturating_add(1);
            if e.src == Source::Verified {
                e.lead = self.lead;
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn leading(&self, xuid: u64) -> Option<AdrKey> {
        self.entries
            .iter()
            .flatten()
            .filter(|e| e.xuid == xuid && e.src == Source::Verified)
            .max_by_key(|e| e.lead)
            .map(|e| e.adr)
    }

    pub fn owner(&self, adr: &AdrKey) -> Owner {
        self.held(adr)
            .map_or(Owner::None, |e| Owner::Xuid(e.xuid, e.src))
    }

    pub fn knows_xuid(&self, xuid: u64) -> bool {
        self.entries.iter().flatten().any(|e| e.xuid == xuid)
    }

    pub fn any_adr(&self, f: impl Fn(&AdrKey) -> bool) -> bool {
        self.entries.iter().flatten().any(|e| f(&e.adr))
    }

    /// Drops entries idle for more than `SESSION_IDLE_MS` whose identity `keep` does not want.
    pub fn expire(&mut self, now_ms: u64, keep: impl Fn(u64) -> bool) {
        for e in &mut self.entries {
            if e.is_some_and(|e| {
                now_ms.saturating_sub(e.last_ms) > SESSION_IDLE_MS && !keep(e.xuid)
            }) {
                *e = None;
            }
        }
    }

    pub fn forget(&mut self, xuid: u64) {
        for e in &mut self.entries {
            if e.is_some_and(|e| e.xuid == xuid) {
                *e = None;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AdrCheck {
    Ok,
    Unverified,
    Conflict,
}

/// Whether a datagram authenticated as `session_peer` may come from `adr`; `game_owner` (from the
/// game's live tables) outranks the book.
pub fn check_source(
    book: &AddrBook,
    game_owner: Option<u64>,
    adr: &AdrKey,
    session_peer: u64,
    now_ms: u64,
) -> AdrCheck {
    if let Some(g) = game_owner {
        return if g == session_peer {
            AdrCheck::Ok
        } else {
            AdrCheck::Conflict
        };
    }
    match book.held(adr) {
        None => AdrCheck::Unverified,
        Some(e) if e.xuid == session_peer => AdrCheck::Ok,
        Some(e) if e.quiet(now_ms) => AdrCheck::Unverified,
        Some(_) => AdrCheck::Conflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{ADDRBOOK_MAX, LOBBY_MEMBERS_MAX, SESSIONS_MAX};
    use proptest::prelude::*;

    const M: u64 = 0x0110_0001_0000_0001;
    const O: u64 = 0x0110_0001_0000_0099;
    const J: u64 = 0x0110_0001_0000_0042;
    const QUIET: u64 = VERIFIED_FRESH_MS;

    fn adr(n: u32) -> AdrKey {
        let mut bytes = [0; 12];
        bytes[..4].copy_from_slice(&n.to_be_bytes());
        AdrKey { kind: 3, bytes }
    }

    fn owner_xuid(b: &AddrBook, a: &AdrKey) -> Option<u64> {
        b.owner(a).xuid()
    }

    fn len(b: &AddrBook) -> usize {
        b.entries.iter().flatten().count()
    }

    #[test]
    fn only_idle_entries_nobody_wants_expire() {
        let mut b = AddrBook::new();
        for (n, x, at) in [(1, M, 0), (2, O, 0), (3, O, 1)] {
            b.learn(adr(n), x, Source::Fragmenter, at);
        }
        b.expire(SESSION_IDLE_MS, |_| false);
        assert_eq!(len(&b), 3);
        b.expire(SESSION_IDLE_MS + 1, |x| x == M);
        let left = [1, 2, 3].map(|n| owner_xuid(&b, &adr(n)));
        assert_eq!(left, [Some(M), None, Some(O)]);
    }

    #[test]
    fn an_unproven_address_is_unverified() {
        let b = AddrBook::new();
        assert_eq!(check_source(&b, None, &adr(1), O, 2), AdrCheck::Unverified);
        assert_eq!(check_source(&b, Some(O), &adr(1), O, 2), AdrCheck::Ok);
        assert_eq!(check_source(&b, Some(M), &adr(1), O, 2), AdrCheck::Conflict);
    }

    #[test]
    fn a_proof_binds_and_then_passes() {
        let mut b = AddrBook::new();
        assert!(b.learn_verified(adr(1), O, 1));
        assert!(b.owner(&adr(1)) == Owner::Xuid(O, Source::Verified));
        assert_eq!(check_source(&b, None, &adr(1), O, 2), AdrCheck::Ok);
        assert_eq!(check_source(&b, None, &adr(1), M, 2), AdrCheck::Conflict);
        assert!(b.learn_verified(adr(1), O, 3));
        assert_eq!(len(&b), 1);
    }

    #[test]
    fn a_quiet_game_state_holder_yields_when_the_table_is_silent() {
        for src in [Source::GameTable, Source::Fragmenter] {
            let mut b = AddrBook::new();
            b.learn(adr(1), M, src, 1);
            assert_eq!(
                check_source(&b, None, &adr(1), J, QUIET),
                AdrCheck::Conflict
            );
            assert_eq!(b.prove(adr(1), J, QUIET), Bind::Taken);
            assert_eq!(
                check_source(&b, None, &adr(1), J, QUIET + 1),
                AdrCheck::Unverified
            );
            assert_eq!(
                check_source(&b, Some(M), &adr(1), J, QUIET + 1),
                AdrCheck::Conflict
            );
            assert_eq!(b.prove(adr(1), J, QUIET + 1), Bind::New);
            assert_eq!(owner_xuid(&b, &adr(1)), Some(J));
        }
    }

    #[test]
    fn a_fresh_proof_keeps_and_a_quiet_one_yields() {
        let mut b = AddrBook::new();
        assert!(b.learn_verified(adr(1), O, 1));
        assert_eq!(
            check_source(&b, None, &adr(1), J, QUIET),
            AdrCheck::Conflict
        );
        assert!(!b.learn_verified(adr(1), J, QUIET));
        assert_eq!(owner_xuid(&b, &adr(1)), Some(O));
        b.used(&adr(1), O, QUIET, true);
        assert!(!b.learn_verified(adr(1), J, 2 * QUIET - 1));
        assert_eq!(
            check_source(&b, None, &adr(1), J, 2 * QUIET),
            AdrCheck::Unverified
        );
        assert!(b.learn_verified(adr(1), J, 2 * QUIET));
        assert!(b.owner(&adr(1)) == Owner::Xuid(J, Source::Verified));
        assert_eq!(
            check_source(&b, None, &adr(1), O, 2 * QUIET),
            AdrCheck::Conflict
        );
    }

    #[test]
    fn game_state_overrides_a_proof_and_a_proof_never_takes_it_while_in_use() {
        let mut b = AddrBook::new();
        assert!(b.learn_verified(adr(1), O, 1));
        b.learn(adr(1), M, Source::GameTable, 2);
        assert!(b.owner(&adr(1)) == Owner::Xuid(M, Source::GameTable));
        assert!(b.learn_verified(adr(2), O, 3));
        b.learn(adr(2), M, Source::Fragmenter, 4);
        assert!(b.owner(&adr(2)) == Owner::Xuid(M, Source::Fragmenter));
        for src in [Source::GameTable, Source::Fragmenter] {
            let mut b = AddrBook::new();
            b.learn(adr(1), M, src, 1);
            assert_eq!(
                check_source(&b, None, &adr(1), O, QUIET),
                AdrCheck::Conflict
            );
            assert!(!b.learn_verified(adr(1), O, QUIET));
            assert_eq!(owner_xuid(&b, &adr(1)), Some(M));
            assert!(b.learn_verified(adr(1), M, 2));
            assert!(b.owner(&adr(1)) == Owner::Xuid(M, src));
        }
    }

    #[test]
    fn two_proven_addresses_per_identity_and_the_newest_datagram_leads() {
        let mut b = AddrBook::new();
        assert_eq!(b.prove(adr(1), O, 1), Bind::New);
        assert_eq!(b.prove(adr(2), O, 2), Bind::New);
        assert_eq!(b.leading(O), Some(adr(1)));
        b.used(&adr(2), O, 3, false);
        assert_eq!(b.leading(O), Some(adr(1)), "an older counter moves nothing");
        b.used(&adr(2), O, 4, true);
        assert_eq!(b.leading(O), Some(adr(2)));
        b.used(&adr(1), O, 5, true);
        assert_eq!(b.leading(O), Some(adr(1)));
        assert_eq!(len(&b), 2);
        assert_eq!(b.prove(adr(3), O, 5 + QUIET), Bind::New);
        assert_eq!(owner_xuid(&b, &adr(2)), None);
        assert_eq!(owner_xuid(&b, &adr(1)), Some(O));
        assert_eq!(b.leading(O), Some(adr(1)));
        b.learn(adr(4), O, Source::Fragmenter, 6);
        b.learn(adr(5), O, Source::GameTable, 7);
        assert_eq!(len(&b), 4);
        assert!(b.learn_verified(adr(9), J, 8));
        assert!(b.learn_verified(adr(9), O, 8 + QUIET));
        assert_eq!(owner_xuid(&b, &adr(3)), None);
        assert_eq!(owner_xuid(&b, &adr(9)), Some(O));
        assert_eq!(owner_xuid(&b, &adr(1)), Some(O));
    }

    #[test]
    fn an_address_in_use_keeps_its_identity_from_proving_another() {
        let mut b = AddrBook::new();
        assert_eq!(b.prove(adr(1), O, 0), Bind::New);
        b.used(&adr(1), O, 100, true);
        assert_eq!(b.prove(adr(2), O, 100 + QUIET - 1), Bind::InUse);
        assert_eq!(owner_xuid(&b, &adr(2)), None);
        for t in 1..50 {
            b.used(&adr(1), O, t * 1000, true);
            assert_eq!(b.prove(adr(2), O, t * 1000 + 1), Bind::InUse);
        }
        assert_eq!(b.prove(adr(2), O, 49_000 + QUIET), Bind::New);
        assert_eq!(b.leading(O), Some(adr(1)));
        b.used(&adr(2), O, 49_000 + QUIET + 1, true);
        assert_eq!(b.leading(O), Some(adr(2)));
        let mut b = AddrBook::new();
        b.learn(adr(1), O, Source::GameTable, 0);
        b.used(&adr(1), O, 0, true);
        assert_eq!(b.prove(adr(2), O, 1), Bind::InUse);
        let dw = AdrKey { kind: 4, ..adr(2) };
        assert_eq!(b.prove(dw, O, 1), Bind::New);
        let mut b = AddrBook::new();
        assert_eq!(b.prove(adr(1), O, 0), Bind::New);
        assert_eq!(b.prove(adr(2), O, 1), Bind::New);
    }

    #[test]
    fn our_own_sends_do_not_keep_an_address_in_use() {
        for src in [Source::Fragmenter, Source::GameTable] {
            let mut b = AddrBook::new();
            assert_eq!(b.prove(adr(1), O, 0), Bind::New);
            b.used(&adr(1), O, 0, true);
            for t in (50..QUIET).step_by(50) {
                b.learn(adr(1), O, src, t);
                assert_eq!(b.prove(adr(2), O, t), Bind::InUse);
            }
            b.learn(adr(1), O, src, QUIET);
            assert_eq!(b.prove(adr(2), O, QUIET), Bind::New);
        }
    }

    #[test]
    fn a_proof_of_another_kind_never_evicts_an_address_in_use() {
        let mut b = AddrBook::new();
        assert_eq!(b.prove(adr(1), O, 0), Bind::New);
        assert_eq!(b.prove(adr(2), O, 0), Bind::New);
        b.used(&adr(1), O, 100, false);
        b.used(&adr(2), O, 100, true);
        let dw = AdrKey { kind: 4, ..adr(3) };
        assert_eq!(b.prove(dw, O, 200), Bind::InUse);
        assert_eq!(owner_xuid(&b, &dw), None);
        assert_eq!(owner_xuid(&b, &adr(1)), Some(O));
        assert_eq!(owner_xuid(&b, &adr(2)), Some(O));
        b.used(&adr(2), O, 2 * QUIET, true);
        assert_eq!(b.prove(dw, O, 2 * QUIET + 1), Bind::New);
        assert_eq!(owner_xuid(&b, &adr(1)), None);
        assert_eq!(owner_xuid(&b, &adr(2)), Some(O));
        assert_eq!(b.prove(dw, O, 3 * QUIET), Bind::Held);
        assert_eq!(
            check_source(&b, None, &dw, J, 4 * QUIET - 1),
            AdrCheck::Conflict
        );
    }

    #[test]
    fn fragmenter_never_evicts_a_fresh_proof() {
        let mut b = AddrBook::new();
        for i in 0..ADDRBOOK_MAX as u32 {
            assert!(b.learn_verified(adr(i), 0x9000 + u64::from(i), 0));
        }
        b.learn(adr(5000), M, Source::Fragmenter, QUIET - 1);
        assert_eq!(owner_xuid(&b, &adr(5000)), None);
        assert!((0..ADDRBOOK_MAX as u32).all(|i| owner_xuid(&b, &adr(i)).is_some()));
        b.learn(adr(5000), M, Source::Fragmenter, QUIET);
        assert_eq!(owner_xuid(&b, &adr(5000)), Some(M));
        let mut b = AddrBook::new();
        for i in 0..ADDRBOOK_MAX as u32 {
            assert!(b.learn_verified(adr(i), 0x9000 + u64::from(i), 0));
        }
        b.learn(adr(5000), M, Source::GameTable, 1);
        assert_eq!(owner_xuid(&b, &adr(5000)), Some(M));
    }

    #[test]
    fn fragmenter_never_overrides_game_table() {
        let mut b = AddrBook::new();
        b.learn(adr(1), M, Source::GameTable, 1);
        b.learn(adr(1), O, Source::Fragmenter, 2);
        assert!(b.owner(&adr(1)) == Owner::Xuid(M, Source::GameTable));
        b.learn(adr(1), O, Source::GameTable, 3);
        assert!(b.owner(&adr(1)) == Owner::Xuid(O, Source::GameTable));
        b.learn(adr(2), M, Source::Fragmenter, 4);
        b.learn(adr(2), O, Source::Fragmenter, 5);
        assert!(b.owner(&adr(2)) == Owner::Xuid(O, Source::Fragmenter));
        b.learn(adr(2), O, Source::GameTable, 6);
        b.learn(adr(2), O, Source::Fragmenter, 7);
        assert!(b.owner(&adr(2)) == Owner::Xuid(O, Source::GameTable));
    }

    #[test]
    fn lru_when_full() {
        let mut b = AddrBook::new();
        let n = ADDRBOOK_MAX as u32;
        for i in 0..n {
            b.learn(adr(i), u64::from(i), Source::Fragmenter, u64::from(i));
        }
        assert_eq!(len(&b), ADDRBOOK_MAX);
        b.learn(adr(0), 0, Source::Fragmenter, 1000);
        b.learn(adr(n), u64::from(n), Source::Fragmenter, 1001);
        assert_eq!(len(&b), ADDRBOOK_MAX);
        assert_eq!(owner_xuid(&b, &adr(1)), None);
        assert_eq!(owner_xuid(&b, &adr(0)), Some(0));
        assert_eq!(owner_xuid(&b, &adr(n)), Some(u64::from(n)));
        let mut b = AddrBook::new();
        b.learn_verified(adr(0), 0, 500);
        for i in 1..n {
            b.learn(adr(i), u64::from(i), Source::GameTable, u64::from(i));
        }
        b.learn(adr(n), u64::from(n), Source::Fragmenter, 500 + QUIET);
        assert_eq!(owner_xuid(&b, &adr(0)), None);
        assert!((1..=n).all(|i| owner_xuid(&b, &adr(i)).is_some()));
    }

    #[test]
    fn sybil_proofs_never_evict_game_state() {
        let mut b = AddrBook::new();
        for i in 0..32 {
            b.learn(adr(i), 0x1000 + u64::from(i), Source::GameTable, 1);
        }
        for i in 0..16 {
            b.learn(adr(100 + i), 0x2000 + u64::from(i), Source::Fragmenter, 1);
        }
        for i in 0..10_000 {
            b.learn_verified(adr(1000 + i), O, 2 + u64::from(i));
        }
        assert_eq!(len(&b), 50);
        for i in 0..10_000u32 {
            b.learn_verified(
                adr(20_000 + i),
                0x9000 + u64::from(i),
                20_000 + u64::from(i),
            );
        }
        assert_eq!(len(&b), ADDRBOOK_MAX);
        assert!((0..32).all(|i| owner_xuid(&b, &adr(i)) == Some(0x1000 + u64::from(i))));
        assert!((0..16).all(|i| owner_xuid(&b, &adr(100 + i)) == Some(0x2000 + u64::from(i))));
        let mut b = AddrBook::new();
        for i in 0..ADDRBOOK_MAX as u32 {
            b.learn(adr(i), u64::from(i), Source::GameTable, 1);
        }
        assert!(!b.learn_verified(adr(5000), O, 2));
        assert_eq!(owner_xuid(&b, &adr(5000)), None);
        assert!((0..ADDRBOOK_MAX as u32).all(|i| owner_xuid(&b, &adr(i)).is_some()));
    }

    #[test]
    fn a_sending_peers_proof_cannot_be_churned_out() {
        let mut b = AddrBook::new();
        b.learn_verified(adr(1), M, 0);
        let mut t = 0;
        for i in 0..100_000u32 {
            t = u64::from(i);
            if i % 1000 == 0 {
                b.used(&adr(1), M, t, true);
            }
            b.learn_verified(adr(10 + i), 0x9000 + u64::from(i), t);
        }
        assert_eq!(owner_xuid(&b, &adr(1)), Some(M));
        assert!(!b.learn_verified(adr(1), O, t));
        assert_eq!(owner_xuid(&b, &adr(1)), Some(M));
    }

    #[test]
    fn a_quiet_proof_can_be_evicted() {
        let mut b = AddrBook::new();
        for i in 0..ADDRBOOK_MAX as u32 {
            b.learn_verified(adr(i), 0x9000 + u64::from(i), 0);
        }
        assert!(!b.learn_verified(adr(5000), O, QUIET - 1));
        assert_eq!(owner_xuid(&b, &adr(5000)), None);
        assert!(b.learn_verified(adr(5000), O, QUIET));
        assert_eq!(owner_xuid(&b, &adr(5000)), Some(O));
        let t = QUIET * 3;
        b.used(&adr(5000), O, t, true);
        b.learn_verified(adr(6000), M, t);
        assert_eq!(owner_xuid(&b, &adr(6000)), Some(M));
        for i in 1..ADDRBOOK_MAX as u32 {
            b.learn_verified(adr(6000 + i), 0xA000 + u64::from(i), t);
        }
        assert_eq!(owner_xuid(&b, &adr(5000)), Some(O));
        assert_eq!(owner_xuid(&b, &adr(6000 + ADDRBOOK_MAX as u32 - 1)), None);
    }

    #[test]
    fn a_new_proof_fits_beside_every_session_and_member() {
        let mut b = AddrBook::new();
        for i in 0..LOBBY_MEMBERS_MAX as u32 {
            b.learn(adr(i), 0x1000 + u64::from(i), Source::GameTable, 0);
        }
        for i in 0..SESSIONS_MAX as u32 {
            assert!(b.learn_verified(adr(100 + i), 0x2000 + u64::from(i), 1));
            assert!(b.learn_verified(adr(1100 + i), 0x2000 + u64::from(i), 1));
        }
        assert!(b.learn_verified(adr(5000), O, 2));
        assert!(
            (0..SESSIONS_MAX as u32).all(|i| owner_xuid(&b, &adr(100 + i)).is_some()
                && owner_xuid(&b, &adr(1100 + i)).is_some())
        );
    }

    #[test]
    fn forget_removes_every_entry_of_xuid() {
        let mut b = AddrBook::new();
        b.learn(adr(1), M, Source::GameTable, 1);
        b.learn(adr(2), M, Source::Fragmenter, 1);
        b.learn_verified(adr(3), O, 1);
        b.learn_verified(adr(4), M, 1);
        b.forget(M);
        assert_eq!(owner_xuid(&b, &adr(1)), None);
        assert_eq!(owner_xuid(&b, &adr(2)), None);
        assert_eq!(owner_xuid(&b, &adr(4)), None);
        assert_eq!(owner_xuid(&b, &adr(3)), Some(O));
    }

    #[test]
    fn knows_xuid_follows_learn_and_forget() {
        let mut b = AddrBook::new();
        assert!(!b.knows_xuid(M));
        b.learn_verified(adr(1), M, 1);
        assert!(b.knows_xuid(M));
        assert!(!b.knows_xuid(O));
        b.forget(M);
        assert!(!b.knows_xuid(M));
    }

    #[test]
    fn address_kind_is_part_of_the_key() {
        let mut b = AddrBook::new();
        b.learn(adr(1), M, Source::GameTable, 1);
        let other = AdrKey { kind: 4, ..adr(1) };
        assert_eq!(owner_xuid(&b, &other), None);
        assert_eq!(format!("{:?}", adr(1)), "AdrKey(..)");
        assert_eq!(format!("{:?}", b.owner(&adr(1))), "Xuid(.., GameTable)");
    }

    #[derive(Debug, Clone)]
    enum Op {
        Game(u32, u64, bool),
        Verified(u32, u64),
        Used(u32, u64, bool),
        UseHeld(usize, bool),
        Forget(u64),
        Check(u32, u64, Option<u64>),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            (0u32..40, 0u64..8, any::<bool>()).prop_map(|(a, x, g)| Op::Game(a, x, g)),
            (0u32..40, 0u64..8).prop_map(|(a, x)| Op::Verified(a, x)),
            (0u32..40, 0u64..8, any::<bool>()).prop_map(|(a, x, n)| Op::Used(a, x, n)),
            (0usize..ADDRBOOK_MAX, any::<bool>()).prop_map(|(i, n)| Op::UseHeld(i, n)),
            (0u64..8).prop_map(Op::Forget),
            (0u32..40, 0u64..8, proptest::option::of(0u64..8))
                .prop_map(|(a, x, g)| Op::Check(a, x, g)),
        ]
    }

    fn padr(a: u32) -> AdrKey {
        AdrKey {
            kind: if a % 4 == 3 { 4 } else { 3 },
            ..adr(a)
        }
    }

    proptest! {
        #[test]
        fn proptest_addrbook_invariants(
            ops in proptest::collection::vec((op(), 0u64..6000), 0..400),
        ) {
            let mut b = AddrBook::new();
            let mut proven = std::collections::BTreeMap::<u32, u64>::new();
            let mut now = 0u64;
            for (o, dt) in ops {
                now += dt;
                let before: Vec<_> = (0..40).map(|a| b.owner(&padr(a))).collect();
                let fresh = |a: u32| b.entries.iter().flatten().any(|e| e.adr == padr(a)
                    && now.saturating_sub(e.last_ms) < VERIFIED_FRESH_MS);
                let mut changed_by: Option<(u32, bool)> = None;
                match o {
                    Op::Game(a, x, g) => {
                        let src = if g { Source::GameTable } else { Source::Fragmenter };
                        b.learn(padr(a), x, src, now);
                        changed_by = Some((a, true));
                    }
                    Op::Verified(a, x) => {
                        let was_fresh = fresh(a);
                        let held = before[a as usize];
                        let busy: Vec<_> = b.entries.iter().flatten()
                            .filter(|e| e.xuid == x && e.adr != padr(a) && e.in_use(now))
                            .map(|e| e.adr).collect();
                        let bound = b.learn_verified(padr(a), x, now);
                        if busy.iter().any(|k| k.kind == padr(a).kind) {
                            prop_assert!(!bound || held.xuid() == Some(x));
                        }
                        for k in &busy {
                            prop_assert_eq!(b.owner(k).xuid(), Some(x));
                        }
                        if let Owner::Xuid(y, _) = held && y != x && was_fresh {
                            prop_assert!(!bound);
                            prop_assert!(b.owner(&padr(a)) == held);
                        }
                        if bound {
                            prop_assert_eq!(b.owner(&padr(a)).xuid(), Some(x));
                            proven.insert(a, x);
                        }
                        changed_by = Some((a, false));
                    }
                    Op::Used(a, x, n) => b.used(&padr(a), x, now, n),
                    Op::UseHeld(i, n) => {
                        let held: Vec<_> = b.entries.iter().flatten().copied().collect();
                        if let Some(e) = held.get(i % held.len().max(1)) {
                            b.used(&e.adr, e.xuid, now, n);
                        }
                    }
                    Op::Forget(x) => b.forget(x),
                    Op::Check(a, x, g) => {
                        let c = check_source(&b, g, &padr(a), x, now);
                        match g {
                            Some(g) if g == x => prop_assert_eq!(c, AdrCheck::Ok),
                            Some(_) => prop_assert_eq!(c, AdrCheck::Conflict),
                            None => prop_assert_eq!(
                                c == AdrCheck::Ok,
                                b.owner(&padr(a)).xuid() == Some(x)
                            ),
                        }
                    }
                }
                for a in 0..40u32 {
                    let after = b.owner(&padr(a));
                    let was = before[a as usize];
                    if after != was && after != Owner::None {
                        prop_assert!(changed_by.is_some_and(|(c, _)| c == a), "address {}", a);
                    }
                }
                prop_assert!(len(&b) <= ADDRBOOK_MAX);
                let mut adrs: Vec<_> = b.entries.iter().flatten().map(|e| e.adr.bytes).collect();
                let n = adrs.len();
                adrs.sort_unstable();
                adrs.dedup();
                prop_assert_eq!(adrs.len(), n);
                for x in 0..8 {
                    let v = b.entries.iter().flatten()
                        .filter(|e| e.xuid == x && e.src == Source::Verified).count();
                    prop_assert!(v <= VERIFIED_PER_ID);
                }
                for e in b.entries.iter().flatten().filter(|e| e.src == Source::Verified) {
                    let a = u32::from_be_bytes(e.adr.bytes[..4].try_into().unwrap());
                    prop_assert_eq!(proven.get(&a), Some(&e.xuid));
                }
            }
        }
    }
}
