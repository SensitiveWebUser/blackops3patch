// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::activity;
use super::{Lock, Mode, Stage, Switch};

macro_rules! switches {
    ($(
        $name:ident = $id:literal, $stage:expr, $mode:expr, $lock:expr, $($activity:ident,)?
            $guards:literal;
    )*) => {
        $(
            pub static $name: Switch = Switch::new($id, $stage, $mode, $lock)
                $(.with_activity(&$activity::$name))?
                .guarding($guards);
        )*

        pub static REGISTRY: &[&Switch] = &[$(&$name),*];
    };
}

switches! {
    NET_034 = "NET-034", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Lobby counts that are too large or negative";
    NET_035 = "NET-035", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Reads past the end of a lobby message";
    NET_036 = "NET-036", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Join-party messages that overfill the member list";
    NET_037 = "NET-037", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Lobby-state messages with oversized or inconsistent lists";
    NET_038 = "NET-038", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Lobby-game-state messages with oversized or inconsistent lists";
    NET_039 = "NET-039", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Host heartbeats with more than 18 nominees";
    NET_040 = "NET-040", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Lobby message types outside the game's range";
    NET_041 = "NET-041", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "A forged \"the host left\" message";
    NET_042 = "NET-042", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Rare lobby message types: stats upload, server-list info, voice";
    NET_043 = "NET-043", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Lobby types that belong to no session";
    STEAM_018 = "STEAM-018", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Host message text that overflows its buffer";
    STEAM_019 = "STEAM-019", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Host menu events with an impossible argument count";
    STEAM_020 = "STEAM-020", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Videos and cinematics started from a network address";
    STEAM_021 = "STEAM-021", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "The demo recorder's animation list overflowing";
    NET_044 = "NET-044", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "A client confirming commands you never sent";
    STEAM_030 = "STEAM-030", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Server error text used as a format string";
    STEAM_024 = "STEAM-024", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "The game's debug server, reachable from the network";
    STEAM_025 = "STEAM-025", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Player icon IDs outside their table";
    STEAM_027 = "STEAM-027", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Mods and maps loading a DLL without asking";
    STEAM_031 = "STEAM-031", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Over-long script module names and paths";
    STEAM_032 = "STEAM-032", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Oversized P2P packets that freeze a host";
    NET_045 = "NET-045", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Forged traffic, password guessing and players posing as others";
    NET_046 = "NET-046", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "A host writing past the config-string arrays";
    NET_047 = "NET-047", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A server changing protected or saved game settings";
    STEAM_033 = "STEAM-033", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Scripts opening files, shares or programs as links";
    CFG_017 = "CFG-017", Stage::Beta, Mode::Observe, Lock::Free,
        "DLLs loaded from a network share or drive";
    STEAM_034 = "STEAM-034", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Floods of host menu events";
    NET_048 = "NET-048", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A player asking the host to disconnect someone else";
    NET_049 = "NET-049", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Voice pieces of zero length";
    NET_050 = "NET-050", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Leader-only lobby commands from someone who is not the leader";
    NET_051 = "NET-051", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A player setting another player's connectivity";
    NET_052 = "NET-052", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A player overwriting another player's lobby content";
    NET_053 = "NET-053", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Voice pieces that run past the packet, or a speaker who does not exist";
    NET_054 = "NET-054", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A player answering a join question for someone else";
    NET_055 = "NET-055", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "A player answering a host-migration test for someone else";
    NET_056 = "NET-056", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Host migration started towards someone not in the lobby";
    STEAM_035 = "STEAM-035", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Scripts opening files through Lua's `io` library";
    STEAM_036 = "STEAM-036", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Scripts starting programs through Lua's `io.popen`";
    STEAM_037 = "STEAM-037", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Map files that load more data than they asked memory for";
    STEAM_038 = "STEAM-038", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Scripts changing the patch's files or reading its settings";
    STEAM_039 = "STEAM-039", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Map file chunks larger than their buffers";
    STEAM_040 = "STEAM-040", Stage::Beta, Mode::Observe, Lock::Free, activity,
        "Map files that point outside the memory they loaded";
    STEAM_041 = "STEAM-041", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Broken text codes that hang or crash the text reader";
    NET_057 = "NET-057", Stage::Beta, Mode::Enforce, Lock::Free, activity,
        "Connections from players who are not friends or in your lobby";
    STEAM_042 = "STEAM-042", Stage::Stable, Mode::Enforce, Lock::Enforce, activity,
        "Malformed Steam ticket messages between players";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_switch_says_what_its_manifest_says() {
        let manifests = concat!(
            include_str!("../../../../protections/net.toml"),
            include_str!("../../../../protections/steam-hooks.toml"),
            include_str!("../../../../protections/config.toml"),
            include_str!("../../../../protections/exceptions.toml"),
        );
        for sw in REGISTRY {
            let id = format!("id = \"{}\"\n", sw.id());
            let (_, row) = manifests.split_once(&id).unwrap();
            let want = format!("\nguards = {:?}\n", sw.guards);
            let row = row.split("[[protection]]").next().unwrap();
            assert!(
                row.contains(&want),
                "{}: its text must match the manifest: {want}",
                sw.id()
            );
        }
    }

    #[test]
    fn free_betas_contract_matches_the_registry() {
        let free: Vec<_> = REGISTRY
            .iter()
            .filter(|s| s.stage() == Stage::Beta && s.lock() == Lock::Free)
            .collect();
        assert_eq!(
            free.iter().map(|s| s.id()).collect::<Vec<_>>(),
            contracts::protect::FREE_BETAS
        );
        for s in free {
            let enforced = contracts::protect::ENFORCED_BETAS.contains(&s.id());
            let want = if enforced {
                Mode::Enforce
            } else {
                Mode::Observe
            };
            assert_eq!(s.default_mode(), want, "{}", s.id());
        }
    }

    #[test]
    fn only_the_record_only_betas_of_the_contract_never_block() {
        use contracts::protect::{FREE_BETAS, RECORD_ONLY_BETAS};
        let betas = |want: Option<activity::ActKind>| -> Vec<_> {
            REGISTRY
                .iter()
                .filter(|s| FREE_BETAS.contains(&s.id()))
                .filter(|s| s.activity().map(activity::Activity::kind) == want)
                .map(|s| s.id())
                .collect()
        };
        assert_eq!(betas(Some(activity::ActKind::Record)), RECORD_ONLY_BETAS);
        assert_eq!(betas(None), ["CFG-017"]);
        assert_eq!(
            betas(Some(activity::ActKind::Gate)).len(),
            FREE_BETAS.len() - RECORD_ONLY_BETAS.len() - 1
        );
    }
}
