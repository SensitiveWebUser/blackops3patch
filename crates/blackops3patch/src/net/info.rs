// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::msg::LobbyMsgBuf;
use crate::net::admission::{self, PeerClass, Peers};
use crate::net::auth::resolve::LobbyHosts;
use crate::protections::{Telemetry, activity};
use game_data::netproto::msg_type::{INFO_REQUEST, INFO_RESPONSE};

pub use super::info_response::{
    Packager, info_response_class, info_response_safe, lobby_hosts, walk,
};

const XUID_TYPE_MASK: u64 = 0x0FFF_F000_0000_0000;
const XUID_INDIVIDUAL: u64 = 0x0110_0000_0000_0000;

pub const fn is_individual_xuid(x: u64) -> bool {
    x & XUID_TYPE_MASK == XUID_INDIVIDUAL
}

pub trait InfoGame: Peers {
    fn prep_read_data(&mut self, lm: &mut LobbyMsgBuf, body: &mut [u8]) -> bool;
    fn info_response_safe(&mut self, lm: &mut LobbyMsgBuf) -> (i32, LobbyHosts);
    fn note_info_response(&mut self, xuid: u64, hosts: LobbyHosts);
    fn friends_only(&self) -> bool;
    /// `xuid` asked for lobby details and gets an answer.
    fn note_answered(&mut self, xuid: u64);
}

// NET-016: Lobby messages the game's own reader refuses.
// NET-017: Strangers reading your lobby details.
/// `true` = dropped; `false` = hand `body` to `HandleIM`, which prepares its own read of it.
pub fn gate_info_messages(
    xuid: i64,
    body: &mut [u8],
    g: &mut impl InfoGame,
    t: &impl Telemetry,
) -> bool {
    let counting = t.may_log();
    let mut lm = LobbyMsgBuf::zeroed();
    let prepared = g.prep_read_data(&mut lm, body);
    if counting {
        activity::NET_016.count(activity::verdict(prepared, 0), t);
    }
    if !prepared {
        return true;
    }
    match lm.msg_type() {
        INFO_RESPONSE => {
            let (rc, hosts) = g.info_response_safe(&mut lm);
            if counting {
                let reason = u8::try_from(rc.saturating_sub(1)).unwrap_or(u8::MAX);
                activity::NET_018.count(activity::verdict(rc == 0, reason), t);
            }
            if rc != 0 {
                return true;
            }
            g.note_info_response(xuid.cast_unsigned(), hosts);
            false
        }
        INFO_REQUEST => {
            let unanswered = unanswered_request(xuid.cast_unsigned(), g, counting, t);
            if !unanswered {
                g.note_answered(xuid.cast_unsigned());
            }
            unanswered
        }
        _ => false,
    }
}

fn unanswered_request(
    sender: u64,
    g: &mut impl InfoGame,
    counting: bool,
    t: &impl Telemetry,
) -> bool {
    if sender == 0 || !g.friends_only() {
        return false;
    }
    let class = admission::admitted(sender, admission::INFO_REQUEST, g);
    if counting && class != Some(PeerClass::Local) {
        activity::NET_017.count(activity::verdict(class.is_some(), 0), t);
    }
    class.is_none()
}

#[cfg(windows)]
pub use sys::gate_info_live;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::net::admission::LivePeers;
    use crate::net::info_response::LivePackager;
    use game_data::addr;
    use game_data::layout::info_response as resp;

    type PrepReadDataFn = unsafe extern "system" fn(*mut core::ffi::c_void, *mut u8, i32) -> u8;

    #[derive(Default)]
    struct Live(LivePeers);

    impl Peers for Live {
        fn holds(&mut self, class: PeerClass, id: u64) -> bool {
            self.0.holds(class, id)
        }
    }

    impl InfoGame for Live {
        fn prep_read_data(&mut self, lm: &mut LobbyMsgBuf, body: &mut [u8]) -> bool {
            let Ok(n) = i32::try_from(body.len()) else {
                return false;
            };
            // SAFETY: LOBBY_MSG_RW_PREP_READ_DATA is `bool(LobbyMsg*, char*, int)`.
            match unsafe { game_fn::<PrepReadDataFn>(addr::LOBBY_MSG_RW_PREP_READ_DATA) } {
                // SAFETY: `lm` is a zeroed aligned LobbyMsg buffer over our copy, which outlives it.
                Some(f) => unsafe { f((lm as *mut LobbyMsgBuf).cast(), body.as_mut_ptr(), n) != 0 },
                None => false,
            }
        }
        fn info_response_safe(&mut self, lm: &mut LobbyMsgBuf) -> (i32, LobbyHosts) {
            let mut out = Out([0; resp::SIZE]);
            let mut p = LivePackager::over(lm, &mut out.0);
            let rc = info_response_safe(&mut p, |i| {
                crate::protections::sites::info_response(i, &crate::protections::LiveTelemetry)
            });
            (rc, lobby_hosts(&p))
        }
        fn note_info_response(&mut self, xuid: u64, hosts: LobbyHosts) {
            crate::net::auth::resolve::note_info_response_live(xuid, hosts);
        }
        fn friends_only(&self) -> bool {
            crate::net::live::friends_only()
        }
        fn note_answered(&mut self, xuid: u64) {
            crate::net::vouch::announce_live(xuid);
        }
    }

    #[repr(C, align(8))]
    struct Out<const N: usize>([u8; N]);

    pub fn gate_info_live(xuid: i64, body: &mut [u8]) -> bool {
        gate_info_messages(
            xuid,
            body,
            &mut Live::default(),
            &crate::protections::LiveTelemetry,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::msg::OFF_MSG_TYPE;
    use crate::protections::CountOnly;

    const STRANGER: i64 = 0x0110_0001_0000_0001;

    #[derive(Default)]
    struct Fake {
        prep_ok: bool,
        msg_type: i32,
        safe: i32,
        local: Option<u64>,
        fo: bool,
        friend: bool,
        bound: bool,
        answered: Vec<u64>,
        events: Vec<String>,
    }

    impl InfoGame for Fake {
        fn prep_read_data(&mut self, lm: &mut LobbyMsgBuf, body: &mut [u8]) -> bool {
            self.events.push(format!("prep({})", body.len()));
            lm.0[OFF_MSG_TYPE..OFF_MSG_TYPE + 4].copy_from_slice(&self.msg_type.to_le_bytes());
            self.prep_ok
        }
        fn info_response_safe(&mut self, _: &mut LobbyMsgBuf) -> (i32, LobbyHosts) {
            self.events.push("safe".into());
            (self.safe, [7, 0])
        }
        fn note_info_response(&mut self, xuid: u64, hosts: LobbyHosts) {
            self.events.push(format!("note({xuid:#x}, {hosts:x?})"));
        }
        fn friends_only(&self) -> bool {
            self.fo
        }
        fn note_answered(&mut self, x: u64) {
            self.answered.push(x);
        }
    }

    impl Peers for Fake {
        fn holds(&mut self, class: PeerClass, x: u64) -> bool {
            match class {
                PeerClass::Local => self.local == Some(x),
                PeerClass::Friend => {
                    self.events.push(format!("friend({x:#x})"));
                    self.friend
                }
                PeerClass::BoundServer => {
                    self.events.push(format!("bound({x:#x})"));
                    self.bound
                }
                other => panic!("{other:?} does not open the lobby details"),
            }
        }
    }

    fn gate(xuid: i64, g: &mut Fake) -> bool {
        let mut body = [0x5Au8; 0x40];
        gate_info_messages(xuid, &mut body, g, &CountOnly)
    }

    fn request(fo: bool, friend: bool) -> Fake {
        Fake {
            prep_ok: true,
            msg_type: INFO_REQUEST,
            fo,
            friend,
            ..Fake::default()
        }
    }

    fn response(safe: i32) -> Fake {
        Fake {
            prep_ok: true,
            msg_type: INFO_RESPONSE,
            safe,
            ..Fake::default()
        }
    }

    #[test]
    fn info_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        for a in [&activity::NET_016, &activity::NET_017, &activity::NET_018] {
            let _ = a.take();
        }
        let run = |g: &mut Fake| {
            let mut body = [0u8; 8];
            gate_info_messages(STRANGER, &mut body, g, &t)
        };
        assert!(!run(&mut response(0)));
        assert!(run(&mut response(3)));
        assert!(run(&mut Fake::default()));
        assert!(!run(&mut request(true, true)));
        assert!(run(&mut request(true, false)));
        assert_eq!(counts(&activity::NET_016), (5, 4, 1, 0));
        let s = activity::NET_018.take();
        assert_eq!((s.checked, s.passed, s.acted, s.reasons[2]), (2, 1, 1, 1));
        assert_eq!(counts(&activity::NET_017), (2, 1, 1, 0));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn a_body_the_reader_refuses_is_dropped_before_any_gate() {
        let mut g = Fake {
            msg_type: INFO_RESPONSE,
            ..Fake::default()
        };
        assert!(gate(STRANGER, &mut g));
        assert_eq!(g.events, vec!["prep(64)"]);
    }

    #[test]
    fn the_reader_gets_the_whole_copy() {
        let mut body = [0u8; 0x7FF];
        let mut g = response(0);
        assert!(!gate_info_messages(STRANGER, &mut body, &mut g, &CountOnly));
        assert_eq!(g.events[0], "prep(2047)");
    }

    #[test]
    fn info_response_paths() {
        let mut g = response(0);
        assert!(!gate(5, &mut g), "well formed: on to HandleIM");
        assert_eq!(g.events, vec!["prep(64)", "safe", "note(0x5, [7, 0])"]);
        for rc in 1..=5 {
            let mut g = response(rc);
            assert!(gate(5, &mut g), "malformed ({rc}): dropped");
            assert_eq!(g.events, vec!["prep(64)", "safe"]);
        }
        let mut g = Fake {
            fo: true,
            ..response(0)
        };
        assert!(!gate(STRANGER, &mut g), "friends-only gates requests only");
        assert!(!g.events.iter().any(|e| e.starts_with("friend")));
    }

    #[test]
    fn info_request_friends_only_paths() {
        let run = |xuid: i64, local: Option<u64>, fo: bool, friend: bool| {
            let mut g = Fake {
                local,
                ..request(fo, friend)
            };
            (gate(xuid, &mut g), g.events)
        };
        assert!(!run(0, None, true, false).0, "xuid 0");
        assert!(
            !run(STRANGER, Some(STRANGER as u64), true, false).0,
            "local"
        );
        assert!(!run(STRANGER, None, false, false).0, "friends-only off");
        assert!(!run(0x0170_0000_0000_0001, None, true, false).0, "clan ID");
        let (r, ev) = run(STRANGER, Some(1), true, false);
        assert!(r, "non-friend unanswered");
        assert_eq!(ev, vec!["prep(64)", "friend(0x110000100000001)"]);
        assert!(!run(STRANGER, None, true, true).0, "friend answered");
    }

    #[test]
    fn only_an_answered_request_is_noted() {
        let answered = |fo, friend, t| {
            let mut g = Fake {
                msg_type: t,
                ..request(fo, friend)
            };
            let _ = gate(STRANGER, &mut g);
            g.answered
        };
        assert_eq!(answered(true, true, INFO_REQUEST), [STRANGER as u64]);
        assert_eq!(answered(false, false, INFO_REQUEST), [STRANGER as u64]);
        assert!(answered(true, false, INFO_REQUEST).is_empty());
        assert!(answered(true, true, INFO_RESPONSE).is_empty());
        assert!(answered(true, true, 0x10).is_empty());
    }

    #[test]
    fn a_game_server_is_answered_only_when_it_is_the_bound_one() {
        for server in [0x0130_0001_0000_0001i64, 0x0140_0001_0000_0001] {
            for bound in [false, true] {
                let mut g = Fake {
                    bound,
                    ..request(true, true)
                };
                assert_eq!(gate(server, &mut g), !bound, "{server:#x} bound={bound}");
                assert_eq!(
                    g.events,
                    vec!["prep(64)".into(), format!("bound({server:#x})")]
                );
            }
            let mut g = request(false, false);
            assert!(!gate(server, &mut g), "friends-only off");
            assert_eq!(g.events, vec!["prep(64)"]);
        }
    }

    #[test]
    fn other_lobby_types_pass_unchecked() {
        for t in [2, 0x10, 0x20, 0xFF, -1] {
            let mut g = Fake {
                msg_type: t,
                ..request(true, false)
            };
            assert!(!gate(STRANGER, &mut g), "type {t}");
            assert_eq!(g.events, vec!["prep(64)"], "type {t}");
        }
    }

    #[test]
    fn info_xuid_rows() {
        for (x, want) in [
            (0x0110_0001_0000_0000u64, true),
            (0x0110_0001_025E_4C00, true),
            (0x0110_0001_FFFF_FFFF, true),
            (0x0110_0000_0000_0000, true),
            (0x0120_0001_0000_0001, false),
            (0x0110_1001_0000_0001, false),
            (0x0170_0000_0000_0001, false),
            (0, false),
        ] {
            assert_eq!(is_individual_xuid(x), want, "{x:#x}");
        }
    }

    proptest::proptest! {
        #[test]
        fn gate_info_messages_never_panics(
            mut body in proptest::collection::vec(proptest::num::u8::ANY, 0..0x800),
            xuid: i64, prep_ok: bool, t in -2i32..4, safe in 0i32..6, fo: bool, friend: bool,
        ) {
            let mut g = Fake { prep_ok, msg_type: t, safe, fo, friend, ..Fake::default() };
            let dropped = gate_info_messages(xuid, &mut body, &mut g, &CountOnly);
            if !prep_ok || (t == INFO_RESPONSE && safe != 0) {
                proptest::prop_assert!(dropped);
            }
            if prep_ok && t != INFO_RESPONSE && t != INFO_REQUEST {
                proptest::prop_assert!(!dropped);
            }
        }

        #[test]
        fn is_individual_xuid_never_panics(x: u64) {
            let _ = is_individual_xuid(x);
        }
    }
}
