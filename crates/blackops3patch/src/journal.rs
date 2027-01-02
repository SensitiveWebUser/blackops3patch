// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const NOTE: &str = "NOTE";
pub const PEER: &str = "PEER";
pub const LOBBY: &str = "LOBBY";
pub const MATCH: &str = "MATCH";
pub const REFUSED: &str = "REFUSED";
pub const BLOCKED: &str = "BLOCKED";
pub const FIXED: &str = "FIXED";
pub const WOULD_BLOCK: &str = "WOULD BLOCK";
pub const WOULD_FIX: &str = "WOULD FIX";
pub const SEEN: &str = "SEEN";

pub type Line = (&'static str, String);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Host {
    #[default]
    None,
    Us,
    Server,
    Player(u64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub in_menus: bool,
    pub host: Host,
    pub players: Vec<u64>,
}

#[derive(Debug, Default)]
pub struct Timeline {
    host: Host,
    players: Vec<(u64, String)>,
    pending: Option<(Host, Vec<u64>)>,
    menus: Option<bool>,
    left_menus: Option<(u64, u64)>,
}

fn duration(ms: u64) -> String {
    match ms / 1000 {
        s @ 0..60 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}

impl Timeline {
    pub const fn new() -> Self {
        Self {
            host: Host::None,
            players: Vec::new(),
            pending: None,
            menus: None,
            left_menus: None,
        }
    }

    /// Whether the menus came back, which ends a match. `look` leaves out players on this PC;
    /// `acted` is the running count of inputs the patch blocked, fixed or recovered from.
    pub fn observe(
        &mut self,
        look: Look,
        now_ms: u64,
        acted: u64,
        name: impl Fn(u64) -> String,
        out: &mut Vec<Line>,
    ) -> bool {
        self.lobby(look.host, look.players, name, out);
        let before = self.menus.replace(look.in_menus);
        match (before, look.in_menus) {
            (Some(true), false) => {
                self.left_menus = Some((now_ms, acted));
                out.push((MATCH, String::from("left the menus")));
                false
            }
            (Some(false), true) => {
                if let Some((at, then)) = self.left_menus.take() {
                    let stopped = match acted.saturating_sub(then) {
                        0 => String::from("nothing bad stopped"),
                        1 => String::from("1 bad input stopped"),
                        n => format!("{n} bad inputs stopped"),
                    };
                    let time = duration(now_ms.saturating_sub(at));
                    let line = format!("back at the menus after {time}, {stopped}");
                    out.push((MATCH, line));
                }
                true
            }
            _ => false,
        }
    }

    /// Reports a change only once two looks in a row agree.
    fn lobby(
        &mut self,
        host: Host,
        players: Vec<u64>,
        name: impl Fn(u64) -> String,
        out: &mut Vec<Line>,
    ) {
        let seen = (host, players);
        if self.pending.as_ref() != Some(&seen) {
            self.pending = Some(seen);
            return;
        }
        let (host, players) = seen;
        if players.is_empty() {
            if !self.players.is_empty() {
                out.push((LOBBY, String::from("no other players any more")));
            }
            self.players.clear();
            self.host = Host::None;
            return;
        }
        for id in &players {
            if !self.players.iter().any(|(p, _)| p == id) {
                let who = name(*id);
                out.push((LOBBY, format!("{who} joined")));
                self.players.push((*id, who));
            }
        }
        self.players.retain(|(id, who)| {
            let here = players.contains(id);
            if !here {
                out.push((LOBBY, format!("{who} left")));
            }
            here
        });
        if host == Host::None || host == self.host {
            return;
        }
        self.host = host;
        let line = match host {
            Host::Us => String::from("you are the host"),
            Host::Server => String::from("a dedicated server is the host"),
            Host::Player(id) => {
                let known = self.players.iter().find(|(p, _)| *p == id);
                let who = known.map_or_else(|| name(id), |(_, who)| who.clone());
                format!("{who} is the host")
            }
            Host::None => return,
        };
        out.push((LOBBY, line));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub auth_ready: bool,
    pub player: bool,
    pub busy: bool,
    pub friends: Option<usize>,
}

impl Refusal {
    pub fn why(self) -> &'static str {
        if !self.auth_ready {
            "the patch is not ready to check players"
        } else if !self.player {
            "not a player account"
        } else if self.busy {
            "a list was busy, so they could not be checked"
        } else {
            match self.friends {
                None => "your Steam friends list has not been read yet",
                Some(0) => "your Steam friends list is empty",
                Some(_) => "not your friend, and nobody in the lobby brought them",
            }
        }
    }
}

#[derive(Debug, Default)]
pub struct Pace {
    next_ms: core::sync::atomic::AtomicU64,
    skipped: core::sync::atomic::AtomicU32,
}

impl Pace {
    pub const PERIOD_MS: u64 = 1_000;

    pub const fn new() -> Self {
        Self {
            next_ms: core::sync::atomic::AtomicU64::new(0),
            skipped: core::sync::atomic::AtomicU32::new(0),
        }
    }

    /// How many were skipped since the last line, when this one may be written.
    pub fn admit(&self, now_ms: u64) -> Option<u32> {
        use core::sync::atomic::Ordering::Relaxed;
        if crate::protections::claim_period(&self.next_ms, now_ms, Self::PERIOD_MS) {
            return Some(self.skipped.swap(0, Relaxed));
        }
        crate::protections::activity::bump(&self.skipped);
        None
    }
}

pub fn more(skipped: u32) -> String {
    match skipped {
        0 => String::new(),
        n => format!(", {n} more not shown"),
    }
}

pub struct Refused {
    id: &'static str,
    word: &'static str,
    pace: Pace,
}

impl Refused {
    pub const fn new(id: &'static str, word: &'static str) -> Self {
        Self {
            id,
            word,
            pace: Pace::new(),
        }
    }

    pub fn admit(&self, now_ms: u64) -> Option<u32> {
        self.pace.admit(now_ms)
    }

    pub fn line(&self, who: &str, blocked: bool, why: &str, skipped: u32) -> Line {
        let (id, more) = (self.id, more(skipped));
        if blocked {
            (REFUSED, format!("{who}: {why} ({id}{more})"))
        } else {
            let word = self.word;
            (
                WOULD_BLOCK,
                format!("{word} from {who}: {why} ({id}{more})"),
            )
        }
    }
}

#[cfg(windows)]
pub mod live {
    use super::*;
    use crate::net::auth::{datagram, story};
    use crate::net::live as game;
    use crate::protections::activity;
    use crate::state::locked;
    use std::sync::Mutex;

    static TIMELINE: Mutex<Timeline> = Mutex::new(Timeline::new());
    pub static CONNECTIONS: Refused = Refused::new("NET-057", "connection");
    static COMMANDS: Refused = Refused::new("NET-045", "server command");

    /// Writes the lobby and match lines that changed. Call about once a second.
    pub fn tick() {
        let timeline = || locked(&TIMELINE);
        if !logging::enabled() {
            *timeline() = Timeline::new();
            return;
        }
        let locals = game::local_xuids();
        let host = datagram::live::hosts()
            .into_iter()
            .rev()
            .find(|h| *h != 0)
            .map_or(Host::None, |h| {
                if locals.contains(&h) {
                    Host::Us
                } else if crate::net::steam_id::is_game_server_id(h) {
                    Host::Server
                } else {
                    Host::Player(h)
                }
            });
        let look = Look {
            in_menus: crate::steam::in_menus(),
            host,
            players: datagram::live::players(&locals),
        };
        let mut lines = Vec::new();
        let name = |id| {
            let friend = if crate::steam::is_listed_friend(id) {
                ", a friend"
            } else {
                ""
            };
            format!("{}{friend}", story::nick_for(id))
        };
        let (now, acted) = (game::now_ms(), activity::acted_total());
        let ended = timeline().observe(look, now, acted, name, &mut lines);
        for (tag, line) in &lines {
            logging::detail_event(tag, format_args!("{line}"));
        }
        if ended {
            activity::release_quiet();
        }
    }

    pub fn refused_command(sender: u64) {
        let who = || story::nick_for(sender).to_string();
        refused(
            &COMMANDS,
            who,
            true,
            || "a server command inside another message",
        );
    }

    /// Keeps the line for a crash entry and logs it: at most one a second per kind. `who` and `why`
    /// are called only then.
    pub fn refused<W: AsRef<str>>(
        kind: &Refused,
        who: impl FnOnce() -> String,
        blocked: bool,
        why: impl FnOnce() -> W,
    ) {
        let Some(skipped) = kind.admit(game::now_ms()) else {
            return;
        };
        let (tag, line) = kind.line(&who(), blocked, why().as_ref(), skipped);
        logging::detail_event(tag, format_args!("{line}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(in_menus: bool, host: Host, players: &[u64]) -> Look {
        Look {
            in_menus,
            host,
            players: players.to_vec(),
        }
    }

    fn run(t: &mut Timeline, l: &Look, now: u64, acted: u64) -> (Vec<String>, bool) {
        let mut out = Vec::new();
        let ended = t.observe(l.clone(), now, acted, |id| format!("peer {id}"), &mut out);
        let lines = out.into_iter().map(|(t, l)| format!("{t} {l}")).collect();
        (lines, ended)
    }

    fn settle(t: &mut Timeline, l: &Look) -> Vec<String> {
        assert!(run(t, l, 0, 0).0.is_empty());
        run(t, l, 0, 0).0
    }

    #[test]
    fn a_lobby_change_is_told_once_two_looks_agree() {
        let mut t = Timeline::new();
        let two = look(true, Host::Player(1), &[1, 2]);
        assert_eq!(
            settle(&mut t, &two),
            [
                "LOBBY peer 1 joined",
                "LOBBY peer 2 joined",
                "LOBBY peer 1 is the host"
            ]
        );
        assert!(run(&mut t, &two, 0, 0).0.is_empty());
        run(&mut t, &look(true, Host::Player(1), &[1, 0xBAD]), 0, 0);
        assert!(settle(&mut t, &two).is_empty(), "a torn look says nothing");
        assert_eq!(
            settle(&mut t, &look(true, Host::Us, &[2])),
            ["LOBBY peer 1 left", "LOBBY you are the host"]
        );
        assert_eq!(
            settle(&mut t, &look(true, Host::Us, &[])),
            ["LOBBY no other players any more"]
        );
    }

    #[test]
    fn a_lobby_between_two_hosts_names_nobody() {
        let mut t = Timeline::new();
        settle(&mut t, &look(false, Host::Player(1), &[1, 2]));
        assert_eq!(
            settle(&mut t, &look(false, Host::None, &[2])),
            ["LOBBY peer 1 left"]
        );
        assert_eq!(
            settle(&mut t, &look(false, Host::Player(2), &[2])),
            ["LOBBY peer 2 is the host"]
        );
        assert_eq!(
            settle(&mut t, &look(false, Host::Server, &[2])),
            ["LOBBY a dedicated server is the host"]
        );
    }

    #[test]
    fn a_player_leaves_under_the_name_they_joined_with() {
        let mut t = Timeline::new();
        settle(&mut t, &look(true, Host::Us, &[1, 2]));
        let mut out = Vec::new();
        for _ in 0..2 {
            let alone = look(true, Host::Us, &[2]);
            t.observe(alone, 0, 0, |_| String::from("peer 170"), &mut out);
        }
        assert_eq!(out, [(LOBBY, String::from("peer 1 left"))]);
    }

    #[test]
    fn a_match_ends_with_its_length_and_what_was_stopped() {
        let mut t = Timeline::new();
        let at = |in_menus| look(in_menus, Host::None, &[]);
        assert!(run(&mut t, &at(true), 0, 3).0.is_empty());
        assert_eq!(
            run(&mut t, &at(false), 10_000, 5),
            (vec![String::from("MATCH left the menus")], false)
        );
        assert_eq!(
            run(&mut t, &at(true), 10_000 + 27 * 60_000, 19),
            (
                vec![String::from(
                    "MATCH back at the menus after 27 min, 14 bad inputs stopped"
                )],
                true
            )
        );
    }

    #[test]
    fn a_quiet_match_says_so() {
        for (acted, want) in [(5, "nothing bad stopped"), (6, "1 bad input stopped")] {
            let mut t = Timeline::new();
            run(&mut t, &look(true, Host::None, &[]), 0, 5);
            run(&mut t, &look(false, Host::None, &[]), 0, 5);
            let (lines, _) = run(&mut t, &look(true, Host::None, &[]), 76_000, acted);
            assert_eq!(
                lines,
                [format!("MATCH back at the menus after 1 min, {want}")]
            );
        }
    }

    #[test]
    fn the_first_menu_of_a_start_is_no_match_but_still_ends_a_wait() {
        let mut t = Timeline::new();
        assert!(
            run(&mut t, &look(false, Host::None, &[]), 0, 0)
                .0
                .is_empty()
        );
        assert_eq!(
            run(&mut t, &look(true, Host::None, &[]), 5, 0),
            (vec![], true)
        );
    }

    #[test]
    fn a_refusal_names_its_protection_and_keeps_its_own_pace() {
        let commands = Refused::new("NET-045", "server command");
        let connections = Refused::new("NET-057", "connection");
        let line = |k: &Refused, blocked, skipped| k.line("peer 6", blocked, "not known", skipped);
        assert_eq!(
            line(&commands, true, 0),
            (REFUSED, String::from("peer 6: not known (NET-045)"))
        );
        assert_eq!(
            line(&commands, false, 0),
            (
                WOULD_BLOCK,
                String::from("server command from peer 6: not known (NET-045)")
            )
        );
        assert_eq!(
            line(&connections, false, 3).1,
            "connection from peer 6: not known (NET-057, 3 more not shown)"
        );
        assert_eq!(commands.admit(5_000), Some(0));
        assert_eq!(commands.admit(5_001), None);
        assert_eq!(connections.admit(5_001), Some(0));
    }

    #[test]
    fn a_refusal_tells_an_empty_friends_list_from_a_stranger() {
        let stranger = Refusal {
            auth_ready: true,
            player: true,
            busy: false,
            friends: Some(12),
        };
        let not_ready = "the patch is not ready to check players";
        let busy = "a list was busy, so they could not be checked";
        let cases = [
            (
                stranger,
                "not your friend, and nobody in the lobby brought them",
            ),
            (
                Refusal {
                    friends: Some(0),
                    ..stranger
                },
                "your Steam friends list is empty",
            ),
            (
                Refusal {
                    friends: None,
                    ..stranger
                },
                "your Steam friends list has not been read yet",
            ),
            (
                Refusal {
                    busy: true,
                    ..stranger
                },
                busy,
            ),
            (
                Refusal {
                    busy: true,
                    friends: Some(0),
                    ..stranger
                },
                busy,
            ),
            (
                Refusal {
                    player: false,
                    ..stranger
                },
                "not a player account",
            ),
            (
                Refusal {
                    auth_ready: false,
                    ..stranger
                },
                not_ready,
            ),
            (
                Refusal {
                    auth_ready: false,
                    player: false,
                    busy: true,
                    ..stranger
                },
                not_ready,
            ),
        ];
        for (refusal, want) in cases {
            assert_eq!(refusal.why(), want, "{refusal:?}");
        }
    }

    #[test]
    fn a_flood_gets_one_line_a_second_with_the_rest_counted() {
        let p = Pace::new();
        assert_eq!(p.admit(5_000), Some(0));
        assert_eq!(p.admit(5_001), None);
        assert_eq!(p.admit(5_999), None);
        assert_eq!(p.admit(6_000), Some(2));
    }
}
