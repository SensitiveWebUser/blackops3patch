// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;
use core::ffi::CStr;

use super::carried_ids::{CarriedIds, IdLines};
use super::net::agreement_response::AgreementResponse;
use super::net::client_disconnect::ClientDisconnect;
use super::net::client_reliable_ack::ClientReliableAck;
use super::net::connection_gate::ConnectionGate;
use super::net::content_relay::ContentRelay;
use super::net::element_overflow::ElementOverflow;
use super::net::heartbeat_nominees::HeartbeatNominees;
use super::net::host_disconnect_sender::HostDisconnectSender;
use super::net::join_party::JoinParty;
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
use super::once::{LOBBY_MESSAGE, REQUIRE, VOICE_PACKET};
use super::steam::gs_p2p_oversize::GsP2pOversize;
use super::steam::lui_model_spam::LuiModelSpam;
use super::steam::lui_notify_rate::LuiNotifyRate;
use super::steam::native_load::NativeLoad;
use super::steam::paragon_icon_index::ParagonIconIndex;
use super::steam::remote_video_url::RemoteVideoUrl;
use super::steam::require_path::RequirePath;
use super::steam::ticket_record::TicketRecord;
use super::{
    Decision, Mode, Protection, Switch, Telemetry, check, check_each, gate, gate_each, record,
};
use crate::net::menu::Variant;
use crate::net::packager::Packager;
use game_data::netproto::msg_type;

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
    let t = &LOBBY_MESSAGE.of(t);
    Decision::Continue
        .and(|| gate::<MsgTypeRange>(i, t))
        .and(|| match i.msg_type {
            msg_type::JOIN_PARTY => gate_each::<JoinParty>(i, "join-party message", t),
            msg_type::LOBBY_STATE => gate::<LobbyState>(i, t),
            msg_type::LOBBY_STATE_GAME => gate::<LobbyStateGame>(i, t),
            msg_type::HOST_HEARTBEAT => gate::<HeartbeatNominees>(i, t),
            _ => Decision::Continue,
        })
        .and(|| gate::<UnvalidatedLobbyTypes>(i, t))
}

pub struct PackageFieldInput<'a> {
    pub key: &'a CStr,
    pub value: i64,
    pub reading: bool,
}

/// Gates only reads: a write must always continue.
#[inline]
pub fn package_field(i: &PackageFieldInput<'_>, t: &impl Telemetry) -> Decision {
    if !i.reading {
        return Decision::Continue;
    }
    let t = &LOBBY_MESSAGE.of(t);
    Decision::Continue
        .and(|| gate::<MemberCount>(i, t))
        .and(|| gate::<NullSessionLobbyType>(i, t))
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
    gate::<ElementOverflow>(i, &LOBBY_MESSAGE.of(t))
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
    gate_each::<HostDisconnectSender>(i, "host-disconnect message", t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CarriedXuidInput {
    pub parse_ok: bool,
    pub carried_xuid: u64,
    pub sender: u64,
    pub carried_is_member: bool,
}

fn carried_xuid<P: for<'a> Protection<Input<'a> = CarriedXuidInput>>(
    i: &CarriedXuidInput,
    what: &str,
    lines: &IdLines,
    t: &impl Telemetry,
) -> Decision {
    let d = gate_each::<P>(i, what, t);
    if P::switch().mode() != Mode::Off {
        let ids = CarriedIds::of(i.parse_ok, i.carried_xuid, i.sender, i.carried_is_member);
        lines.log(P::ID, ids, t);
    }
    d
}

#[inline]
pub fn client_disconnect(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<ClientDisconnect>(i, "client-disconnect message", &IDS, t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct VoiceSubpacketInput {
    pub length: u32,
}

#[inline]
pub fn voice_subpacket(i: &VoiceSubpacketInput, t: &impl Telemetry) -> Decision {
    gate_each::<VoiceSubpacket>(i, "voice sub-packet", &VOICE_PACKET.of(t))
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
    gate_each::<VoiceSubpacketWalk>(i, "voice packet", t)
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
    reliable_data_with(ReliableData::switch(), i, t)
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
    carried_xuid::<AgreementResponse>(i, "join-agreement response", &IDS, t)
}

#[inline]
pub fn migrate_test(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<MigrateTest>(i, "migrate-test message", &IDS, t)
}

#[inline]
pub fn migrate_start(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<MigrateStart>(i, "migrate-start message", &IDS, t)
}

#[inline]
pub fn peer_info(i: &CarriedXuidInput, t: &impl Telemetry) -> Decision {
    static IDS: IdLines = IdLines::new();
    carried_xuid::<PeerInfo>(i, "peer-to-peer-info message", &IDS, t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContentRelayInput {
    pub parse_ok: bool,
    pub session_host: u64,
    pub sender: u64,
}

#[inline]
pub fn content_relay(i: &ContentRelayInput, t: &impl Telemetry) -> Decision {
    gate_each::<ContentRelay>(i, "content-relay message", t)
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
    lui_notify_with(LuiModelSpam::switch(), LuiNotifyRate::switch(), i, t)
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
    gate_each::<RemoteVideoUrl>(i, what, t)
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
    gate::<TicketRecord>(i, t)
}

pub use super::net::connection_gate::ConnectionInput;

/// A Block leaves the session request unanswered.
#[inline]
pub fn accept_p2p_session(i: &ConnectionInput, t: &impl Telemetry) -> Decision {
    gate::<ConnectionGate>(i, t)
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
    gate::<ClientReliableAck>(i, t)
}

pub use super::steam::paragon_icon_index::ParagonIconInput;

#[inline]
pub fn paragon_icon(i: &ParagonIconInput, t: &impl Telemetry) -> Decision {
    gate::<ParagonIconIndex>(i, t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NativeLoadInput {
    pub answer: Option<contracts::mods_answers::Answer>,
}

#[inline]
pub fn native_load(i: &NativeLoadInput, t: &impl Telemetry) -> Decision {
    gate_each::<NativeLoad>(i, "script library load", t)
}

pub use super::steam::require_path::RequirePathInput;

#[inline]
pub fn require_path(i: &RequirePathInput, t: &impl Telemetry) -> Decision {
    gate::<RequirePath>(i, &REQUIRE.of(t))
}

pub use super::steam::gs_p2p_oversize::GsP2pInput;

/// A Block drains and discards the packet instead of leaving it pending.
#[inline]
pub fn gs_p2p_pending(i: &GsP2pInput, t: &impl Telemetry) -> Decision {
    gate::<GsP2pOversize>(i, t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::net::lobby_inspect::scripted::{
        ScriptedPackager, hostile_join_party, well_formed,
    };
    use crate::protections::recording::switch;
    use crate::protections::{CountOnly, Mode, registry};

    #[test]
    fn every_site_continues_on_benign_input() {
        let t = &CountOnly;
        let bytes = [0u8; 8];
        let lobby = RefCell::new(ScriptedPackager::new(&[]));
        let own = CarriedXuidInput {
            parse_ok: true,
            carried_xuid: 0x0110_0000_0000_0001,
            sender: 0x0110_0000_0000_0001,
            carried_is_member: true,
        };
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
            package_field(
                &PackageFieldInput {
                    key: c"membercount",
                    value: 18,
                    reading: true,
                },
                t,
            ),
            package_field(
                &PackageFieldInput {
                    key: c"lobbytype",
                    value: 1,
                    reading: true,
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
            client_disconnect(&own, t),
            agreement_response(&own, t),
            migrate_test(&own, t),
            migrate_start(&own, t),
            peer_info(&own, t),
            content_relay(
                &ContentRelayInput {
                    parse_ok: true,
                    session_host: 1,
                    sender: 1,
                },
                t,
            ),
            voice_subpacket(&VoiceSubpacketInput { length: 1 }, t),
            voice_packet(
                &VoicePacketInput {
                    talker: 0,
                    declared: 2,
                    count: 1,
                    data: &[2, 0],
                },
                t,
            ),
            reliable_data(
                &ReliableDataInput {
                    parse_ok: true,
                    datamask: u32::MAX,
                    session_leader: 1,
                    sender: 1,
                },
                t,
            ),
            paragon_icon(
                &ParagonIconInput {
                    id: 63,
                    record: Some(63),
                },
                t,
            ),
            native_load(
                &NativeLoadInput {
                    answer: Some(contracts::mods_answers::Answer::Allow),
                },
                t,
            ),
            require_path(&RequirePathInput { len: 0xFF }, t),
            gs_p2p_pending(&GsP2pInput { size: 0xFFF }, t),
        ];
        assert!(all.iter().all(|&d| d == Decision::Continue));
    }

    #[test]
    fn a_carried_id_check_that_is_off_writes_no_ids() {
        use crate::protections::Evidence;
        use crate::protections::net::peer_info::PeerInfoClass;
        use crate::protections::recording::Recording;
        static SWITCH: Switch = switch("TST-048", Mode::Observe);
        struct Passes;
        impl Protection for Passes {
            const ID: &'static str = "TST-048";
            type Input<'a> = CarriedXuidInput;
            type Class = PeerInfoClass;
            fn switch() -> &'static Switch {
                &SWITCH
            }
            fn inspect(_: &CarriedXuidInput) -> Option<Evidence<PeerInfoClass>> {
                None
            }
        }
        let i = CarriedXuidInput {
            parse_ok: true,
            carried_xuid: 1,
            sender: 2,
            carried_is_member: true,
        };
        for (mode, want) in [(Mode::Off, 0), (Mode::Observe, 1), (Mode::Enforce, 1)] {
            let _ = SWITCH.set(mode);
            let t = Recording::new();
            let _ = carried_xuid::<Passes>(&i, "message", &IdLines::new(), &t);
            let ids = t.lines().iter().filter(|l| l.contains(" ids: ")).count();
            assert_eq!(ids, want, "{mode:?}");
        }
    }

    #[test]
    fn prep_read_msg_reports_activity() {
        use crate::protections::activity::NET_036;
        use crate::protections::recording::{Recording, counts};
        let _serial = crate::protections::recording::serial();
        let t = Recording::new();
        t.now.set(10_000);
        let _ = NET_036.take();
        let run = |ty, p: ScriptedPackager| p.asked(ty, |i| prep_read_msg(i, &t)).0;
        assert_eq!(run(0x10, well_formed()), Decision::Continue);
        t.advance(1_000);
        assert_eq!(run(0x10, hostile_join_party()), Decision::Block);
        assert_eq!(run(0x11, ScriptedPackager::new(&[])), Decision::Continue);
        assert_eq!(counts(&NET_036), (2, 1, 1, 0));
        assert_eq!(
            t.checked(),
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
        assert_eq!(
            t.checked(),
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
        assert_eq!(
            t.checked(),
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
        assert_eq!(
            t.checked(),
            [
                "protect: STEAM-027 checked script library load: passed",
                "protect: STEAM-027 checked script library load: would block \
                 (native-load-denied)",
            ]
        );
    }

    #[test]
    fn lui_notify_blocks_a_bad_shape_and_only_watches_the_rate() {
        let t = &CountOnly;
        let (shape, rate) = (registry::STEAM_019.fired(), registry::STEAM_034.fired());
        for (argc, len, within_rate, want) in [
            (9, 17, true, Decision::Block),
            (5, 9, false, Decision::Continue),
        ] {
            let i = LuiNotifyInput {
                argc,
                count: 2,
                len,
                within_rate,
            };
            assert_eq!(lui_notify(&i, t), want);
        }
        assert!(registry::STEAM_019.fired() > shape);
        assert!(registry::STEAM_034.fired() > rate);
    }

    #[test]
    fn lui_notify_chains_the_shape_before_the_rate() {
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
            let shape = switch("TST-019", shape_mode);
            let rate = switch("TST-034", rate_mode);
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
    fn prep_read_msg_refuses_an_unknown_type_unwalked() {
        let t = &CountOnly;
        let f = |ty| {
            let (d, log) = ScriptedPackager::new(&[]).asked(ty, |i| prep_read_msg(i, t));
            assert!(log.is_empty(), "{ty:#x}");
            d
        };
        for ty in [0, 1, 8, 0x1E, 0x20] {
            assert_eq!(f(ty), Decision::Continue, "{ty:#x}");
        }
        for ty in [0x21, 0x25, 0x26, 0xFF, 0x110, -1, i32::MIN] {
            assert_eq!(f(ty), Decision::Block, "{ty:#x}");
        }
    }

    fn enforced_reliable_data(datamask: u32) -> (Decision, String) {
        let t = crate::protections::recording::Recording::new();
        t.now.set(1_000_000);
        let sw = switch("NET-050", Mode::Enforce);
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
        use crate::protections::activity::{Activity, class_name};
        use crate::protections::net::reliable_data::{
            DISCONNECT_BIT, PLATFORM_SESSION_BIT, ReliableDataClass,
        };
        use crate::protections::{
            activity::ActKind,
            recording::{Recording, summary_of},
        };
        static ACT: Activity =
            Activity::new("NET-050", ActKind::Gate, class_name::<ReliableDataClass>);
        for (mode, disconnect) in [(Mode::Enforce, "blocked"), (Mode::Observe, "would block")] {
            let sw = switch("NET-050", mode).with_activity(&ACT);
            for datamask in [PLATFORM_SESSION_BIT, DISCONNECT_BIT] {
                let i = ReliableDataInput {
                    parse_ok: true,
                    datamask,
                    session_leader: 1,
                    sender: 2,
                };
                let _ = reliable_data_with(&sw, &i, &Recording::new());
            }
            assert_eq!(
                summary_of(&ACT, &ACT.take()),
                format!(
                    "protect: NET-050 last 5s: checked 2, passed 0, {disconnect} 1, recorded 1 \
                     (reliable-data-non-leader-disconnect x1, \
                     reliable-data-non-leader-platform-session x1)"
                )
            );
        }
    }
}
