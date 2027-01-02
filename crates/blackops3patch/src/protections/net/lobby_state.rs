// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::lobby_inspect::{self, InspectFail, counted_list, next_element};
use crate::net::packager::{Packager, walk};
use crate::protections::sites::LobbyMsgInput;
use crate::protections::{Evidence, Protection, Switch, registry};
use game_data::layout::{Field, LOBBY_CLIENT_SLOTS, lobby_state as ls};
use game_data::netproto::{MAIN_MODE_CAMPAIGN, lobby_mode, msg_type};

#[cfg(test)]
pub(super) const HEADER_CALLS: usize = 19;

/// An oversized count is named even when its own read refused it.
fn lobby_state(p: &mut (impl Packager + ?Sized)) -> Result<(), InspectFail> {
    let header = walk(p, 0, ls::HEADER);
    let _ = p.array_start(c"clientlist");
    let count = p.i32_at(ls::CLIENT_COUNT);
    if count > ls::MAX_CLIENTS {
        return Err(InspectFail::OversizedMembers);
    }
    require(header)?;
    let count = usize::try_from(count).unwrap_or(0);
    counted_list(p, count, ls::CLIENTS, ls::CLIENT_STRIDE, ls::CLIENT)?;
    if !walk(p, 0, ls::MIGRATION) {
        return Err(InspectFail::BadPacket);
    }
    let _ = p.array_start(c"nomineelist");
    let mut n = 0usize;
    while p.element(n < ls::MAX_NOMINEES) {
        if n >= ls::MAX_NOMINEES {
            return Err(InspectFail::NomineeOverflow);
        }
        let base = ls::NOMINEES.wrapping_add(n.wrapping_mul(ls::NOMINEE_STRIDE));
        if !walk(p, base, ls::NOMINEE) {
            return Err(InspectFail::BadMember);
        }
        n = n.wrapping_add(1);
    }
    Ok(())
}

/// Reads `head`, which holds the count, and the votes. The count must be compared unsigned: a
/// negative one is refused. An oversized count is named even when its own read refused it.
fn votes(p: &mut (impl Packager + ?Sized), head: &[Field]) -> Result<(), InspectFail> {
    let read = walk(p, 0, head);
    let _ = p.array_start(c"votes");
    let count = p.i32_at(ls::VOTE_COUNT).cast_unsigned();
    if count > ls::MAX_VOTES {
        return Err(InspectFail::OversizedVotes);
    }
    require(read)?;
    let count = usize::try_from(count).unwrap_or(0);
    counted_list(p, count, ls::VOTES, ls::VOTE_STRIDE, ls::VOTE)
}

#[derive(Clone, Copy)]
enum Clients18 {
    Lobby,
    Custom,
    Arena,
}

/// Reads at most 18 clients. A `clvotecount` above [`ls::MAX_CLIENT_VOTES`] must be refused.
fn clients18(p: &mut (impl Packager + ?Sized), kind: Clients18) -> Result<(), InspectFail> {
    let (head, voted) = match kind {
        Clients18::Lobby => (ls::CLIENT18_LOBBY, false),
        Clients18::Custom => (ls::CLIENT18_CUSTOM_HEAD, true),
        Clients18::Arena => (ls::CLIENT18_ARENA_HEAD, true),
    };
    let _ = p.array_start(c"clientlist");
    let mut more = p.element(true);
    let mut i = 0usize;
    while more {
        let b = ls::CLIENTS18.wrapping_add(i.wrapping_mul(ls::CLIENT18_STRIDE));
        if !walk(p, b, head) {
            return Err(InspectFail::BadMember);
        }
        if voted {
            let votes_at = b.wrapping_add(ls::CLIENT18_VOTE_COUNT);
            if p.i32_at(votes_at).cast_unsigned() > ls::MAX_CLIENT_VOTES {
                return Err(InspectFail::ClientVoteCount);
            }
            if !walk(p, b, ls::CLIENT18_TAIL) {
                return Err(InspectFail::BadMember);
            }
        }
        i = i.wrapping_add(1);
        more = next_element(p, i < LOBBY_CLIENT_SLOTS, false)?;
    }
    Ok(())
}

fn require(ok: bool) -> Result<(), InspectFail> {
    if ok {
        Ok(())
    } else {
        Err(InspectFail::BadPacket)
    }
}

fn lobby_state_game(p: &mut (impl Packager + ?Sized)) -> Result<(), InspectFail> {
    require(walk(p, 0, ls::GAME_HEADER))?;
    if p.i32_at(ls::MAIN_MODE) == MAIN_MODE_CAMPAIGN {
        require(walk(p, 0, ls::CAMPAIGN))?;
    }
    match p.i32_at(ls::LOBBY_MODE) {
        lobby_mode::LOBBY => {
            clients18(p, Clients18::Lobby)?;
            require(walk(p, 0, ls::PLIST) && walk(p, 0, ls::PLIST_NAV))
        }
        lobby_mode::CUSTOM => {
            votes(p, ls::VOTE_COUNT_FIELD)?;
            clients18(p, Clients18::Custom)?;
            require(walk(p, 0, ls::SETTINGS_SIZE_FIELD))?;
            let size = p.i32_at(ls::SETTINGS_SIZE);
            if size > 0 {
                require(size <= ls::SETTINGS_MAX && p.glob(c"settings", ls::SETTINGS, size))?;
            }
            require(walk(p, 0, ls::CUSTOM_TAIL) && walk(p, 0, ls::PLIST))
        }
        lobby_mode::THEATER => require(walk(p, 0, ls::THEATER)),
        lobby_mode::ARENA => {
            votes(p, ls::ARENA_HEAD)?;
            clients18(p, Clients18::Arena)?;
            require(walk(p, 0, ls::PLIST))
        }
        _ => Ok(()),
    }
}

pub fn package_inspect(p: &mut (impl Packager + ?Sized), msg_type: i32) -> Option<InspectFail> {
    let r = lobby_state(p).and_then(|()| match msg_type {
        msg_type::LOBBY_STATE_GAME => lobby_state_game(p),
        _ => {
            if p.i32_at(ls::LOBBY_MODE) == lobby_mode::ARENA && !walk(p, 0, ls::TYPE2_TRAILER) {
                Err(InspectFail::BadTrailer)
            } else {
                Ok(())
            }
        }
    });
    r.err()
}

input_class! {
    pub enum LobbyStateClass {
        OversizedClients => "lobby-state-oversized-clients",
        OversizedVotes => "lobby-state-oversized-votes",
        ElementCountMismatch => "lobby-state-element-count-mismatch",
        ShortList => "lobby-state-short-list",
        NomineeOverflow => "lobby-state-nominee-overflow",
        Malformed => "lobby-state-malformed",
        ClientVoteCount => "lobby-state-client-vote-count",
        Unavailable = lobby_inspect::UNAVAILABLE_CODE => lobby_inspect::UNAVAILABLE_NAME,
    }
}

impl From<InspectFail> for LobbyStateClass {
    fn from(f: InspectFail) -> Self {
        match f {
            InspectFail::OversizedMembers => LobbyStateClass::OversizedClients,
            InspectFail::OversizedVotes => LobbyStateClass::OversizedVotes,
            InspectFail::ElementWithoutMembers | InspectFail::ElementOverflow => {
                LobbyStateClass::ElementCountMismatch
            }
            InspectFail::NomineeOverflow => LobbyStateClass::NomineeOverflow,
            InspectFail::ShortList => LobbyStateClass::ShortList,
            InspectFail::BadPacket | InspectFail::BadMember | InspectFail::BadTrailer => {
                LobbyStateClass::Malformed
            }
            InspectFail::ClientVoteCount => LobbyStateClass::ClientVoteCount,
            InspectFail::Unavailable => LobbyStateClass::Unavailable,
        }
    }
}

fn evidence(input: &LobbyMsgInput<'_>, own: i32) -> Option<Evidence<LobbyStateClass>> {
    lobby_inspect::inspect_input(input, own).map(|f| Evidence::of(f.into()))
}

pub struct LobbyState;

impl Protection for LobbyState {
    const ID: &'static str = "NET-037";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = LobbyStateClass;

    fn switch() -> &'static Switch {
        &registry::NET_037
    }

    // NET-037: Lobby-state messages with oversized or inconsistent lists.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<LobbyStateClass>> {
        evidence(input, msg_type::LOBBY_STATE)
    }
}

pub struct LobbyStateGame;

impl Protection for LobbyStateGame {
    const ID: &'static str = "NET-038";
    type Input<'a> = LobbyMsgInput<'a>;
    type Class = LobbyStateClass;

    fn switch() -> &'static Switch {
        &registry::NET_038
    }

    // NET-038: Lobby-game-state messages with oversized or inconsistent lists.
    fn inspect(input: &LobbyMsgInput<'_>) -> Option<Evidence<LobbyStateClass>> {
        evidence(input, msg_type::LOBBY_STATE_GAME)
    }
}

#[cfg(test)]
mod tests {
    use super::super::lobby_inspect::scripted::{ScriptedPackager, field_end};
    use super::*;
    use core::cell::RefCell;
    use game_data::layout::lobby_state::*;
    use proptest::prelude::*;

    const CLIENT_CALLS: usize = 14;
    const GAME_HEADER_CALLS: usize = 11;
    const VOTE_FIELDS: usize = 6;

    #[derive(Clone)]
    struct Msg {
        clientcount: i32,
        clients: usize,
        nominees: usize,
        lobbymode: i32,
        mainmode: i32,
        votecount: i32,
        votes: usize,
        clients18: usize,
        settingssize: i32,
        clvotecounts: Vec<(usize, i32)>,
    }

    impl Msg {
        fn new() -> Self {
            Self {
                clientcount: 0,
                clients: 0,
                nominees: 0,
                lobbymode: 0,
                mainmode: 1,
                votecount: 0,
                votes: 0,
                clients18: 18,
                settingssize: 0,
                clvotecounts: Vec::new(),
            }
        }
        fn full() -> Self {
            Self {
                clientcount: 18,
                clients: 18,
                nominees: 18,
                ..Self::new()
            }
        }

        fn list(r: &mut Vec<bool>, n: usize, fields: usize) {
            r.push(n > 0);
            for k in 0..n {
                r.extend(core::iter::repeat_n(true, fields));
                r.push(k + 1 < n);
            }
        }

        fn lobby_state(&self, r: &mut Vec<bool>) {
            r.extend([true; HEADER_CALLS]);
            Self::list(r, self.clients, CLIENT_CALLS);
            r.extend([true; 2]);
            Self::list(r, self.nominees, 1);
        }

        fn answers(&self, msg_type: i32) -> Vec<bool> {
            let mut r = Vec::new();
            self.lobby_state(&mut r);
            if msg_type == msg_type::LOBBY_STATE {
                if self.lobbymode == 3 {
                    r.push(true);
                }
                return r;
            }
            r.extend([true; GAME_HEADER_CALLS]);
            if self.mainmode == 0 {
                r.extend([true; 2]);
            }
            match self.lobbymode {
                0 => {
                    Self::list(&mut r, self.clients18, 3);
                    r.extend([true; 6]);
                }
                1 => {
                    r.push(true);
                    Self::list(&mut r, self.votes, VOTE_FIELDS);
                    Self::list(&mut r, self.clients18, 6);
                    r.push(true);
                    if self.settingssize > 0 {
                        r.push(true);
                    }
                    r.extend([true; 6]);
                }
                2 => r.extend([true; 9]),
                3 => {
                    r.extend([true; 2]);
                    Self::list(&mut r, self.votes, VOTE_FIELDS);
                    Self::list(&mut r, self.clients18, 7);
                    r.extend([true; 3]);
                }
                _ => {}
            }
            r
        }

        fn packager(&self, answers: &[bool]) -> ScriptedPackager {
            let p = ScriptedPackager::new(answers)
                .with_int(CLIENT_COUNT, self.clientcount)
                .with_int(LOBBY_MODE, self.lobbymode)
                .with_int(MAIN_MODE, self.mainmode)
                .with_int(VOTE_COUNT, self.votecount)
                .with_int(SETTINGS_SIZE, self.settingssize);
            self.clvotecounts
                .iter()
                .fold(p, |p, &(k, v)| p.with_int(clvotecount_at(k), v))
        }

        fn run(&self, msg_type: i32) -> (Option<LobbyStateClass>, Vec<String>, bool) {
            let answers = self.answers(msg_type);
            let (got, log) = run_with(self.packager(&answers), msg_type);
            let calls = log.iter().filter(|l| !l.starts_with("array")).count();
            (got, log, calls == answers.len())
        }
    }

    fn clvotecount_at(k: usize) -> usize {
        CLIENTS18 + k * CLIENT18_STRIDE + CLIENT18_VOTE_COUNT
    }

    fn run_with(p: ScriptedPackager, msg_type: i32) -> (Option<LobbyStateClass>, Vec<String>) {
        let (got, log) = if msg_type == msg_type::LOBBY_STATE {
            p.asked(msg_type, LobbyState::inspect)
        } else {
            p.asked(msg_type, LobbyStateGame::inspect)
        };
        let got = got.map(|e| {
            assert_eq!(e.value, None);
            e.class
        });
        (got, log)
    }

    const BOTH: [i32; 2] = [msg_type::LOBBY_STATE, msg_type::LOBBY_STATE_GAME];

    #[test]
    fn lobby_state_accepts_max_legal_18_members() {
        for lobbymode in [0, 3] {
            let m = Msg {
                lobbymode,
                ..Msg::full()
            };
            let (got, log, exact) = m.run(msg_type::LOBBY_STATE);
            assert_eq!(got, None, "lobbymode {lobbymode}");
            assert!(exact, "lobbymode {lobbymode}: {log:?}");
            assert_eq!(log.iter().filter(|l| l.starts_with("mutable")).count(), 18);
        }
        for (count, clients) in [(0, 0), (1, 1), (-5, 0)] {
            let m = Msg {
                clientcount: count,
                clients,
                ..Msg::new()
            };
            assert_eq!(m.run(msg_type::LOBBY_STATE).0, None, "{count}/{clients}");
        }
    }

    #[test]
    fn lobby_state_game_accepts_max_legal() {
        for lobbymode in [0, 1, 2, 3, 7, -1] {
            for mainmode in [0, 1] {
                let m = Msg {
                    lobbymode,
                    mainmode,
                    votecount: 216,
                    votes: 216,
                    settingssize: 0xC000,
                    ..Msg::full()
                };
                let (got, log, exact) = m.run(msg_type::LOBBY_STATE_GAME);
                assert_eq!(got, None, "lobbymode {lobbymode} mainmode {mainmode}");
                assert!(exact, "lobbymode {lobbymode} mainmode {mainmode}: {log:?}");
            }
        }
        for lobbymode in [0, 1, 3] {
            let m = Msg {
                lobbymode,
                clients18: 2,
                ..Msg::new()
            };
            let (got, _, exact) = m.run(msg_type::LOBBY_STATE_GAME);
            assert_eq!(got, None, "lobbymode {lobbymode}");
            assert!(exact, "lobbymode {lobbymode}");
        }
    }

    #[test]
    fn settings_size_follows_the_reader() {
        for size in [0, -1, i32::MIN, 1, 0xC000] {
            let m = Msg {
                lobbymode: 1,
                settingssize: size,
                ..Msg::new()
            };
            let (got, log, exact) = m.run(msg_type::LOBBY_STATE_GAME);
            assert_eq!(got, None, "{size}");
            assert!(exact, "{size}");
            let blob = log.iter().any(|l| l.contains(" settings 0x72dc"));
            assert_eq!(blob, size > 0, "{size}: {log:?}");
        }
        let m = Msg {
            lobbymode: 1,
            settingssize: 0xC001,
            ..Msg::new()
        };
        let (got, log, _) = m.run(msg_type::LOBBY_STATE_GAME);
        assert_eq!(got, Some(LobbyStateClass::Malformed));
        assert!(
            !log.iter().any(|l| l.contains(" settings 0x72dc")),
            "{log:?}"
        );
    }

    #[test]
    fn member_count_19_flagged() {
        for ty in BOTH {
            let m = Msg {
                clientcount: 19,
                clients: 19,
                ..Msg::new()
            };
            let (got, log, _) = m.run(ty);
            assert_eq!(got, Some(LobbyStateClass::OversizedClients), "{ty}");
            assert!(!log.iter().any(|l| l.starts_with("element")), "{ty}");
            let m = Msg {
                clientcount: i32::MAX,
                ..Msg::new()
            };
            assert_eq!(m.run(ty).0, Some(LobbyStateClass::OversizedClients));
        }
    }

    #[test]
    fn vote_count_217_flagged() {
        for lobbymode in [1, 3] {
            for votecount in [217, -1, i32::MIN] {
                let m = Msg {
                    lobbymode,
                    votecount,
                    ..Msg::new()
                };
                let (got, log, _) = m.run(msg_type::LOBBY_STATE_GAME);
                assert_eq!(
                    got,
                    Some(LobbyStateClass::OversizedVotes),
                    "mode {lobbymode} count {votecount}"
                );
                assert_eq!(log.last().map(String::as_str), Some("array votes"));
            }
        }
    }

    #[test]
    fn an_oversized_count_its_own_read_refuses_is_named() {
        use crate::net::scripted::behind_field_checks;
        let run = |values: &[(usize, i32)], ty| {
            let mut p = behind_field_checks(values, &crate::protections::CountOnly);
            package_inspect(&mut p, ty)
        };
        for ty in BOTH {
            let got = run(&[(CLIENT_COUNT, 19)], ty);
            assert_eq!(got, Some(InspectFail::OversizedMembers), "{ty}");
        }
        for mode in [lobby_mode::CUSTOM, lobby_mode::ARENA] {
            let votes = |n| {
                let values = [(LOBBY_MODE, mode), (VOTE_COUNT, n)];
                run(&values, msg_type::LOBBY_STATE_GAME)
            };
            assert_eq!(votes(216), None, "mode {mode}");
            assert_eq!(votes(217), Some(InspectFail::OversizedVotes), "mode {mode}");
        }
    }

    #[test]
    fn twelve_votes_per_client_pass() {
        for lobbymode in [1, 3] {
            let m = Msg {
                lobbymode,
                votecount: 216,
                votes: 216,
                clvotecounts: (0..18).map(|k| (k, 12)).collect(),
                ..Msg::full()
            };
            let (got, log, exact) = m.run(msg_type::LOBBY_STATE_GAME);
            assert_eq!(got, None, "mode {lobbymode}");
            assert!(exact, "mode {lobbymode}: {log:?}");
        }
    }

    #[test]
    fn client_vote_count_above_12_flagged() {
        for lobbymode in [1, 3] {
            for (k, v) in [(0, 13), (17, 13), (5, -1), (9, i32::MAX), (3, i32::MIN)] {
                let m = Msg {
                    lobbymode,
                    clvotecounts: vec![(k, v)],
                    ..Msg::new()
                };
                let (got, log, _) = m.run(msg_type::LOBBY_STATE_GAME);
                assert_eq!(
                    got,
                    Some(LobbyStateClass::ClientVoteCount),
                    "mode {lobbymode} client {k} count {v}"
                );
                let last = format!("uint clvotecount {:#x}", clvotecount_at(k));
                assert_eq!(log.last(), Some(&last));
            }
        }
        let m = Msg {
            lobbymode: 0,
            clvotecounts: vec![(0, 13)],
            ..Msg::new()
        };
        assert_eq!(m.run(msg_type::LOBBY_STATE_GAME).0, None);
        assert_eq!(m.run(msg_type::LOBBY_STATE).0, None);
    }

    #[test]
    fn nominee_overflow_flagged() {
        for ty in BOTH {
            let m = Msg {
                nominees: 19,
                ..Msg::full()
            };
            let (got, log, _) = m.run(ty);
            assert_eq!(got, Some(LobbyStateClass::NomineeOverflow), "{ty}");
            let nominees = log
                .iter()
                .filter(|l| l.starts_with("xuid xuid 0x5"))
                .count();
            assert_eq!(nominees, 18, "{ty}");
        }
    }

    #[test]
    fn element_without_member_flagged() {
        for ty in BOTH {
            for count in [0, -1] {
                let m = Msg {
                    clientcount: count,
                    clients: 1,
                    ..Msg::new()
                };
                assert_eq!(
                    m.run(ty).0,
                    Some(LobbyStateClass::ElementCountMismatch),
                    "{ty}/{count}"
                );
            }
        }
        for lobbymode in [1, 3] {
            let m = Msg {
                lobbymode,
                votecount: 0,
                votes: 1,
                ..Msg::new()
            };
            assert_eq!(
                m.run(msg_type::LOBBY_STATE_GAME).0,
                Some(LobbyStateClass::ElementCountMismatch),
                "mode {lobbymode}"
            );
        }
    }

    #[test]
    fn element_past_the_count_flagged() {
        for ty in BOTH {
            let m = Msg {
                clientcount: 2,
                clients: 3,
                ..Msg::new()
            };
            assert_eq!(
                m.run(ty).0,
                Some(LobbyStateClass::ElementCountMismatch),
                "{ty}"
            );
        }
        for lobbymode in [0, 1, 3] {
            let m = Msg {
                lobbymode,
                clients18: 19,
                ..Msg::new()
            };
            assert_eq!(
                m.run(msg_type::LOBBY_STATE_GAME).0,
                Some(LobbyStateClass::ElementCountMismatch),
                "clients18, mode {lobbymode}"
            );
        }
        for lobbymode in [1, 3] {
            for (count, votes) in [(3, 4), (216, 217)] {
                let m = Msg {
                    lobbymode,
                    votecount: count,
                    votes,
                    ..Msg::new()
                };
                assert_eq!(
                    m.run(msg_type::LOBBY_STATE_GAME).0,
                    Some(LobbyStateClass::ElementCountMismatch),
                    "votes {count}/{votes}, mode {lobbymode}"
                );
            }
        }
    }

    #[test]
    fn short_client_list_flagged() {
        for ty in BOTH {
            for (count, clients) in [(5, 2), (5, 0), (18, 17)] {
                let m = Msg {
                    clientcount: count,
                    clients,
                    ..Msg::new()
                };
                assert_eq!(
                    m.run(ty).0,
                    Some(LobbyStateClass::ShortList),
                    "{ty}/{count}/{clients}"
                );
            }
        }
    }

    #[test]
    fn short_vote_list_flagged() {
        for lobbymode in [1, 3] {
            for (count, votes) in [(10, 3), (1, 0), (216, 215)] {
                let m = Msg {
                    lobbymode,
                    votecount: count,
                    votes,
                    ..Msg::new()
                };
                assert_eq!(
                    m.run(msg_type::LOBBY_STATE_GAME).0,
                    Some(LobbyStateClass::ShortList),
                    "votes {count}/{votes}, mode {lobbymode}"
                );
            }
        }
    }

    #[test]
    fn array_start_result_is_ignored_as_the_reader_does() {
        for ty in BOTH {
            let m = Msg {
                lobbymode: 1,
                votecount: 2,
                votes: 2,
                ..Msg::full()
            };
            let mut p = m.packager(&m.answers(ty));
            p.array_start_result = false;
            assert_eq!(run_with(p, ty).0, None, "{ty}");
        }
    }

    #[test]
    fn a_failed_field_is_malformed() {
        let cases = [
            (
                msg_type::LOBBY_STATE,
                Msg {
                    lobbymode: 3,
                    clientcount: 2,
                    clients: 2,
                    nominees: 2,
                    ..Msg::new()
                },
            ),
            (
                msg_type::LOBBY_STATE_GAME,
                Msg {
                    lobbymode: 1,
                    mainmode: 0,
                    clientcount: 1,
                    clients: 1,
                    nominees: 1,
                    votecount: 2,
                    votes: 2,
                    clients18: 2,
                    settingssize: 8,
                    clvotecounts: Vec::new(),
                },
            ),
        ];
        let mut extra = Vec::new();
        for lobbymode in [0, 2, 3] {
            extra.push((
                msg_type::LOBBY_STATE_GAME,
                Msg {
                    lobbymode,
                    votecount: 1,
                    votes: 1,
                    clients18: 1,
                    ..Msg::new()
                },
            ));
        }
        for (ty, m) in cases.into_iter().chain(extra) {
            let answers = m.answers(ty);
            let (_, log) = run_with(m.packager(&answers), ty);
            let calls: Vec<&String> = log.iter().filter(|l| !l.starts_with("array")).collect();
            assert_eq!(
                calls.len(),
                answers.len(),
                "type {ty}: the walk is the reader's"
            );
            for (at, call) in calls.iter().enumerate() {
                if call.starts_with("element") {
                    continue;
                }
                let mut r = answers.clone();
                r[at] = false;
                let (got, log) = run_with(m.packager(&r), ty);
                assert_eq!(
                    got,
                    Some(LobbyStateClass::Malformed),
                    "type {ty} mode {}: {call}",
                    m.lobbymode
                );
                let last = log.iter().rfind(|l| !l.starts_with("array"));
                assert_eq!(last, Some(*call), "type {ty} mode {}", m.lobbymode);
                assert_eq!(
                    log.iter().filter(|l| !l.starts_with("array")).count(),
                    at + 1
                );
            }
        }
    }

    const EXE_LOBBY_STATE_ORDER: &[&str] = &[
        "int statenum 0x0",
        "int networkmode 0x4",
        "int mainmode 0x8",
        "int partyprivacy 0xc",
        "int lobbytype 0x10",
        "int lobbymode 0x14",
        "int sessionstatus 0x18",
        "int uiscreen 0x1c",
        "uchar leaderactivity 0x20",
        "string/0x20 key 0x24",
        "xuid leader 0x48",
        "xuid platformsession 0x50",
        "int maxclients 0x58",
        "bool isadvertised 0x5c",
        "int clientcount 0x60",
        "string/0x40 sessionid 0x5320",
        "string/0x40 sessioninfo 0x5360",
        "string/0x20 ugcName 0x53a0",
        "uint ugcVersion 0x53c0",
        "array clientlist",
        "element true",
        "xuid xuid 0x68",
        "uchar clientNum 0x70",
        "string/0x20 gamertag 0x71",
        "bool isGuest 0x91",
        "u64 lobbyid 0x98",
        "int connectbit 0x4bc",
        "int score 0x4b8",
        "glob/0x25 address 0x4c1",
        "int qport 0xa0",
        "uchar band 0xa4",
        "uint netsrc 0x4e8",
        "uint joinorder 0x4ec",
        "uint dlcBits 0x4f0",
        "mutable clientinfo 0xa8",
        "element false",
        "uchar migratebits 0x5288",
        "int lasthosttimems 0x528c",
        "array nomineelist",
        "element true",
        "xuid xuid 0x5290",
        "element true",
        "int plistid 0x53c8",
    ];

    const EXE_GAME_HEADER: &[&str] = &[
        "int serverstatus 0x53c8",
        "int launchnonce 0x53cc",
        "u64 matchhashlow 0x53d0",
        "u64 matchhashhigh 0x53d8",
        "int status 0x5448",
        "int statusvalue 0x544c",
        "int gamemode 0x53e0",
        "string/0x20 gametype 0x53e4",
        "string/0x20 map 0x5404",
        "string/0x20 ugcName 0x5424",
        "uint ugcVersion 0x5444",
    ];
    const EXE_MAIN_MODE_0: &[&str] = &[
        "string/0x20 cpqueuedlevel 0x71f4",
        "bool movieskipped 0x7214",
    ];
    const EXE_VOTE: &[&str] = &[
        "array votes",
        "element true",
        "short itemtype 0x5460",
        "uint item 0x5464",
        "short itemgroup 0x5468",
        "short attachment 0x546c",
        "short votetype 0x5470",
        "xuid votexuid 0x5458",
        "element false",
    ];
    const EXE_PLIST: &[&str] = &[
        "int plistid 0x6f58",
        "int plistcurr 0x6f5c",
        "glob/0x8 plistentries 0x6f60",
    ];
    const EXE_MODE_0: &[&str] = &[
        "array clientlist",
        "element true",
        "int team 0x6f6c",
        "int mapvote 0x6f70",
        "bool readyup 0x6f74",
        "element true",
        "int plistid 0x6f58",
        "int plistcurr 0x6f5c",
        "glob/0x8 plistentries 0x6f60",
        "uchar plistnext 0x6f68",
        "uchar plistprev 0x6f69",
        "uchar plistprevcount 0x6f6a",
    ];
    const EXE_MODE_1_CLIENTS: &[&str] = &[
        "array clientlist",
        "element true",
        "int team 0x6f6c",
        "int pregamepos 0x6f7c",
        "int pregamestate 0x6f78",
        "uint clvotecount 0x6f84",
        "uint character 0x6f88",
        "uint loadout 0x6f8c",
        "element true",
        "int settingssize 0x72d8",
        "glob/0x4 settings 0x72dc",
        "int compstate 0x5450",
        "string/0x40 customname 0x7294",
        "bool customofficial 0x72d4",
    ];
    const EXE_MODE_2: &[&str] = &[
        "string/0x20 demoname 0x7215",
        "u64 fileid 0x7238",
        "int filesize 0x7240",
        "bool isuserfile 0x7244",
        "bool islivestream 0x7245",
        "int mainmode 0x7250",
        "string/0x20 demomode 0x7254",
        "string/0x20 filecategory 0x7274",
        "xuid authorxuid 0x7248",
    ];
    const EXE_MODE_3_CLIENTS: &[&str] = &[
        "array clientlist",
        "element true",
        "int team 0x6f6c",
        "int mapvote 0x6f70",
        "int pregamepos 0x6f7c",
        "int pregamestate 0x6f78",
        "uint clvotecount 0x6f84",
        "uint character 0x6f88",
        "uint loadout 0x6f8c",
        "element true",
    ];

    #[test]
    fn field_order_matches_exe_reader() {
        let m = Msg {
            clientcount: 1,
            clients: 1,
            nominees: 1,
            lobbymode: 3,
            ..Msg::new()
        };
        let (got, log, _) = m.run(msg_type::LOBBY_STATE);
        assert_eq!(got, None);
        assert_eq!(log, EXE_LOBBY_STATE_ORDER);

        let empty_state = EXE_LOBBY_STATE_ORDER
            .iter()
            .take(HEADER_CALLS + 1)
            .chain(&["element false", "uchar migratebits 0x5288"])
            .chain(&["int lasthosttimems 0x528c", "array nomineelist"])
            .chain(&["element true"]);
        let concat = |parts: &[&[&str]]| -> Vec<String> {
            empty_state
                .clone()
                .copied()
                .chain(parts.iter().flat_map(|p| p.iter().copied()))
                .map(str::to_owned)
                .collect()
        };
        let one = |lobbymode, mainmode, settingssize| Msg {
            lobbymode,
            mainmode,
            votecount: 1,
            votes: 1,
            clients18: 1,
            settingssize,
            ..Msg::new()
        };
        let mode_1_votes = ["int votecount 0x5454"];
        let mode_3_votes = ["int compstate 0x5450", "int votecount 0x5454"];
        let expected = [
            (
                one(0, 0, 0),
                concat(&[EXE_GAME_HEADER, EXE_MAIN_MODE_0, EXE_MODE_0]),
            ),
            (
                one(1, 1, 4),
                concat(&[
                    EXE_GAME_HEADER,
                    &mode_1_votes,
                    EXE_VOTE,
                    EXE_MODE_1_CLIENTS,
                    EXE_PLIST,
                ]),
            ),
            (one(2, 1, 0), concat(&[EXE_GAME_HEADER, EXE_MODE_2])),
            (
                one(3, 1, 0),
                concat(&[
                    EXE_GAME_HEADER,
                    &mode_3_votes,
                    EXE_VOTE,
                    EXE_MODE_3_CLIENTS,
                    EXE_PLIST,
                ]),
            ),
            (one(4, 1, 0), concat(&[EXE_GAME_HEADER])),
        ];
        for (m, want) in expected {
            let (got, log, _) = m.run(msg_type::LOBBY_STATE_GAME);
            assert_eq!(got, None, "mode {}", m.lobbymode);
            assert_eq!(log, want, "mode {}", m.lobbymode);
        }
    }

    #[test]
    fn every_slot_fits_the_lobby_state_game_struct() {
        let m = Msg {
            lobbymode: 1,
            votecount: 216,
            votes: 216,
            settingssize: 0xC000,
            ..Msg::full()
        };
        let (_, log, _) = m.run(msg_type::LOBBY_STATE_GAME);
        let max = log.iter().filter_map(|l| field_end(l)).max().unwrap();
        assert!(max <= game_data::layout::LOBBY_STATE_GAME_SIZE, "{max:#x}");
        assert_eq!(max, 0x72DC + 0xC000);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(1024))]
        #[test]
        fn lobby_state_inspect_never_panics(
            results in prop::collection::vec(
                prop_oneof![9999 => Just(true), 1 => Just(false)],
                0..4000,
            ),
            clientcount in prop_oneof![9 => 0..20i32, 1 => any::<i32>()],
            lobbymode in prop_oneof![9 => 0..4i32, 1 => any::<i32>()],
            mainmode in prop_oneof![Just(0), any::<i32>()],
            votecount in prop_oneof![4 => 0..220i32, 4 => 214..220i32, 1 => any::<i32>()],
            settingssize in prop_oneof![9 => 0..=SETTINGS_MAX, 1 => any::<i32>()],
            (slot, clvotecount) in (0..18usize, prop_oneof![9 => 0..14i32, 1 => any::<i32>()]),
            follow_elements in prop_oneof![0..40usize, Just(usize::MAX)],
            array_start in any::<bool>(),
            msg_type in prop_oneof![
                Just(msg_type::LOBBY_STATE),
                Just(msg_type::LOBBY_STATE_GAME),
                any::<i32>(),
            ],
        ) {
            let mut p = ScriptedPackager::new(&results)
                .with_int(CLIENT_COUNT, clientcount)
                .with_int(LOBBY_MODE, lobbymode)
                .with_int(MAIN_MODE, mainmode)
                .with_int(VOTE_COUNT, votecount)
                .with_int(SETTINGS_SIZE, settingssize)
                .with_int(clvotecount_at(slot), clvotecount);
            p.follow_elements = follow_elements;
            p.array_start_result = array_start;
            let cell = RefCell::new(p);
            let input = LobbyMsgInput { msg_type, packager: &cell };
            let a = LobbyState::inspect(&input);
            let b = LobbyStateGame::inspect(&input);
            if msg_type != msg_type::LOBBY_STATE {
                prop_assert!(a.is_none());
            }
            if msg_type != msg_type::LOBBY_STATE_GAME {
                prop_assert!(b.is_none());
            }
            let log = &cell.borrow().log;
            let count = |prefix: &str| log.iter().filter(|l| l.starts_with(prefix)).count();
            prop_assert!(count("mutable") <= 18);
            prop_assert!(count("xuid xuid 0x5") <= 18);
            prop_assert!(count("xuid votexuid") <= 216);
            prop_assert!(count("int team") <= 18);
        }
    }
}
