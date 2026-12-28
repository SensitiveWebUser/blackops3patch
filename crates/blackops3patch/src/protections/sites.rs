// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::ffi::CStr;

use super::carried_ids::{CarriedIds, IdLines};
use super::net::agreement_response::AgreementResponse;
use super::net::client_disconnect::ClientDisconnect;
use super::net::client_reliable_ack::ClientReliableAck;
use super::net::content_relay::ContentRelay;
use super::net::element_overflow::ElementOverflow;
use super::net::heartbeat_nominees::HeartbeatNominees;
use super::net::host_disconnect_sender::HostDisconnectSender;
use super::net::join_party::JoinParty;
use super::net::lobby_inspect::{
    MESSAGE_TYPE_HOST_HEARTBEAT, MESSAGE_TYPE_JOIN_PARTY, MESSAGE_TYPE_LOBBY_STATE,
    MESSAGE_TYPE_LOBBY_STATE_GAME,
};
use super::net::lobby_state::{LobbyState, LobbyStateGame};
use super::net::member_count::MemberCount;
use super::net::migrate_start::MigrateStart;
use super::net::migrate_test::MigrateTest;
use super::net::msg_type_range::MsgTypeRange;
use super::net::null_session_lobby_type::NullSessionLobbyType;
use super::net::peer_info::PeerInfo;
use super::net::reliable_data::ReliableData;
use super::net::unvalidated_lobby_types::UnvalidatedLobbyTypes;
use super::net::voice_subpacket::VoiceSubpacket;
use super::net::voice_subpacket_walk::VoiceSubpacketWalk;
use super::steam::lui_model_spam::LuiModelSpam;
use super::steam::lui_notify_rate::LuiNotifyRate;
use super::steam::native_load::NativeLoad;
use super::steam::remote_video_url::RemoteVideoUrl;
use super::{Decision, Protection, Switch, Telemetry, check, check_each, record, registry};
use crate::net::info::Packager;
use crate::net::menu::Variant;

pub struct ImInput<'a> {
    pub message: &'a [u8],
}

#[inline]
pub fn instant_dispatch(i: &ImInput<'_>, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct LobbyMsgInput<'a> {
    pub msg_type: i32,
    pub packager: &'a RefCell<dyn Packager + 'a>,
}

#[inline]
pub fn prep_read_msg(i: &LobbyMsgInput<'_>, t: &impl Telemetry) -> Decision {
    Decision::Continue
        .and(|| check::<MsgTypeRange>(&registry::NET_040, i, t))
        .and(|| match i.msg_type {
            MESSAGE_TYPE_JOIN_PARTY => {
                check_each::<JoinParty>(&registry::NET_036, i, "join-party message", t)
            }
            MESSAGE_TYPE_LOBBY_STATE => check::<LobbyState>(&registry::NET_037, i, t),
            MESSAGE_TYPE_LOBBY_STATE_GAME => check::<LobbyStateGame>(&registry::NET_038, i, t),
            MESSAGE_TYPE_HOST_HEARTBEAT => check::<HeartbeatNominees>(&registry::NET_039, i, t),
            _ => Decision::Continue,
        })
        .and(|| check::<UnvalidatedLobbyTypes>(&registry::NET_042, i, t))
}

pub struct PackageFieldInput<'a> {
    pub key: &'a CStr,
    pub value: i64,
    pub reading: bool,
}

/// A write is never gated: outbound packaging must never fail because of a protection.
#[inline]
pub fn package_field(i: &PackageFieldInput<'_>, t: &impl Telemetry) -> Decision {
    if !i.reading {
        return Decision::Continue;
    }
    Decision::Continue
        .and(|| check::<MemberCount>(&registry::NET_034, i, t))
        .and(|| check::<NullSessionLobbyType>(&registry::NET_043, i, t))
}

pub struct PackageElementInput {
    pub reading: bool,
    pub overflowed: bool,
}

#[inline]
pub fn package_element(i: &PackageElementInput, t: &impl Telemetry) -> Decision {
    if !i.reading {
        return Decision::Continue;
    }
    Decision::Continue.and(|| check::<ElementOverflow>(&registry::NET_035, i, t))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct HostDisconnectInput {
    pub parse_ok: bool,
    pub carried_xuid: u64,
    pub session_host: u64,
    pub sender: u64,
}

#[inline]
pub fn host_disconnect(i: &HostDisconnectInput, t: &impl Telemetry) -> Decision {
    check_each::<HostDisconnectSender>(&registry::NET_041, i, "host-disconnect message", t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CarriedXuidInput {
    pub parse_ok: bool,
    pub carried_xuid: u64,
    pub sender: u64,
    pub carried_is_member: bool,
}

fn carried_xuid<P: for<'a> Protection<Input<'a> = CarriedXuidInput>>(
    sw: &Switch,
    i: &CarriedXuidInput,
    what: &str,
    lines: &IdLines,
    t: &impl Telemetry,
) -> Decision {
    let d = check_each::<P>(sw, i, what, t);
    let ids = CarriedIds::of(i.parse_ok, i.carried_xuid, i.sender, i.carried_is_member);
    lines.log(P::ID, ids, t);
    d
}

#[inline]
pub fn client_disconnect(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<ClientDisconnect>(&registry::NET_048, i, "client-disconnect message", &IDS, t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VoiceSubpacketInput {
    pub length: u32,
}

#[inline]
pub fn voice_subpacket(i: &VoiceSubpacketInput, t: &impl Telemetry) -> Decision {
    check_each::<VoiceSubpacket>(&registry::NET_049, i, "voice sub-packet", t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VoicePacketInput<'a> {
    pub talker: u8,
    pub declared: u16,
    pub count: u8,
    pub data: &'a [u8],
}

#[inline]
pub fn voice_packet(i: &VoicePacketInput<'_>, t: &impl Telemetry) -> Decision {
    check_each::<VoiceSubpacketWalk>(&registry::NET_053, i, "voice packet", t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReliableDataInput {
    pub parse_ok: bool,
    pub datamask: u32,
    pub session_leader: u64,
    pub sender: u64,
}

/// A Block refuses only the removal the message asks for; the rest of it still runs.
#[inline]
pub fn reliable_data(i: &ReliableDataInput, t: &impl Telemetry) -> Decision {
    reliable_data_with(&registry::NET_050, i, t)
}

#[inline]
fn reliable_data_with(sw: &Switch, i: &ReliableDataInput, t: &impl Telemetry) -> Decision {
    match ReliableData::inspect(i) {
        Some(ev) if !ev.class.can_refuse() => {
            record::<ReliableData>(sw, i, t);
            Decision::Continue
        }
        _ => check_each::<ReliableData>(sw, i, "reliable-data message", t),
    }
}

#[inline]
pub fn agreement_response(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<AgreementResponse>(&registry::NET_054, i, "join-agreement response", &IDS, t)
}

#[inline]
pub fn migrate_test(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<MigrateTest>(&registry::NET_055, i, "migrate-test message", &IDS, t)
}

#[inline]
pub fn migrate_start(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<MigrateStart>(&registry::NET_056, i, "migrate-start message", &IDS, t)
}

#[inline]
pub fn peer_info(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<PeerInfo>(&registry::NET_051, i, "peer-to-peer-info message", &IDS, t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContentRelayInput {
    pub parse_ok: bool,
    pub session_host: u64,
    pub sender: u64,
}

#[inline]
pub fn content_relay(i: &ContentRelayInput, t: &impl Telemetry) -> Decision {
    check_each::<ContentRelay>(&registry::NET_052, i, "content-relay message", t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LuiNotifyInput {
    pub argc: i32,
    pub count: i32,
    pub len: usize,
    pub within_rate: bool,
}

#[inline]
pub fn lui_notify(i: &LuiNotifyInput, t: &impl Telemetry) -> Decision {
    lui_notify_with(&registry::STEAM_019, &registry::STEAM_034, i, t)
}

#[inline]
fn lui_notify_with(
    shape: &Switch,
    rate: &Switch,
    i: &LuiNotifyInput,
    t: &impl Telemetry,
) -> Decision {
    Decision::Continue
        .and(|| check::<LuiModelSpam>(shape, i, t))
        .and(|| check::<LuiNotifyRate>(rate, i, t))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum VideoInput<'a> {
    ClientCommand { client_num: i32, command: &'a [u8] },
    Cinematic { name: &'a [u8], flags: u32 },
}

#[inline]
pub fn remote_video(i: &VideoInput<'_>, t: &impl Telemetry) -> Decision {
    let what = match i {
        VideoInput::ClientCommand { .. } => "client command",
        VideoInput::Cinematic { .. } => "cinematic",
    };
    check_each::<RemoteVideoUrl>(&registry::STEAM_020, i, what, t)
}

pub struct ConnectionlessInput<'a> {
    pub cmd: &'a CStr,
}

#[inline]
pub fn connectionless_cmd(i: &ConnectionlessInput<'_>, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct InfoResponseInput;

#[inline]
pub fn info_response(i: &InfoResponseInput, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct MenuResponseInput {
    pub variant: Variant,
    pub client_num: i32,
}

#[inline]
pub fn menu_response(i: &MenuResponseInput, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct ConfigStringInput {
    pub index: i32,
}

#[inline]
pub fn get_config_string(i: &ConfigStringInput, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct PresenceInput {
    pub word: i32,
}

#[inline]
pub fn presence_serialize(i: &PresenceInput, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

pub struct P2pInput<'a> {
    pub data: &'a [u8],
    pub msg_size: u32,
}

#[inline]
pub fn read_p2p_packet(i: &P2pInput<'_>, t: &impl Telemetry) -> Decision {
    Decision::Continue
        .and(|| check::<super::steam::ticket_record::TicketRecord>(&registry::STEAM_042, i, t))
}

pub use super::net::connection_gate::ConnectionInput;

/// A Block leaves the session request unanswered.
#[inline]
pub fn accept_p2p_session(i: &ConnectionInput, t: &impl Telemetry) -> Decision {
    Decision::Continue
        .and(|| check::<super::net::connection_gate::ConnectionGate>(&registry::NET_057, i, t))
}

pub struct LobbyChatInput {
    pub result: i32,
    pub entry_type: i32,
}

#[inline]
pub fn lobby_chat_entry(i: &LobbyChatInput, t: &impl Telemetry) -> Decision {
    let _ = (i, t);
    Decision::Continue
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReliableAckInput {
    pub sequence: i32,
    pub acknowledge: i32,
}

#[inline]
pub fn client_reliable_ack(i: &ReliableAckInput, t: &impl Telemetry) -> Decision {
    Decision::Continue.and(|| check::<ClientReliableAck>(&registry::NET_044, i, t))
}

pub use super::steam::paragon_icon_index::ParagonIconInput;

#[inline]
pub fn paragon_icon(i: &ParagonIconInput, t: &impl Telemetry) -> Decision {
    Decision::Continue.and(|| {
        check::<super::steam::paragon_icon_index::ParagonIconIndex>(&registry::STEAM_025, i, t)
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NativeLoadInput {
    pub answer: Option<contracts::mods_answers::Answer>,
}

#[inline]
pub fn native_load(i: &NativeLoadInput, t: &impl Telemetry) -> Decision {
    check_each::<NativeLoad>(&registry::STEAM_027, i, "script library load", t)
}

pub use super::steam::require_path::RequirePathInput;

#[inline]
pub fn require_path(i: &RequirePathInput, t: &impl Telemetry) -> Decision {
    Decision::Continue
        .and(|| check::<super::steam::require_path::RequirePath>(&registry::STEAM_031, i, t))
}

pub use super::steam::gs_p2p_oversize::GsP2pInput;

/// A Block drains and discards the packet instead of leaving it pending.
#[inline]
pub fn gs_p2p_pending(i: &GsP2pInput, t: &impl Telemetry) -> Decision {
    Decision::Continue
        .and(|| check::<super::steam::gs_p2p_oversize::GsP2pOversize>(&registry::STEAM_032, i, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::CountOnly;
    use crate::protections::net::lobby_inspect::scripted::{
        ScriptedPackager, empty_join_party, hostile_heartbeat, hostile_join_party,
        hostile_lobby_state,
    };

    #[test]
    fn every_site_continues_on_benign_input() {
        let t = &CountOnly;
        let bytes = [0u8; 8];
        let lobby = RefCell::new(ScriptedPackager::new(&[]));
        let all = [
            instant_dispatch(&ImInput { message: &bytes }, t),
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type: 1,
                    packager: &lobby,
                },
                t,
            ),
            package_field(
                &PackageFieldInput {
                    key: c"membercount",
                    value: i64::MAX,
                    reading: false,
                },
                t,
            ),
            package_element(
                &PackageElementInput {
                    reading: true,
                    overflowed: false,
                },
                t,
            ),
            connectionless_cmd(&ConnectionlessInput { cmd: c"rcon" }, t),
            info_response(&InfoResponseInput, t),
            menu_response(
                &MenuResponseInput {
                    variant: Variant::Cached,
                    client_num: 1,
                },
                t,
            ),
            get_config_string(
                &ConfigStringInput {
                    index: crate::net::connectionless::SCRUB_INDEX,
                },
                t,
            ),
            presence_serialize(&PresenceInput { word: -1 }, t),
            read_p2p_packet(
                &P2pInput {
                    data: &bytes,
                    msg_size: u32::MAX,
                },
                t,
            ),
            accept_p2p_session(
                &ConnectionInput {
                    admitted: true,
                    player: true,
                    auth_ready: true,
                    busy: false,
                },
                t,
            ),
            lobby_chat_entry(
                &LobbyChatInput {
                    result: -1,
                    entry_type: 1,
                },
                t,
            ),
            host_disconnect(
                &HostDisconnectInput {
                    parse_ok: true,
                    carried_xuid: 1,
                    session_host: 1,
                    sender: 1,
                },
                t,
            ),
            lui_notify(
                &LuiNotifyInput {
                    argc: 5,
                    count: 2,
                    len: 9,
                    within_rate: true,
                },
                t,
            ),
            remote_video(
                &VideoInput::ClientCommand {
                    client_num: 3,
                    command: b"say",
                },
                t,
            ),
            remote_video(
                &VideoInput::Cinematic {
                    name: b"cp_mi_cairo_intro",
                    flags: 0x10,
                },
                t,
            ),
            client_reliable_ack(
                &ReliableAckInput {
                    sequence: 40,
                    acknowledge: 35,
                },
                t,
            ),
        ];
        assert!(all.iter().all(|&d| d == Decision::Continue));
    }

    #[test]
    fn prep_read_msg_reports_activity() {
        use crate::protections::activity::NET_036;
        use crate::protections::recording::{Recording, counts};
        let _serial = crate::protections::recording::serial();
        let t = Recording::new();
        let _ = NET_036.take();
        let run = |msg_type, p: ScriptedPackager| {
            let p = RefCell::new(p);
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                &t,
            )
        };
        assert_eq!(run(0x10, empty_join_party()), Decision::Continue);
        t.now.set(1_000);
        assert_eq!(run(0x10, hostile_join_party()), Decision::Block);
        assert_eq!(run(0x11, ScriptedPackager::new(&[])), Decision::Continue);
        assert_eq!(counts(&NET_036), (2, 1, 1, 0));
        let lines = t.lines();
        let mine: Vec<_> = lines.iter().filter(|l| l.contains("checked")).collect();
        assert_eq!(
            mine,
            [
                "protect: NET-036 checked join-party message: passed",
                "protect: NET-036 checked join-party message: blocked \
                 (join-party-oversized-members)",
            ]
        );
    }

    #[test]
    fn host_disconnect_reports_activity() {
        use crate::protections::activity::NET_041;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = NET_041.take();
        let f = |sender| {
            host_disconnect(
                &HostDisconnectInput {
                    parse_ok: true,
                    carried_xuid: 5,
                    session_host: 5,
                    sender,
                },
                &t,
            )
        };
        assert_eq!(f(5), Decision::Continue);
        t.now.set(1_000);
        assert_eq!(f(6), Decision::Block);
        assert_eq!(counts(&NET_041), (2, 1, 1, 0));
        let lines = t.lines();
        let mine: Vec<_> = lines.iter().filter(|l| l.contains("checked")).collect();
        assert_eq!(
            mine,
            [
                "protect: NET-041 checked host-disconnect message: passed",
                "protect: NET-041 checked host-disconnect message: blocked \
                 (host-disconnect-from-non-host)",
            ]
        );
    }

    #[test]
    fn remote_video_reports_activity() {
        use crate::protections::activity::STEAM_020;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = STEAM_020.take();
        let command = |command| VideoInput::ClientCommand {
            client_num: 2,
            command,
        };
        assert_eq!(remote_video(&command(b"say"), &t), Decision::Continue);
        t.now.set(1_000);
        assert_eq!(remote_video(&command(b"video_start"), &t), Decision::Block);
        t.now.set(2_000);
        let cinematic = VideoInput::Cinematic {
            name: b"cp_mi_cairo_intro",
            flags: 0x10,
        };
        assert_eq!(remote_video(&cinematic, &t), Decision::Continue);
        assert_eq!(counts(&STEAM_020), (3, 2, 1, 0));
        let lines = t.lines();
        let mine: Vec<_> = lines.iter().filter(|l| l.contains("checked")).collect();
        assert_eq!(
            mine,
            [
                "protect: STEAM-020 checked client command: passed",
                "protect: STEAM-020 checked client command: blocked (remote-video-start)",
                "protect: STEAM-020 checked cinematic: passed",
            ]
        );
    }

    #[test]
    fn native_load_reports_activity() {
        use crate::protections::activity::STEAM_027;
        use crate::protections::recording::{Recording, counts};
        use contracts::mods_answers::Answer;
        let t = Recording::new();
        let _ = STEAM_027.take();
        let f = |answer| native_load(&NativeLoadInput { answer }, &t);
        assert_eq!(f(Some(Answer::Allow)), Decision::Continue);
        t.now.set(1_000);
        assert_eq!(f(Some(Answer::Deny)), Decision::Continue);
        assert_eq!(counts(&STEAM_027), (2, 1, 0, 1));
        let lines = t.lines();
        let mine: Vec<_> = lines.iter().filter(|l| l.contains("checked")).collect();
        assert_eq!(
            mine,
            [
                "protect: STEAM-027 checked script library load: passed",
                "protect: STEAM-027 checked script library load: would block \
                 (native-load-denied)",
            ]
        );
    }

    #[test]
    fn lui_notify_observes_without_blocking() {
        let t = &CountOnly;
        let (shape, rate) = (registry::STEAM_019.fired(), registry::STEAM_034.fired());
        for i in [
            LuiNotifyInput {
                argc: 9,
                count: 2,
                len: 17,
                within_rate: true,
            },
            LuiNotifyInput {
                argc: 5,
                count: 2,
                len: 9,
                within_rate: false,
            },
        ] {
            assert_eq!(lui_notify(&i, t), Decision::Continue);
        }
        assert!(registry::STEAM_019.fired() > shape);
        assert!(registry::STEAM_034.fired() > rate);
    }

    #[test]
    fn lui_notify_chains_the_shape_before_the_rate() {
        use crate::protections::{Lock, Mode, Stage};
        let t = &CountOnly;
        let bad_shape = LuiNotifyInput {
            argc: 9,
            count: 2,
            len: 17,
            within_rate: false,
        };
        let over_rate = LuiNotifyInput {
            argc: 5,
            count: 2,
            len: 9,
            within_rate: false,
        };
        let run = |shape_mode, rate_mode, i: &LuiNotifyInput| {
            let shape = Switch::new("TST-019", Stage::Beta, shape_mode, Lock::Free);
            let rate = Switch::new("TST-034", Stage::Beta, rate_mode, Lock::Free);
            let d = lui_notify_with(&shape, &rate, i, t);
            (d, shape.fired(), rate.fired())
        };
        use Decision::{Block, Continue};
        use Mode::{Enforce, Observe, Off};
        assert_eq!(run(Enforce, Enforce, &bad_shape), (Block, 1, 0));
        assert_eq!(run(Observe, Observe, &bad_shape), (Continue, 1, 1));
        assert_eq!(run(Observe, Enforce, &bad_shape), (Block, 1, 1));
        assert_eq!(run(Enforce, Observe, &over_rate), (Continue, 0, 1));
        assert_eq!(run(Observe, Enforce, &over_rate), (Block, 0, 1));
        assert_eq!(run(Off, Enforce, &over_rate), (Block, 0, 1));
        assert_eq!(run(Enforce, Off, &over_rate), (Continue, 0, 0));
    }

    #[test]
    fn remote_video_blocks_a_remote_video_start_and_a_url() {
        let t = &CountOnly;
        let remote = VideoInput::ClientCommand {
            client_num: 2,
            command: b"video_start",
        };
        let host = VideoInput::ClientCommand {
            client_num: 0,
            command: b"video_start",
        };
        let url = VideoInput::Cinematic {
            name: b"http://example.invalid/v",
            flags: 0x10,
        };
        let stream = VideoInput::Cinematic {
            name: b"http://example.invalid/v",
            flags: 0x200,
        };
        assert_eq!(remote_video(&remote, t), Decision::Block);
        assert_eq!(remote_video(&url, t), Decision::Block);
        assert_eq!(remote_video(&host, t), Decision::Continue);
        assert_eq!(remote_video(&stream, t), Decision::Continue);
    }

    #[test]
    fn prep_read_msg_gates_only_a_hostile_join_party() {
        let t = &CountOnly;
        let f = |msg_type| {
            let p = RefCell::new(hostile_join_party());
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                t,
            )
        };
        assert_eq!(f(0x10), Decision::Block);
        assert_eq!(f(0x11), Decision::Continue);
    }

    #[test]
    fn prep_read_msg_gates_a_hostile_lobby_state_of_either_type() {
        let t = &CountOnly;
        let f = |msg_type| {
            let p = RefCell::new(hostile_lobby_state());
            prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                t,
            )
        };
        assert_eq!(f(2), Decision::Block);
        assert_eq!(f(3), Decision::Block);
        assert_eq!(f(4), Decision::Continue);
    }

    #[test]
    fn prep_read_msg_gates_a_hostile_heartbeat() {
        let t = &CountOnly;
        let f = |msg_type| {
            let p = RefCell::new(hostile_heartbeat());
            let d = prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                t,
            );
            (d, p.borrow().log.is_empty())
        };
        assert_eq!(f(7), (Decision::Block, false));
        assert_eq!(f(0x107), (Decision::Block, true));
        assert_eq!(f(8), (Decision::Continue, true));
    }

    #[test]
    fn host_disconnect_gates_only_a_non_host_sender() {
        let t = &CountOnly;
        let f = |session_host, sender| {
            host_disconnect(
                &HostDisconnectInput {
                    parse_ok: true,
                    carried_xuid: 5,
                    session_host,
                    sender,
                },
                t,
            )
        };
        assert_eq!(f(5, 6), Decision::Block);
        assert_eq!(f(5, 5), Decision::Continue);
        assert_eq!(f(0, 6), Decision::Continue);
    }

    #[test]
    fn prep_read_msg_refuses_an_unknown_type_unwalked() {
        let t = &CountOnly;
        let f = |msg_type| {
            let p = RefCell::new(ScriptedPackager::new(&[]));
            let d = prep_read_msg(
                &LobbyMsgInput {
                    msg_type,
                    packager: &p,
                },
                t,
            );
            assert!(p.borrow().log.is_empty(), "{msg_type:#x}");
            d
        };
        for ty in [0, 1, 8, 0x1E, 0x20] {
            assert_eq!(f(ty), Decision::Continue, "{ty:#x}");
        }
        for ty in [0x21, 0x25, 0x26, 0xFF, 0x110, -1, i32::MIN] {
            assert_eq!(f(ty), Decision::Block, "{ty:#x}");
        }
    }

    #[test]
    fn prep_read_msg_observes_the_unvalidated_types_without_blocking() {
        let t = &CountOnly;
        for ty in [0x0F, 0x16, 0x1E] {
            let p = RefCell::new(ScriptedPackager::new(&[]));
            let d = prep_read_msg(
                &LobbyMsgInput {
                    msg_type: ty,
                    packager: &p,
                },
                t,
            );
            assert_eq!(d, Decision::Continue, "{ty:#x}");
            assert!(p.borrow().log.is_empty(), "{ty:#x}");
        }
    }

    #[test]
    fn package_field_gates_a_read_and_never_a_write() {
        let t = &CountOnly;
        let f = |reading| {
            package_field(
                &PackageFieldInput {
                    key: c"membercount",
                    value: 19,
                    reading,
                },
                t,
            )
        };
        assert_eq!(f(true), Decision::Block);
        assert_eq!(f(false), Decision::Continue);
    }

    #[test]
    fn package_field_gates_a_null_session_lobby_type() {
        let t = &CountOnly;
        let f = |value, reading| {
            package_field(
                &PackageFieldInput {
                    key: c"lobbytype",
                    value,
                    reading,
                },
                t,
            )
        };
        assert_eq!(f(2, true), Decision::Block);
        assert_eq!(f(1, true), Decision::Continue);
        assert_eq!(f(0, true), Decision::Continue);
        assert_eq!(f(2, false), Decision::Continue, "a write is never gated");
    }

    #[test]
    fn package_element_gates_an_overflowed_read_and_never_a_write() {
        let t = &CountOnly;
        let f = |reading, overflowed| {
            package_element(
                &PackageElementInput {
                    reading,
                    overflowed,
                },
                t,
            )
        };
        assert_eq!(f(true, true), Decision::Block);
        assert_eq!(f(true, false), Decision::Continue);
        assert_eq!(f(false, true), Decision::Continue);
        assert_eq!(f(false, false), Decision::Continue);
    }

    fn enforced_reliable_data(datamask: u32) -> (Decision, String) {
        let t = crate::protections::recording::Recording::new();
        t.now.set(1_000_000);
        let sw = Switch::new(
            "NET-050",
            crate::protections::Stage::Beta,
            crate::protections::Mode::Enforce,
            crate::protections::Lock::Free,
        );
        let i = ReliableDataInput {
            parse_ok: true,
            datamask,
            session_leader: 1,
            sender: 2,
        };
        (reliable_data_with(&sw, &i, &t), t.lines().join("\n"))
    }

    #[test]
    fn enforce_refuses_a_non_leaders_disconnect_only() {
        use crate::protections::net::reliable_data::{
            DISCONNECT_BIT, LEADER_ACTIVITY_BIT, PLATFORM_SESSION_BIT,
        };
        const READY_UP: u32 = 0x80;
        let (d, lines) = enforced_reliable_data(DISCONNECT_BIT | READY_UP);
        assert_eq!(d, Decision::Block);
        assert!(
            lines.contains("blocked class=reliable-data-non-leader-disconnect"),
            "{lines}"
        );
        for bit in [LEADER_ACTIVITY_BIT, PLATFORM_SESSION_BIT] {
            let (d, lines) = enforced_reliable_data(bit | READY_UP);
            assert_eq!(d, Decision::Continue);
            assert!(lines.contains("recorded class="), "{lines}");
            assert!(!lines.contains("block"), "{lines}");
        }
        assert_eq!(enforced_reliable_data(READY_UP).0, Decision::Continue);
    }

    #[test]
    fn a_class_never_refused_is_summed_up_as_recorded() {
        use crate::protections::activity::{Activity, class_name, render_summary};
        use crate::protections::net::reliable_data::{
            DISCONNECT_BIT, PLATFORM_SESSION_BIT, ReliableDataClass,
        };
        use crate::protections::{Lock, Mode, Stage, activity::ActKind, recording::Recording};
        static ACT: Activity =
            Activity::new("NET-050", ActKind::Gate, class_name::<ReliableDataClass>);
        for (mode, disconnect) in [(Mode::Enforce, "blocked"), (Mode::Observe, "would block")] {
            let sw = Switch::new("NET-050", Stage::Beta, mode, Lock::Free).with_activity(&ACT);
            for datamask in [PLATFORM_SESSION_BIT, DISCONNECT_BIT] {
                let i = ReliableDataInput {
                    parse_ok: true,
                    datamask,
                    session_leader: 1,
                    sender: 2,
                };
                let _ = reliable_data_with(&sw, &i, &Recording::new());
            }
            let mut line = String::new();
            assert!(render_summary(&ACT, &ACT.take(), 5000, false, &mut line));
            assert_eq!(
                line,
                format!(
                    "protect: NET-050 last 5s: checked 2, passed 0, {disconnect} 1, recorded 1 \
                     (reliable-data-non-leader-disconnect x1, \
                     reliable-data-non-leader-platform-session x1)"
                )
            );
        }
    }

    #[test]
    fn client_reliable_ack_blocks_an_ack_ahead_of_the_sequence() {
        let t = &CountOnly;
        let f = |sequence, acknowledge| {
            client_reliable_ack(
                &ReliableAckInput {
                    sequence,
                    acknowledge,
                },
                t,
            )
        };
        assert_eq!(f(40, 41), Decision::Block);
        assert_eq!(f(40, i32::MAX), Decision::Block);
        assert_eq!(f(40, 40), Decision::Continue);
        assert_eq!(f(i32::MIN, i32::MAX), Decision::Continue);
    }

    #[test]
    fn paragon_icon_blocks_an_id_or_record_outside_the_table() {
        let t = &CountOnly;
        let f = |id, record| paragon_icon(&ParagonIconInput { id, record }, t);
        assert_eq!(f(-1, Some(0)), Decision::Block);
        assert_eq!(f(64, Some(0)), Decision::Block);
        assert_eq!(f(0, None), Decision::Block);
        assert_eq!(f(63, Some(64)), Decision::Block);
        assert_eq!(f(0, Some(0)), Decision::Continue);
        assert_eq!(f(63, Some(63)), Decision::Continue);
    }

    #[test]
    fn native_load_observes_without_blocking() {
        use contracts::mods_answers::Answer;
        let t = &CountOnly;
        let before = registry::STEAM_027.fired();
        for answer in [None, Some(Answer::Deny), Some(Answer::Allow)] {
            assert_eq!(
                native_load(&NativeLoadInput { answer }, t),
                Decision::Continue
            );
        }
        assert!(registry::STEAM_027.fired() >= before + 2);
    }

    #[test]
    fn require_path_blocks_what_does_not_fit() {
        let t = &CountOnly;
        let f = |len| require_path(&RequirePathInput { len }, t);
        assert_eq!(f(0xFE), Decision::Continue);
        assert_eq!(f(0xFF), Decision::Continue);
        assert_eq!(f(0x100), Decision::Block);
    }

    #[test]
    fn gs_p2p_pending_blocks_what_the_pump_cannot_read() {
        let t = &CountOnly;
        let f = |size| gs_p2p_pending(&GsP2pInput { size }, t);
        assert_eq!(f(0), Decision::Continue);
        assert_eq!(f(0xFFF), Decision::Continue);
        assert_eq!(f(0x1000), Decision::Block);
        assert_eq!(f(u32::MAX), Decision::Block);
    }
}
