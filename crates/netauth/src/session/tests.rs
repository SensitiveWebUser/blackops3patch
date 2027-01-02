// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use crate::limits::{PATH_GAP_MS, PATH_PER_PERIOD, PATH_PERIOD_MS};
use proptest::prelude::*;

const TO: AdrKey = AdrKey {
    kind: 3,
    bytes: [1; 12],
};

const T0: u64 = 1_000_000;

fn peer(n: u64) -> u64 {
    0x0110_0001_0000_0000 + n
}

fn idx(n: u64) -> u32 {
    0x1000_0000 + n as u32
}

fn est(p: u64, idx_local: u32) -> Established {
    Established::for_test(p, idx_local, !idx_local, [1, 2, 3, 4].map(|b| [b; 16]))
}

fn put(t: &mut SessionTable, n: u64, kind: Kind, now: u64) -> SlotRef {
    t.install(est(peer(n), idx(n)), 1, kind, now).unwrap()
}

fn present(t: &SessionTable, n: u64) -> bool {
    t.by_index(idx(n)).is_some()
}

#[test]
fn install_then_lookup() {
    let mut t = SessionTable::new();
    let r = t
        .install(est(peer(1), idx(1)), 7, Kind::Member, T0)
        .unwrap();
    let (r2, s) = t.by_index(idx(1)).unwrap();
    assert_eq!(r2, r);
    assert_eq!(s.peer(), peer(1));
    assert_eq!(s.idx_local(), idx(1));
    assert_eq!(s.idx_peer(), !idx(1));
    assert_eq!(s.pw_gen(), 7);
    assert_eq!(s.kind(), Kind::Member);
    assert_eq!(s.state(), SessionState::Live);
    assert_eq!(s.send_key(Class::Datagram).expose(), [1; 16]);
    assert_eq!(s.recv_key(Class::Datagram).expose(), [2; 16]);
    assert_eq!(s.send_key(Class::Instant).expose(), [3; 16]);
    assert_eq!(s.recv_key(Class::Instant).expose(), [4; 16]);
    assert!(s.recent_auth(T0 + RECENT_AUTH_MS));
    assert!(!s.recent_auth(T0 + RECENT_AUTH_MS + 1));
    let (r3, s3) = t.live_for(peer(1)).unwrap();
    assert_eq!(r3, r);
    assert_eq!(s3.idx_local(), idx(1));
    assert!(t.by_index(idx(2)).is_none());
    assert!(t.by_index(0).is_none());
    assert!(t.live_for(peer(2)).is_none());
}

#[test]
fn path_gates_are_per_session() {
    let mut t = SessionTable::new();
    let a = put(&mut t, 1, Kind::Member, T0);
    let b = put(&mut t, 2, Kind::Member, T0);
    assert!(t.take_challenge(a, T0, TO));
    assert!(!t.challenge_due(a, T0 + 1) && !t.take_challenge(a, T0 + 1, TO));
    assert!(t.challenge_due(b, T0 + 1) && t.take_challenge(b, T0 + 1, TO));
    assert!(t.take_response(a, T0) && !t.take_response(a, T0 + 1));
    let a2 = t
        .install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 2)
        .unwrap();
    assert!(!t.take_challenge(a2, T0 + 2, TO));
    assert!(t.take_challenge(a2, T0 + PATH_GAP_MS, TO));
    t.expire(T0 + SESSION_IDLE_MS + 10);
    assert!(!t.challenge_due(b, T0 + SESSION_IDLE_MS + 10));
    assert!(!t.take_response(b, T0 + SESSION_IDLE_MS + 10));
}

#[test]
fn labels_follow_the_session() {
    let mut t = SessionTable::new();
    let r = put(&mut t, 1, Kind::Member, T0);
    assert_eq!(t.session(r).map(Session::label), Some(0));
    assert!(t.set_label(r, 7));
    assert_eq!(t.live_for(peer(1)).map(|(_, s)| s.label()), Some(7));
    assert_eq!(t.session(r).map(Session::label), Some(7));
    t.expire(T0 + SESSION_IDLE_MS + 1);
    assert!(t.session(r).is_none());
    assert!(!t.set_label(r, 8));
    let r2 = put(&mut t, 2, Kind::Member, T0 + SESSION_IDLE_MS + 2);
    assert_eq!(t.session(r2).map(Session::label), Some(0));
}

#[test]
fn indices_unique() {
    let mut t = SessionTable::new();
    assert!(!t.index_free(0));
    assert!(t.index_free(idx(1)));
    let r1 = put(&mut t, 1, Kind::Member, T0);
    assert!(!t.index_free(idx(1)));
    assert_eq!(
        t.install(est(peer(2), idx(1)), 1, Kind::Member, T0)
            .unwrap_err(),
        InstallError::IndexInUse
    );
    assert_eq!(
        t.install(est(peer(2), 0), 1, Kind::Member, T0).unwrap_err(),
        InstallError::IndexInUse
    );
    assert!(t.live_for(peer(2)).is_none());
    assert_eq!(t.by_index(idx(1)).unwrap().1.peer(), peer(1));
    assert_eq!(
        t.install(est(peer(1), idx(1)), 1, Kind::Member, T0)
            .unwrap_err(),
        InstallError::IndexInUse
    );
    let r2 = put(&mut t, 2, Kind::Member, T0);
    assert_ne!(r1.generation, r2.generation);
    assert_ne!(r1.slot, r2.slot);
}

#[test]
fn has_peer_and_peers_cover_live_and_retiring() {
    let mut t = SessionTable::new();
    assert!(!t.has_peer(peer(1)));
    put(&mut t, 1, Kind::Member, T0);
    put(&mut t, 2, Kind::Query, T0);
    t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
        .unwrap();
    let mut ps: Vec<u64> = t.peers().collect();
    ps.sort_unstable();
    assert_eq!(ps, [peer(1), peer(1), peer(2)]);
    let until = T0 + 1 + OLD_SESSION_GRACE_MS;
    t.expire(until + 1);
    assert!(t.has_peer(peer(1)));
    assert_eq!(t.peers().count(), 2);
    t.expire(T0 + 1 + SESSION_IDLE_MS + 1);
    assert!(!t.has_peer(peer(1)) && !t.has_peer(peer(2)));
    assert_eq!(t.peers().count(), 0);
}

#[test]
fn rekey_retires_old_for_2000ms() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    let now = T0 + 5;
    let rn = t
        .install(est(peer(1), idx(100)), 1, Kind::Member, now)
        .unwrap();
    let until = now + OLD_SESSION_GRACE_MS;
    let (ro, old) = t.by_index(idx(1)).unwrap();
    assert_eq!(old.state(), SessionState::Retiring { until_ms: until });
    assert_eq!(old.next_counter(Class::Datagram), None);
    assert_eq!(t.live_for(peer(1)).unwrap().0, rn);
    t.expire(until);
    assert!(t.commit(ro, Class::Datagram, 1, until));
    assert!(!t.commit(ro, Class::Datagram, 2, until + 1));
    t.expire(until + 1);
    assert!(!present(&t, 1));
    assert!(t.by_index(idx(100)).is_some());
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
        .unwrap();
    t.install(est(peer(1), idx(200)), 1, Kind::Member, T0 + 2)
        .unwrap();
    assert!(!present(&t, 1));
    assert!(matches!(
        t.by_index(idx(100)).unwrap().1.state(),
        SessionState::Retiring { .. }
    ));
    assert_eq!(t.live_for(peer(1)).unwrap().1.idx_local(), idx(200));
}

#[test]
fn counters_start_at_1() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    let s = t.by_index(idx(1)).unwrap().1;
    assert_eq!(s.next_counter(Class::Datagram), Some(1));
    assert_eq!(s.next_counter(Class::Datagram), Some(2));
    assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 1));
    let resends: Vec<_> = std::iter::from_fn(|| s.next_resend()).collect();
    assert!(resends.into_iter().eq(1..=IM_RESENDS));
    assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 2));
}

#[test]
fn counter_max_then_none() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    let s = t.by_index(idx(1)).unwrap().1;
    s.ctr[Class::Datagram.at()].store(COUNTER_MAX - 1, Ordering::Relaxed);
    assert_eq!(s.next_counter(Class::Datagram), Some(COUNTER_MAX));
    assert_eq!(s.next_counter(Class::Datagram), None);
    assert_eq!(s.next_counter(Class::Datagram), None);
    assert_eq!(s.next_counter(Class::Instant), Some(IM_RESENDS + 1));
}

#[test]
fn needs_rekey_at_0x7000_0000() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    let s = t.by_index(idx(1)).unwrap().1;
    for c in [Class::Datagram, Class::Instant] {
        s.ctr[0].store(0, Ordering::Relaxed);
        s.ctr[1].store(0, Ordering::Relaxed);
        s.ctr[c.at()].store(REKEY_AT - 2, Ordering::Relaxed);
        assert_eq!(s.next_counter(c), Some(REKEY_AT - 1));
        assert!(!s.needs_rekey());
        assert_eq!(s.next_counter(c), Some(REKEY_AT));
        assert!(s.needs_rekey());
    }
}

#[test]
fn commit_rejects_stale_slotref() {
    let mut t = SessionTable::new();
    let r1 = put(&mut t, 1, Kind::Member, T0);
    t.expire(T0 + SESSION_IDLE_MS + 1);
    let r2 = put(&mut t, 2, Kind::Member, T0 + SESSION_IDLE_MS + 2);
    assert_eq!(r1.slot, r2.slot);
    assert!(!t.commit(r1, Class::Datagram, 1, T0 + SESSION_IDLE_MS + 3));
    assert!(t.by_index(idx(2)).unwrap().1.replay_ok(Class::Datagram, 1));
    let bogus = SlotRef {
        slot: u8::MAX,
        generation: r2.generation,
    };
    assert!(!t.commit(bogus, Class::Datagram, 1, T0));
}

#[test]
fn replay_window_per_class_independent() {
    let mut t = SessionTable::new();
    let r = put(&mut t, 1, Kind::Member, T0);
    assert!(t.commit(r, Class::Datagram, 5, T0 + 1));
    let s = t.by_index(idx(1)).unwrap().1;
    assert!(!s.replay_ok(Class::Datagram, 5));
    assert!(s.replay_ok(Class::Instant, 5));
    assert!(t.commit(r, Class::Instant, 5, T0 + 2));
    assert!(!t.commit(r, Class::Datagram, 5, T0 + 3));
    assert!(!t.commit(r, Class::Instant, 5, T0 + 3));
    assert!(t.by_index(idx(1)).unwrap().1.recent_auth(T0 + 3));
}

#[test]
fn query_sessions_capped_at_24_and_evicted_first() {
    let mut t = SessionTable::new();
    let n = QUERY_SESSIONS_MAX as u64;
    let refs: Vec<_> = (0..n)
        .map(|i| put(&mut t, i, Kind::Query, T0 + i))
        .collect();
    assert!(t.commit(refs[0], Class::Datagram, 1, T0 + 1000));
    put(&mut t, 100, Kind::Query, T0 + 1001);
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    assert!(!present(&t, 1));
    assert!(present(&t, 0) && present(&t, 100));
    for i in 200..260 {
        put(&mut t, i, Kind::Query, T0 + 2000 + i);
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }
    let mut t = SessionTable::new();
    for i in 0..40 {
        put(&mut t, 1000 + i, Kind::Member, T0);
    }
    for i in 0..n {
        put(&mut t, i, Kind::Query, T0 + 10 + i);
    }
    put(&mut t, 5000, Kind::Member, T0 + SESSION_EVICT_IDLE_MS + 100);
    assert!(!present(&t, 0));
    assert_eq!(t.count(Kind::Member), 41);
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX - 1);
}

fn put_inbound(t: &mut SessionTable, n: u64, now: u64) -> Result<SlotRef, InstallError> {
    let e = Established {
        role: Role::Responder,
        ..est(peer(n), idx(n))
    };
    t.install(e, 1, Kind::Query, now)
}

fn put_active(t: &mut SessionTable, n: u64, at: u64) {
    let r = put_inbound(t, n, at).unwrap();
    assert!(t.commit(r, Class::Datagram, 1, at));
}

#[test]
fn inbound_query_flood_never_evicts_a_recently_active_query() {
    let mut t = SessionTable::new();
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put_inbound(&mut t, i, T0 + i).unwrap();
    }
    let j = t.by_index(idx(0)).unwrap().0;
    assert!(t.commit(j, Class::Datagram, 1, T0 + 3000));
    for i in 1..QUERY_SPARED_MAX as u64 {
        let r = t.by_index(idx(i)).unwrap().0;
        assert!(t.commit(r, Class::Datagram, 1, T0 + 4000 + i));
    }
    for i in 100..400 {
        put_inbound(&mut t, i, T0 + 5000 + i).unwrap();
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }
    assert!((0..QUERY_SPARED_MAX as u64).all(|i| present(&t, i)));
    let e = Established {
        role: Role::Responder,
        ..est(peer(0), idx(50))
    };
    t.install(e, 1, Kind::Query, T0 + 6000).unwrap();
    assert_eq!(t.live_for(peer(0)).unwrap().1.idx_local(), idx(50));
    let mut t = SessionTable::new();
    let members = (SESSIONS_MAX - 4) as u64;
    for i in 0..members {
        put(&mut t, 1000 + i, Kind::Member, T0);
    }
    for i in 0..4 {
        put_active(&mut t, i, T0 + 1);
    }
    let now = T0 + RECENT_AUTH_MS;
    assert_eq!(put_inbound(&mut t, 9, now).unwrap_err(), InstallError::Full);
    assert!((0..4).all(|i| present(&t, i)));
    put(&mut t, 2000, Kind::Member, now);
    assert_eq!(t.count(Kind::Query), 3);
}

#[test]
fn active_query_flood_still_admits_a_newcomer() {
    let mut t = SessionTable::new();
    let n = QUERY_SESSIONS_MAX as u64;
    for i in 0..n {
        put_active(&mut t, i, T0 + i);
    }
    let now = T0 + n;
    put_inbound(&mut t, 900, now).unwrap();
    assert!(present(&t, 900) && !present(&t, 0));
    assert!((1..n).all(|i| present(&t, i)));
    for k in 0..100 {
        put_inbound(&mut t, 1000 + k, now + 1 + k).unwrap();
    }
    let spared = n - QUERY_SPARED_MAX as u64..n;
    assert!(spared.clone().all(|i| present(&t, i)));
    assert!((1..spared.start).all(|i| !present(&t, i)));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    let r = t.by_index(idx(1000 + 99)).unwrap().0;
    assert!(t.commit(r, Class::Datagram, 1, now + 200));
    put_inbound(&mut t, 2000, now + 201).unwrap();
    assert!(!present(&t, spared.start) && present(&t, 1099));
}

#[test]
fn spared_queries_are_the_most_recently_active() {
    let mut t = SessionTable::new();
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put_active(&mut t, i, T0 + 100 - i);
    }
    put(&mut t, 50, Kind::Member, T0 + 200);
    let s = t.spared_queries(T0 + 200);
    let spared: Vec<_> = (0..QUERY_SESSIONS_MAX as u64)
        .filter(|i| {
            let r = t.by_index(idx(*i)).unwrap().0;
            s[usize::from(r.slot)]
        })
        .collect();
    assert_eq!(spared, (0..QUERY_SPARED_MAX as u64).collect::<Vec<_>>());
    assert!(
        t.spared_queries(T0 + 101 + RECENT_AUTH_MS)
            .iter()
            .all(|b| !b)
    );
}

#[test]
fn an_installed_query_that_never_sent_is_not_spared() {
    let mut t = SessionTable::new();
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put_inbound(&mut t, i, T0 + i).unwrap();
    }
    let now = T0 + QUERY_SESSIONS_MAX as u64;
    put_inbound(&mut t, 900, now).unwrap();
    assert!(!present(&t, 0) && present(&t, 900));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
}

#[test]
fn an_inbound_query_never_evicts_a_member() {
    let mut t = SessionTable::new();
    for i in 0..SESSIONS_MAX as u64 {
        put(&mut t, 3000 + i, Kind::Member, T0);
    }
    let idle = T0 + SESSION_EVICT_IDLE_MS + 1;
    assert_eq!(
        put_inbound(&mut t, 9, idle).unwrap_err(),
        InstallError::Full
    );
    assert!((0..SESSIONS_MAX as u64).all(|i| present(&t, 3000 + i)));
    put(&mut t, 5000, Kind::Member, idle);
    assert!(present(&t, 5000));
}

#[test]
fn member_sessions_survive_query_flood() {
    let mut t = SessionTable::new();
    let members = (SESSIONS_MAX - QUERY_SESSIONS_MAX) as u64;
    for i in 0..members {
        put(&mut t, 1000 + i, Kind::Member, T0);
    }
    for i in 0..64 {
        put(&mut t, i, Kind::Query, T0 + 1 + i);
        assert_eq!(t.count(Kind::Member), members as usize);
    }
    assert!((0..members).all(|i| present(&t, 1000 + i)));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    let mut t = SessionTable::new();
    for i in 0..5 {
        put(&mut t, 1000 + i, Kind::Member, T0);
    }
    for i in 0..64 {
        put(&mut t, i, Kind::Query, T0 + 1 + i);
    }
    assert_eq!(t.count(Kind::Member), 5);
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
}

#[test]
fn full_table_refuses_when_only_busy_members() {
    let mut t = SessionTable::new();
    let refs: Vec<_> = (0..SESSIONS_MAX as u64)
        .map(|i| put(&mut t, i, Kind::Member, T0))
        .collect();
    let busy = T0 + SESSION_EVICT_IDLE_MS - 1;
    for kind in [Kind::Query, Kind::Member] {
        assert_eq!(
            t.install(est(peer(500), idx(500)), 1, kind, busy)
                .unwrap_err(),
            InstallError::Full
        );
    }
    assert!((0..SESSIONS_MAX as u64).all(|i| present(&t, i)));
    assert!(t.live_for(peer(500)).is_none());
    t.install(est(peer(3), idx(300)), 1, Kind::Member, busy)
        .unwrap();
    assert!(!present(&t, 3));
    assert_eq!(t.live_for(peer(3)).unwrap().1.idx_local(), idx(300));
    assert!(
        (0..SESSIONS_MAX as u64)
            .filter(|i| *i != 3)
            .all(|i| present(&t, i))
    );
    for (i, r) in refs.iter().enumerate() {
        if i != 7 && i != 3 {
            assert!(t.commit(*r, Class::Datagram, 1, T0 + 10));
        }
    }
    put(&mut t, 500, Kind::Query, T0 + SESSION_EVICT_IDLE_MS);
    assert!(!present(&t, 7));
    assert!(present(&t, 500));
}

#[test]
fn full_table_evicts_retiring_first() {
    let mut t = SessionTable::new();
    for i in 0..SESSIONS_MAX as u64 - 2 {
        put(&mut t, i, Kind::Member, T0);
    }
    put(&mut t, 100, Kind::Query, T0);
    t.install(est(peer(5), idx(500)), 1, Kind::Member, T0 + 1)
        .unwrap();
    assert!(!t.slots.iter().any(Slot::is_none));
    put(&mut t, 200, Kind::Member, T0 + 2);
    assert!(!present(&t, 5));
    assert!(present(&t, 100));
    assert!(
        (0..SESSIONS_MAX as u64 - 2)
            .filter(|i| *i != 5)
            .all(|i| present(&t, i))
    );
    assert_eq!(t.live_for(peer(5)).unwrap().1.idx_local(), idx(500));
}

#[test]
fn idle_expiry_600000() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    let r2 = put(&mut t, 2, Kind::Member, T0);
    assert!(t.commit(r2, Class::Instant, 1, T0 + 100));
    t.by_index(idx(1)).unwrap().1.note_send(T0 + 50);
    t.expire(T0 + 50 + SESSION_IDLE_MS);
    assert!(present(&t, 1) && present(&t, 2));
    t.expire(T0 + 51 + SESSION_IDLE_MS);
    assert!(!present(&t, 1));
    assert!(present(&t, 2));
    t.expire(T0 + 101 + SESSION_IDLE_MS);
    assert!(!present(&t, 2));
}

#[test]
fn sync_members_promotes_only_named_sessions() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Query, T0);
    put(&mut t, 2, Kind::Query, T0);
    put(&mut t, 3, Kind::Member, T0);
    t.sync_members(|p| p == peer(1) || p == peer(3), T0);
    let kind = |n| t.live_for(peer(n)).map(|(_, s)| s.kind());
    assert_eq!(kind(1), Some(Kind::Member));
    assert_eq!(kind(2), Some(Kind::Query));
    assert_eq!(kind(3), Some(Kind::Member));
}

#[test]
fn sync_members_demotes_after_the_grace() {
    let mut t = SessionTable::new();
    put(&mut t, 1, Kind::Member, T0);
    put(&mut t, 2, Kind::Member, T0);
    t.install(est(peer(1), idx(100)), 1, Kind::Member, T0 + 1)
        .unwrap();
    let kind = |t: &SessionTable, n| t.live_for(peer(n)).map(|(_, s)| s.kind());
    let only2 = |p| p == peer(2);
    for dt in (0..MEMBER_GRACE_MS).step_by(1000) {
        t.sync_members(only2, T0 + 10 + dt);
        assert_eq!(kind(&t, 1), Some(Kind::Member));
    }
    t.sync_members(|_| true, T0 + MEMBER_GRACE_MS);
    t.sync_members(only2, T0 + MEMBER_GRACE_MS + 1);
    t.sync_members(only2, T0 + 2 * MEMBER_GRACE_MS);
    assert_eq!(kind(&t, 1), Some(Kind::Member));
    t.sync_members(only2, T0 + 2 * MEMBER_GRACE_MS + 1);
    assert_eq!(kind(&t, 1), Some(Kind::Query));
    assert!(
        t.slots
            .iter()
            .flatten()
            .filter(|s| s.peer == peer(1))
            .all(|s| s.kind == Kind::Query)
    );
    assert_eq!(kind(&t, 2), Some(Kind::Member));
    t.sync_members(|_| true, T0 + 2 * MEMBER_GRACE_MS + 2);
    assert_eq!(kind(&t, 1), Some(Kind::Member));
}

#[test]
fn a_demoted_session_is_never_closed_for_the_query_cap() {
    let mut t = SessionTable::new();
    put(&mut t, 900, Kind::Member, T0);
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put(&mut t, i, Kind::Query, T0 + 10 + i);
    }
    let none = |_| false;
    t.sync_members(none, T0 + 1000);
    t.sync_members(none, T0 + 1000 + MEMBER_GRACE_MS);
    assert!(present(&t, 900));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    assert!(!present(&t, 0));
    let mut t = SessionTable::new();
    for i in 0..=QUERY_SESSIONS_MAX as u64 {
        put(&mut t, 900 + i, Kind::Member, T0 + i);
    }
    t.sync_members(none, T0 + 1000);
    t.sync_members(none, T0 + 1000 + MEMBER_GRACE_MS);
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX + 1);
    t.sync_members(none, T0 + 1000 + 2 * MEMBER_GRACE_MS);
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    assert!(!present(&t, 900));
}

#[test]
fn a_later_demotion_or_join_never_closes_a_recently_demoted_session() {
    let mut t = SessionTable::new();
    put(&mut t, 900, Kind::Member, T0);
    put(&mut t, 901, Kind::Member, T0);
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put(&mut t, i, Kind::Query, T0 + 10 + i);
    }
    let first = T0 + 1000 + MEMBER_GRACE_MS;
    t.sync_members(|p| p == peer(901), T0 + 1000);
    t.sync_members(|_| false, T0 + 2000);
    t.sync_members(|_| false, first);
    assert!(present(&t, 900) && !present(&t, 0));
    t.sync_members(|_| false, first + 1000);
    assert!(present(&t, 900) && present(&t, 901) && !present(&t, 1));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    let mut t = SessionTable::new();
    for i in 0..=QUERY_SESSIONS_MAX as u64 {
        put(&mut t, 900 + i, Kind::Member, T0 + i);
    }
    put(&mut t, 1, Kind::Member, T0 + 100);
    t.sync_members(|p| p == peer(1), T0 + 1000);
    t.sync_members(|p| p == peer(1), first);
    t.note_join(peer(1));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX + 1);
}

#[test]
fn an_inbound_query_never_evicts_a_recently_demoted_member() {
    let mut t = SessionTable::new();
    put(&mut t, 900, Kind::Member, T0);
    let start = T0 + 100;
    for i in 0..QUERY_SESSIONS_MAX as u64 - 1 {
        put_active(&mut t, i, start + i);
    }
    let none = |_| false;
    t.sync_members(none, start + 100);
    let demoted = start + 100 + MEMBER_GRACE_MS;
    t.sync_members(none, demoted);
    assert_eq!(
        t.live_for(peer(900)).map(|(_, s)| s.kind()),
        Some(Kind::Query)
    );
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    for n in 0..2 * QUERY_SESSIONS_MAX as u64 {
        let now = demoted + 1 + n;
        put_active(&mut t, 2000 + n, now);
        assert!(present(&t, 900), "inbound {n}");
        assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    }
    put_active(&mut t, 3000, demoted + MEMBER_GRACE_MS);
    assert!(!present(&t, 900));
    let mut t = SessionTable::new();
    for i in 0..(QUERY_SESSIONS_MAX - QUERY_SPARED_MAX) as u64 {
        put(&mut t, 900 + i, Kind::Member, T0);
    }
    t.sync_members(none, start + 100);
    t.sync_members(none, demoted);
    for i in 0..QUERY_SPARED_MAX as u64 {
        put_active(&mut t, i, demoted + i);
    }
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
    assert_eq!(
        put_inbound(&mut t, 4000, demoted + 100).err(),
        Some(InstallError::Full)
    );
    assert!(
        t.install(est(peer(4001), idx(4001)), 1, Kind::Query, demoted + 101)
            .is_ok()
    );
}

#[test]
fn rekeys_never_refill_the_path_budget() {
    let mut t = SessionTable::new();
    let mut r = put(&mut t, 1, Kind::Query, T0);
    let mut taken = 0;
    for step in 0..39u64 {
        let now = T0 + step * PATH_GAP_MS;
        assert!(now < T0 + PATH_PERIOD_MS);
        taken += usize::from(t.take_challenge(r, now, TO));
        if step % 5 == 4 {
            r = t
                .install(est(peer(1), idx(200 + step)), 1, Kind::Query, now)
                .unwrap();
        }
    }
    assert_eq!(taken, PATH_PER_PERIOD as usize);
}

#[test]
fn queries_never_evict_a_joined_peer() {
    let mut t = SessionTable::new();
    for i in 0..QUERY_SESSIONS_MAX as u64 {
        put(&mut t, i, Kind::Query, T0 + i);
    }
    t.note_join(peer(0));
    assert_eq!(t.by_index(idx(0)).unwrap().1.kind(), Kind::Member);
    for i in 100..200 {
        put(&mut t, i, Kind::Query, T0 + 1000 + i);
    }
    assert!(present(&t, 0));
    assert_eq!(t.count(Kind::Query), QUERY_SESSIONS_MAX);
}

#[test]
fn remembered_gen_for_live_retiring_and_recently_closed() {
    let mut t = SessionTable::new();
    assert_eq!(t.remembered_gen(peer(1), T0), None);
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    assert_eq!(t.remembered_gen(peer(1), T0), Some(3));
    t.install(est(peer(1), idx(2)), 4, Kind::Member, T0 + 1)
        .unwrap();
    assert_eq!(t.remembered_gen(peer(1), T0 + 1), Some(4));
    let mut t = SessionTable::new();
    t.install(est(peer(1), idx(1)), 6, Kind::Member, T0)
        .unwrap();
    t.slots
        .iter_mut()
        .flatten()
        .for_each(|s| s.state = SessionState::Retiring { until_ms: T0 + 10 });
    assert!(t.live_for(peer(1)).is_none());
    assert_eq!(t.remembered_gen(peer(1), T0 + 1), Some(6));
    t.expire(T0 + 11);
    assert!(t.slots.iter().all(Slot::is_none));
    assert_eq!(t.remembered_gen(peer(1), T0 + 5000), Some(6));
    assert_eq!(t.remembered_gen(peer(2), T0 + 5000), None);
}

#[test]
fn remembered_gen_expires_after_session_idle_ms() {
    let mut t = SessionTable::new();
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    let closed_at = T0 + SESSION_IDLE_MS + 1;
    t.expire(closed_at);
    assert!(!present(&t, 1));
    assert_eq!(
        t.remembered_gen(peer(1), closed_at + SESSION_IDLE_MS),
        Some(3)
    );
    assert_eq!(
        t.remembered_gen(peer(1), closed_at + SESSION_IDLE_MS + 1),
        None
    );
}

#[test]
fn previous_password_expires_from_the_change_not_renewed() {
    let mut t = SessionTable::new();
    t.set_password_gen(3, T0);
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    t.expire(T0 + SESSION_IDLE_MS + 1);
    let change = T0 + SESSION_IDLE_MS + 2;
    t.set_password_gen(4, change);
    assert_eq!(t.remembered_gen(peer(1), change + 10), Some(3));
    t.install(est(peer(1), idx(2)), 3, Kind::Member, change + 10)
        .unwrap();
    t.close_where(change + 20, |s| s.peer == peer(1));
    assert_eq!(t.remembered_gen(peer(1), change + SESSION_IDLE_MS), Some(3));
    assert_eq!(
        t.remembered_gen(peer(1), change + SESSION_IDLE_MS + 1),
        None
    );
}

#[test]
fn live_member_keeps_its_generation_after_a_change() {
    let mut t = SessionTable::new();
    t.set_password_gen(3, T0);
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    t.set_password_gen(4, T0 + 1);
    assert_eq!(
        t.remembered_gen(peer(1), T0 + 10 * SESSION_IDLE_MS),
        Some(3)
    );
}

#[test]
fn two_changes_drop_a_live_sessions_generation() {
    let mut t = SessionTable::new();
    t.set_password_gen(3, T0);
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    t.install(est(peer(2), idx(2)), 3, Kind::Member, T0)
        .unwrap();
    t.install(est(peer(2), idx(20)), 3, Kind::Member, T0 + 1)
        .unwrap();
    t.close_where(T0 + 1, |s| s.idx_local == idx(20));
    assert!(t.live_for(peer(2)).is_none());
    t.set_password_gen(4, T0 + 2);
    assert_eq!(t.remembered_gen(peer(1), T0 + 3), Some(3));
    assert_eq!(t.remembered_gen(peer(2), T0 + 3), Some(3));
    t.set_password_gen(5, T0 + 4);
    assert_eq!(t.remembered_gen(peer(1), T0 + 5), None);
    assert_eq!(t.remembered_gen(peer(2), T0 + 5), None);
    t.install(est(peer(3), idx(3)), 4, Kind::Member, T0 + 6)
        .unwrap();
    assert_eq!(
        t.remembered_gen(peer(3), T0 + 6 + 10 * SESSION_IDLE_MS),
        Some(4)
    );
}

#[test]
fn query_flood_keeps_a_members_remembered_generation() {
    let mut t = SessionTable::new();
    t.install(est(peer(1), idx(1)), 7, Kind::Member, T0)
        .unwrap();
    t.close_where(T0 + 1, |s| s.peer == peer(1));
    for i in 0..(4 * SESSIONS_MAX as u64) {
        t.install(est(peer(100 + i), idx(100 + i)), 9, Kind::Query, T0 + 2 + i)
            .unwrap();
    }
    assert_eq!(t.remembered_gen(peer(1), T0 + 1000), Some(7));
}

#[test]
fn generations_older_than_the_previous_are_forgotten() {
    let mut t = SessionTable::new();
    t.set_password_gen(1, T0);
    t.install(est(peer(1), idx(1)), 1, Kind::Member, T0)
        .unwrap();
    t.close_where(T0 + 1, |s| s.peer == peer(1));
    t.set_password_gen(2, T0 + 2);
    t.set_password_gen(3, T0 + 3);
    assert_eq!(t.remembered_gen(peer(1), T0 + 4), None);
}

#[test]
fn forget_gen_falls_back_to_current() {
    let mut t = SessionTable::new();
    t.install(est(peer(1), idx(1)), 3, Kind::Member, T0)
        .unwrap();
    t.forget_gen(peer(1));
    assert_eq!(t.remembered_gen(peer(1), T0), None);
    t.expire(T0 + SESSION_IDLE_MS + 1);
    assert_eq!(t.remembered_gen(peer(1), T0 + SESSION_IDLE_MS + 2), None);
    t.install(
        est(peer(1), idx(2)),
        5,
        Kind::Member,
        T0 + SESSION_IDLE_MS + 3,
    )
    .unwrap();
    assert_eq!(t.remembered_gen(peer(1), T0 + SESSION_IDLE_MS + 3), Some(5));
    t.expire(T0 + 2 * SESSION_IDLE_MS + 10);
    assert_eq!(
        t.remembered_gen(peer(1), T0 + 2 * SESSION_IDLE_MS + 10),
        Some(5)
    );
    t.forget_gen(peer(1));
    assert_eq!(
        t.remembered_gen(peer(1), T0 + 2 * SESSION_IDLE_MS + 10),
        None
    );
}

#[test]
fn a_former_members_generation_goes_with_its_query_session() {
    for rekey in [false, true] {
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        put(&mut t, 1, Kind::Member, T0);
        if rekey {
            t.install(est(peer(1), idx(2)), 1, Kind::Member, T0 + 1)
                .unwrap();
            t.expire(T0 + 2 + OLD_SESSION_GRACE_MS);
        }
        t.sync_members(|_| false, T0 + 3000);
        t.sync_members(|_| false, T0 + 3000 + MEMBER_GRACE_MS);
        let left = T0 + 3000 + 2 * MEMBER_GRACE_MS;
        for i in 0..QUERY_SESSIONS_MAX as u64 {
            put(&mut t, 100 + i, Kind::Query, left + i);
        }
        assert!(!t.has_peer(peer(1)));
        t.set_password_gen(2, left + 100);
        t.close_queries(|_| false, left + 100);
        assert_eq!(t.remembered_gen(peer(1), left + 200), None, "{rekey}");
    }
}

#[test]
fn a_returning_members_generation_outlives_its_query_session() {
    const BACK: u64 = T0 + 10;
    for at_the_change in [false, true] {
        let mut t = SessionTable::new();
        t.set_password_gen(1, T0);
        put(&mut t, 1, Kind::Member, T0);
        t.close_where(T0 + 1, |_| true);
        if at_the_change {
            put(&mut t, 1, Kind::Query, BACK);
            t.set_password_gen(2, BACK + 1);
            t.close_queries(|_| false, BACK + 1);
        } else {
            t.set_password_gen(2, T0 + 2);
            t.close_queries(|_| true, T0 + 2);
            t.install(est(peer(1), idx(1)), 1, Kind::Query, BACK)
                .unwrap();
            for i in 0..QUERY_SESSIONS_MAX as u64 {
                t.install(
                    est(peer(100 + i), idx(100 + i)),
                    2,
                    Kind::Query,
                    BACK + 1 + i,
                )
                .unwrap();
            }
        }
        assert!(!t.has_peer(peer(1)));
        let after = BACK + 100;
        assert_eq!(t.remembered_gen(peer(1), after), Some(1), "{at_the_change}");
        t.sync_members(|_| false, after);
        t.sync_members(|_| false, after + MEMBER_GRACE_MS);
        assert_eq!(t.remembered_gen(peer(1), after + MEMBER_GRACE_MS), None);
    }
}

#[test]
fn a_change_forgets_closed_generations_of_peers_that_left() {
    const CHANGE: u64 = T0 + 2 + MEMBER_GRACE_MS;
    let mut t = SessionTable::new();
    t.set_password_gen(1, T0);
    for n in 1..4 {
        put(&mut t, n, Kind::Member, T0);
    }
    t.close_where(T0 + 1, |_| true);
    t.sync_members(|p| p != peer(1), T0 + 2);
    t.set_password_gen(2, CHANGE);
    t.close_queries(|p| p == peer(2), CHANGE);
    assert_eq!(t.remembered_gen(peer(1), CHANGE), None);
    assert_eq!(t.remembered_gen(peer(2), CHANGE), Some(1));
    assert_eq!(t.remembered_gen(peer(3), CHANGE), Some(1));
}

#[test]
fn a_closed_members_old_generation_ends_once_it_has_left() {
    const GONE: u64 = T0 + 100_000;
    let mut t = SessionTable::new();
    t.set_password_gen(1, T0);
    for n in 1..3 {
        put(&mut t, n, Kind::Member, T0);
    }
    t.close_where(T0 + 1, |s| s.peer == peer(1));
    t.set_password_gen(2, T0 + 2);
    t.close_queries(|_| true, T0 + 2);
    t.sync_members(|_| false, T0 + 3);
    t.sync_members(|_| true, T0 + 2 + MEMBER_GRACE_MS);
    t.sync_members(|p| p == peer(1), GONE - 10_000);
    t.close_where(GONE - 5_000, |_| true);
    t.sync_members(|_| false, GONE);
    assert_eq!(t.remembered_gen(peer(2), GONE), Some(1));
    t.sync_members(|_| false, GONE - 10_000 + MEMBER_GRACE_MS);
    assert_eq!(t.remembered_gen(peer(2), GONE + MEMBER_GRACE_MS), None);
    t.sync_members(|_| false, GONE + MEMBER_GRACE_MS - 1);
    assert_eq!(t.remembered_gen(peer(1), GONE + MEMBER_GRACE_MS), Some(1));
    t.sync_members(|_| false, GONE + MEMBER_GRACE_MS);
    assert_eq!(t.remembered_gen(peer(1), GONE + MEMBER_GRACE_MS), None);
    let late = t.install(est(peer(1), idx(9)), 1, Kind::Query, GONE + MEMBER_GRACE_MS);
    assert_eq!(late, Err(InstallError::OldPassword));
}

#[test]
fn a_query_under_the_previous_password_ends_unless_it_joins() {
    let mut t = SessionTable::new();
    t.set_password_gen(1, T0);
    for n in 1..3 {
        put(&mut t, n, Kind::Member, T0);
    }
    t.close_where(T0 + 1, |_| true);
    t.set_password_gen(2, T0 + 2);
    for n in 1..3 {
        t.install(est(peer(n), idx(10 + n)), 1, Kind::Query, T0 + 3)
            .unwrap();
    }
    t.sync_members(|_| false, T0 + 4);
    t.sync_members(|p| p == peer(2), T0 + 3 + MEMBER_GRACE_MS);
    assert!(t.has_peer(peer(1)));
    t.sync_members(|p| p == peer(2), T0 + 4 + MEMBER_GRACE_MS);
    assert!(!t.has_peer(peer(1)));
    assert_eq!(t.remembered_gen(peer(1), T0 + 5 + MEMBER_GRACE_MS), None);
    assert_eq!(
        t.live_for(peer(2)).map(|(_, s)| s.kind()),
        Some(Kind::Member)
    );
}

#[test]
fn closed_memory_bounded() {
    let mut t = SessionTable::new();
    let n = CLOSED_MAX as u64 + 20;
    for i in 0..n {
        t.install(est(peer(i), idx(i)), i as u32, Kind::Member, T0 + i)
            .unwrap();
        t.close_where(T0 + i, |s| s.peer == peer(i));
    }
    let now = T0 + n;
    let remembered: Vec<u64> = (0..n)
        .filter(|i| t.remembered_gen(peer(*i), now).is_some())
        .collect();
    assert_eq!(remembered, (20..n).collect::<Vec<_>>());
    assert_eq!(t.remembered_gen(peer(n - 1), now), Some(n as u32 - 1));
}

#[test]
fn class_keys_are_wiped_on_drop() {
    fn wiped<T: zeroize::ZeroizeOnDrop>() {}
    wiped::<ClassKey>();
}

#[cfg(all(target_os = "linux", not(miri)))]
#[test]
fn a_closed_slot_holds_no_key() {
    use std::os::unix::fs::FileExt;
    fn keys_in(t: &SessionTable) -> usize {
        let mut b = vec![0; size_of_val(&t.slots)];
        let at = std::ptr::from_ref(&t.slots).addr() as u64;
        let mem = std::fs::File::open("/proc/self/mem").unwrap();
        mem.read_exact_at(&mut b, at).unwrap();
        (0xA1..=0xA4)
            .filter(|k| b.windows(16).any(|w| w == [*k; 16]))
            .count()
    }
    let holding = |kind| {
        let mut t = Box::new(SessionTable::new());
        let keys = [0xA1, 0xA2, 0xA3, 0xA4].map(|b| [b; 16]);
        let e = Established::for_test(peer(0), idx(0), !idx(0), keys);
        t.install(e, 1, kind, T0).unwrap();
        assert_eq!(keys_in(&t), 4);
        t
    };
    let mut t = holding(Kind::Member);
    t.close_where(T0 + 1, |_| true);
    assert_eq!(keys_in(&t), 0);
    let mut t = holding(Kind::Member);
    t.expire(T0 + SESSION_IDLE_MS + 1);
    assert_eq!(keys_in(&t), 0);
    let mut t = holding(Kind::Query);
    for i in 1..=QUERY_SESSIONS_MAX as u64 {
        put(&mut t, i, Kind::Query, T0 + i);
    }
    assert!(!present(&t, 0));
    assert_eq!(keys_in(&t), 0);
}

#[derive(Debug, Clone)]
enum Op {
    Install(u8, u32, bool, u32),
    ByIndex(u32),
    Commit(u8, u32, bool, u32),
    Expire(u32),
    Join(u8),
    Sync(u8, u32),
    Forget(u8),
    Send(u8, bool),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (any::<u8>(), 0u32..300, any::<bool>(), 0u32..70_000)
            .prop_map(|(p, i, q, dt)| Op::Install(p, i, q, dt)),
        (0u32..300).prop_map(Op::ByIndex),
        (any::<u8>(), any::<u32>(), any::<bool>(), 0u32..3000)
            .prop_map(|(s, c, d, dt)| Op::Commit(s, c, d, dt)),
        (0u32..700_000).prop_map(Op::Expire),
        any::<u8>().prop_map(Op::Join),
        (any::<u8>(), 0u32..40_000).prop_map(|(m, dt)| Op::Sync(m, dt)),
        any::<u8>().prop_map(Op::Forget),
        (any::<u8>(), any::<bool>()).prop_map(|(p, d)| Op::Send(p, d)),
    ]
}

proptest! {
    #[test]
    fn proptest_table_never_panics(ops in proptest::collection::vec(op(), 0..300)) {
        let mut t = SessionTable::new();
        let mut now = T0;
        for o in ops {
            let mut query_max = t.count(Kind::Query).max(QUERY_SESSIONS_MAX);
            match o {
                Op::Install(p, i, q, dt) => {
                    now += u64::from(dt);
                    let kind = if q { Kind::Query } else { Kind::Member };
                    let who = u64::from(p % 96);
                    let busy: Vec<_> = t.slots.iter().flatten()
                        .filter(|s| s.kind == Kind::Member && s.peer != who
                            && s.state == SessionState::Live
                            && now.saturating_sub(s.last()) < SESSION_EVICT_IDLE_MS)
                        .map(|s| s.idx_local).collect();
                    let was_retiring: Vec<_> = t.slots.iter().flatten()
                        .filter(|s| s.is_retiring()).map(|s| s.idx_local).collect();
                    let inbound = i % 2 == 1;
                    let spared = t.spared_queries(now);
                    let active: Vec<_> = t.slots.iter().enumerate()
                        .filter_map(|(i, s)| s.as_ref().filter(|s| s.peer != who
                            && spared[i]))
                        .map(|s| s.idx_local).collect();
                    let role = if inbound { Role::Responder } else { Role::Initiator };
                    let _ = t.install(Established { role, ..est(who, i) }, u32::from(p), kind, now);
                    if kind == Kind::Query {
                        prop_assert!(busy.iter().all(|i| t.by_index(*i).is_some()));
                        if inbound {
                            prop_assert!(active.iter().all(|i| t.by_index(*i).is_some()));
                        }
                    }
                    for s in t.slots.iter().flatten() {
                        if let SessionState::Retiring { until_ms } = s.state
                            && !was_retiring.contains(&s.idx_local)
                        {
                            prop_assert_eq!(until_ms, now + OLD_SESSION_GRACE_MS);
                        }
                    }
                }
                Op::ByIndex(i) => { let _ = t.by_index(i); }
                Op::Commit(s, c, d, dt) => {
                    now += u64::from(dt);
                    let class = if d { Class::Datagram } else { Class::Instant };
                    let r = SlotRef { slot: s, generation: u32::from(s) };
                    let _ = t.commit(r, class, c, now);
                    if let Some((r, _)) = t.by_index(u32::from(s)) {
                        let _ = t.commit(r, class, c, now);
                    }
                }
                Op::Expire(dt) => { now += u64::from(dt); t.expire(now); }
                Op::Join(p) => t.note_join(u64::from(p % 96)),
                Op::Sync(m, dt) => {
                    now += u64::from(dt);
                    let m = u64::from(m % 8);
                    t.sync_members(|p| p % 8 == m, now);
                    prop_assert!(t.slots.iter().flatten()
                        .all(|s| s.peer % 8 != m || s.kind == Kind::Member));
                    let demoted = t.slots.iter().flatten()
                        .filter(|s| s.kind == Kind::Query && s.recently_demoted(now)).count();
                    query_max = QUERY_SESSIONS_MAX.max(demoted);
                }
                Op::Forget(p) => t.forget_gen(u64::from(p % 96)),
                Op::Send(p, d) => {
                    if let Some((_, s)) = t.live_for(u64::from(p % 96)) {
                        let _ = s.next_counter(if d { Class::Datagram } else { Class::Instant });
                        let _ = s.needs_rekey();
                        s.note_send(now);
                    }
                    let _ = t.remembered_gen(u64::from(p % 96), now);
                }
            }
            prop_assert!(t.count(Kind::Query) <= query_max);
            let live: Vec<_> = t.slots.iter().flatten()
                .filter(|s| s.state == SessionState::Live).map(|s| s.peer).collect();
            let mut dedup = live.clone();
            dedup.sort_unstable();
            dedup.dedup();
            prop_assert_eq!(dedup.len(), live.len());
            let retiring: Vec<_> = t.slots.iter().flatten()
                .filter(|s| s.is_retiring()).map(|s| s.peer).collect();
            let mut dedup = retiring.clone();
            dedup.sort_unstable();
            dedup.dedup();
            prop_assert_eq!(dedup.len(), retiring.len());
            let graces_ok = t.slots.iter().flatten().all(|s| match s.state {
                SessionState::Retiring { until_ms } => until_ms <= now + OLD_SESSION_GRACE_MS,
                SessionState::Live => true,
            });
            prop_assert!(graces_ok);
            let mut ids: Vec<_> = t.slots.iter().flatten().map(|s| s.idx_local).collect();
            prop_assert!(ids.iter().all(|i| *i != 0));
            ids.sort_unstable();
            let n = ids.len();
            ids.dedup();
            prop_assert_eq!(ids.len(), n);
        }
    }
}
