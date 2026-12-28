// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::cell::RefCell;

use contracts::mods_answers::Answer;
use game_data::layout::p2p_ticket::{KIND_TICKET, LENGTH, RECORD_SIZE};
use game_data::netproto::msg_type;

use super::fixtures::{HOST, MEMBER};
use crate::lua::open_url::{OpenUrl, OpenUrlClass, OpenUrlInput};
use crate::protections::net::agreement_response::AgreementResponse;
use crate::protections::net::client_disconnect::ClientDisconnect;
use crate::protections::net::client_reliable_ack::ClientReliableAck;
use crate::protections::net::configstring_index::ConfigStringIndex;
use crate::protections::net::connection_gate::ConnectionGate;
use crate::protections::net::content_relay::ContentRelay;
use crate::protections::net::element_overflow::ElementOverflow;
use crate::protections::net::heartbeat_nominees::HeartbeatNominees;
use crate::protections::net::host_disconnect_sender::HostDisconnectSender;
use crate::protections::net::join_party::JoinParty;
use crate::protections::net::lobby_inspect::scripted::{
    ScriptedPackager, hostile_heartbeat, hostile_join_party, hostile_lobby_state,
};
use crate::protections::net::lobby_state::{LobbyState, LobbyStateGame};
use crate::protections::net::member_count::MemberCount;
use crate::protections::net::migrate_start::MigrateStart;
use crate::protections::net::migrate_test::MigrateTest;
use crate::protections::net::msg_type_range::MsgTypeRange;
use crate::protections::net::null_session_lobby_type::NullSessionLobbyType;
use crate::protections::net::peer_info::PeerInfo;
use crate::protections::net::reliable_data::{DISCONNECT_BIT, ReliableData};
use crate::protections::net::server_dvar::{Route, ServerDvar, ServerDvarWrite};
use crate::protections::net::unvalidated_lobby_types::UnvalidatedLobbyTypes;
use crate::protections::net::voice_subpacket::VoiceSubpacket;
use crate::protections::net::voice_subpacket_walk::VoiceSubpacketWalk;
use crate::protections::registry::REGISTRY;
use crate::protections::sites::*;
use crate::protections::steam::asset_pointer::{AssetPointer, AssetPointers};
use crate::protections::steam::asset_stream::{AssetLoad, AssetStream, Block};
use crate::protections::steam::chunk_length::{Chunk, ChunkLength};
use crate::protections::steam::demo_xanim_cap::{DEMO_MAX_XANIMS, DemoXanimCap};
use crate::protections::steam::gs_p2p_oversize::GsP2pOversize;
use crate::protections::steam::io_open::{Access, IoOpen, IoOpenInput, Place};
use crate::protections::steam::io_popen::IoPopen;
use crate::protections::steam::lui_model_spam::LuiModelSpam;
use crate::protections::steam::lui_notify_rate::LuiNotifyRate;
use crate::protections::steam::native_load::NativeLoad;
use crate::protections::steam::own_files::{OwnFiles, OwnFilesClass, OwnFilesInput};
use crate::protections::steam::paragon_icon_index::ParagonIconIndex;
use crate::protections::steam::remote_video_url::RemoteVideoUrl;
use crate::protections::steam::require_path::RequirePath;
use crate::protections::steam::ticket_record::TicketRecord;
use crate::protections::{
    CountOnly, Decision, Lock, Mode, Protection, Stage, Switch, check, record,
};

fn switch(id: &'static str, mode: Mode) -> Switch {
    Switch::new(id, Stage::Beta, mode, Lock::Free)
}

/// The input is built again for every use: a scripted message can be read once.
macro_rules! judged {
    ($ids:ident, $p:ty, $attack:expr, $normal:expr) => {
        let id = <$p>::ID;
        for (mode, want, fired) in [
            (Mode::Off, Decision::Continue, 0),
            (Mode::Observe, Decision::Continue, 1),
            (Mode::Enforce, Decision::Block, 1),
        ] {
            let sw = switch(id, mode);
            let d = check::<$p>(&sw, &$normal, &CountOnly);
            assert_eq!(
                (d, sw.fired()),
                (Decision::Continue, 0),
                "{id} {mode:?} normal"
            );
            let d = check::<$p>(&sw, &$attack, &CountOnly);
            assert_eq!((d, sw.fired()), (want, fired), "{id} {mode:?} attack");
        }
        $ids.push(id);
    };
}

macro_rules! recorded {
    ($ids:ident, $p:ty, $attack:expr, $normal:expr) => {
        let id = <$p>::ID;
        for (mode, fired) in [(Mode::Off, 0), (Mode::Observe, 1), (Mode::Enforce, 1)] {
            let sw = switch(id, mode);
            record::<$p>(&sw, &$normal, &CountOnly);
            assert_eq!(sw.fired(), 0, "{id} {mode:?} normal");
            record::<$p>(&sw, &$attack, &CountOnly);
            assert_eq!(sw.fired(), fired, "{id} {mode:?} attack");
        }
        $ids.push(id);
    };
}

macro_rules! lobby {
    ($ty:expr, $packager:expr) => {
        LobbyMsgInput {
            msg_type: $ty,
            packager: &RefCell::new($packager),
        }
    };
}

/// A message whose reader succeeds everywhere, with every count at zero.
fn well_formed() -> ScriptedPackager {
    let mut p = ScriptedPackager::new(&[true; 512]);
    p.follow_elements = true;
    p
}

fn field(key: &core::ffi::CStr, value: i64) -> PackageFieldInput<'_> {
    PackageFieldInput {
        key,
        value,
        reading: true,
    }
}

fn carried(carried_xuid: u64, carried_is_member: bool) -> CarriedXuidInput {
    CarriedXuidInput {
        parse_ok: true,
        carried_xuid,
        sender: MEMBER,
        carried_is_member,
    }
}

fn ticket(length: u32) -> Vec<u8> {
    let mut r = vec![0u8; RECORD_SIZE];
    r[..4].copy_from_slice(&KIND_TICKET.to_le_bytes());
    r[LENGTH..LENGTH + 4].copy_from_slice(&length.to_le_bytes());
    r
}

fn network_rows(ids: &mut Vec<&'static str>) {
    judged!(
        ids,
        MemberCount,
        field(c"membercount", 19),
        field(c"membercount", 18)
    );
    judged!(
        ids,
        NullSessionLobbyType,
        field(c"lobbytype", 2),
        field(c"lobbytype", 1)
    );
    let element = |overflowed| PackageElementInput {
        reading: true,
        overflowed,
    };
    judged!(ids, ElementOverflow, element(true), element(false));
    judged!(
        ids,
        JoinParty,
        lobby!(msg_type::JOIN_PARTY, hostile_join_party()),
        lobby!(msg_type::JOIN_PARTY, well_formed())
    );
    judged!(
        ids,
        LobbyState,
        lobby!(msg_type::LOBBY_STATE, hostile_lobby_state()),
        lobby!(msg_type::LOBBY_STATE, well_formed())
    );
    judged!(
        ids,
        LobbyStateGame,
        lobby!(msg_type::LOBBY_STATE_GAME, hostile_lobby_state()),
        lobby!(msg_type::LOBBY_STATE_GAME, well_formed())
    );
    judged!(
        ids,
        HeartbeatNominees,
        lobby!(msg_type::HOST_HEARTBEAT, hostile_heartbeat()),
        lobby!(msg_type::HOST_HEARTBEAT, ScriptedPackager::new(&[true; 3]))
    );
    judged!(
        ids,
        MsgTypeRange,
        lobby!(0x21, well_formed()),
        lobby!(0x20, well_formed())
    );
    judged!(
        ids,
        UnvalidatedLobbyTypes,
        lobby!(msg_type::VOICE_PACKET, well_formed()),
        lobby!(msg_type::JOIN_PARTY, well_formed())
    );
    let host_left = |sender| HostDisconnectInput {
        parse_ok: true,
        carried_xuid: HOST,
        session_host: HOST,
        sender,
    };
    judged!(
        ids,
        HostDisconnectSender,
        host_left(MEMBER),
        host_left(HOST)
    );
    let ack = |acknowledge| ReliableAckInput {
        sequence: 100,
        acknowledge,
    };
    judged!(ids, ClientReliableAck, ack(101), ack(100));
    judged!(ids, ConfigStringIndex, 3631, 3629);
    let write = |saved| ServerDvarWrite {
        route: Route::Replicated,
        flags: Some(0),
        saved,
    };
    judged!(ids, ServerDvar, write(true), write(false));
    judged!(
        ids,
        ClientDisconnect,
        carried(HOST, true),
        carried(MEMBER, true)
    );
    judged!(ids, PeerInfo, carried(HOST, true), carried(MEMBER, true));
    judged!(
        ids,
        AgreementResponse,
        carried(HOST, true),
        carried(MEMBER, true)
    );
    judged!(ids, MigrateTest, carried(HOST, true), carried(MEMBER, true));
    judged!(ids, MigrateStart, carried(HOST, false), carried(HOST, true));
    let piece = |length| VoiceSubpacketInput { length };
    judged!(ids, VoiceSubpacket, piece(0), piece(1));
    let voice = |talker, declared| VoicePacketInput {
        talker,
        declared,
        count: 2,
        data: &[2, 0, 2, 0],
    };
    judged!(ids, VoiceSubpacketWalk, voice(0, 3), voice(17, 4));
    let command = |sender| ReliableDataInput {
        parse_ok: true,
        datamask: DISCONNECT_BIT,
        session_leader: HOST,
        sender,
    };
    judged!(ids, ReliableData, command(MEMBER), command(HOST));
    let relay = |sender| ContentRelayInput {
        parse_ok: true,
        session_host: HOST,
        sender,
    };
    judged!(ids, ContentRelay, relay(MEMBER), relay(HOST));
    let connection = |admitted| ConnectionInput {
        admitted,
        player: true,
        auth_ready: true,
        busy: false,
    };
    judged!(ids, ConnectionGate, connection(false), connection(true));
}

fn steam_rows(ids: &mut Vec<&'static str>) {
    let notify = |argc, within_rate| LuiNotifyInput {
        argc,
        count: 2,
        len: 9,
        within_rate,
    };
    judged!(ids, LuiModelSpam, notify(9, true), notify(5, true));
    judged!(ids, LuiNotifyRate, notify(5, false), notify(5, true));
    let start = |client_num| VideoInput::ClientCommand {
        client_num,
        command: b"video_start",
    };
    judged!(ids, RemoteVideoUrl, start(2), start(0));
    judged!(ids, DemoXanimCap, DEMO_MAX_XANIMS, DEMO_MAX_XANIMS - 1);
    let icon = |id| ParagonIconInput {
        id,
        record: Some(0),
    };
    judged!(ids, ParagonIconIndex, icon(64), icon(63));
    let library = |answer| NativeLoadInput { answer };
    judged!(
        ids,
        NativeLoad,
        library(Some(Answer::Deny)),
        library(Some(Answer::Allow))
    );
    let require = |len| RequirePathInput { len };
    judged!(ids, RequirePath, require(0x1000), require(12));
    let packet = |size| GsP2pInput { size };
    judged!(ids, GsP2pOversize, packet(0x1000), packet(0xFFF));
    let link = |refused| OpenUrlInput { refused };
    judged!(ids, OpenUrl, link(Some(OpenUrlClass::NotWeb)), link(None));
    judged!(
        ids,
        OwnFiles,
        OwnFilesInput {
            refused: Some(OwnFilesClass::ConfRead),
        },
        OwnFilesInput { refused: None }
    );
    let (long, fits) = (ticket(0x401), ticket(0x400));
    let read = |data| P2pInput {
        data,
        msg_size: RECORD_SIZE as u32,
    };
    judged!(ids, TicketRecord, read(&long), read(&fits));
    let chunk = |unpacked| Chunk {
        packing: 1,
        stored: 0x100,
        unpacked,
        source: 0x10_0000,
        ring: 0x10_0000,
    };
    judged!(ids, ChunkLength, chunk(0x4_0001), chunk(0x4_0000));
}

fn recorder_rows(ids: &mut Vec<&'static str>) {
    let block = Some(Block {
        base: 0x1000,
        size: 0x100,
    });
    let load = |size| AssetLoad {
        index: 1,
        block,
        dest: 0x1000,
        size,
        deferred: 0,
    };
    recorded!(ids, AssetStream, load(0x101), load(0x100));
    let pointer = |offset| AssetPointer {
        index: 1,
        offset,
        reads: 8,
        block,
    };
    recorded!(ids, AssetPointers, pointer(0xF9), pointer(0xF8));
}

#[test]
fn every_switch_does_what_its_mode_says() {
    let mut ids = Vec::new();
    network_rows(&mut ids);
    steam_rows(&mut ids);
    recorder_rows(&mut ids);

    let sw = switch("STEAM-035", Mode::Enforce);
    let opened = IoOpenInput {
        opened: Some((Access::Write, Place::Elsewhere)),
    };
    record::<IoOpen>(&sw, &opened, &CountOnly);
    assert_eq!(sw.fired(), 1, "every open is recorded");
    for (mode, want) in [
        (Mode::Off, Decision::Continue),
        (Mode::Observe, Decision::Continue),
        (Mode::Enforce, Decision::Block),
    ] {
        let sw = switch("STEAM-036", mode);
        assert_eq!(check::<IoPopen>(&sw, &(), &CountOnly), want, "{mode:?}");
    }
    ids.extend([IoOpen::ID, IoPopen::ID]);

    /// Judged elsewhere: no `Protection` input, or its attacks run through a whole engine.
    const ELSEWHERE: [&str; 6] = [
        "STEAM-018",
        "STEAM-024",
        "STEAM-030",
        "STEAM-041",
        "NET-045",
        "CFG-017",
    ];
    ids.extend(ELSEWHERE);
    ids.sort_unstable();
    let mut want: Vec<_> = REGISTRY.iter().map(|s| s.id()).collect();
    want.sort_unstable();
    assert_eq!(
        ids, want,
        "a switch without a row, or a row without a switch"
    );
}
