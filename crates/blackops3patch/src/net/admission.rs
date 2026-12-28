// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::net::auth::dedicated::is_game_server_id;
use crate::net::info::is_individual_xuid;
use crate::protections::Decision;
use crate::protections::sites::ConnectionInput;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PeerClass {
    Local,
    Friend,
    Member,
    /// A player whose answer to our own info request is still owed; asking spends one admission.
    Asked,
    /// A player we are connecting to, or asked or were pointed to a moment ago.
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

// NET-057: Connections from players who are not friends or in your lobby.
/// Whether to accept the Steam session `id` asks for, and the class that admitted it.
pub fn accept_session(
    id: u64,
    auth_ready: bool,
    peers: &mut impl Peers,
    gate: impl FnOnce(&ConnectionInput) -> Decision,
) -> (bool, Option<PeerClass>) {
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

#[cfg(windows)]
pub use live::{LivePeers, accept_session_live};

#[cfg(windows)]
mod live {
    use super::*;
    use crate::journal::{Refusal, live::refused};
    use crate::net::auth::{ENGINE, datagram, resolve, story};
    use crate::net::live as game;
    use crate::protections::{CountsWithoutLines, Mode, registry, sites};

    #[derive(Default)]
    pub struct LivePeers {
        busy: bool,
    }

    impl LivePeers {
        fn known(&mut self, answer: Option<bool>) -> bool {
            self.busy |= answer.is_none();
            answer.unwrap_or(false)
        }
    }

    impl Peers for LivePeers {
        fn holds(&mut self, class: PeerClass, id: u64) -> bool {
            match class {
                Local => id != 0 && game::local_xuids().contains(&id),
                Friend => game::is_friend(id),
                Member => {
                    datagram::live::is_member_or_host(id) || self.known(ENGINE.member_session(id))
                }
                Asked => resolve::admit_answer_live(id),
                Joining => {
                    self.known(resolve::JOIN_HINT.expects(id, game::now_ms()))
                        || self.known(ENGINE.initiating(id))
                }
                Vouched => crate::net::vouch::VOUCHED.holds(id, game::now_ms()),
                BoundServer => game::is_bound_server(id),
                NotAPlayer => false,
            }
        }

        fn busy(&self) -> bool {
            self.busy
        }
    }

    pub fn accept_session_live(id: u64) -> bool {
        if registry::NET_057.mode() == Mode::Off || !game::friends_only() {
            return true;
        }
        let ready = !crate::net::auth::mode().refuses_remote();
        let mut peers = LivePeers::default();
        let (accept, class) = accept_session(id, ready, &mut peers, |i| {
            sites::accept_p2p_session(i, &CountsWithoutLines)
        });
        if class.is_none() {
            let why = Refusal {
                auth_ready: ready,
                player: is_individual_xuid(id),
                busy: peers.busy(),
                friends: crate::steam::friends_known(),
            };
            refused(id, !accept, why);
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

    /// Holds the listed classes and records every lookup.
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
    use super::testkit::FakePeers;
    use super::*;
    use crate::protections::net::connection_gate::{ConnectionClass, ConnectionGate};
    use crate::protections::{CountOnly, InputClass, Lock, Mode, Stage, Switch, check, sites};

    const PLAYER: u64 = 0x0110_0001_0000_0001;
    const SERVER: u64 = 0x0130_0001_0000_0001;
    const ANON_SERVER: u64 = 0x0140_0001_0000_0001;
    const CLAN: u64 = 0x0170_0000_0000_0001;
    const ALL: [PeerClass; 8] = [
        Local,
        Friend,
        Member,
        Asked,
        Joining,
        Vouched,
        BoundServer,
        NotAPlayer,
    ];

    /// The one place that says which gate lets which peer through.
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

    fn switch(mode: Mode) -> Switch {
        let sw = Switch::new("NET-057", Stage::Beta, Mode::Enforce, Lock::Free);
        let _ = sw.set(mode);
        sw
    }

    fn accept(id: u64, ready: bool, held: &[PeerClass], busy: bool, mode: Mode) -> bool {
        let mut p = FakePeers::holding(held);
        p.busy = busy;
        let sw = switch(mode);
        accept_session(id, ready, &mut p, |i| {
            check::<ConnectionGate>(&sw, i, &CountOnly)
        })
        .0
    }

    #[test]
    fn connection_rows() {
        for class in [Local, Friend, Member, Joining, Vouched] {
            assert!(accept(PLAYER, true, &[class], false, Mode::Enforce));
            assert!(accept(PLAYER, true, &[class], true, Mode::Enforce));
            assert!(!accept(PLAYER, false, &[class], false, Mode::Enforce));
        }
        assert!(accept(SERVER, true, &[BoundServer], false, Mode::Enforce));
        for (id, held) in [
            (PLAYER, &[][..]),
            (PLAYER, &[Asked]),
            (SERVER, &[Friend]),
            (CLAN, &[]),
            (0, &[]),
        ] {
            assert!(!accept(id, true, held, false, Mode::Enforce), "{id:#x}");
            assert!(accept(id, true, held, false, Mode::Observe), "{id:#x}");
        }
    }

    #[test]
    fn a_refusal_names_its_reason() {
        use crate::protections::recording::Recording;
        let _serial = crate::protections::recording::serial();
        let a = &crate::protections::activity::NET_057;
        let reason = |id, ready, busy| {
            let mut p = FakePeers {
                busy,
                ..FakePeers::default()
            };
            let _ = a.take();
            let t = Recording::new();
            let (ok, class) =
                accept_session(id, ready, &mut p, |i| sites::accept_p2p_session(i, &t));
            assert_eq!((ok, class), (false, None));
            let s = a.take();
            assert_eq!((s.checked, s.acted), (1, 1));
            s.reasons.iter().position(|n| *n == 1)
        };
        let code = |c: ConnectionClass| Some(usize::from(c.code()));
        assert_eq!(reason(PLAYER, true, false), code(ConnectionClass::Stranger));
        assert_eq!(reason(PLAYER, true, true), code(ConnectionClass::LockBusy));
        assert_eq!(reason(CLAN, true, true), code(ConnectionClass::NotAPlayer));
        assert_eq!(
            reason(SERVER, true, false),
            code(ConnectionClass::NotAPlayer)
        );
        assert_eq!(
            reason(PLAYER, false, false),
            code(ConnectionClass::AuthUnavailable)
        );
    }

    proptest::proptest! {
        #[test]
        fn only_a_listed_class_connects(id: u64, held in proptest::collection::vec(0usize..8, 0..8)) {
            let held: Vec<_> = held.into_iter().map(|i| ALL[i]).collect();
            let ok = accept(id, true, &held, false, Mode::Enforce);
            if ok {
                proptest::prop_assert!(CONNECTION.iter().any(|c| held.contains(c)));
            }
        }
    }
}
