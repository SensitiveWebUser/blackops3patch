// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::net::auth::AuthMode;
use crate::net::steam_id::{is_game_server_id, is_individual_xuid};
use crate::protections::sites::ConnectionInput;
use crate::protections::{Decision, Mode};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PeerClass {
    Local,
    Friend,
    Member,
    Asked,
    Joining,
    Vouched,
    BoundServer,
    NotAPlayer,
}

use PeerClass::{Asked, BoundServer, Friend, Joining, Local, Member, NotAPlayer, Vouched};

impl PeerClass {
    pub fn word(self) -> &'static str {
        match self {
            Local => "local",
            Friend => "friend",
            Member => "member",
            Asked => "asked",
            Joining => "joining",
            Vouched => "vouched",
            BoundServer => "bound server",
            NotAPlayer => "not a player",
        }
    }
}

pub const LOBBY_MESSAGE: &[PeerClass] = &[BoundServer, Friend, Asked];
pub const INFO_REQUEST: &[PeerClass] = &[NotAPlayer, Local, BoundServer, Friend];
pub const INVITE: &[PeerClass] = &[Friend];
pub const CONNECTION: &[PeerClass] = &[Local, BoundServer, Friend, Member, Joining, Vouched];

pub trait Peers {
    fn holds(&mut self, class: PeerClass, id: u64) -> bool;
    /// Whether a lookup that said no could not read its table.
    fn busy(&self) -> bool {
        false
    }
}

/// The first class in `accepts` that `id` belongs to; later ones are not looked up. A game-server
/// ID can only be the bound server.
pub fn admitted(id: u64, accepts: &[PeerClass], peers: &mut impl Peers) -> Option<PeerClass> {
    let server = is_game_server_id(id);
    accepts.iter().copied().find(|&class| match class {
        NotAPlayer => !server && !is_individual_xuid(id),
        BoundServer => server && peers.holds(class, id),
        _ => !server && peers.holds(class, id),
    })
}

/// Whether a friends-only gate in this mode judges anyone; `false` lets everyone in.
pub fn gate_applies(mode: Mode, friends_only: bool) -> bool {
    mode != Mode::Off && friends_only
}

// NET-057: Connections from players who are not friends or in your lobby.
/// Whether to accept the Steam session `id` asks for, and the class that admitted it.
pub fn accept_session(
    id: u64,
    auth: AuthMode,
    peers: &mut impl Peers,
    gate: impl FnOnce(&ConnectionInput) -> Decision,
) -> (bool, Option<PeerClass>) {
    let auth_ready = !auth.refuses_remote();
    let class = auth_ready
        .then(|| admitted(id, CONNECTION, peers))
        .flatten();
    let input = ConnectionInput {
        admitted: class.is_some(),
        player: is_individual_xuid(id),
        auth_ready,
        busy: peers.busy(),
    };
    (gate(&input) == Decision::Continue, class)
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct Answers {
    busy: bool,
}

#[cfg(any(windows, test))]
impl Answers {
    /// A lookup that could not read its table (`None`) counts as a no, and is remembered.
    fn known(&mut self, answer: Option<bool>) -> bool {
        self.busy |= answer.is_none();
        answer.unwrap_or(false)
    }
}

#[cfg(windows)]
pub use live::{LivePeers, accept_session_live};

#[cfg(windows)]
mod live {
    use super::*;
    use crate::journal::Refusal;
    use crate::journal::live::{CONNECTIONS, refused};
    use crate::net::auth::{ENGINE, datagram, resolve, story};
    use crate::net::live as game;
    use crate::net::vouch::VOUCHED;
    use crate::protections::{CountWhileLogging, registry, sites};

    #[derive(Default)]
    pub struct LivePeers {
        answers: Answers,
    }

    impl Peers for LivePeers {
        fn holds(&mut self, class: PeerClass, id: u64) -> bool {
            match class {
                Local => id != 0 && game::local_xuids().contains(&id),
                Friend => game::is_friend(id),
                Member => {
                    datagram::live::is_member_or_host(id)
                        || self.answers.known(ENGINE.member_session(id))
                }
                Asked => resolve::admit_answer_live(id),
                Joining => {
                    self.answers
                        .known(resolve::JOIN_HINT.expects(id, game::now_ms()))
                        || self.answers.known(ENGINE.initiating(id))
                }
                Vouched => VOUCHED.holds(id, game::now_ms()),
                BoundServer => game::is_bound_server(id),
                NotAPlayer => false,
            }
        }

        fn busy(&self) -> bool {
            self.answers.busy
        }
    }

    pub fn accept_session_live(id: u64) -> bool {
        if !gate_applies(registry::NET_057.mode(), game::friends_only()) {
            return true;
        }
        let auth = crate::net::auth::mode();
        let mut peers = LivePeers::default();
        let (accept, class) = accept_session(id, auth, &mut peers, |i| {
            sites::accept_p2p_session(i, &CountWhileLogging)
        });
        if class.is_none() {
            let why = Refusal {
                auth_ready: !auth.refuses_remote(),
                player: is_individual_xuid(id),
                busy: peers.busy(),
                friends: crate::steam::friends_known(),
            };
            refused(
                &CONNECTIONS,
                || story::nick_for(id).to_string(),
                !accept,
                || why.why(),
            );
        }
        if let Some(class) = class
            && logging::enabled()
        {
            logging::debug!(
                "connection: accepted {} ({})",
                story::nick_for(id),
                class.word()
            );
        }
        accept
    }
}

#[cfg(test)]
pub mod testkit {
    use super::*;

    pub const ALL: [PeerClass; 8] = [
        Local,
        Friend,
        Member,
        Asked,
        Joining,
        Vouched,
        BoundServer,
        NotAPlayer,
    ];

    #[derive(Default)]
    pub struct FakePeers {
        pub held: Vec<PeerClass>,
        pub busy: bool,
        pub asked: Vec<PeerClass>,
    }

    impl FakePeers {
        pub fn holding(held: &[PeerClass]) -> Self {
            Self {
                held: held.to_vec(),
                ..Self::default()
            }
        }
    }

    impl Peers for FakePeers {
        fn holds(&mut self, class: PeerClass, _: u64) -> bool {
            self.asked.push(class);
            self.held.contains(&class)
        }
        fn busy(&self) -> bool {
            self.busy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::{ALL, FakePeers};
    use super::*;
    use crate::attacks::fixtures::SERVER;
    use crate::net::auth::AuthMode::{Ready, Starting, Unavailable};
    use crate::protections::net::connection_gate::{ConnectionClass, ConnectionGate};
    use crate::protections::recording::switch;
    use crate::protections::{CountOnly, InputClass, check, sites};

    const PLAYER: u64 = 0x0110_0001_0000_0001;
    const ANON_SERVER: u64 = 0x0140_0001_0000_0001;
    const CLAN: u64 = 0x0170_0000_0000_0001;

    #[test]
    fn a_busy_table_says_no_and_is_remembered() {
        let mut a = Answers::default();
        assert!(a.known(Some(true)) && !a.known(Some(false)) && !a.busy);
        assert!(!a.known(None) && a.busy);
        assert!(a.known(Some(true)) && !a.known(Some(false)) && a.busy);
    }

    #[cfg(windows)]
    #[test]
    fn a_live_lookup_asks_only_its_own_table() {
        use crate::net::auth::resolve::JOIN_HINT;
        use crate::net::vouch::{VOUCH_MS, VOUCHED};
        const ASKED: u64 = 0x0110_0001_00AD_0001;
        const NAMED: u64 = 0x0110_0001_00AD_0002;
        const NOBODY: u64 = 0x0110_0001_00AD_0003;
        const OLDER: u64 = 0x0110_0001_00AD_0004;
        let now = crate::net::live::now_ms();
        JOIN_HINT.note_request(ASKED, now);
        assert!(VOUCHED.record(NAMED, ASKED, 1, now));
        for (id, want) in [
            (ASKED, Some(Joining)),
            (NAMED, Some(Vouched)),
            (NOBODY, None),
        ] {
            for class in ALL {
                let mut p = LivePeers::default();
                assert_eq!(p.holds(class, id), want == Some(class), "{id:#x} {class:?}");
                assert!(!p.busy(), "{class:?}");
            }
        }
        assert!(VOUCHED.record(OLDER, NAMED, 1, now.saturating_sub(VOUCH_MS)));
        assert!(!LivePeers::default().holds(Vouched, OLDER));
    }

    #[test]
    fn each_gate_accepts_exactly_these_peers() {
        for (gate, accepts, players) in [
            ("NET-012", LOBBY_MESSAGE, &[Friend, Asked][..]),
            ("NET-017", INFO_REQUEST, &[Local, Friend]),
            ("NET-020", INVITE, &[Friend]),
            (
                "NET-057",
                CONNECTION,
                &[Local, Friend, Member, Joining, Vouched],
            ),
        ] {
            for class in ALL {
                let got = |id| admitted(id, accepts, &mut FakePeers::holding(&[class]));
                let want = players.contains(&class).then_some(class);
                assert_eq!(got(PLAYER), want, "{gate} player held as {class:?}");
                let server = (class == BoundServer && gate != "NET-020").then_some(class);
                assert_eq!(got(SERVER), server, "{gate} server held as {class:?}");
                assert_eq!(got(ANON_SERVER), server, "{gate} server held as {class:?}");
            }
            let other = (gate == "NET-017").then_some(NotAPlayer);
            for id in [0, CLAN] {
                let got = admitted(id, accepts, &mut FakePeers::default());
                assert_eq!(got, other, "{gate} {id:#x}");
            }
        }
    }

    #[test]
    fn a_match_ends_the_lookups_and_a_server_is_only_ever_the_bound_one() {
        let mut p = FakePeers::holding(&[Friend]);
        assert_eq!(admitted(PLAYER, LOBBY_MESSAGE, &mut p), Some(Friend));
        assert_eq!(p.asked, [Friend], "a friend spends no answer");
        let mut p = FakePeers::holding(&[Friend, Asked, Member, Vouched]);
        assert_eq!(admitted(SERVER, LOBBY_MESSAGE, &mut p), None);
        assert_eq!(admitted(SERVER, CONNECTION, &mut p), None);
        assert_eq!(p.asked, [BoundServer, BoundServer]);
    }

    fn accept(id: u64, auth: AuthMode, held: &[PeerClass], busy: bool, mode: Mode) -> bool {
        let mut p = FakePeers::holding(held);
        p.busy = busy;
        let sw = switch("NET-057", mode);
        accept_session(id, auth, &mut p, |i| {
            check::<ConnectionGate>(&sw, i, &CountOnly)
        })
        .0
    }

    #[test]
    fn the_gate_applies_only_when_on_and_friends_only() {
        for mode in [Mode::Observe, Mode::Enforce] {
            assert!(gate_applies(mode, true), "{mode:?}");
            assert!(!gate_applies(mode, false), "{mode:?}");
        }
        assert!(!gate_applies(Mode::Off, true));
        assert!(!gate_applies(Mode::Off, false));
    }

    #[test]
    fn connection_rows() {
        for class in [Local, Friend, Member, Joining, Vouched] {
            assert!(accept(PLAYER, Ready, &[class], false, Mode::Enforce));
            assert!(accept(PLAYER, Ready, &[class], true, Mode::Enforce));
            for down in [Starting, Unavailable] {
                assert!(!accept(PLAYER, down, &[class], false, Mode::Enforce));
            }
        }
        assert!(accept(SERVER, Ready, &[BoundServer], false, Mode::Enforce));
        for (id, held) in [
            (PLAYER, &[][..]),
            (PLAYER, &[Asked]),
            (SERVER, &[Friend]),
            (CLAN, &[]),
            (0, &[]),
        ] {
            assert!(!accept(id, Ready, held, false, Mode::Enforce), "{id:#x}");
            assert!(accept(id, Ready, held, false, Mode::Observe), "{id:#x}");
        }
    }

    #[test]
    fn a_refusal_names_its_reason() {
        use crate::protections::recording::Recording;
        let _serial = crate::protections::recording::serial();
        let a = &crate::protections::activity::NET_057;
        let reason = |id, auth, busy| {
            let mut p = FakePeers {
                busy,
                ..FakePeers::default()
            };
            let _ = a.take();
            let t = Recording::new();
            let (ok, class) =
                accept_session(id, auth, &mut p, |i| sites::accept_p2p_session(i, &t));
            assert_eq!((ok, class), (false, None));
            let s = a.take();
            assert_eq!((s.checked(), s.acted), (1, 1));
            s.reasons.iter().position(|n| *n == 1)
        };
        let code = |c: ConnectionClass| Some(usize::from(c.code()));
        assert_eq!(
            reason(PLAYER, Ready, false),
            code(ConnectionClass::Stranger)
        );
        assert_eq!(reason(PLAYER, Ready, true), code(ConnectionClass::LockBusy));
        assert_eq!(reason(CLAN, Ready, true), code(ConnectionClass::NotAPlayer));
        assert_eq!(
            reason(SERVER, Ready, false),
            code(ConnectionClass::NotAPlayer)
        );
        for down in [Starting, Unavailable] {
            assert_eq!(
                reason(PLAYER, down, false),
                code(ConnectionClass::AuthUnavailable)
            );
        }
    }

    proptest::proptest! {
        #[test]
        fn only_a_listed_class_connects(id: u64, held in proptest::collection::vec(0usize..ALL.len(), 0..8)) {
            let held: Vec<_> = held.into_iter().map(|i| ALL[i]).collect();
            let ok = accept(id, Ready, &held, false, Mode::Enforce);
            let want = if is_game_server_id(id) {
                held.contains(&BoundServer)
            } else {
                CONNECTION.iter().any(|c| *c != BoundServer && held.contains(c))
            };
            proptest::prop_assert_eq!(ok, want);
        }
    }
}
