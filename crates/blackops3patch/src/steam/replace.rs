// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::{active_client, lobby_session, player_data};
use game_data::{Memory, MemoryExt};

pub fn is_local_player(xuid: u64, local: Option<u64>) -> bool {
    local == Some(xuid)
}

/// `None` before sign-in.
pub fn local_xuid(mem: &impl Memory, player_data_global: usize) -> Option<u64> {
    let pd = mem.ptr(player_data_global).ok()?;
    if pd == 0 {
        return None;
    }
    let xuid = mem.u64(pd.checked_add(player_data::XUID)?).ok()?;
    (xuid != 0).then_some(xuid)
}

pub fn client_xuid(mem: &impl Memory, client: usize) -> Option<u64> {
    if client == 0 {
        return None;
    }
    let active = mem
        .ptr(client.checked_add(lobby_session::MEMBER_PTR)?)
        .ok()?;
    if active == 0 {
        return None;
    }
    mem.u64(active.checked_add(active_client::XUID)?).ok()
}

pub use game_data::steam::lobby_type::FRIENDS_ONLY as FRIENDS_ONLY_LOBBY_TYPE;

// STEAM-005: Lobbies open to the public.
pub fn create_lobby_type(_requested: i32) -> i32 {
    FRIENDS_ONLY_LOBBY_TYPE
}

crate::protections::class_names! {
    pub fn lobby_type_class => ["lobby-type-not-friends-only"];
}

pub fn report_create_lobby(requested: i32, t: &impl crate::protections::Telemetry) {
    use crate::protections::activity;
    activity::STEAM_005.each(
        "lobby create",
        activity::verdict(requested == FRIENDS_ONLY_LOBBY_TYPE, 0),
        t,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_data::memory::fake::FakeMemory;

    const LOCAL: u64 = 0x0110_0001_0000_0001;

    #[test]
    fn replace_reports_activity() {
        use crate::protections::activity::STEAM_005;
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = STEAM_005.take();
        report_create_lobby(FRIENDS_ONLY_LOBBY_TYPE, &t);
        t.now.set(1_000);
        report_create_lobby(2, &t);
        assert_eq!(counts(&STEAM_005), (2, 1, 1, 0));
        assert_eq!(
            t.lines(),
            [
                "protect: STEAM-005 checked lobby create: passed",
                "protect: STEAM-005 checked lobby create: sanitized (lobby-type-not-friends-only)",
            ]
        );
    }

    #[test]
    fn persona_vectors() {
        assert!(!is_local_player(LOCAL, None));
        assert!(is_local_player(LOCAL, Some(LOCAL)));
        assert!(!is_local_player(LOCAL + 1, Some(LOCAL)));
    }

    #[test]
    fn local_xuid_reads_through_player_data() {
        let mut m = FakeMemory::new();
        m.map(0x1000, &0x2000usize.to_le_bytes());
        m.map(0x2000, &LOCAL.to_le_bytes());
        assert_eq!(local_xuid(&m, 0x1000), Some(LOCAL));

        let mut m = FakeMemory::new();
        m.map(0x1000, &0x2000usize.to_le_bytes());
        m.map(0x2000, &0u64.to_le_bytes());
        assert_eq!(local_xuid(&m, 0x1000), None, "not signed in");

        let mut m = FakeMemory::new();
        m.map(0x1000, &0usize.to_le_bytes());
        assert_eq!(local_xuid(&m, 0x1000), None);
        assert_eq!(local_xuid(&FakeMemory::new(), 0x1000), None);
    }

    #[test]
    fn client_xuid_follows_the_layout() {
        let mut m = FakeMemory::new();
        let client = 0x3000usize;
        let active = 0x8000usize;
        m.map(client, &[0u8; 8]);
        m.map(client + 8, &active.to_le_bytes());
        m.map(active + 0x410, &LOCAL.to_le_bytes());
        assert_eq!(client_xuid(&m, client), Some(LOCAL));
        assert_eq!(client_xuid(&m, 0), None);

        let mut m = FakeMemory::new();
        m.map(client + 8, &0usize.to_le_bytes());
        assert_eq!(client_xuid(&m, client), None);
    }

    #[test]
    fn create_lobby_is_always_friends_only() {
        assert_eq!(create_lobby_type(2), 1);
        assert_eq!(create_lobby_type(0), 1);
    }

    proptest::proptest! {
        #[test]
        fn xuid_walks_never_panic(
            at in 0usize..0x1_0000_0000,
            bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..64),
            second in 0usize..0x1_0000_0000,
            bytes2 in proptest::collection::vec(proptest::num::u8::ANY, 0..64),
        ) {
            let mut m = FakeMemory::new();
            m.map(at, &bytes);
            m.map(second, &bytes2);
            let _ = local_xuid(&m, at);
            let _ = client_xuid(&m, at);
            let _ = client_xuid(&m, second);
            let _ = client_xuid(&m, 0);
            let _ = client_xuid(&m, usize::MAX);
        }
    }
}
