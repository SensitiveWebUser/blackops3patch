// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::netproto::fragment::{ENTRY_KIND_MASK, ENTRY_KIND_RECORD};
use netauth::geometry::{
    BUNDLE_MAX_PIECES, E0_MARKER, EntryRange, SendFrame, Transport, dg_limit, frame_into,
    recv_precheck, send_frame, split_bundle,
};
use netauth::handshake::{HS_VERSION, HsMsg};
use netauth::keys::ClassKey;
use netauth::limits::{
    BUNDLE_ENTRY_HDR, BUNDLE_PREFIX, CTL_DG, CTL_MARKER, DG_RECV_MAX, DG_SEND_BUF, FLAG, HS_MAX,
    TRAILER,
};
use netauth::path::{self, Ctl};
use netauth::trailer::{self, Ad};
use netauth_engine::seal::{open_datagram, open_im, restore};

use crate::input::Input;
use crate::run::Target;

pub const WIRE: Target = Target {
    name: "wire",
    seeds: wire_seeds,
    dict: &[&[HS_VERSION, 1, 0, 0], &CTL_MARKER, &[0, 0, 0, 0]],
    max_len: 64,
    gate_runs: 100_000,
    run: wire,
};

fn wire_seeds() -> Vec<Vec<u8>> {
    let hs = [(1, 36), (2, 40), (3, 24), (4, 24), (5, 9)].map(|(kind, body)| {
        let mut m = vec![HS_VERSION, kind, 0, 0];
        m.extend(std::iter::repeat_n(1, body));
        m
    });
    let key = ClassKey::from_bytes([7; 16]);
    let ctl = path::seal(&key, 1, 1, Ctl::Challenge, &[9; 8]).unwrap();
    hs.into_iter().chain([ctl.to_vec()]).collect()
}

fn well_formed(b: &[u8]) -> bool {
    let index = |at: usize| b.get(at..at + 4).is_some_and(|i| i != [0; 4]);
    let kinds = [(1, 40), (2, 44), (3, 28), (4, 28), (5, 13)];
    b.len() >= 4
        && b[0] == HS_VERSION
        && b[2..4] == [0, 0]
        && kinds.contains(&(b[1], b.len()))
        && index(4)
        && (b[1] == 1 || index(8))
        && (b[1] != 5 || (1..=4).contains(&b[12]))
}

fn wire(b: &[u8]) {
    let m = HsMsg::decode(b);
    assert_eq!(m.is_ok(), well_formed(b));
    if let Ok(m) = m {
        let mut out = [0; HS_MAX];
        let n = m.encode(&mut out);
        assert_eq!(&out[..n], b, "one message, one encoding");
    }
    let c = path::classify(b);
    let is_ctl =
        b.len() == CTL_DG && b.starts_with(&CTL_MARKER) && matches!(b[CTL_MARKER.len()], 1 | 2);
    assert_eq!(c.is_some(), is_ctl);
    if let Some(c) = c {
        assert_eq!(c.ctl.byte(), b[CTL_MARKER.len()]);
        assert_eq!(c.token, b[CTL_DG - TRAILER - 8..CTL_DG - TRAILER]);
        assert_eq!(c.trailer.to_bytes(), b[CTL_DG - TRAILER..]);
        assert!(path::open(&ClassKey::from_bytes([7; 16]), &c).is_err() || b == wire_seeds()[5]);
    }
    assert!(!recv_precheck(b.len()) || b.len() >= TRAILER);
}

pub const SEAL: Target = Target {
    name: "seal",
    seeds: || {
        let slack = |t| {
            let choices = [t, 1, 0, 0, 0, 0, 0];
            [&[3; 24][..], &choices, &[3; 1200], &[0; 45]].concat()
        };
        vec![vec![0; 40], vec![1; 1300], slack(0), slack(1)]
    },
    dict: &[&[0; TRAILER]],
    max_len: 1400,
    gate_runs: 30_000,
    run: |b| {
        seal(b);
    },
};

fn seal(b: &[u8]) -> Option<(SendFrame, bool)> {
    let mut i = Input::new(b);
    let key = ClassKey::from_bytes(i.array());
    let (idx, counter) = (i.u32(), i.u32());
    let t = [Transport::Ip, Transport::Demonware][usize::from(i.flag())];
    let datagram = i.flag();
    let im_type = i.u8();
    let (edit, at, with) = (i.u8() % 4, usize::from(i.u16()), i.u8());
    let payload = i.rest();

    let frame = send_frame(payload, t);
    let slack = frame == SendFrame::Slack;
    let mut wire = if datagram {
        if frame == SendFrame::Refuse {
            assert!(payload.len() + TRAILER > dg_limit(t));
            return None;
        }
        let kept = payload.len() - if slack { TRAILER } else { 0 };
        let (&hdr, body) = payload[..kept].split_first()?;
        let counter = if slack {
            counter | FLAG
        } else {
            counter & !FLAG
        };
        let Some(tr) = trailer::seal(&key, Ad::Datagram { hdr }, idx, counter, body) else {
            assert_eq!(counter & !FLAG, 0);
            return None;
        };
        let mut out = [0xEE; DG_SEND_BUF];
        let n = frame_into(payload, frame, t, &tr.to_bytes(), &mut out).unwrap();
        assert!(n <= dg_limit(t) && recv_precheck(n) && n <= DG_RECV_MAX);
        out[..n].to_vec()
    } else {
        let Some(tr) = trailer::seal(&key, Ad::Instant { im_type }, idx, counter, payload) else {
            assert!(counter == 0 || counter & FLAG != 0);
            return None;
        };
        [payload, &tr.to_bytes()].concat()
    };

    let sent = wire.clone();
    let n = wire.len();
    match edit {
        0 => {}
        1 => wire[at % n] ^= with,
        2 => wire.truncate(at % n),
        _ => wire.insert(at % n, with),
    }
    let opened = if datagram {
        open_datagram(&key, &wire).is_ok()
    } else {
        open_im(&key, im_type, &wire).is_ok()
    };
    assert_eq!(opened, wire == sent);
    if !datagram {
        assert!(open_im(&key, im_type ^ 1, &sent).is_err());
    } else if opened {
        let tr = open_datagram(&key, &wire).unwrap();
        let len = restore(&mut wire, &tr);
        assert_eq!(&wire[..len], payload);
    }
    datagram.then_some((frame, opened))
}

pub const BUNDLE: Target = Target {
    name: "bundle",
    seeds: bundle_seeds,
    dict: &[&[ENTRY_KIND_RECORD], &[0; TRAILER]],
    max_len: 3000,
    gate_runs: 30_000,
    run: |b| {
        bundle(b);
    },
};

fn bundle_seeds() -> Vec<Vec<u8>> {
    let make = |t: u8, entries: &[(usize, u8)]| {
        let mut b = vec![1; BUNDLE_PREFIX];
        b[0] = E0_MARKER;
        for &(n, fill) in entries {
            b.extend([ENTRY_KIND_RECORD, 0, 0, 0, 0, 0, 0, 0, 0]);
            b.extend((n as u16).to_le_bytes());
            b.extend(std::iter::repeat_n(fill, n));
        }
        b.push(t);
        b
    };
    let all = |t| {
        [
            make(t, &[(0, 0)]),
            make(t, &[(100, 1); 3]),
            make(t, &[(400, 1); 6]),
            make(t, &[(600, 1), (596, 1), (1222, 0)]),
        ]
    };
    [all(0), all(1)].concat()
}

fn bundle(b: &[u8]) -> Option<usize> {
    let (&t, b) = b.split_last()?;
    let t = [Transport::Ip, Transport::Demonware][usize::from(t & 1)];
    let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
    let n = split_bundle(b, t, &mut out).ok()?;
    assert_eq!(b[0], E0_MARKER);
    let mut at = BUNDLE_PREFIX;
    for r in &out[..n] {
        assert_eq!(r.start, at);
        while at < r.end {
            assert_eq!(b[at] & ENTRY_KIND_MASK, ENTRY_KIND_RECORD);
            let len = [b[at + BUNDLE_ENTRY_HDR - 2], b[at + BUNDLE_ENTRY_HDR - 1]];
            at += BUNDLE_ENTRY_HDR + usize::from(u16::from_le_bytes(len));
        }
        assert!(r.end == at && r.end > r.start);
        let piece = [&b[..BUNDLE_PREFIX], &b[r.start..r.end]].concat();
        assert_ne!(send_frame(&piece, t), SendFrame::Refuse);
    }
    assert!(n > 0 && at == b.len());
    assert!(n == 1 || send_frame(b, t) == SendFrame::Refuse);
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seal_seeds_open_a_slack_datagram_on_each_transport() {
        let got: Vec<_> = (SEAL.seeds)().iter().map(|b| seal(b)).collect();
        assert_eq!(got[2..], [Some((SendFrame::Slack, true)); 2], "{got:?}");
    }

    #[test]
    fn the_bundle_seeds_split_into_one_two_and_three_pieces_on_each_transport() {
        let got: Vec<_> = bundle_seeds().iter().map(|b| bundle(b)).collect();
        let each = [1, 1, 3, 2].map(Some);
        assert_eq!(got, [each, each].concat());
    }
}
