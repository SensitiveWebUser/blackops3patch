// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const TRAILER: usize = 16;

pub use game_data::caps::{
    DG_LIMIT_DW, DG_LIMIT_IP, DG_RECV_MAX, DG_SEND_BUF, FRAG_MAX_COUNT, FRAG_RECORD_CAP,
    FRAG_STOCK, IM_P2P_CAP,
};
pub use game_data::layout::LOBBY_CLIENT_SLOTS as LOBBY_MEMBERS_MAX;
pub use game_data::netproto::fragment::PREFIX as BUNDLE_PREFIX;
pub use game_data::netproto::fragment::{ENTRY_HDR as BUNDLE_ENTRY_HDR, HDR as FRAG_HDR};
pub use game_data::netproto::instant::HDR as IM_HDR;

pub const FRAG_DATA: usize = FRAG_STOCK - TRAILER;
pub const FRAG_CAP_KEYED: usize = FRAG_MAX_COUNT * FRAG_DATA;
const SCRATCH_GRAIN: usize = 0x800;
pub const ASSEMBLE_SCRATCH: usize =
    (u8::MAX as usize * FRAG_STOCK + FRAG_RECORD_CAP).next_multiple_of(SCRATCH_GRAIN);

pub const IM_DATA_MAX: usize = 1006;
pub const IM_BUF: usize = 1024;

pub const HS_INIT: usize = 40;
pub const HS_REPLY: usize = 44;
pub const HS_CONFIRM: usize = 28;
pub const HS_ACCEPT: usize = 28;
pub const HS_REJECT: usize = 13;
pub const HS_MAX: usize = 44;

pub const CTL_DG: usize = 30;
pub const CTL_MARKER: [u8; 5] = [0xFF, 0xFF, 0xFF, 0xFF, 0x00];
pub const PATH_TOKEN: usize = 8;

const HS_HDR: usize = 4;
const IDX: usize = 4;
const POINT: usize = 32;
const CONFIRM_TAG: usize = 16;
const REASON: usize = 1;

pub const WINDOW: u32 = 1024;
pub const COUNTER_MAX: u32 = 0x7FFF_FFFF;
pub const FLAG: u32 = 0x8000_0000;
pub const REKEY_AT: u32 = 0x7000_0000;

pub const SESSIONS_MAX: usize = 64;
pub const QUERY_SESSIONS_MAX: usize = 24;
pub const QUERY_SPARED_MAX: usize = QUERY_SESSIONS_MAX / 2;
pub const ADDRBOOK_MAX: usize = 160;
pub const HS_PENDING_INIT: usize = 16;
pub const HS_PENDING_RESP: usize = 16;
pub const JOB_RING: usize = 16;

pub const DG_QUEUE_SLOTS: usize = 64;
pub const DG_QUEUE_PER_PEER: usize = 16;
pub const IM_QUEUE_SLOTS: usize = 16;

pub const HS_RESEND_MS: [u64; 2] = [1000, 2000];
pub const HS_TIMEOUT_MS: u64 = 6000;
pub const OLD_SESSION_GRACE_MS: u64 = 2000;
pub const SESSION_IDLE_MS: u64 = 600_000;
pub const SESSION_EVICT_IDLE_MS: u64 = 60_000;
pub const UNKNOWN_IDX_HINT_MS: u64 = 5000;
pub const RECENT_AUTH_MS: u64 = 10_000;
pub const ANSWER_MS: u64 = 500;
pub const QUIET_MAX_MS: u64 = 60_000;
pub const REFRESH_GAP_MAX_MS: u64 = 30_000;
pub const IM_REPEATS: usize = 2 * IM_QUEUE_SLOTS;
pub const IM_RESENDS: u32 = 16;
const _: () = assert!(IM_RESENDS as usize == IM_QUEUE_SLOTS);
pub const IM_REPEAT_MS: u64 = HS_TIMEOUT_MS + 2_000;
pub const JOIN_HINT_MS: u64 = 30_000;
pub const MEMBER_GRACE_MS: u64 = 30_000;

pub const RECV_RETRY_MAX: usize = 4096;
pub const RECV_MAC_REJECT_MAX: usize = 64;
pub const RECV_FAILED_SOURCES: usize = 16;
pub const RECV_MAC_REJECT_GLOBAL_MAX: usize = 256;
pub const LOCK_TRY_MAX: usize = 64;

pub const RATE_INIT_PER_PEER: u32 = 8;
pub const RATE_INIT_PERIOD_MS: u64 = 10_000;
pub const RATE_INIT_GLOBAL_PER_S: u32 = 64;
pub const CONFIRM_FAILS: u32 = 10;
pub const CONFIRM_FAIL_PERIOD_MS: u64 = 60_000;
pub const CONFIRM_FAILS_LONG: u32 = 30;
pub const CONFIRM_FAIL_LONG_PERIOD_MS: u64 = 600_000;
pub const LOCKOUT_MS: u64 = 30_000;
pub const LOCKOUT_ESCALATE_WINDOW_MS: u64 = 600_000;
pub const LOCKOUT_MAX_MS: u64 = 900_000;
pub const RATE_PEERS: usize = 64;
pub const RATE_LOCKOUTS: usize = 512;
pub const CONFIRM_FAILS_GLOBAL: u32 = 128;
pub const NOTICE_PERIOD_MS: u64 = 60_000;

pub const PATH_GAP_MS: u64 = 250;
pub const PATH_PER_PERIOD: u32 = 16;
pub const PATH_PERIOD_MS: u64 = 10_000;
pub const PATH_GLOBAL_PER_S: u32 = 64;
pub const PATH_RESP_GAP_MS: u64 = 100;
pub const PATH_EPOCH_MS: u64 = 2000;
pub const CTL_OUT_SLOTS: usize = 16;
pub const CTL_OUT_MEMBER_RESERVE: usize = 4;
pub const HOLD_SLOTS: usize = 16;
pub const HOLD_PER_PEER: usize = 8;
pub const HOLD_BYTES_PER_PEER: usize = 8192;
pub const HOLD_SOURCES: usize = 4;
pub const HOLD_ANSWER_MS: u64 = 1000;
pub const HOLD_MS: u64 = 2 * PATH_EPOCH_MS;

const _: () = assert!(FRAG_HDR + FRAG_STOCK <= DG_LIMIT_DW);
const _: () = assert!(FRAG_HDR + FRAG_DATA + TRAILER == FRAG_HDR + FRAG_STOCK);
const _: () = assert!(255 * FRAG_STOCK + FRAG_RECORD_CAP <= ASSEMBLE_SCRATCH);
const _: () = assert!(FLAG & COUNTER_MAX == 0 && FLAG | COUNTER_MAX == u32::MAX);

const _: () = assert!(HS_MAX + IM_HDR <= IM_P2P_CAP);
const _: () = assert!(IM_DATA_MAX == IM_P2P_CAP - IM_HDR - TRAILER);
const _: () = assert!(IM_DATA_MAX + TRAILER <= IM_BUF);
const _: () = assert!(BUNDLE_PREFIX + BUNDLE_ENTRY_HDR == FRAG_HDR);
const _: () = assert!(BUNDLE_PREFIX + BUNDLE_ENTRY_HDR + FRAG_STOCK <= DG_LIMIT_DW);
const _: () = assert!(REKEY_AT < COUNTER_MAX);
const _: () = assert!(HS_TIMEOUT_MS < RECENT_AUTH_MS && RECENT_AUTH_MS <= QUIET_MAX_MS);
const _: () = assert!(QUERY_SESSIONS_MAX < SESSIONS_MAX);
const _: () = assert!(QUERY_SPARED_MAX < QUERY_SESSIONS_MAX);
const _: () = assert!(ADDRBOOK_MAX > 2 * SESSIONS_MAX + LOBBY_MEMBERS_MAX);
const _: () = assert!(
    2 * CONFIRM_FAILS_GLOBAL as usize + 2 * SESSIONS_MAX + HS_PENDING_INIT + HS_PENDING_RESP
        <= RATE_LOCKOUTS
);
const _: () = assert!(CTL_OUT_MEMBER_RESERVE < CTL_OUT_SLOTS);
const _: () = assert!(HOLD_PER_PEER < HOLD_SLOTS && DG_RECV_MAX <= HOLD_BYTES_PER_PEER);
const _: () = assert!(CTL_DG == CTL_MARKER.len() + 1 + PATH_TOKEN + TRAILER);
const _: () = assert!(CTL_DG <= DG_LIMIT_DW && CTL_DG <= DG_LIMIT_IP);
const _: () = assert!(PATH_GAP_MS * PATH_PER_PERIOD as u64 <= PATH_PERIOD_MS);
const _: () = assert!(HS_INIT == HS_HDR + IDX + POINT);
const _: () = assert!(HS_REPLY == HS_HDR + 2 * IDX + POINT);
const _: () = assert!(HS_CONFIRM == HS_HDR + 2 * IDX + CONFIRM_TAG);
const _: () = assert!(HS_ACCEPT == HS_HDR + 2 * IDX + CONFIRM_TAG);
const _: () = assert!(HS_REJECT == HS_HDR + 2 * IDX + REASON);
const _: () = assert!(
    HS_MAX >= HS_INIT
        && HS_MAX >= HS_REPLY
        && HS_MAX >= HS_CONFIRM
        && HS_MAX >= HS_ACCEPT
        && HS_MAX >= HS_REJECT
        && (HS_MAX == HS_INIT || HS_MAX == HS_REPLY)
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_sizes_are_pinned() {
        assert_eq!(
            [TRAILER, DG_LIMIT_IP, DG_LIMIT_DW, DG_RECV_MAX, DG_SEND_BUF],
            [16, 1253, 1251, 1253, 1264]
        );
        assert_eq!(
            [FRAG_STOCK, FRAG_DATA, FRAG_HDR, FRAG_MAX_COUNT],
            [1222, 1206, 28, 128]
        );
        assert_eq!(
            [FRAG_CAP_KEYED, ASSEMBLE_SCRATCH, FRAG_RECORD_CAP],
            [0x25B00, 0x4C800, 0x4E8]
        );
        assert_eq!([BUNDLE_PREFIX, BUNDLE_ENTRY_HDR], [17, 11]);
        assert_eq!(
            [IM_P2P_CAP, IM_HDR, IM_DATA_MAX, IM_BUF],
            [0x400, 2, 1006, 1024]
        );
        assert_eq!(
            [HS_INIT, HS_REPLY, HS_CONFIRM, HS_ACCEPT, HS_REJECT, HS_MAX],
            [40, 44, 28, 28, 13, 44]
        );
        assert_eq!((COUNTER_MAX, FLAG), (0x7FFF_FFFF, 0x8000_0000));
        assert_eq!(
            (CTL_DG, CTL_MARKER, PATH_TOKEN),
            (30, [0xFF, 0xFF, 0xFF, 0xFF, 0], 8)
        );
    }
}
