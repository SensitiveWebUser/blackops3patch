// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const XUID_TYPE_MASK: u64 = 0x0FFF_F000_0000_0000;
const XUID_INDIVIDUAL: u64 = 0x0110_0000_0000_0000;

pub const fn is_individual_xuid(x: u64) -> bool {
    x & XUID_TYPE_MASK == XUID_INDIVIDUAL
}

const ACCOUNT_TYPE_SHIFT: u32 = 52;
const ACCOUNT_TYPE_MASK: u64 = 0xF;
pub const ACCOUNT_GAME_SERVER: u64 = 3;
pub const ACCOUNT_ANON_GAME_SERVER: u64 = 4;

pub fn is_game_server_id(id: u64) -> bool {
    matches!(
        (id >> ACCOUNT_TYPE_SHIFT) & ACCOUNT_TYPE_MASK,
        ACCOUNT_GAME_SERVER | ACCOUNT_ANON_GAME_SERVER
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::auth::testkit::steam_id;
    use proptest::strategy::Strategy as _;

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

    #[test]
    fn account_type_names_game_servers_only() {
        assert!(!is_game_server_id(0x0110_0001_0000_0002));
        assert!(is_game_server_id(steam_id(ACCOUNT_GAME_SERVER, 9)));
        assert!(is_game_server_id(steam_id(ACCOUNT_ANON_GAME_SERVER, 9)));
        for t in [0, 1, 2, 5, 6, 7, 8, 9, 10, 15] {
            assert!(!is_game_server_id(steam_id(t, 9)), "{t}");
        }
        assert!(!is_game_server_id(0));
    }

    proptest::proptest! {
        #[test]
        fn an_id_is_individual_iff_its_type_bits_say_so(
            top in 0u64..16,
            type_bits in proptest::prop_oneof![
                proptest::strategy::Just(0x1100u64),
                (0u32..16).prop_map(|bit| 0x1100 ^ (1 << bit)),
                0..0x1_0000u64,
            ],
            low in 0u64..1 << 44,
        ) {
            let x = top << 60 | type_bits << 44 | low;
            proptest::prop_assert_eq!(is_individual_xuid(x), type_bits == 0x1100, "{:#x}", x);
        }
    }
}
