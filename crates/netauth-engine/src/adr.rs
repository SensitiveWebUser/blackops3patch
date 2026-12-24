// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::{NETSRC_MAX, netadr};
use netauth::addrbook::AdrKey;

use crate::queue::NETADR_LEN;

/// `None` for loopback, unknown types and all-zero. Demonware keys on the address alone.
pub fn adr_key(raw: &[u8; NETADR_LEN]) -> Option<AdrKey> {
    let (ip, rest) = raw.split_first_chunk::<{ netadr::IP_LEN }>()?;
    if *ip == [0; netadr::IP_LEN] {
        return None;
    }
    let port = rest.first_chunk::<{ netadr::PORT_LEN }>()?;
    let ty = crate::seal::adr_type(raw)?;
    let mut bytes = [0u8; 12];
    let (a, p) = bytes.split_at_mut(netadr::IP_LEN);
    a.copy_from_slice(ip);
    match ty {
        netadr::TYPE_IP => p.get_mut(..netadr::PORT_LEN)?.copy_from_slice(port),
        netadr::TYPE_DEMONWARE => {}
        _ => return None,
    }
    Some(AdrKey { kind: ty, bytes })
}

#[cfg(any(test, feature = "test-support"))]
pub fn raw_of(k: &AdrKey) -> [u8; NETADR_LEN] {
    let mut raw = [0u8; NETADR_LEN];
    if let (Some(dst), Some(src)) = (raw.get_mut(..6), k.bytes.get(..6)) {
        dst.copy_from_slice(src);
    }
    if let Some(t) = raw.get_mut(netadr::TYPE..netadr::TYPE + 4) {
        t.copy_from_slice(&k.kind.to_le_bytes());
    }
    raw
}

pub fn answer_netsrc(netsrc: i32) -> i32 {
    if (0..=NETSRC_MAX).contains(&netsrc) {
        netsrc
    } else {
        0
    }
}
