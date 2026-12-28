// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

/// What each switch protects against, in the words of its manifest.
#[cfg_attr(not(windows), allow(dead_code))]
const GUARDS: &[(&str, &str)] = &[
    ("CFG-017", "DLLs loaded from a network share or drive"),
    ("NET-034", "Lobby counts that are too large or negative"),
    ("NET-035", "Reads past the end of a lobby message"),
    (
        "NET-036",
        "Join-party messages that overfill the member list",
    ),
    (
        "NET-037",
        "Lobby-state messages with oversized or inconsistent lists",
    ),
    (
        "NET-038",
        "Lobby-game-state messages with oversized or inconsistent lists",
    ),
    ("NET-039", "Host heartbeats with more than 18 nominees"),
    ("NET-040", "Lobby message types the game has no handler for"),
    ("NET-041", "A forged \"the host left\" message"),
    (
        "NET-042",
        "Rare lobby message types: stats upload, server-list info, voice",
    ),
    ("NET-043", "Lobby types that belong to no session"),
    ("NET-044", "A client confirming commands you never sent"),
    (
        "NET-045",
        "Forged traffic, password guessing and players posing as others",
    ),
    ("NET-046", "A host writing past the config-string arrays"),
    (
        "NET-047",
        "A server changing protected or saved game settings",
    ),
    (
        "NET-048",
        "A player asking the host to disconnect someone else",
    ),
    ("NET-049", "Voice pieces of zero length"),
    (
        "NET-050",
        "Leader-only lobby commands from someone who is not the leader",
    ),
    ("NET-051", "A player setting another player's connectivity"),
    (
        "NET-052",
        "A player overwriting another player's lobby content",
    ),
    (
        "NET-053",
        "Voice pieces that run past the packet, or a speaker who does not exist",
    ),
    (
        "NET-054",
        "A player answering a join question for someone else",
    ),
    (
        "NET-055",
        "A player answering a host-migration test for someone else",
    ),
    (
        "NET-056",
        "Host migration started towards someone not in the lobby",
    ),
    (
        "NET-057",
        "Connections from players who are not friends or in your lobby",
    ),
    ("STEAM-018", "Host message text that overflows its buffer"),
    (
        "STEAM-019",
        "Host menu events with an impossible argument count",
    ),
    (
        "STEAM-020",
        "Videos and cinematics started from a network address",
    ),
    (
        "STEAM-021",
        "The demo recorder's animation list overflowing",
    ),
    (
        "STEAM-024",
        "The game's debug server, reachable from the network",
    ),
    ("STEAM-025", "Player icon IDs outside their table"),
    ("STEAM-027", "Mods and maps loading a DLL without asking"),
    ("STEAM-030", "Server error text used as a format string"),
    ("STEAM-031", "Over-long script module names and paths"),
    ("STEAM-032", "Oversized P2P packets that freeze a host"),
    (
        "STEAM-033",
        "Scripts opening files, shares or programs as links",
    ),
    ("STEAM-034", "Floods of host menu events"),
    (
        "STEAM-035",
        "Scripts opening files through Lua's `io` library",
    ),
    (
        "STEAM-036",
        "Scripts starting programs through Lua's `io.popen`",
    ),
    (
        "STEAM-037",
        "Map files that load more data than they asked memory for",
    ),
    (
        "STEAM-038",
        "Scripts changing the patch's files or reading its settings",
    ),
    ("STEAM-039", "Map file chunks larger than their buffers"),
    (
        "STEAM-040",
        "Map files that point outside the memory they loaded",
    ),
    (
        "STEAM-041",
        "Broken text codes that hang or crash the text reader",
    ),
    (
        "STEAM-042",
        "Malformed Steam ticket messages between players",
    ),
];

#[cfg_attr(not(windows), allow(dead_code))]
pub fn guards(id: &str) -> &'static str {
    GUARDS
        .iter()
        .find(|(i, _)| *i == id)
        .map_or("Bad input", |(_, g)| g)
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
        for sw in crate::protections::registry::REGISTRY {
            let id = format!("id = \"{}\"\n", sw.id());
            let (_, row) = manifests.split_once(&id).unwrap();
            let want = format!("\nguards = {:?}\n", guards(sw.id()));
            let row = row.split("[[protection]]").next().unwrap();
            assert!(row.contains(&want), "{}: {want}", sw.id());
        }
        assert_eq!(GUARDS.len(), crate::protections::registry::REGISTRY.len());
    }
}
