// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::{Mutex, MutexGuard, PoisonError};

use game_data::layout::LOBBY_CLIENT_SLOTS;
use game_data::layout::join_party as jp;

use crate::net::info::{Packager, is_individual_xuid};

/// A private instant-message type: only this patch sends it, and it never reaches the game.
pub const VOUCH_IM_TYPE: u8 = 0x7C;
pub const VOUCH_MS: u64 = 30_000;
pub const RESEND_MS: u64 = 5_000;
pub const PER_MEMBER: usize = 4;
const OUTBOX_MAX: usize = 8;

pub type Hosts = [u64; 2];

/// 0, which is never recorded, for anything but one ID.
pub fn parse(data: &[u8]) -> u64 {
    data.try_into().map_or(0, u64::from_le_bytes)
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn within(at_ms: u64, now_ms: u64, ms: u64) -> bool {
    now_ms.saturating_sub(at_ms) < ms
}

#[derive(Clone, Copy)]
struct Vouch {
    id: u64,
    by: u64,
    at_ms: u64,
}

/// Players someone we trust said would connect. A record grants a Steam session and nothing else.
pub struct Vouched {
    rows: Mutex<[Option<Vouch>; LOBBY_CLIENT_SLOTS]>,
}

impl Vouched {
    pub const fn new() -> Self {
        Self {
            rows: Mutex::new([None; LOBBY_CLIENT_SLOTS]),
        }
    }

    /// At most `cap` live records per voucher; the oldest record makes room in a full table.
    pub fn record(&self, id: u64, by: u64, cap: usize, now_ms: u64) -> bool {
        if by == 0 || id == by || !is_individual_xuid(id) {
            return false;
        }
        let mut rows = locked(&self.rows);
        for r in rows.iter_mut() {
            if r.is_some_and(|v| !within(v.at_ms, now_ms, VOUCH_MS)) {
                *r = None;
            }
        }
        if let Some(v) = rows.iter_mut().flatten().find(|v| v.id == id) {
            v.at_ms = now_ms;
            return true;
        }
        if rows.iter().flatten().filter(|v| v.by == by).count() >= cap {
            return false;
        }
        let Some(slot) = rows.iter_mut().min_by_key(|r| r.map(|v| v.at_ms)) else {
            return false;
        };
        *slot = Some(Vouch {
            id,
            by,
            at_ms: now_ms,
        });
        true
    }

    pub fn holds(&self, id: u64, now_ms: u64) -> bool {
        id != 0
            && locked(&self.rows)
                .iter()
                .flatten()
                .any(|v| v.id == id && within(v.at_ms, now_ms, VOUCH_MS))
    }
}

impl Default for Vouched {
    fn default() -> Self {
        Self::new()
    }
}

pub static VOUCHED: Vouched = Vouched::new();

/// What was sent lately, so a friend who keeps asking costs the host one message per period.
pub struct Outbox {
    rows: Mutex<[Option<(u64, u64, u64)>; OUTBOX_MAX]>,
}

impl Outbox {
    pub const fn new() -> Self {
        Self {
            rows: Mutex::new([None; OUTBOX_MAX]),
        }
    }

    pub fn due(&self, friend: u64, host: u64, now_ms: u64) -> bool {
        !locked(&self.rows)
            .iter()
            .flatten()
            .any(|&(f, h, at)| (f, h) == (friend, host) && within(at, now_ms, RESEND_MS))
    }

    pub fn note(&self, friend: u64, host: u64, now_ms: u64) {
        let mut rows = locked(&self.rows);
        let same =
            |r: &Option<(u64, u64, u64)>| r.is_some_and(|(f, h, _)| (f, h) == (friend, host));
        let at = rows.iter().position(same).or_else(|| {
            (0..rows.len()).min_by_key(|&i| rows.get(i).copied().flatten().map(|(_, _, at)| at))
        });
        if let Some(r) = at.and_then(|i| rows.get_mut(i)) {
            *r = Some((friend, host, now_ms));
        }
    }
}

impl Default for Outbox {
    fn default() -> Self {
        Self::new()
    }
}

pub trait Lobby {
    /// Hosts, other than us, of the lobbies we are in; 0 for none.
    fn remote_hosts(&self) -> Hosts;
    fn is_friend(&self, id: u64) -> bool;
    /// Whether `id` is in a lobby `host` runs.
    fn is_guest_of(&self, host: u64, id: u64) -> bool;
    /// Whether `id` is in a lobby we host.
    fn is_guest(&self, id: u64) -> bool;
}

/// A friend asked about the lobby we are in: `send` tells its host to expect them, and says
/// whether the message left.
pub fn announce(
    asker: u64,
    g: &impl Lobby,
    outbox: &Outbox,
    now_ms: u64,
    mut send: impl FnMut(u64) -> bool,
) {
    if !is_individual_xuid(asker) {
        return;
    }
    let mut hosts = g.remote_hosts();
    if hosts[0] == hosts[1] {
        hosts[1] = 0;
    }
    if hosts == [0; 2] || !g.is_friend(asker) {
        return;
    }
    for host in hosts {
        let wanted = is_individual_xuid(host) && !g.is_guest_of(host, asker);
        if wanted && outbox.due(asker, host, now_ms) && send(host) {
            outbox.note(asker, host, now_ms);
        }
    }
}

/// A member of a lobby we host vouches for one friend.
pub fn on_vouch(member: u64, id: u64, g: &impl Lobby, vouched: &Vouched, now_ms: u64) -> bool {
    g.is_guest(member) && vouched.record(id, member, PER_MEMBER, now_ms)
}

pub fn party_members(p: &(impl Packager + ?Sized)) -> impl Iterator<Item = u64> + '_ {
    let count = usize::try_from(p.i32_at(jp::MEMBER_COUNT)).unwrap_or(0);
    (0..count.min(LOBBY_CLIENT_SLOTS))
        .map(|i| p.u64_at(jp::MEMBERS.saturating_add(i.saturating_mul(jp::MEMBER_STRIDE))))
}

/// A friend asks to join with a party: its members will connect too.
pub fn on_party(
    leader: u64,
    members: impl Iterator<Item = u64>,
    is_friend: impl FnOnce(u64) -> bool,
    vouched: &Vouched,
    now_ms: u64,
) {
    if leader == 0 || !is_friend(leader) {
        return;
    }
    for id in members {
        vouched.record(id, leader, LOBBY_CLIENT_SLOTS, now_ms);
    }
}

#[cfg(windows)]
pub use live::{announce_live, on_party_live, on_vouch_live};

#[cfg(windows)]
mod live {
    use super::*;
    use crate::net::auth::{self, AuthMode, ENGINE, datagram, sender, story};
    use crate::net::live as game;
    use crate::protections::{Mode, registry};
    use netauth_engine::engine::Sent;

    static OUTBOX: Outbox = Outbox::new();

    struct LiveLobby;

    impl Lobby for LiveLobby {
        fn remote_hosts(&self) -> Hosts {
            datagram::live::remote_hosts(&game::local_xuids())
        }
        fn is_friend(&self, id: u64) -> bool {
            game::is_friend(id)
        }
        fn is_guest_of(&self, host: u64, id: u64) -> bool {
            datagram::live::is_guest(&[host], id)
        }
        fn is_guest(&self, id: u64) -> bool {
            datagram::live::is_guest(&game::local_xuids(), id)
        }
    }

    fn active() -> bool {
        registry::NET_057.mode() != Mode::Off && auth::mode() == AuthMode::Ready
    }

    pub fn announce_live(asker: u64) {
        let Some(local) = game::local_xuid().filter(|_| active()) else {
            return;
        };
        let now = game::now_ms();
        announce(asker, &LiveLobby, &OUTBOX, now, |host| {
            let id = asker.to_le_bytes();
            let sent = ENGINE.send_im(local, host, VOUCH_IM_TYPE, &id, now, &auth::live::LiveEnv);
            matches!(sent, Sent::Sent(true) | Sent::Queued)
        });
    }

    pub fn on_vouch_live(member: u64, id: u64) {
        if active() && on_vouch(member, id, &LiveLobby, &VOUCHED, game::now_ms()) {
            log(member);
        }
    }

    pub fn on_party_live(p: &(impl Packager + ?Sized)) {
        if active() {
            let now = game::now_ms();
            on_party(
                sender::current(),
                party_members(p),
                game::is_friend,
                &VOUCHED,
                now,
            );
        }
    }

    fn log(by: u64) {
        if logging::enabled() {
            logging::debug!("connection: {} vouched for a player", story::nick_for(by));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{FnPackager, put_i32};

    const ME: u64 = 0x0110_0001_0000_0001;
    const HOST: u64 = 0x0110_0001_0000_0002;
    const PAL: u64 = 0x0110_0001_0000_0003;
    const SERVER: u64 = 0x0130_0001_0000_0001;
    const CLAN: u64 = 0x0170_0000_0000_0001;
    const T0: u64 = 1_000_000;

    fn id(n: u64) -> u64 {
        0x0110_0001_0000_1000 + n
    }

    #[derive(Default)]
    struct Fake {
        hosts: Hosts,
        friends: Vec<u64>,
        members: Vec<(u64, u64)>,
        guests: Vec<u64>,
    }

    impl Lobby for Fake {
        fn remote_hosts(&self) -> Hosts {
            self.hosts
        }
        fn is_friend(&self, id: u64) -> bool {
            self.friends.contains(&id)
        }
        fn is_guest_of(&self, host: u64, id: u64) -> bool {
            self.members.contains(&(host, id))
        }
        fn is_guest(&self, id: u64) -> bool {
            self.guests.contains(&id)
        }
    }

    fn told(asker: u64, g: &Fake, o: &Outbox, now: u64) -> Vec<u64> {
        let mut to = Vec::new();
        announce(asker, g, o, now, |h| {
            to.push(h);
            true
        });
        to
    }

    #[test]
    fn a_record_lasts_thirty_seconds_and_is_renewed() {
        let v = Vouched::new();
        assert!(v.record(PAL, HOST, 1, T0));
        assert!(v.holds(PAL, T0 + VOUCH_MS - 1));
        assert!(!v.holds(PAL, T0 + VOUCH_MS));
        assert!(!v.holds(id(1), T0));
        assert!(!v.holds(0, T0));
        assert!(v.record(PAL, HOST, 1, T0 + 10));
        assert!(v.holds(PAL, T0 + VOUCH_MS));
    }

    #[test]
    fn only_players_other_than_the_voucher_are_recorded() {
        let v = Vouched::new();
        for bad in [0, SERVER, CLAN, HOST] {
            assert!(!v.record(bad, HOST, 18, T0), "{bad:#x}");
        }
        assert!(!v.record(PAL, 0, 18, T0));
    }

    #[test]
    fn a_voucher_has_a_cap_that_frees_as_records_expire() {
        let v = Vouched::new();
        for n in 0..4 {
            assert!(v.record(id(n), HOST, PER_MEMBER, T0));
        }
        assert!(!v.record(id(4), HOST, PER_MEMBER, T0));
        assert!(
            v.record(id(0), HOST, PER_MEMBER, T0),
            "a renewal is no new one"
        );
        assert!(v.record(id(4), ME, PER_MEMBER, T0), "another voucher");
        assert!(v.record(id(5), HOST, PER_MEMBER, T0 + VOUCH_MS));
    }

    #[test]
    fn a_full_table_drops_its_oldest_record() {
        let v = Vouched::new();
        for n in 0..LOBBY_CLIENT_SLOTS as u64 {
            assert!(v.record(id(n), HOST, 18, T0 + n));
        }
        assert!(v.record(PAL, ME, 1, T0 + 100));
        assert!(!v.holds(id(0), T0 + 100));
        assert!(v.holds(id(1), T0 + 100) && v.holds(PAL, T0 + 100));
    }

    #[test]
    fn the_host_is_told_of_a_friend_who_asks() {
        let g = Fake {
            hosts: [HOST, HOST],
            friends: vec![PAL],
            ..Fake::default()
        };
        let o = Outbox::new();
        assert_eq!(told(PAL, &g, &o, T0), [HOST]);
        assert!(told(PAL, &g, &o, T0 + RESEND_MS - 1).is_empty());
        assert_eq!(told(PAL, &g, &o, T0 + RESEND_MS), [HOST]);
        assert!(told(id(1), &g, &o, T0).is_empty(), "not a friend");
    }

    #[test]
    fn nobody_is_told_without_a_player_to_tell_or_a_reason_to() {
        let friends = vec![PAL, SERVER, 0];
        let base = |hosts| Fake {
            hosts,
            friends: friends.clone(),
            ..Fake::default()
        };
        assert!(told(PAL, &base([0, 0]), &Outbox::new(), T0).is_empty());
        assert!(told(PAL, &base([SERVER, 0]), &Outbox::new(), T0).is_empty());
        for asker in [0, SERVER] {
            assert!(told(asker, &base([HOST, 0]), &Outbox::new(), T0).is_empty());
        }
        let mut g = base([HOST, 0]);
        g.members = vec![(HOST, PAL)];
        assert!(told(PAL, &g, &Outbox::new(), T0).is_empty(), "already in");
        g.hosts = [id(9), HOST];
        assert_eq!(
            told(PAL, &g, &Outbox::new(), T0),
            [id(9)],
            "in one of the two"
        );
        assert_eq!(
            told(PAL, &base([HOST, id(9)]), &Outbox::new(), T0),
            [HOST, id(9)]
        );
    }

    #[test]
    fn a_message_that_did_not_leave_is_tried_again_at_once() {
        let g = Fake {
            hosts: [HOST, 0],
            friends: vec![PAL],
            ..Fake::default()
        };
        let o = Outbox::new();
        let mut tries = 0;
        for _ in 0..2 {
            announce(PAL, &g, &o, T0, |_| {
                tries += 1;
                false
            });
        }
        assert_eq!(tries, 2);
        assert_eq!(told(PAL, &g, &o, T0), [HOST]);
        assert!(told(PAL, &g, &o, T0).is_empty());
    }

    #[test]
    fn a_vouch_counts_only_from_a_guest_of_ours() {
        let v = Vouched::new();
        let g = Fake {
            guests: vec![HOST],
            friends: vec![ME],
            ..Fake::default()
        };
        assert!(!on_vouch(ME, PAL, &g, &v, T0));
        assert!(!v.holds(PAL, T0));
        assert!(on_vouch(HOST, PAL, &g, &v, T0));
        assert!(v.holds(PAL, T0));
    }

    #[test]
    fn a_vouch_is_one_whole_id() {
        assert_eq!(parse(&PAL.to_le_bytes()), PAL);
        for n in [0usize, 7, 9, 16] {
            assert_eq!(parse(&vec![0xFF; n]), 0, "{n}");
        }
    }

    fn join_party(count: i32) -> Vec<u8> {
        let mut out = vec![0u8; game_data::layout::JOIN_PARTY_SIZE];
        put_i32(&mut out, jp::MEMBER_COUNT, count);
        out
    }

    #[test]
    fn a_friends_party_is_expected_and_a_strangers_is_not() {
        let party = || {
            let mut out = join_party(3);
            for (n, x) in [PAL, id(1), id(2), id(3)].into_iter().enumerate() {
                let at = jp::MEMBERS + n * jp::MEMBER_STRIDE;
                out[at..at + 8].copy_from_slice(&x.to_le_bytes());
            }
            party_members(&FnPackager::new(out, |_, _| false)).collect::<Vec<_>>()
        };
        assert_eq!(party(), [PAL, id(1), id(2)]);
        let v = Vouched::new();
        on_party(PAL, party().into_iter(), |_| false, &v, T0);
        on_party(0, party().into_iter(), |_| panic!("no sender"), &v, T0);
        assert!(!v.holds(id(1), T0));
        on_party(PAL, party().into_iter(), |x| x == PAL, &v, T0);
        assert!(v.holds(id(1), T0) && v.holds(id(2), T0));
        assert!(!v.holds(PAL, T0), "the leader vouches for others");
    }

    #[test]
    fn a_party_count_out_of_range_reads_nothing_past_the_list() {
        for (count, want) in [(-1, 0), (0, 0), (18, 18), (i32::MAX, 18)] {
            let p = FnPackager::new(join_party(count), |_, _| false);
            assert_eq!(party_members(&p).count(), want, "{count}");
        }
    }

    proptest::proptest! {
        #[test]
        fn records_stay_bounded(steps in proptest::collection::vec((0u64..40, 0u64..6, 0u64..3_000), 0..200)) {
            let v = Vouched::new();
            let mut now = T0;
            for (n, by, dt) in steps {
                now += dt;
                v.record(id(n), id(100 + by), PER_MEMBER, now);
                let rows = locked(&v.rows);
                for b in 0..6 {
                    let live = rows.iter().flatten().filter(|r| r.by == id(100 + b) && within(r.at_ms, now, VOUCH_MS)).count();
                    proptest::prop_assert!(live <= PER_MEMBER);
                }
            }
        }
    }
}
