// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use netauth::addrbook::Bind;
use netauth::limits::{CTL_DG, CTL_OUT_MEMBER_RESERVE, CTL_OUT_SLOTS};
use netauth::path::{self, Control, Ctl, GlobalBucket, PathKey, Token};
use zeroize::Zeroizing;

use super::*;

#[derive(Clone, Copy)]
pub struct Reply {
    pub raw: [u8; NETADR_LEN],
    pub netsrc: i32,
}

#[cfg(any(test, feature = "test-support"))]
impl Reply {
    pub fn to(k: &AdrKey) -> Self {
        Self {
            raw: crate::adr::raw_of(k),
            netsrc: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct CtlSlot {
    netsrc: i32,
    adr: [u8; NETADR_LEN],
    bytes: [u8; CTL_DG],
}

pub struct CtlOut {
    slots: [Option<CtlSlot>; CTL_OUT_SLOTS],
    global: GlobalBucket,
}

impl CtlOut {
    pub const fn new() -> Self {
        Self {
            slots: [None; CTL_OUT_SLOTS],
            global: GlobalBucket::new(),
        }
    }

    /// The last `CTL_OUT_MEMBER_RESERVE` slots are for member sessions only.
    fn full(&self, kind: Kind) -> bool {
        let used = self.slots.iter().flatten().count();
        match kind {
            Kind::Member => used >= CTL_OUT_SLOTS,
            Kind::Query => used >= CTL_OUT_SLOTS - CTL_OUT_MEMBER_RESERVE,
        }
    }

    fn push(&mut self, s: CtlSlot) -> bool {
        match self.slots.iter_mut().find(|x| x.is_none()) {
            Some(x) => {
                *x = Some(s);
                true
            }
            None => false,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn queued(&self) -> usize {
        self.slots.iter().flatten().count()
    }
}

impl Default for CtlOut {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Quiet {
    pub refusals: [Option<Refusal>; 3],
    pub verified: Option<u64>,
}

impl Quiet {
    pub fn refused(r: Refusal) -> Self {
        Self {
            refusals: [Some(r), None, None],
            verified: None,
        }
    }

    pub(super) fn add(&mut self, r: Option<Refusal>) {
        if let Some(slot) = self.refusals.iter_mut().find(|x| x.is_none()) {
            *slot = r;
        }
    }

    pub(super) fn settle(&self, now_ms: u64, env: &impl Env) {
        for r in self.refusals.iter().flatten() {
            env.refusal(*r, now_ms);
        }
        if let Some(p) = self.verified {
            env.story(p, Event::AddressVerified, now_ms);
        }
    }
}

impl Engine {
    pub(super) fn path_key(&self, env: &impl Env) -> Option<&PathKey> {
        if let Some(k) = self.path_key.get() {
            return Some(k);
        }
        let mut b = Zeroizing::new([0u8; 16]);
        if !env.fill(&mut b[..]) {
            return None;
        }
        let _ = self.path_key.set(PathKey::from_bytes(*b));
        self.path_key.get()
    }

    /// Seals `ctl` under `peer`'s live session and queues it to `to`. Under the session lock; a busy
    /// outbox skips (the next datagram retries). `Err` names a refusal to count after release.
    fn queue_ctl(
        &self,
        t: &SessionTable,
        peer: u64,
        ctl: Ctl,
        token: &Token,
        to: Reply,
        now_ms: u64,
    ) -> Result<bool, Refusal> {
        let Some((_, s)) = t.live_for(peer) else {
            return Ok(false);
        };
        let Some(mut q) = self.ctl.try_lock() else {
            return Ok(false);
        };
        if q.full(s.kind()) {
            return Err(Refusal::CtlOutFull);
        }
        if ctl == Ctl::Challenge && s.kind() == Kind::Query && !q.global.take(now_ms) {
            return Err(Refusal::PathGlobal);
        }
        let Some(counter) = s.next_counter(Class::Datagram) else {
            return Ok(false);
        };
        let Some(bytes) = path::seal(
            s.send_key(Class::Datagram),
            s.idx_peer(),
            counter,
            ctl,
            token,
        ) else {
            return Ok(false);
        };
        s.note_send(now_ms);
        let pushed = q.push(CtlSlot {
            netsrc: to.netsrc,
            adr: to.raw,
            bytes,
        });
        if pushed {
            self.ctl_queued.store(true, Ordering::Release);
        }
        Ok(pushed)
    }

    /// Challenges `peer` at `from` if its gates admit; the token never leaves this side's key.
    /// Marks what is held from there as asked; returns the refusal to count after release.
    pub(super) fn challenge(
        &self,
        t: &mut SessionTable,
        key: &PathKey,
        peer: u64,
        from: &AdrKey,
        to: Reply,
        now_ms: u64,
    ) -> Option<Refusal> {
        let r = t.live_for(peer).map(|(r, _)| r)?;
        if !t.challenge_due(r, now_ms) {
            return None;
        }
        let token = path::token(key, peer, from, now_ms);
        match self.queue_ctl(t, peer, Ctl::Challenge, &token, to, now_ms) {
            Ok(queued) => {
                if queued
                    && t.take_challenge(r, now_ms, *from)
                    && self.holding()
                    && let Some(mut h) = self.hold.try_lock()
                {
                    h.asked(peer, from, now_ms);
                }
                None
            }
            Err(e) => Some(e),
        }
    }

    pub(super) fn pre_source(
        &self,
        game_owner: Option<u64>,
        from: &AdrKey,
        peer: u64,
        now_ms: u64,
    ) -> Option<AdrCheck> {
        match game_owner {
            Some(g) if g == peer => Some(AdrCheck::Ok),
            Some(_) => Some(AdrCheck::Conflict),
            None => self
                .addr
                .try_lock()
                .map(|a| check_source(&a, None, from, peer, now_ms)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_control(
        &self,
        t: &mut SessionTable,
        r: SlotRef,
        peer: u64,
        c: &Control,
        from: &AdrKey,
        to: Reply,
        game_owner: Option<u64>,
        key: Option<&PathKey>,
        now_ms: u64,
        tally: &Tally,
        env: &impl Env,
    ) -> Result<usize, OpenFail> {
        use PeerAuthClass as C;
        let nick = Nick::from_label(t.session(r).map_or(0, |s| s.label()));
        if game_owner.is_some_and(|g| g != peer) {
            return Err(Self::blame(&tally.who, nick, C::DatagramIdentity));
        }
        if !t.commit(r, Class::Datagram, c.trailer.value(), now_ms) {
            return Err(Self::blame(&tally.who, nick, C::DatagramReplay));
        }
        tally.who.set(nick);
        let mut q = Quiet::default();
        match c.ctl {
            Ctl::Challenge => {
                let live = t.live_for(peer).map(|(r, _)| r);
                if live.is_some_and(|r| t.take_response(r, now_ms)) {
                    let sent = self.queue_ctl(t, peer, Ctl::Response, &c.token, to, now_ms);
                    q.add(sent.err());
                }
                if self.pre_source(game_owner, from, peer, now_ms) == Some(AdrCheck::Unverified)
                    && let Some(k) = key
                {
                    q.add(self.challenge(t, k, peer, from, to, now_ms));
                }
            }
            Ctl::Response => {
                if !key.is_some_and(|k| path::token_ok(k, peer, from, now_ms, &c.token)) {
                    return Err(OpenFail::Quiet(Quiet::refused(Refusal::PathTokenStale)));
                }
                let Some(mut a) = self.addr.try_lock_bounded(LOCK_TRY_MAX) else {
                    return Err(OpenFail::LockBusy);
                };
                let bind = a.prove(*from, peer, now_ms);
                drop(a);
                if bind.bound() {
                    env.forget_exempt(from);
                    let _ = t.set_adr(r, *from);
                    self.proofs.fetch_add(1, Ordering::AcqRel);
                }
                match bind {
                    Bind::New => q.verified = Some(peer),
                    Bind::InUse => q.add(Some(Refusal::PathInUse)),
                    Bind::Held | Bind::Taken => {}
                }
            }
        }
        Err(OpenFail::Quiet(q))
    }

    /// After a datagram is sent to `raw`: challenges an address not yet proven for `peer`, so a
    /// joiner's first send starts proving the host's address before the host answers. A proven
    /// address, or a closed gate, costs no session write lock.
    pub(super) fn pre_challenge(
        &self,
        peer: u64,
        netsrc: i32,
        raw: &[u8; NETADR_LEN],
        game_owner: Option<u64>,
        now_ms: u64,
        env: &impl Env,
    ) {
        if game_owner == Some(peer) {
            return;
        }
        let Some(k) = crate::adr::adr_key(raw) else {
            return;
        };
        if self.pre_source(game_owner, &k, peer, now_ms) != Some(AdrCheck::Unverified) {
            return;
        }
        let due = self.sessions.try_read().is_some_and(|t| {
            t.live_for(peer)
                .is_some_and(|(r, _)| t.challenge_due(r, now_ms))
        });
        if !due {
            return;
        }
        let Some(key) = self.path_key(env) else {
            return;
        };
        let refused = {
            let Some(mut t) = self.sessions.try_lock() else {
                return;
            };
            let to = Reply { raw: *raw, netsrc };
            self.challenge(&mut t, key, peer, &k, to, now_ms)
        };
        if let Some(r) = refused {
            env.refusal(r, now_ms);
        }
    }

    pub(super) fn flush_ctl(&self, env: &impl Env) {
        if !self.ctl_queued.load(Ordering::Acquire) {
            return;
        }
        let mut out = [None; CTL_OUT_SLOTS];
        {
            let Some(mut q) = self.ctl.try_lock() else {
                return;
            };
            for (o, s) in out.iter_mut().zip(q.slots.iter_mut()) {
                *o = s.take();
            }
            self.ctl_queued.store(false, Ordering::Release);
        }
        for s in out.iter().flatten() {
            let _ = env.send_dg(s.netsrc, &s.adr, &s.bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use netauth::handshake::{Established, Role, SessionKeys};
    use netauth::keys::ClassKey;
    use netauth::limits::{PATH_GAP_MS, PATH_GLOBAL_PER_S, QUERY_SESSIONS_MAX};

    use super::*;
    use crate::test_engine;
    use crate::testkit::fixture::{TestEnv, adr};
    use crate::testkit::{A, T0};

    fn peer(n: u64) -> u64 {
        0x0110_0001_0000_1000 + n
    }

    fn install(e: &Engine, n: u64, kind: Kind) {
        let k = || ClassKey::from_bytes([n as u8; 16]);
        let est = Established {
            role: Role::Initiator,
            peer: peer(n),
            idx_local: 0x1000 + n as u32,
            idx_peer: 0x2000 + n as u32,
            keys: SessionKeys {
                dg_send: k(),
                dg_recv: k(),
                im_send: k(),
                im_recv: k(),
            },
        };
        e.sessions
            .try_lock()
            .unwrap()
            .install(est, 0, kind, T0)
            .unwrap();
    }

    fn challenge(e: &Engine, env: &TestEnv, n: u64, now: u64) -> Result<bool, Refusal> {
        let key = e.path_key(env).unwrap();
        let before = e.ctl.try_lock().unwrap().queued();
        let from = crate::adr::adr_key(&adr(peer(n))).unwrap();
        let mut t = e.sessions.try_lock().unwrap();
        match e.challenge(&mut t, key, peer(n), &from, Reply::to(&from), now) {
            Some(r) => Err(r),
            None => Ok(e.ctl.try_lock().unwrap().queued() > before),
        }
    }

    #[test]
    fn query_challenges_share_a_global_budget_members_do_not() {
        let e = test_engine!();
        let env = TestEnv::new(A);
        let q = QUERY_SESSIONS_MAX as u64;
        for n in 0..q {
            install(e, n, Kind::Query);
        }
        for n in 100..104 {
            install(e, n, Kind::Member);
        }
        let (mut sent, mut over) = (0, 0);
        for step in 0..4 {
            let now = T0 + step * PATH_GAP_MS;
            for n in 0..q {
                match challenge(e, &env, n, now) {
                    Ok(b) => sent += usize::from(b),
                    Err(r) => {
                        assert_eq!(r, Refusal::PathGlobal);
                        over += 1;
                    }
                }
                e.flush_ctl(&env);
            }
            assert_ne!(challenge(e, &env, 0, now + 1), Ok(true));
        }
        assert_eq!(sent, PATH_GLOBAL_PER_S as usize);
        assert_eq!(over, 4 * q as usize - PATH_GLOBAL_PER_S as usize);
        for n in 100..104 {
            assert!(challenge(e, &env, n, T0 + 3 * PATH_GAP_MS).unwrap());
            e.flush_ctl(&env);
        }
        assert_eq!(env.take_out().len(), PATH_GLOBAL_PER_S as usize + 4);
        assert!(challenge(e, &env, 0, T0 + 1000).unwrap());
    }

    #[test]
    fn query_traffic_never_takes_the_member_reserve() {
        let e = test_engine!();
        let env = TestEnv::new(A);
        let free = (CTL_OUT_SLOTS - CTL_OUT_MEMBER_RESERVE) as u64;
        for n in 0..=free {
            install(e, n, Kind::Query);
        }
        for n in 100..100 + CTL_OUT_MEMBER_RESERVE as u64 {
            install(e, n, Kind::Member);
        }
        for n in 0..free {
            assert_eq!(challenge(e, &env, n, T0), Ok(true));
        }
        assert_eq!(challenge(e, &env, free, T0), Err(Refusal::CtlOutFull));
        for n in 100..100 + CTL_OUT_MEMBER_RESERVE as u64 {
            assert_eq!(challenge(e, &env, n, T0), Ok(true));
        }
        e.flush_ctl(&env);
        assert_eq!(env.take_out().len(), CTL_OUT_SLOTS);
    }

    #[test]
    fn a_full_outbox_refuses_and_a_flush_empties_it() {
        let e = test_engine!();
        let env = TestEnv::new(A);
        for n in 0..17 {
            install(e, n, Kind::Member);
        }
        for n in 0..16 {
            assert_eq!(challenge(e, &env, n, T0), Ok(true));
        }
        assert_eq!(challenge(e, &env, 16, T0), Err(Refusal::CtlOutFull));
        e.flush_ctl(&env);
        assert_eq!(env.take_out().len(), 16);
        assert_eq!(challenge(e, &env, 16, T0), Ok(true));
    }
}
