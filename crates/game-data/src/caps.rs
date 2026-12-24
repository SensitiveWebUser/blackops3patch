// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const GS_P2P_BUF: usize = 0x1000;

pub const PARAGON_ICON_COUNT: u32 = 64;
pub const PARAGON_ICON_RECORD: usize = 0x38;
pub const PARAGON_ICON_MODE_STRIDE: usize = 0xE08;
const _: () =
    assert!(PARAGON_ICON_MODE_STRIDE == PARAGON_ICON_COUNT as usize * PARAGON_ICON_RECORD + 8);

pub const MENU_BUF: usize = 1024;
pub const MAX_MENU_INDEX: u32 = 0x3F;

pub const LOCALIZE_DEST_CAP: usize = 0x100;
pub const LOCALIZE_EXPANDED_MAX: usize = 0x400;

pub const LUI_NOTIFY_SENDER_BUF: usize = 0x100;
pub const SCRIPT_VM_STACK_VALUES: i32 = 0x7FF;

pub const EVENT_STRING_COUNT: u32 = 256;
pub const CONFIGSTRINGS: i32 = 0xE2E;
pub const CONFIGSTRING_BUFFER_LEN: usize = 0x10000;
pub const RELIABLE_COMMANDS: i32 = 0x80;

pub const UI_STRING_INPUT_BUF: usize = 0x1000;
pub const KEY_BINDING_NAME_BUF: usize = 0x100;
pub const TEXT_BUTTON_NAME_BUF: usize = 0x40;
pub const UI_MODEL_KEY_BUF: usize = 0x40;
pub const UI_MODEL_POOL_NODES: u16 = 0x9000;
pub const DEMO_XANIM_RECORDS: i32 = 2048;
pub const DEMO_XANIM_RECORD: usize = 12;
pub const HKS_REQUIRE_BUF: usize = 0x100;
pub const MOD_NAME_READ_CAP: usize = 64;

pub const USER_NAME_CAP: i32 = 0x11;
pub const CONNECT_ADDRESS_BUF: usize = 0x20;

pub const FRAG_CAP_STOCK: usize = 0x26300;
pub const LOBBY_TRANSPORT_CAP: usize = 0x20000;
pub const DG_LIMIT_IP: usize = 1253;
pub const DG_LIMIT_DW: usize = 1251;
pub const DG_RECV_MAX: usize = DG_LIMIT_IP;
pub const DG_SEND_BUF: usize = 1264;
pub const FRAG_STOCK: usize = 1222;
pub const FRAG_MAX_COUNT: usize = FRAG_CAP_STOCK / FRAG_STOCK;
pub const FRAG_RECORD_CAP: usize = 0x4E8;
pub const IM_P2P_CAP: usize = 0x400;
pub const OOB_LINE_CAP: usize = 0x400;
const _: () = assert!(FRAG_MAX_COUNT * FRAG_STOCK == FRAG_CAP_STOCK);
const _: () = assert!(DG_LIMIT_DW < DG_LIMIT_IP && DG_LIMIT_IP < DG_SEND_BUF);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_are_pinned() {
        assert_eq!(GS_P2P_BUF, 4096);
        assert_eq!((PARAGON_ICON_COUNT, PARAGON_ICON_RECORD), (64, 0x38));
        assert_eq!((MENU_BUF, MAX_MENU_INDEX), (1024, 0x3F));
        assert_eq!((LOCALIZE_DEST_CAP, LOCALIZE_EXPANDED_MAX), (0x100, 0x400));
        assert_eq!(
            (LUI_NOTIFY_SENDER_BUF, SCRIPT_VM_STACK_VALUES),
            (0x100, 0x7FF)
        );
        assert_eq!((USER_NAME_CAP, CONNECT_ADDRESS_BUF), (0x11, 0x20));
        assert_eq!((FRAG_CAP_STOCK, LOBBY_TRANSPORT_CAP), (0x26300, 0x20000));
        assert_eq!(
            [DG_LIMIT_IP, DG_LIMIT_DW, DG_RECV_MAX, DG_SEND_BUF],
            [1253, 1251, 1253, 1264]
        );
        assert_eq!(
            [FRAG_STOCK, FRAG_MAX_COUNT, FRAG_RECORD_CAP],
            [1222, 128, 0x4E8]
        );
        assert_eq!((IM_P2P_CAP, OOB_LINE_CAP), (0x400, 0x400));
    }

    #[test]
    fn ui_demo_and_hks_caps_are_pinned() {
        assert_eq!(
            (
                UI_STRING_INPUT_BUF,
                KEY_BINDING_NAME_BUF,
                TEXT_BUTTON_NAME_BUF
            ),
            (4096, 0x100, 0x40)
        );
        assert_eq!((UI_MODEL_KEY_BUF, UI_MODEL_POOL_NODES), (64, 0x9000));
        assert_eq!((DEMO_XANIM_RECORDS, DEMO_XANIM_RECORD), (2048, 12));
        assert_eq!((HKS_REQUIRE_BUF, MOD_NAME_READ_CAP), (0x100, 64));
    }
}
