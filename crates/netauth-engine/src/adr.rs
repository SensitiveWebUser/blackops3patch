// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::{NETSRC_MAX, netadr};
use game_data::memory::bytes_at;
use netauth::addrbook::AdrKey;
use netauth::geometry::Transport;

pub const NETADR_LEN: usize = netadr::SIZE;

fn adr_type(adr: &[u8; NETADR_LEN]) -> Option<u32> {
    bytes_at(adr, netadr::TYPE).map(u32::from_le_bytes)
}

/// `None` for loopback and unknown types, which are never sealed.
pub fn transport_of(adr: &[u8; NETADR_LEN]) -> Option<Transport> {
    match adr_type(adr)? {
        netadr::TYPE_IP => Some(Transport::Ip),
        netadr::TYPE_DEMONWARE => Some(Transport::Demonware),
        _ => None,
    }
}

pub fn is_loopback(adr: &[u8; NETADR_LEN]) -> bool {
    adr_type(adr) == Some(netadr::TYPE_LOOPBACK)
}

/// `None` for loopback, unknown types and all-zero. Demonware keys on the address alone.
pub fn adr_key(raw: &[u8; NETADR_LEN]) -> Option<AdrKey> {
    let (ip, rest) = raw.split_first_chunk::<{ netadr::IP_LEN }>()?;
    if *ip == [0; netadr::IP_LEN] {
        return None;
    }
    let port = rest.first_chunk::<{ netadr::PORT_LEN }>()?;
    let ty = adr_type(raw)?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::fixture::raw;

    #[test]
    fn only_ip_and_demonware_addresses_have_a_transport() {
        let of = |ty| transport_of(&raw(0, 0, ty));
        assert_eq!(of(netadr::TYPE_IP), Some(Transport::Ip));
        assert_eq!(of(netadr::TYPE_DEMONWARE), Some(Transport::Demonware));
        assert_eq!(of(netadr::TYPE_LOOPBACK), None);
        assert_eq!(of(u32::MAX), None);
    }

    #[test]
    fn adr_key_identifies_network_endpoints_only() {
        let ip = adr_key(&raw(0x0A00_0001, 3074, netadr::TYPE_IP)).unwrap();
        assert_eq!(ip.kind, netadr::TYPE_IP);
        assert_eq!(&ip.bytes[..6], &raw(0x0A00_0001, 3074, 3)[..6]);
        assert_eq!(&ip.bytes[6..], &[0; 6]);
        assert_ne!(Some(ip), adr_key(&raw(0x0A00_0001, 3075, netadr::TYPE_IP)));
        let mut noisy = raw(0x0A00_0001, 3074, netadr::TYPE_IP);
        noisy[6] = 0x55;
        noisy[12..].fill(0xAA);
        assert_eq!(adr_key(&noisy), Some(ip));
        let dw = adr_key(&raw(0x0A00_0001, 1, netadr::TYPE_DEMONWARE)).unwrap();
        assert_eq!(dw.kind, netadr::TYPE_DEMONWARE);
        assert_eq!(&dw.bytes[4..], &[0; 8]);
        assert_eq!(
            adr_key(&raw(0x0A00_0001, 2, netadr::TYPE_DEMONWARE)),
            Some(dw)
        );
        assert_ne!(dw, ip);
        for ty in [0, 1, netadr::TYPE_LOOPBACK, 5, u32::MAX] {
            assert_eq!(adr_key(&raw(0x0A00_0001, 3074, ty)), None);
        }
        assert_eq!(adr_key(&raw(0, 3074, netadr::TYPE_IP)), None);
    }
}
