// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::Game;
use game_data::steam::Slot;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Replacement {
    PersonaName,
    FriendPersonaName,
    DlcInstalled,
    SubscribedApp,
    VacBanned,
    DlcDownloadProgress,
    LobbyChatEntry,
    CreateLobby,
    ReadP2PPacket,
    AcceptP2PSession,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Interface {
    Friends,
    Apps,
    Matchmaking,
    Networking,
}

pub const SLOT_COUNT: usize = game_data::steam::SWAP_ORDER.len();

impl Replacement {
    pub const ORDER: [Replacement; SLOT_COUNT] = [
        Self::PersonaName,
        Self::FriendPersonaName,
        Self::DlcInstalled,
        Self::SubscribedApp,
        Self::VacBanned,
        Self::DlcDownloadProgress,
        Self::LobbyChatEntry,
        Self::CreateLobby,
        Self::ReadP2PPacket,
        Self::AcceptP2PSession,
    ];

    pub const fn method(self) -> &'static str {
        match self {
            Self::PersonaName => "GetPersonaName",
            Self::FriendPersonaName => "GetFriendPersonaName",
            Self::DlcInstalled => "BIsDlcInstalled",
            Self::SubscribedApp => "BIsSubscribedApp",
            Self::VacBanned => "BIsVACBanned",
            Self::DlcDownloadProgress => "GetDlcDownloadProgress",
            Self::LobbyChatEntry => "GetLobbyChatEntry",
            Self::CreateLobby => "CreateLobby",
            Self::ReadP2PPacket => "ReadP2PPacket",
            Self::AcceptP2PSession => "AcceptP2PSessionWithUser",
        }
    }

    #[cfg(test)]
    pub fn slot_index(self) -> Option<usize> {
        game_data::steam::SWAP_ORDER
            .iter()
            .find(|s| s.name == self.method())
            .map(|s| s.index)
    }

    pub const fn interface(self) -> Interface {
        match self {
            Self::PersonaName | Self::FriendPersonaName => Interface::Friends,
            Self::DlcInstalled
            | Self::SubscribedApp
            | Self::VacBanned
            | Self::DlcDownloadProgress => Interface::Apps,
            Self::LobbyChatEntry | Self::CreateLobby => Interface::Matchmaking,
            Self::ReadP2PPacket | Self::AcceptP2PSession => Interface::Networking,
        }
    }

    pub const fn position(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrderError {
    Length(usize),
    Method {
        position: usize,
        expected: &'static str,
        found: &'static str,
    },
    Interface {
        position: usize,
    },
    FriendsGlobal,
}

/// Otherwise a replacement would be written over an unrelated method.
pub fn validate_order(slots: &[Slot]) -> Result<(), OrderError> {
    if slots.len() != SLOT_COUNT {
        return Err(OrderError::Length(slots.len()));
    }
    for (position, (slot, r)) in slots.iter().zip(Replacement::ORDER).enumerate() {
        if slot.name != r.method() {
            return Err(OrderError::Method {
                position,
                expected: r.method(),
                found: slot.name,
            });
        }
        for (other, r2) in slots.iter().zip(Replacement::ORDER) {
            if (r.interface() == r2.interface()) != (slot.iface == other.iface) {
                return Err(OrderError::Interface { position });
            }
        }
    }
    match slots.first() {
        Some(s) if s.iface == game_data::addr::STEAM_FRIENDS_IFACE => Ok(()),
        _ => Err(OrderError::FriendsGlobal),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Originals {
    values: [usize; SLOT_COUNT],
}

impl Originals {
    pub fn get(&self, r: Replacement) -> usize {
        self.values.get(r.position()).copied().unwrap_or(0)
    }
}

pub trait SlotWriter {
    fn vtable(&self, global: usize) -> Option<usize>;
    fn read_slot(&self, vtable: usize, index: usize) -> Option<usize>;
    /// Written even when `VirtualProtect` fails (load-bearing); returns whether it succeeded.
    fn write_slot(&self, vtable: usize, index: usize, value: usize) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InstallError {
    Order(OrderError),
    InterfaceNull(Replacement),
}

// STEAM-001: Steam filters that are missing or misplaced.
/// Records every original, publishes them, then swaps. A second install reuses the table.
pub fn install_swaps(
    slots: &[Slot],
    replacements: &[usize; SLOT_COUNT],
    originals: &std::sync::OnceLock<Originals>,
    game: &Game,
    mem: &impl SlotWriter,
) -> Result<(), InstallError> {
    validate_order(slots).map_err(InstallError::Order)?;

    if originals.get().is_none() {
        let mut values = [0usize; SLOT_COUNT];
        for ((slot, r), v) in slots.iter().zip(Replacement::ORDER).zip(values.iter_mut()) {
            let vt = mem
                .vtable(game.addr(slot.iface))
                .ok_or(InstallError::InterfaceNull(r))?;
            *v = mem.read_slot(vt, slot.index).unwrap_or(0);
        }
        let _ = originals.set(Originals { values });
    }

    for ((slot, r), &replacement) in slots.iter().zip(Replacement::ORDER).zip(replacements) {
        let vtable = mem
            .vtable(game.addr(slot.iface))
            .ok_or(InstallError::InterfaceNull(r))?;
        let _ = mem.write_slot(vtable, slot.index, replacement);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::Rva;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::sync::OnceLock;

    const FRIENDS: Rva = game_data::addr::STEAM_FRIENDS_IFACE;
    const APPS: Rva = game_data::addr::STEAM_APPS_IFACE;
    const MATCH: Rva = game_data::addr::STEAM_MATCHMAKING_IFACE;
    const NET: Rva = game_data::addr::STEAM_NETWORKING_IFACE;

    fn table() -> Vec<Slot> {
        game_data::steam::SWAP_ORDER.to_vec()
    }

    struct FakeSteam {
        globals: BTreeMap<usize, Option<usize>>,
        vtables: RefCell<BTreeMap<usize, Vec<usize>>>,
        protect_ok: bool,
        writes: RefCell<Vec<(usize, usize, usize)>>,
    }

    impl FakeSteam {
        fn new() -> Self {
            let mut globals = BTreeMap::new();
            let mut vtables = BTreeMap::new();
            for (n, g) in [FRIENDS, APPS, MATCH, NET].iter().enumerate() {
                let vt = 0x9000_0000 + n * 0x1000;
                globals.insert(g.0 as usize, Some(vt));
                vtables.insert(vt, (0..31).map(|k| vt + 0x100 + k).collect());
            }
            Self {
                globals,
                vtables: RefCell::new(vtables),
                protect_ok: true,
                writes: RefCell::new(Vec::new()),
            }
        }

        fn slot(&self, iface: Rva, index: usize) -> usize {
            let vt = self.globals[&(iface.0 as usize)].unwrap();
            self.vtables.borrow()[&vt][index]
        }
    }

    impl SlotWriter for FakeSteam {
        fn vtable(&self, global: usize) -> Option<usize> {
            self.globals.get(&global).copied().flatten()
        }
        fn read_slot(&self, vtable: usize, index: usize) -> Option<usize> {
            self.vtables.borrow().get(&vtable)?.get(index).copied()
        }
        fn write_slot(&self, vt: usize, index: usize, value: usize) -> bool {
            self.writes.borrow_mut().push((vt, index, value));
            if self.protect_ok {
                self.vtables.borrow_mut().get_mut(&vt).unwrap()[index] = value;
            }
            self.protect_ok
        }
    }

    const GAME: Game = Game {
        base: 0,
        build: None,
    };

    fn hooks(base: usize) -> [usize; SLOT_COUNT] {
        core::array::from_fn(|k| base + k)
    }

    #[test]
    fn order_matches_positions() {
        for (k, r) in Replacement::ORDER.iter().enumerate() {
            assert_eq!(r.position(), k);
        }
    }

    #[test]
    fn validate_accepts_the_test_table() {
        assert_eq!(validate_order(&table()), Ok(()));
    }

    #[test]
    fn validate_rejects_bad_tables() {
        assert_eq!(validate_order(&[]), Err(OrderError::Length(0)));
        let mut t = table();
        t[5].name = "GetDlcCount";
        assert_eq!(
            validate_order(&t),
            Err(OrderError::Method {
                position: 5,
                expected: "GetDlcDownloadProgress",
                found: "GetDlcCount",
            })
        );
        let mut t = table();
        t.swap(2, 3);
        assert!(matches!(
            validate_order(&t),
            Err(OrderError::Method { position: 2, .. })
        ));
        let mut t = table();
        t[3].iface = MATCH;
        assert!(matches!(
            validate_order(&t),
            Err(OrderError::Interface { .. })
        ));
        let mut t = table();
        t[0].iface = Rva(1);
        t[1].iface = Rva(1);
        assert_eq!(validate_order(&t), Err(OrderError::FriendsGlobal));
    }

    #[test]
    fn the_real_swap_order_matches_the_replacements() {
        assert_eq!(validate_order(game_data::steam::SWAP_ORDER), Ok(()));
    }

    #[test]
    fn slot_indices_come_from_the_swap_table() {
        for (r, slot) in Replacement::ORDER.iter().zip(game_data::steam::SWAP_ORDER) {
            assert_eq!(r.slot_index(), Some(slot.index), "{}", r.method());
        }
    }

    #[test]
    fn install_records_then_swaps_in_order() {
        let steam = FakeSteam::new();
        let cell = OnceLock::new();
        install_swaps(&table(), &hooks(0xAAAA_0000), &cell, &GAME, &steam).unwrap();

        let orig = cell.get().unwrap();
        let fresh = FakeSteam::new();
        for (k, (r, slot)) in Replacement::ORDER.iter().zip(table()).enumerate() {
            assert_eq!(orig.get(*r), fresh.slot(slot.iface, slot.index));
            assert_eq!(steam.slot(slot.iface, slot.index), 0xAAAA_0000 + k);
        }

        let order: Vec<usize> = steam.writes.borrow().iter().map(|w| w.1).collect();
        let want: Vec<usize> = table().iter().map(|s| s.index).collect();
        assert_eq!(order, want);
    }

    #[test]
    fn originals_are_never_overwritten() {
        let steam = FakeSteam::new();
        let cell = OnceLock::new();
        install_swaps(&table(), &hooks(0xAAAA_0000), &cell, &GAME, &steam).unwrap();
        install_swaps(&table(), &hooks(0xBBBB_0000), &cell, &GAME, &steam).unwrap();
        let slot = table()[Replacement::FriendPersonaName.position()];
        assert_eq!(
            cell.get().unwrap().get(Replacement::FriendPersonaName),
            FakeSteam::new().slot(slot.iface, slot.index)
        );
        assert_eq!(steam.slot(slot.iface, slot.index), 0xBBBB_0001);
    }

    #[test]
    fn a_protect_failure_does_not_stop_the_other_swaps() {
        let mut steam = FakeSteam::new();
        steam.protect_ok = false;
        let cell = OnceLock::new();
        install_swaps(&table(), &hooks(0xAAAA_0000), &cell, &GAME, &steam).unwrap();
        let writes = steam.writes.borrow();
        assert_eq!(writes.len(), SLOT_COUNT);
        for (w, r) in writes.iter().zip(Replacement::ORDER) {
            assert_eq!(Some(w.1), r.slot_index());
        }
    }

    #[test]
    fn null_interface_stops_install_before_any_write() {
        let mut steam = FakeSteam::new();
        steam.globals.insert(MATCH.0 as usize, None);
        let cell = OnceLock::new();
        assert_eq!(
            install_swaps(&table(), &hooks(0xAAAA_0000), &cell, &GAME, &steam),
            Err(InstallError::InterfaceNull(Replacement::LobbyChatEntry))
        );
        assert!(steam.writes.borrow().is_empty());
        assert!(cell.get().is_none());
    }

    #[test]
    fn invalid_table_refuses_install() {
        let steam = FakeSteam::new();
        let cell = OnceLock::new();
        assert_eq!(
            install_swaps(&[], &hooks(0xAAAA_0000), &cell, &GAME, &steam),
            Err(InstallError::Order(OrderError::Length(0)))
        );
        assert!(steam.writes.borrow().is_empty());
    }
}
