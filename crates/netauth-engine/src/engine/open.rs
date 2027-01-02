// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::hold::pick;
use super::*;

impl Engine {
    pub fn on_handshake(
        &self,
        local: u64,
        sender: u64,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Result<(), OpenFail> {
        match self.with_driver(LOCK_TRY_MAX, now_ms, env, |d, t, lobby| {
            d.on_message(&self.cx(local, now_ms, env), sender, data, t, lobby)
        }) {
            Some(r) => r.map_err(OpenFail::Fire),
            None => Self::busy(now_ms, env),
        }
    }

    pub(super) fn blame(who: &Cell<Nick>, nick: Nick, c: PeerAuthClass) -> OpenFail {
        who.set(nick);
        OpenFail::Fire(c)
    }

    pub(super) fn busy<T>(now_ms: u64, env: &impl Env) -> Result<T, OpenFail> {
        env.refusal(Refusal::LockBusy, now_ms);
        Err(OpenFail::LockBusy)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn open_im(
        &self,
        sender: u64,
        im_type: u8,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
    ) -> Result<usize, OpenFail> {
        self.open_im_from(
            sender,
            im_type,
            data,
            now_ms,
            env,
            &Cell::new(Nick::UNKNOWN),
        )
    }

    pub fn open_im_from(
        &self,
        sender: u64,
        im_type: u8,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
        who: &Cell<Nick>,
    ) -> Result<usize, OpenFail> {
        match self.open_im_locked(sender, im_type, data, now_ms, env, who) {
            Err(OpenFail::LockBusy) => Self::busy(now_ms, env),
            r => r,
        }
    }

    pub(super) fn open_im_locked(
        &self,
        sender: u64,
        im_type: u8,
        data: &[u8],
        now_ms: u64,
        env: &impl Env,
        who: &Cell<Nick>,
    ) -> Result<usize, OpenFail> {
        use PeerAuthClass as C;
        let Some((tr, _)) = seal::split(data) else {
            return Err(OpenFail::Fire(C::ImTrailerMissing));
        };
        {
            let Some(mut t) = self.sessions.try_lock_bounded(LOCK_TRY_MAX) else {
                return Err(OpenFail::LockBusy);
            };
            if let Some((r, s)) = t.by_index(tr.idx) {
                let nick = Nick::from_label(s.label());
                let drop = |c| Self::blame(who, nick, c);
                if s.peer() != sender {
                    return Err(OpenFail::Fire(C::ImIdentity));
                }
                let (tr, n) = seal::open_im(s.recv_key(Class::Instant), im_type, data)
                    .map_err(|_| drop(C::ImTag))?;
                if !t.commit(r, Class::Instant, tr.value(), now_ms) {
                    return Err(drop(C::ImReplay));
                }
                who.set(nick);
                return Self::unless_repeat(&mut t, r, tr.value(), im_type, data, n, now_ms);
            }
        }
        if self
            .driver
            .try_read()
            .is_some_and(|d| d.pending_keys(tr.idx).is_none())
        {
            return Err(OpenFail::Fire(C::ImNoSession));
        }
        self.with_driver(LOCK_TRY_MAX, now_ms, env, |d, t, lobby| {
            let Some((peer, _, key)) = d.pending_keys(tr.idx) else {
                return Err(C::ImNoSession);
            };
            if peer != sender {
                return Err(C::ImIdentity);
            }
            let (tr, n) = seal::open_im(key, im_type, data).map_err(|_| C::ImTag)?;
            let r = d
                .implicit_accept(tr.idx, now_ms, t, lobby)
                .ok_or(C::ImNoSession)?;
            let nick = nick_of(t, r);
            who.set(nick);
            if !t.commit(r, Class::Instant, tr.value(), now_ms) {
                return Err(C::ImReplay);
            }
            Ok(Self::unless_repeat(
                t,
                r,
                tr.value(),
                im_type,
                data,
                n,
                now_ms,
            ))
        })
        .map_or(Err(OpenFail::LockBusy), |r| {
            r.unwrap_or_else(|c| Err(OpenFail::Fire(c)))
        })
    }

    fn unless_repeat(
        t: &mut SessionTable,
        r: SlotRef,
        counter: u32,
        im_type: u8,
        data: &[u8],
        n: usize,
        now_ms: u64,
    ) -> Result<usize, OpenFail> {
        let body = data.get(..n).unwrap_or_default();
        if t.is_repeat(r, counter, &[&[im_type], body], now_ms) {
            return Err(OpenFail::Quiet(Quiet::default()));
        }
        Ok(n)
    }

    /// Returns the length the game should see (a slack-sealed zero tail is restored). Answers go
    /// back to `from` itself on local net id 0; a datagram from an unproven source is held.
    #[cfg(any(test, feature = "test-support"))]
    #[allow(clippy::too_many_arguments)]
    pub fn open_datagram(
        &self,
        local: u64,
        from: &AdrKey,
        game_owner: Option<u64>,
        wire: &mut [u8],
        now_ms: u64,
        env: &impl Env,
        identity: &impl Fn(u64, &[u8]) -> bool,
    ) -> Result<usize, OpenFail> {
        let raw = crate::adr::raw_of(from);
        let arrival = Arrival::bare(raw, 0);
        let inb = Inbound {
            from,
            reply: Reply { raw, netsrc: 0 },
            game_owner,
            arrival: Some(&arrival),
            replay: false,
        };
        self.open_datagram_counted(local, inb, wire, now_ms, env, identity, &Tally::default())
    }

    /// A replay must cost no MAC, and a forgery at most two.
    #[allow(clippy::too_many_arguments)]
    pub fn open_datagram_counted(
        &self,
        local: u64,
        inb: Inbound<'_>,
        wire: &mut [u8],
        now_ms: u64,
        env: &impl Env,
        identity: &impl Fn(u64, &[u8]) -> bool,
        tally: &Tally,
    ) -> Result<usize, OpenFail> {
        let key = self.path_key(env);
        let src = Src { inb, key };
        match self.open_datagram_locked(local, &src, wire, now_ms, env, identity, tally) {
            Err(OpenFail::LockBusy) => Self::busy(now_ms, env),
            Err(OpenFail::Quiet(q)) => {
                q.settle(now_ms, env);
                Err(OpenFail::Quiet(q))
            }
            r => r,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_datagram_locked(
        &self,
        local: u64,
        src: &Src<'_>,
        wire: &mut [u8],
        now_ms: u64,
        env: &impl Env,
        identity: &impl Fn(u64, &[u8]) -> bool,
        tally: &Tally,
    ) -> Result<usize, OpenFail> {
        use PeerAuthClass as C;
        let mac = || tally.macs.set(tally.macs.get().saturating_add(1));
        let (from, game_owner) = (src.inb.from, src.inb.game_owner);
        let stale = || Err(OpenFail::Quiet(Quiet::refused(Refusal::HeldStale)));
        if !recv_precheck(wire.len()) {
            return Err(OpenFail::Fire(C::DatagramLength));
        }
        let Some((tr, _)) = seal::split(wire) else {
            return Err(OpenFail::Fire(C::DatagramLength));
        };
        let ctl = netauth::path::classify(wire);
        {
            let Some(mut t) = self.sessions.try_lock_bounded(LOCK_TRY_MAX) else {
                return Err(OpenFail::LockBusy);
            };
            if let Some((r, s)) = t.by_index(tr.idx) {
                let peer = s.peer();
                let pre_tag = if s.adr() == Some(*from) || game_owner == Some(peer) {
                    Nick::from_label(s.label())
                } else {
                    Nick::UNKNOWN
                };
                if !s.replay_ok(Class::Datagram, tr.value()) {
                    return Err(Self::blame(&tally.who, pre_tag, C::DatagramReplay));
                }
                if let Some(c) = ctl {
                    mac();
                    if netauth::path::open(s.recv_key(Class::Datagram), &c).is_ok() {
                        return self.on_control(&mut t, r, peer, &c, src, now_ms, tally, env);
                    }
                }
                match self.pre_source(game_owner, from, peer, now_ms) {
                    Some(AdrCheck::Conflict) => return Err(OpenFail::Fire(C::DatagramIdentity)),
                    Some(AdrCheck::Unverified) if src.inb.replay => return stale(),
                    Some(AdrCheck::Unverified)
                        if ctl.is_none() && src.inb.arrival.is_some() && self.holds(peer, wire) =>
                    {
                        let nick = Nick::from_label(s.label());
                        return self.unverified(&mut t, peer, nick, src, wire, now_ms, tally, true);
                    }
                    Some(AdrCheck::Unverified)
                        if ctl.is_none()
                            && !t.live_for(peer).is_some_and(|(l, _)| {
                                t.challenge_due(l, now_ms)
                                    || (src.inb.arrival.is_some()
                                        && t.challenged(l, from, now_ms).is_some()
                                        && self.hold_room(peer, wire))
                            }) =>
                    {
                        return Err(OpenFail::Quiet(Quiet::refused(Refusal::PathUnverified)));
                    }
                    _ => {}
                }
                mac();
                let tr = seal::open_datagram(s.recv_key(Class::Datagram), wire)
                    .map_err(|_| Self::blame(&tally.who, pre_tag, C::DatagramTag))?;
                return self
                    .accept_datagram(&mut t, r, peer, &tr, src, wire, now_ms, identity, tally);
            }
        }
        if let Some(f) = self.stray(tr.idx, &src.inb, ctl.is_some()) {
            return Err(f);
        }
        self.with_driver(LOCK_TRY_MAX, now_ms, env, |d, t, lobby| {
            if let Some((peer, key, _)) = d.pending_keys(tr.idx) {
                if let Some(c) = ctl {
                    mac();
                    if netauth::path::open(key, &c).is_ok() {
                        let r = d
                            .implicit_accept(tr.idx, now_ms, t, lobby)
                            .ok_or(OpenFail::Fire(C::DatagramNoSession))?;
                        return self.on_control(t, r, peer, &c, src, now_ms, tally, env);
                    }
                }
                if self.pre_source(game_owner, from, peer, now_ms) == Some(AdrCheck::Conflict) {
                    return Err(OpenFail::Fire(C::DatagramIdentity));
                }
                mac();
                let tr =
                    seal::open_datagram(key, wire).map_err(|_| OpenFail::Fire(C::DatagramTag))?;
                let r = d
                    .implicit_accept(tr.idx, now_ms, t, lobby)
                    .ok_or(OpenFail::Fire(C::DatagramNoSession))?;
                return self.accept_datagram(t, r, peer, &tr, src, wire, now_ms, identity, tally);
            }
            if src.inb.replay {
                return stale();
            }
            if ctl.is_some() {
                return Err(OpenFail::Quiet(Quiet::refused(Refusal::PathNoSession)));
            }
            let owner = game_owner.or_else(|| match self.addr.try_read()?.owner(from) {
                Owner::Xuid(x, _) => Some(x),
                Owner::None => None,
            });
            if let Some(p) = owner {
                let _ = d.hint_unknown_index(&self.cx(local, now_ms, env), p, t);
            }
            Err(OpenFail::Fire(C::DatagramNoSession))
        })
        .unwrap_or(Err(OpenFail::LockBusy))
    }

    /// The refusal for a datagram under an unknown index that no handshake and no peer owns. `None`
    /// when one may own it or a lock is busy.
    fn stray(&self, idx: u32, inb: &Inbound<'_>, ctl: bool) -> Option<OpenFail> {
        if inb.replay {
            return None;
        }
        let d = self.driver.try_read()?;
        if d.pending_keys(idx).is_some() {
            return None;
        }
        if ctl {
            return Some(OpenFail::Quiet(Quiet::refused(Refusal::PathNoSession)));
        }
        let owned =
            inb.game_owner.is_some() || self.addr.try_read()?.owner(inb.from) != Owner::None;
        (!owned).then_some(OpenFail::Fire(PeerAuthClass::DatagramNoSession))
    }

    /// Runs under the session lock and must not log: the caller counts a `LockBusy` after release.
    /// An unproven source is challenged and its datagram held uncommitted.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn accept_datagram(
        &self,
        t: &mut SessionTable,
        r: SlotRef,
        peer: u64,
        tr: &Trailer,
        src: &Src<'_>,
        wire: &mut [u8],
        now_ms: u64,
        identity: &impl Fn(u64, &[u8]) -> bool,
        tally: &Tally,
    ) -> Result<usize, OpenFail> {
        use PeerAuthClass as C;
        let (from, game_owner) = (src.inb.from, src.inb.game_owner);
        let nick = nick_of(t, r);
        let before = seal::split(wire).map_or(&[][..], |(_, b)| b);
        if !identity(peer, before) {
            return Err(Self::blame(&tally.who, nick, C::DatagramIdentity));
        }
        let Some(mut a) = self.addr.try_lock_bounded(LOCK_TRY_MAX) else {
            return Err(OpenFail::LockBusy);
        };
        let check = check_source(&a, game_owner, from, peer, now_ms);
        match check {
            AdrCheck::Conflict => return Err(Self::blame(&tally.who, nick, C::DatagramIdentity)),
            AdrCheck::Unverified => {
                drop(a);
                return self.unverified(t, peer, nick, src, wire, now_ms, tally, false);
            }
            AdrCheck::Ok => {}
        }
        if !t.commit(r, Class::Datagram, tr.value(), now_ms) {
            return Err(Self::blame(&tally.who, nick, C::DatagramReplay));
        }
        tally.who.set(nick);
        let newest = t.newest_game(r, tr.value());
        if game_owner == Some(peer) {
            a.learn(*from, peer, Source::GameTable, now_ms);
        }
        a.used(from, peer, now_ms, newest);
        drop(a);
        let _ = t.set_adr(r, *from);
        Ok(seal::restore(wire, tr))
    }

    /// Challenges an unproven source if due and holds its datagram uncommitted; with `copy_only` it
    /// only joins one already held. Runs under the session lock, with the address book released.
    #[allow(clippy::too_many_arguments)]
    fn unverified(
        &self,
        t: &mut SessionTable,
        peer: u64,
        nick: Nick,
        src: &Src<'_>,
        wire: &[u8],
        now_ms: u64,
        tally: &Tally,
        copy_only: bool,
    ) -> Result<usize, OpenFail> {
        let from = src.inb.from;
        tally.who.set(nick);
        if src.inb.replay {
            return Err(OpenFail::Quiet(Quiet::refused(Refusal::HeldStale)));
        }
        let mut q = Quiet::refused(Refusal::PathUnverified);
        if let Some(k) = src.key {
            q.add(self.challenge(t, k, peer, from, src.inb.reply, now_ms));
        }
        if let Some(arr) = src.inb.arrival {
            let asked = t
                .live_for(peer)
                .and_then(|(l, _)| t.challenged(l, from, now_ms));
            let pick = src.key.map_or(0, |k| pick(k, peer, from, wire, now_ms));
            q.add(self.hold(peer, from, wire, arr, now_ms, asked, pick, copy_only));
        }
        Err(OpenFail::Quiet(q))
    }
}

#[derive(Clone, Copy)]
pub struct Inbound<'a> {
    pub from: &'a AdrKey,
    pub reply: Reply,
    pub game_owner: Option<u64>,
    pub arrival: Option<&'a Arrival>,
    pub replay: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl<'a> Inbound<'a> {
    pub fn live(from: &'a AdrKey, reply: Reply, game_owner: Option<u64>) -> Self {
        Self {
            from,
            reply,
            game_owner,
            arrival: None,
            replay: false,
        }
    }
}

pub(super) struct Src<'a> {
    pub inb: Inbound<'a>,
    pub key: Option<&'a PathKey>,
}
