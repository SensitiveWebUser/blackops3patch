// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::sync::Mutex;

use game_data::layout::LOBBY_CLIENT_SLOTS;
use game_data::layout::join_party as jp;

use crate::net::auth::AuthMode;
use crate::net::packager::Packager;
use crate::net::steam_id::is_individual_xuid;
use crate::protections::Mode;
use crate::slots::put_for;
use crate::state::locked;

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

fn within(at_ms: u64, now_ms: u64, ms: u64) -> bool {
    now_ms.saturating_sub(at_ms) < ms
}

#[derive(Clone, Copy)]
struct Vouch {
    id: u64,
    by: u64,
    cap: usize,
    at_ms: u64,
}

const PARTY_MAX: usize = LOBBY_CLIENT_SLOTS;
const ROWS: usize = LOBBY_CLIENT_SLOTS * PER_MEMBER + PARTY_MAX;

pub struct Vouched {
    rows: Mutex<[Option<Vouch>; ROWS]>,
}

impl Vouched {
    pub const fn new() -> Self {
        Self {
            rows: Mutex::new([None; ROWS]),
        }
    }

    /// At most `cap` players per voucher may connect at a time: past that only a renewal counts. Rows
    /// with another `cap` are counted apart. The oldest row of all makes room.
    pub fn record(&self, id: u64, by: u64, cap: usize, now_ms: u64) -> bool {
        if by == 0 || id == by || !is_individual_xuid(id) {
            return false;
        }
        let mut rows = locked(&self.rows);
        let own = || {
            rows.iter()
                .flatten()
                .filter(|v| (v.by, v.cap) == (by, cap) && within(v.at_ms, now_ms, VOUCH_MS))
        };
        if own().count() >= cap && !own().any(|v| v.id == id) {
            return false;
        }
        let new = Vouch {
            id,
            by,
            cap,
            at_ms: now_ms,
        };
        put_for(&mut *rows, new, |v| ((v.id, v.by), v.at_ms));
        true
    }

    /// Whether `id` may open a Steam session. A yes allows nothing else.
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

/// Whether to record vouches and parties: the check that reads them is not off, and peer
/// authentication is ready.
pub fn records(connection: Mode, auth: AuthMode) -> bool {
    connection != Mode::Off && auth == AuthMode::Ready
}

/// Whether to tell hosts who will come. Our own protection modes must not change it.
pub fn announces(auth: AuthMode) -> bool {
    auth == AuthMode::Ready
}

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
        put_for(
            &mut *locked(&self.rows),
            (friend, host, now_ms),
            |&(f, h, at)| ((f, h), at),
        );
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heard {
    New,
    Renewed,
    NotCounted,
}

/// A member of a lobby we host vouches for one friend.
pub fn on_vouch(member: u64, id: u64, g: &impl Lobby, vouched: &Vouched, now_ms: u64) -> Heard {
    let known = vouched.holds(id, now_ms);
    if !g.is_guest(member) || !vouched.record(id, member, PER_MEMBER, now_ms) {
        Heard::NotCounted
    } else if known {
        Heard::Renewed
    } else {
        Heard::New
    }
}

pub fn party_members(p: &(impl Packager + ?Sized)) -> impl Iterator<Item = u64> + '_ {
    let count = usize::try_from(p.i32_at(jp::MEMBER_COUNT)).unwrap_or(0);
    (0..count.min(PARTY_MAX))
        .map(|i| p.u64_at(jp::MEMBERS.saturating_add(i.saturating_mul(jp::MEMBER_STRIDE))))
}

/// A friend asks to join with a party: its members will connect too. Nobody else brings one.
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
        vouched.record(id, leader, PARTY_MAX, now_ms);
    }
}

#[cfg(windows)]
pub use live::{announce_live, on_party_live, on_vouch_live};

#[cfg(windows)]
mod live {
    use super::*;
    use crate::journal::{Pace, more};
    use crate::net::auth::sender::{self, Sender};
    use crate::net::auth::{self, ENGINE, datagram, story};
    use crate::net::live as game;
    use crate::protections::registry;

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

    fn recording() -> bool {
        records(registry::NET_057.mode(), auth::mode())
    }

    pub fn announce_live(asker: u64) {
        if !announces(auth::mode()) {
            return;
        }
        let Some(local) = game::local_xuid() else {
            return;
        };
        let now = game::now_ms();
        announce(asker, &LiveLobby, &OUTBOX, now, |host| {
            let id = asker.to_le_bytes();
            ENGINE
                .send_im(local, host, VOUCH_IM_TYPE, &id, now, &auth::live::LiveEnv)
                .accepted()
        });
    }

    pub fn on_vouch_live(member: u64, id: u64) {
        if !recording() {
            return;
        }
        let now = game::now_ms();
        match on_vouch(member, id, &LiveLobby, &VOUCHED, now) {
            Heard::New => {}
            Heard::Renewed => return,
            Heard::NotCounted => {
                static NOT_COUNTED: Pace = Pace::new();
                if let Some(skipped) = NOT_COUNTED.admit(now) {
                    logging::debug!(
                        "connection: a vouch from {} was not counted{}",
                        story::nick_for(member),
                        more(skipped)
                    );
                }
                return;
            }
        }
        logging::debug!(
            "connection: {} vouched for a player",
            story::nick_for(member)
        );
    }

    /// Call with a request to join that passed every check, on the thread that assembled it.
    pub fn on_party_live(p: &(impl Packager + ?Sized)) {
        if let Sender::Peer(leader) = sender::current()
            && recording()
        {
            let now = game::now_ms();
            on_party(leader, party_members(p), game::is_friend, &VOUCHED, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attacks::fixtures::SERVER;
    use crate::net::scripted::{FnPackager, put_i32};

    const ME: u64 = 0x0110_0001_0000_0001;
    const HOST: u64 = 0x0110_0001_0000_0002;
    const PAL: u64 = 0x0110_0001_0000_0003;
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
    fn a_vouch_opens_a_connection_for_30_s() {
        let v = Vouched::new();
        assert!(v.record(PAL, HOST, 1, T0));
        assert_eq!(VOUCH_MS, 30_000);
        assert!(v.holds(PAL, T0 + VOUCH_MS - 1));
        assert!(!v.holds(PAL, T0 + VOUCH_MS));
        assert!(!v.holds(id(1), T0));
        assert!(!v.holds(0, T0));
        assert!(v.record(PAL, HOST, 1, T0 + 10));
        assert!(v.holds(PAL, T0 + VOUCH_MS), "renewed");
    }

    #[test]
    fn only_players_other_than_the_voucher_are_recorded() {
        let v = Vouched::new();
        for bad in [0, SERVER, CLAN, HOST] {
            assert!(!v.record(bad, HOST, 18, T0), "{bad:#x}");
        }
        assert!(!v.record(PAL, 0, 18, T0));
    }

    fn held(v: &Vouched, ids: core::ops::Range<u64>, now: u64) -> Vec<u64> {
        ids.filter(|&n| v.holds(id(n), now)).collect()
    }

    #[test]
    fn a_voucher_has_a_cap_that_frees_as_connections_expire() {
        let v = Vouched::new();
        assert!(v.record(id(90), ME, PER_MEMBER, T0));
        for n in 0..4 {
            assert!(v.record(id(n), HOST, PER_MEMBER, T0 + n));
        }
        let last = T0 + VOUCH_MS - 1;
        assert!(!v.record(id(4), HOST, PER_MEMBER, last), "a fifth");
        assert_eq!(held(&v, 0..10, last), [0, 1, 2, 3], "none made room");
        assert!(v.record(id(4), ME, PER_MEMBER, last), "another voucher's");
        assert!(v.record(id(0), HOST, PER_MEMBER, last), "a renewal");

        let now = T0 + VOUCH_MS + 1;
        assert!(v.record(id(5), HOST, PER_MEMBER, now), "1 ran out");
        assert!(!v.record(id(6), HOST, PER_MEMBER, now));
        assert!(!v.record(id(1), HOST, PER_MEMBER, now), "a late renewal");
        assert_eq!(held(&v, 0..10, now), [0, 2, 3, 4, 5]);
    }

    #[test]
    fn every_guest_at_the_cap_and_a_full_party_fit() {
        let v = Vouched::new();
        let guests = LOBBY_CLIENT_SLOTS as u64;
        let party = guests * 100;
        let all = 0..party + guests;
        for g in 0..guests {
            for n in 0..PER_MEMBER as u64 {
                let friend = id(g * 100 + n);
                assert!(v.record(friend, id(10_000 + g), PER_MEMBER, T0 + g));
            }
        }
        let now = T0 + guests;
        let members = (party..party + guests).map(id);
        on_party(HOST, members, |_| true, &v, now);
        assert_eq!(held(&v, all.clone(), now).len(), ROWS);
        assert!(v.record(PAL, ME, PER_MEMBER, now));
        assert!(v.holds(PAL, now));
        assert_eq!(held(&v, all, now).len(), ROWS - 1);
        assert_eq!(held(&v, 0..4, now).len(), 3, "the oldest made room");
    }

    #[test]
    fn two_vouchers_for_one_player_are_two_rows() {
        let v = Vouched::new();
        assert!(v.record(PAL, HOST, PER_MEMBER, T0));
        assert!(v.record(PAL, ME, PER_MEMBER, T0 + 5));
        assert!(v.holds(PAL, T0 + VOUCH_MS + 4), "the last one counts");
        assert!(!v.holds(PAL, T0 + VOUCH_MS + 5));
        assert!(v.record(PAL, HOST, PER_MEMBER, T0 + 7));
        assert!(v.holds(PAL, T0 + VOUCH_MS + 6));
    }

    #[test]
    fn recording_runs_while_the_gate_does() {
        use AuthMode::{Ready, Starting, Unavailable};
        for m in [Mode::Off, Mode::Observe, Mode::Enforce] {
            assert_eq!(records(m, Ready), m != Mode::Off);
            assert!(!records(m, Starting) && !records(m, Unavailable));
        }
    }

    #[test]
    fn a_guest_with_the_gate_off_still_vouches() {
        assert!(!records(Mode::Off, AuthMode::Ready));
        assert!(announces(AuthMode::Ready));
        assert!(!announces(AuthMode::Starting) && !announces(AuthMode::Unavailable));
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
        assert_eq!(on_vouch(ME, PAL, &g, &v, T0), Heard::NotCounted);
        assert!(!v.holds(PAL, T0));
        assert_eq!(on_vouch(HOST, PAL, &g, &v, T0), Heard::New);
        assert!(v.holds(PAL, T0));
    }

    #[test]
    fn a_repeated_vouch_is_a_renewal_and_not_news() {
        let v = Vouched::new();
        let g = Fake {
            guests: vec![HOST],
            ..Fake::default()
        };
        let vouch = |who, now| on_vouch(HOST, who, &g, &v, now);
        assert_eq!(vouch(PAL, T0), Heard::New);
        assert_eq!(vouch(PAL, T0 + VOUCH_MS - 1), Heard::Renewed);
        let now = T0 + VOUCH_MS;
        assert!(v.holds(PAL, now), "renewed all the same");
        let now = T0 + 2 * VOUCH_MS;
        for n in 0..4 {
            assert_eq!(vouch(id(n), now), Heard::New);
        }
        assert_eq!(vouch(PAL, now), Heard::NotCounted, "a fifth");
        assert_eq!(vouch(PAL, now + VOUCH_MS), Heard::New);
    }

    #[test]
    fn a_full_outbox_drops_its_oldest_row() {
        let o = Outbox::new();
        for n in 0..OUTBOX_MAX as u64 {
            o.note(id(n), HOST, T0 + n);
        }
        let now = T0 + 100;
        o.note(id(1), HOST, now);
        assert!(!o.due(id(0), HOST, now), "a known pair takes its own row");
        o.note(PAL, HOST, now);
        let due: Vec<u64> = (0..OUTBOX_MAX as u64)
            .filter(|&n| o.due(id(n), HOST, now))
            .collect();
        assert_eq!(due, [0]);
        assert!(!o.due(PAL, HOST, now));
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
    fn a_friends_party_is_expected_and_nobody_elses_is() {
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
        on_party(0, party().into_iter(), |_| panic!("no sender"), &v, T0);
        on_party(PAL, party().into_iter(), |x| x != PAL, &v, T0);
        assert!(held(&v, 0..4, T0).is_empty());
        on_party(PAL, party().into_iter(), |x| x == PAL, &v, T0);
        assert_eq!(held(&v, 0..4, T0), [1, 2]);
        assert!(!v.holds(PAL, T0), "the leader vouches for others");
    }

    #[test]
    fn a_friends_party_takes_none_of_the_vouches_they_give_as_a_guest() {
        let v = Vouched::new();
        let g = Fake {
            guests: vec![HOST],
            ..Fake::default()
        };
        let party = (10..27).map(id);
        on_party(HOST, party.clone(), |_| true, &v, T0);
        for n in 0..4 {
            assert_eq!(on_vouch(HOST, id(n), &g, &v, T0), Heard::New);
        }
        assert_eq!(on_vouch(HOST, id(4), &g, &v, T0), Heard::NotCounted);
        assert_eq!(held(&v, 0..30, T0).len(), 4 + 17);
        on_party(HOST, party, |_| true, &v, T0 + 1);
        assert!((10..27).all(|n| v.holds(id(n), T0 + VOUCH_MS)));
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
        fn records_stay_bounded(steps in proptest::collection::vec((0u64..40, 0u64..6, 0u64..9_000), 0..200)) {
            let v = Vouched::new();
            let mut now = T0;
            for (n, by, dt) in steps {
                now += dt;
                let counted = v.record(id(n), id(100 + by), PER_MEMBER, now);
                proptest::prop_assert!(!counted || v.holds(id(n), now));
                let rows = locked(&v.rows);
                for b in 0..6 {
                    let live = rows.iter().flatten().filter(|r| r.by == id(100 + b) && within(r.at_ms, now, VOUCH_MS)).count();
                    proptest::prop_assert!(live <= PER_MEMBER);
                }
            }
        }
    }
}
