// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::limits::{
    BUNDLE_ENTRY_HDR, BUNDLE_PREFIX, DG_LIMIT_DW, DG_LIMIT_IP, DG_RECV_MAX, DG_SEND_BUF,
    FRAG_CAP_KEYED, FRAG_DATA, FRAG_STOCK, TRAILER,
};
use game_data::netproto::fragment::{ENTRY_KIND_MASK, ENTRY_KIND_RECORD};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Transport {
    Ip,
    Demonware,
}

pub const fn dg_limit(t: Transport) -> usize {
    match t {
        Transport::Ip => DG_LIMIT_IP,
        Transport::Demonware => DG_LIMIT_DW,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SendFrame {
    Append,
    Slack,
    Refuse,
}

pub fn send_frame(payload: &[u8], t: Transport) -> SendFrame {
    classify(payload, dg_limit(t))
}

fn classify(payload: &[u8], limit: usize) -> SendFrame {
    seal_kind(payload.len(), limit, payload)
}

fn seal_kind(len: usize, limit: usize, tail_src: &[u8]) -> SendFrame {
    if len.checked_add(TRAILER).is_some_and(|s| s <= limit) {
        SendFrame::Append
    } else if len <= limit && zero_tail(tail_src) {
        SendFrame::Slack
    } else {
        SendFrame::Refuse
    }
}

fn zero_tail(b: &[u8]) -> bool {
    b.split_last_chunk::<TRAILER>()
        .is_some_and(|(_, tail)| tail.iter().all(|&x| x == 0))
}

/// Writes the sealed datagram into `out`; `frame` is re-checked rather than trusted, so a mixed-up
/// caller gets `None` instead of overwriting nonzero bytes or exceeding the limit.
pub fn frame_into(
    payload: &[u8],
    frame: SendFrame,
    t: Transport,
    trailer: &[u8; TRAILER],
    out: &mut [u8; DG_SEND_BUF],
) -> Option<usize> {
    let body = match (frame, send_frame(payload, t)) {
        (SendFrame::Append, SendFrame::Append) => payload,
        (SendFrame::Slack, SendFrame::Append | SendFrame::Slack) if zero_tail(payload) => {
            payload.split_last_chunk::<TRAILER>()?.0
        }
        _ => return None,
    };
    let len = body.len().checked_add(TRAILER)?;
    let (head, rest) = out.get_mut(..len)?.split_at_mut_checked(body.len())?;
    head.copy_from_slice(body);
    rest.copy_from_slice(trailer);
    Some(len)
}

pub fn recv_precheck(n: usize) -> bool {
    (TRAILER..=DG_RECV_MAX).contains(&n)
}

pub fn expanded_len(t: usize) -> Option<usize> {
    if t > FRAG_CAP_KEYED {
        return None;
    }
    let gaps = t.checked_sub(1).map_or(0, |last| last / FRAG_DATA);
    gaps.checked_mul(TRAILER)?.checked_add(t)
}

pub fn expand(src: &[u8], dst: &mut [u8]) -> Option<usize> {
    let e = expanded_len(src.len())?;
    let mut out = dst.get_mut(..e)?;
    let mut runs = src.chunks(FRAG_DATA).peekable();
    while let Some(run) = runs.next() {
        let (data, rest) = out.split_at_mut_checked(run.len())?;
        data.copy_from_slice(run);
        out = rest;
        if runs.peek().is_some() {
            let (gap, rest) = out.split_at_mut_checked(TRAILER)?;
            gap.fill(0);
            out = rest;
        }
    }
    Some(e)
}

pub fn compacted_len(e: usize) -> Option<usize> {
    let Some(before_last) = e.checked_sub(1) else {
        return Some(0);
    };
    let full = before_last / FRAG_STOCK;
    let last = e.checked_sub(full.checked_mul(FRAG_STOCK)?)?;
    if last > FRAG_DATA {
        return None;
    }
    let t = e.checked_sub(full.checked_mul(TRAILER)?)?;
    (t <= FRAG_CAP_KEYED).then_some(t)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CompactError {
    Overflow,
    Malformed,
}

/// Removes the gaps from `scratch[..e]` into `dst`; on error `dst` is untouched. A nonzero gap is
/// refused: full fragments are always slack, so the receiver restored their gaps to zero.
pub fn compact(scratch: &[u8], e: usize, dst: &mut [u8]) -> Result<usize, CompactError> {
    let t = compacted_len(e).ok_or(CompactError::Malformed)?;
    let src = scratch.get(..e).ok_or(CompactError::Malformed)?;
    let out = dst.get_mut(..t).ok_or(CompactError::Overflow)?;
    let gaps_zero = src
        .chunks(FRAG_STOCK)
        .filter_map(|f| f.get(FRAG_DATA..))
        .all(|gap| gap.iter().all(|&b| b == 0));
    if !gaps_zero {
        return Err(CompactError::Malformed);
    }
    for (frag, o) in src.chunks(FRAG_STOCK).zip(out.chunks_mut(FRAG_DATA)) {
        o.copy_from_slice(frag.get(..o.len()).ok_or(CompactError::Malformed)?);
    }
    Ok(t)
}

pub const BUNDLE_MAX_PIECES: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct EntryRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BundleError {
    Malformed,
    Unframeable,
}

/// Splits a bundle into at most `BUNDLE_MAX_PIECES` sealable pieces in `out` and returns the
/// count. The prefix is repeated unchanged, since the assembler keys transfers by its source id.
/// Greedy cutting is optimal: a record's flags byte is never zero, so a slack tail stays in-entry.
pub fn split_bundle(
    bundle: &[u8],
    t: Transport,
    out: &mut [EntryRange; BUNDLE_MAX_PIECES],
) -> Result<usize, BundleError> {
    e0_keys(bundle).ok_or(BundleError::Malformed)?;
    let limit = dg_limit(t);
    let mut pieces = 0usize;
    let mut start = BUNDLE_PREFIX;
    let mut sealed_to: Option<usize> = None;
    let mut pos = BUNDLE_PREFIX;
    while pos < bundle.len() {
        let end = entry_end(bundle, pos).ok_or(BundleError::Malformed)?;
        if !piece_seals(bundle, start, end, limit) {
            let cut = sealed_to.ok_or(BundleError::Unframeable)?;
            push(out, &mut pieces, EntryRange { start, end: cut })?;
            start = cut;
            if !piece_seals(bundle, start, end, limit) {
                return Err(BundleError::Unframeable);
            }
        }
        sealed_to = Some(end);
        pos = end;
    }
    let end = sealed_to.ok_or(BundleError::Malformed)?;
    push(out, &mut pieces, EntryRange { start, end })?;
    Ok(pieces)
}

fn entry_end(bundle: &[u8], pos: usize) -> Option<usize> {
    let hdr_end = pos.checked_add(BUNDLE_ENTRY_HDR)?;
    let hdr = bundle.get(pos..hdr_end)?;
    let (&flags, _) = hdr.split_first()?;
    if flags & ENTRY_KIND_MASK != ENTRY_KIND_RECORD {
        return None;
    }
    let (_, len) = hdr.split_last_chunk::<2>()?;
    let end = hdr_end.checked_add(usize::from(u16::from_le_bytes(*len)))?;
    (end <= bundle.len()).then_some(end)
}

fn piece_seals(bundle: &[u8], start: usize, end: usize, limit: usize) -> bool {
    let Some(len) = end
        .checked_sub(start)
        .and_then(|n| n.checked_add(BUNDLE_PREFIX))
    else {
        return false;
    };
    seal_kind(len, limit, bundle.get(start..end).unwrap_or(&[])) != SendFrame::Refuse
}

fn push(
    out: &mut [EntryRange; BUNDLE_MAX_PIECES],
    pieces: &mut usize,
    r: EntryRange,
) -> Result<(), BundleError> {
    *out.get_mut(*pieces).ok_or(BundleError::Unframeable)? = r;
    *pieces = pieces.checked_add(1).ok_or(BundleError::Unframeable)?;
    Ok(())
}

pub use game_data::netproto::fragment::MARKER as E0_MARKER;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct E0Keys {
    pub dest_key: u64,
    pub src_id: u64,
}

pub fn e0_keys(payload: &[u8]) -> Option<E0Keys> {
    let (prefix, _) = payload.split_first_chunk::<BUNDLE_PREFIX>()?;
    let (&marker, ids) = prefix.split_first()?;
    let (dest, rest) = ids.split_first_chunk::<8>()?;
    let (src, _) = rest.split_first_chunk::<8>()?;
    (marker == E0_MARKER).then(|| E0Keys {
        dest_key: u64::from_le_bytes(*dest),
        src_id: u64::from_le_bytes(*src),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::{FRAG_HDR, FRAG_MAX_COUNT, HS_MAX, IM_HDR, IM_P2P_CAP};
    use game_data::caps::FRAG_CAP_STOCK;
    use proptest::prelude::*;

    const BOTH: [Transport; 2] = [Transport::Ip, Transport::Demonware];
    const TR: [u8; TRAILER] = [0xA5; TRAILER];

    fn payload(n: usize, zero_tail: bool) -> Vec<u8> {
        let mut p: Vec<u8> = (0..n).map(|i| (i % 251) as u8 | 1).collect();
        if zero_tail {
            let from = n.saturating_sub(TRAILER);
            p[from..].fill(0);
        }
        p
    }

    fn frame_and_check(p: &[u8], t: Transport) -> SendFrame {
        let f = send_frame(p, t);
        let mut out = [0u8; DG_SEND_BUF];
        let r = frame_into(p, f, t, &TR, &mut out);
        match f {
            SendFrame::Refuse => assert_eq!(r, None),
            SendFrame::Append => {
                let len = r.expect("append frames");
                assert_eq!(len, p.len() + TRAILER);
                assert!(len <= dg_limit(t) && recv_precheck(len));
                assert_eq!(&out[..p.len()], p);
                assert_eq!(&out[p.len()..len], &TR);
            }
            SendFrame::Slack => {
                let len = r.expect("slack frames");
                assert_eq!(len, p.len());
                assert!(len <= dg_limit(t) && recv_precheck(len));
                let body = len - TRAILER;
                assert_eq!(&out[..body], &p[..body]);
                assert_eq!(&out[body..len], &TR);
                assert!(p[body..].iter().all(|&b| b == 0));
            }
        }
        f
    }

    #[test]
    fn dg_limit_per_transport() {
        assert_eq!(dg_limit(Transport::Ip), 1253);
        assert_eq!(dg_limit(Transport::Demonware), 1251);
    }

    #[test]
    fn datagram_every_length_both_transports() {
        for t in BOTH {
            let l = dg_limit(t);
            for n in 0..=1300 {
                for zero in [false, true] {
                    let want = if n + TRAILER <= l {
                        SendFrame::Append
                    } else if zero && n <= l {
                        SendFrame::Slack
                    } else {
                        SendFrame::Refuse
                    };
                    let got = frame_and_check(&payload(n, zero), t);
                    assert_eq!(got, want, "{t:?} n={n} zero_tail={zero}");
                }
            }
        }
        use SendFrame::*;
        let rows = [
            (Transport::Ip, 1237, Append, Append),
            (Transport::Ip, 1238, Refuse, Slack),
            (Transport::Ip, 1253, Refuse, Slack),
            (Transport::Ip, 1254, Refuse, Refuse),
            (Transport::Demonware, 1235, Append, Append),
            (Transport::Demonware, 1236, Refuse, Slack),
            (Transport::Demonware, 1251, Refuse, Slack),
            (Transport::Demonware, 1252, Refuse, Refuse),
        ];
        for (t, n, nonzero, zero) in rows {
            assert_eq!(send_frame(&payload(n, false), t), nonzero, "{t:?} {n}");
            assert_eq!(
                send_frame(&payload(n, true), t),
                zero,
                "{t:?} {n} zero tail"
            );
        }
    }

    #[test]
    fn frame_into_rejects_an_inconsistent_frame() {
        let mut out = [0u8; DG_SEND_BUF];
        for (p, frame) in [
            (payload(1240, false), SendFrame::Slack),
            (payload(15, true), SendFrame::Slack),
            (payload(1238, false), SendFrame::Append),
            (payload(1254, true), SendFrame::Slack),
            (payload(0, false), SendFrame::Refuse),
        ] {
            assert_eq!(
                frame_into(&p, frame, Transport::Ip, &TR, &mut out),
                None,
                "{} bytes as {frame:?}",
                p.len()
            );
        }
        for (n, zero, frame) in [
            (DG_LIMIT_DW + 1, true, SendFrame::Slack),
            (DG_LIMIT_IP, true, SendFrame::Slack),
            (DG_LIMIT_DW - TRAILER + 1, false, SendFrame::Append),
            (DG_LIMIT_IP - TRAILER, false, SendFrame::Append),
        ] {
            let p = payload(n, zero);
            assert_eq!(
                frame_into(&p, frame, Transport::Demonware, &TR, &mut out),
                None,
                "Demonware n={n}"
            );
            assert!(
                frame_into(&p, frame, Transport::Ip, &TR, &mut out).is_some(),
                "IP n={n}"
            );
        }
    }

    #[test]
    fn recv_precheck_bounds() {
        for (n, ok) in [
            (0, false),
            (TRAILER - 1, false),
            (TRAILER, true),
            (DG_RECV_MAX, true),
            (DG_RECV_MAX + 1, false),
            (usize::MAX, false),
        ] {
            assert_eq!(recv_precheck(n), ok, "n={n}");
        }
        assert_eq!((TRAILER, DG_RECV_MAX), (16, 1253));
    }

    #[test]
    fn expanded_len_values() {
        for (t, e) in [
            (0, Some(0)),
            (1, Some(1)),
            (FRAG_DATA, Some(FRAG_DATA)),
            (FRAG_DATA + 1, Some(FRAG_STOCK + 1)),
            (2 * FRAG_DATA, Some(FRAG_STOCK + FRAG_DATA)),
            (2 * FRAG_DATA + 1, Some(2 * FRAG_STOCK + 1)),
            (FRAG_CAP_KEYED, Some(0x262F0)),
            (FRAG_CAP_KEYED + 1, None),
            (usize::MAX, None),
        ] {
            assert_eq!(expanded_len(t), e, "t={t}");
        }
        let max = expanded_len(FRAG_CAP_KEYED).unwrap();
        assert!(max <= FRAG_CAP_STOCK);
        assert_eq!(max.div_ceil(FRAG_STOCK), FRAG_MAX_COUNT);
    }

    #[test]
    fn compacted_len_inverts_and_rejects_impossible_lengths() {
        for t in (0..=3 * FRAG_STOCK).chain(FRAG_CAP_KEYED - 3 * FRAG_STOCK..=FRAG_CAP_KEYED) {
            let e = expanded_len(t).unwrap();
            assert_eq!(compacted_len(e), Some(t), "t={t}");
        }
        for last in FRAG_DATA + 1..=FRAG_STOCK {
            assert_eq!(compacted_len(last), None, "last={last}");
            assert_eq!(compacted_len(FRAG_STOCK + last), None, "1 + last={last}");
        }
        let max = expanded_len(FRAG_CAP_KEYED).unwrap();
        assert_eq!(compacted_len(max + 1), None);
        assert_eq!(compacted_len(FRAG_CAP_STOCK), None);
        assert_eq!(compacted_len(usize::MAX), None);
    }

    #[test]
    fn expand_places_zero_gaps_at_fragment_ends() {
        let t = 3 * FRAG_DATA + 7;
        let src: Vec<u8> = (0..t).map(|i| (i % 253) as u8 | 1).collect();
        let mut dst = vec![0xFFu8; FRAG_CAP_STOCK];
        let e = expand(&src, &mut dst).unwrap();
        assert_eq!(e, 3 * FRAG_STOCK + 7);
        for (k, frag) in dst[..e].chunks(FRAG_STOCK).enumerate() {
            let data = &src[k * FRAG_DATA..t.min((k + 1) * FRAG_DATA)];
            assert_eq!(&frag[..data.len()], data, "fragment {k}");
            if frag.len() == FRAG_STOCK {
                assert!(frag[FRAG_DATA..].iter().all(|&b| b == 0), "fragment {k}");
            }
        }
        assert!(dst[e..].iter().all(|&b| b == 0xFF));
    }

    #[test]
    fn expand_refuses_oversize_or_short_destination() {
        let src = vec![1u8; FRAG_CAP_KEYED + 1];
        let mut dst = vec![0u8; FRAG_CAP_STOCK];
        assert_eq!(expand(&src, &mut dst), None);
        let src = vec![1u8; FRAG_DATA + 1];
        let mut dst = vec![0u8; FRAG_STOCK];
        assert_eq!(expand(&src, &mut dst), None);
        let mut dst = vec![0u8; FRAG_STOCK + 1];
        assert_eq!(expand(&src, &mut dst), Some(FRAG_STOCK + 1));
        assert_eq!(expand(&[], &mut []), Some(0));
    }

    #[test]
    fn expand_compact_round_trip_at_the_cap() {
        let src: Vec<u8> = (0..FRAG_CAP_KEYED).map(|i| (i % 249) as u8).collect();
        let mut scratch = vec![0u8; crate::limits::ASSEMBLE_SCRATCH];
        let e = expand(&src, &mut scratch).unwrap();
        let mut out = vec![0u8; FRAG_CAP_KEYED];
        assert_eq!(compact(&scratch, e, &mut out), Ok(FRAG_CAP_KEYED));
        assert_eq!(out, src);
    }

    #[test]
    fn compact_errors() {
        let src = vec![7u8; 2 * FRAG_DATA + 5];
        let mut scratch = vec![0u8; 4 * FRAG_STOCK];
        let e = expand(&src, &mut scratch).unwrap();
        let mut out = vec![0u8; src.len() - 1];
        assert_eq!(compact(&scratch, e, &mut out), Err(CompactError::Overflow));
        assert!(out.iter().all(|&b| b == 0), "nothing written on error");
        let mut out = vec![0u8; src.len()];
        assert_eq!(
            compact(&scratch, FRAG_STOCK, &mut out),
            Err(CompactError::Malformed)
        );
        assert_eq!(
            compact(&scratch[..e - 1], e, &mut out),
            Err(CompactError::Malformed)
        );
        for at in [FRAG_DATA, FRAG_STOCK - 1, FRAG_STOCK + FRAG_DATA] {
            let mut bad = scratch.clone();
            bad[at] = 1;
            assert_eq!(
                compact(&bad, e, &mut out),
                Err(CompactError::Malformed),
                "gap byte {at}"
            );
        }
        assert_eq!(compact(&scratch, e, &mut out), Ok(src.len()));
        assert_eq!(out, src);
    }

    #[test]
    fn fragment_datagram_fits() {
        let lens = (0..=3 * FRAG_STOCK).step_by(7).chain([
            FRAG_DATA,
            FRAG_DATA + 1,
            FRAG_STOCK,
            FRAG_CAP_KEYED - 1,
            FRAG_CAP_KEYED,
        ]);
        let mut scratch = vec![0u8; FRAG_CAP_STOCK];
        for t in lens {
            let src = vec![0x5Au8; t];
            let e = expand(&src, &mut scratch).unwrap();
            let frags: Vec<&[u8]> = scratch[..e].chunks(FRAG_STOCK).collect();
            assert!(frags.len() <= FRAG_MAX_COUNT);
            for (k, data) in frags.iter().enumerate() {
                let mut dg = vec![E0_MARKER; FRAG_HDR];
                dg.extend_from_slice(data);
                let last = k + 1 == frags.len();
                for tr in BOTH {
                    let f = frame_and_check(&dg, tr);
                    let want = if last {
                        SendFrame::Append
                    } else {
                        SendFrame::Slack
                    };
                    assert_eq!(f, want, "t={t} fragment {k} {tr:?}");
                }
            }
        }
    }

    fn entry(data: &[u8]) -> Vec<u8> {
        entry_with_flags(ENTRY_KIND_RECORD | 0x01, data)
    }

    fn entry_with_flags(flags: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![flags, 0x02, 0x00, 0x10, 0x00, 0x00, 0x00, 0x03, 0x05];
        v.extend_from_slice(&(data.len() as u16).to_le_bytes());
        assert_eq!(v.len(), BUNDLE_ENTRY_HDR);
        v.extend_from_slice(data);
        v
    }

    fn bundle(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut b = vec![E0_MARKER];
        b.extend_from_slice(&0x1111_2222_3333_4444u64.to_le_bytes());
        b.extend_from_slice(&0x5555_6666_7777_8888u64.to_le_bytes());
        assert_eq!(b.len(), BUNDLE_PREFIX);
        for e in entries {
            b.extend_from_slice(e);
        }
        b
    }

    fn piece(b: &[u8], r: EntryRange) -> Vec<u8> {
        let mut p = b[..BUNDLE_PREFIX].to_vec();
        p.extend_from_slice(&b[r.start..r.end]);
        p
    }

    fn full_record() -> Vec<u8> {
        let mut d = vec![0x33u8; FRAG_STOCK];
        d[FRAG_DATA..].fill(0);
        d
    }

    #[test]
    fn bundle_under_limit_is_one_piece() {
        for tr in BOTH {
            let b = bundle(&[entry(&[9u8; 100]), entry(&[8u8; 200])]);
            let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
            assert_eq!(split_bundle(&b, tr, &mut out), Ok(1));
            assert_eq!(
                out[0],
                EntryRange {
                    start: BUNDLE_PREFIX,
                    end: b.len()
                }
            );
            assert_eq!(piece(&b, out[0]), b);
        }
    }

    #[test]
    fn bundle_1250_partial_last_entry_splits_in_two() {
        let first = entry(&[4u8; 600]);
        let rest = 1250 - BUNDLE_PREFIX - first.len() - BUNDLE_ENTRY_HDR;
        let b = bundle(&[first.clone(), entry(&vec![6u8; rest])]);
        assert_eq!(b.len(), 1250);
        for tr in BOTH {
            assert_eq!(send_frame(&b, tr), SendFrame::Refuse);
            let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
            assert_eq!(split_bundle(&b, tr, &mut out), Ok(2), "{tr:?}");
            let cut = BUNDLE_PREFIX + first.len();
            assert_eq!(
                out[0],
                EntryRange {
                    start: BUNDLE_PREFIX,
                    end: cut
                }
            );
            assert_eq!(
                out[1],
                EntryRange {
                    start: cut,
                    end: b.len()
                }
            );
            for r in &out[..2] {
                assert_eq!(frame_and_check(&piece(&b, *r), tr), SendFrame::Append);
            }
        }
    }

    #[test]
    fn bundle_piece_ending_full_record_uses_slack() {
        let small = entry(&[2u8; 10]);
        let b = bundle(&[small.clone(), entry(&full_record())]);
        for tr in BOTH {
            let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
            assert_eq!(split_bundle(&b, tr, &mut out), Ok(2), "{tr:?}");
            assert_eq!(frame_and_check(&piece(&b, out[0]), tr), SendFrame::Append);
            let p = piece(&b, out[1]);
            assert_eq!(p.len(), FRAG_HDR + FRAG_STOCK);
            assert_eq!(frame_and_check(&p, tr), SendFrame::Slack);
        }
    }

    #[test]
    fn bundle_needing_three_pieces() {
        let room = dg_limit(Transport::Demonware) - TRAILER - BUNDLE_PREFIX;
        let a = entry(&[]);
        let b2 = entry(&vec![3u8; room + 1 - a.len() - BUNDLE_ENTRY_HDR]);
        let c = entry(&[]);
        let b = bundle(&[a, b2, c]);
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        assert_eq!(split_bundle(&b, Transport::Demonware, &mut out), Ok(3));
        for r in &out[..3] {
            assert_ne!(
                frame_and_check(&piece(&b, *r), Transport::Demonware),
                SendFrame::Refuse
            );
        }
    }

    #[test]
    fn bundle_unframeable_entry() {
        let b = bundle(&[entry(&[1u8; 5]), entry(&vec![1u8; FRAG_STOCK])]);
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        for tr in BOTH {
            assert_eq!(
                split_bundle(&b, tr, &mut out),
                Err(BundleError::Unframeable)
            );
        }
    }

    #[test]
    fn bundle_more_pieces_than_allowed_is_unframeable() {
        let big = entry(&vec![5u8; FRAG_DATA]);
        let b = bundle(&vec![big; 5]);
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        assert_eq!(
            split_bundle(&b, Transport::Ip, &mut out),
            Err(BundleError::Unframeable)
        );
        let b4 = bundle(&[
            entry(&vec![5u8; FRAG_DATA]),
            entry(&vec![5u8; FRAG_DATA]),
            entry(&vec![5u8; FRAG_DATA]),
            entry(&vec![5u8; FRAG_DATA]),
        ]);
        assert_eq!(split_bundle(&b4, Transport::Ip, &mut out), Ok(4));
    }

    #[test]
    fn bundle_entry_overrun_is_malformed() {
        let mut b = bundle(&[entry(&[1u8; 20]), entry(&[2u8; 30])]);
        b.pop();
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        assert_eq!(
            split_bundle(&b, Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
        let mut b = bundle(&[entry(&[1u8; 20])]);
        b.extend_from_slice(&[0u8; BUNDLE_ENTRY_HDR - 1]);
        assert_eq!(
            split_bundle(&b, Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
    }

    #[test]
    fn bundle_entry_that_is_not_a_record_is_malformed() {
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        for flags in [0x00, 0x01, 0x3F, 0x80, 0x81, 0xC0, 0xC1, 0xFF] {
            for at_end in [false, true] {
                let odd = entry_with_flags(flags, &[1u8; 8]);
                let b = if at_end {
                    bundle(&[entry(&[2u8; 8]), odd])
                } else {
                    bundle(&[odd, entry(&[2u8; 8])])
                };
                assert_eq!(
                    split_bundle(&b, Transport::Ip, &mut out),
                    Err(BundleError::Malformed),
                    "flags={flags:#04x} at_end={at_end}"
                );
            }
        }
        for flags in [0x40, 0x41, 0x7F] {
            let b = bundle(&[entry_with_flags(flags, &[1u8; 8])]);
            assert_eq!(split_bundle(&b, Transport::Ip, &mut out), Ok(1));
        }
    }

    #[test]
    fn bundle_prefix_only_is_malformed() {
        let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
        let b = bundle(&[]);
        assert_eq!(
            split_bundle(&b, Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
        assert_eq!(
            split_bundle(&b[..BUNDLE_PREFIX - 1], Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
        assert_eq!(
            split_bundle(&[], Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
        let mut b = bundle(&[entry(&[1u8; 4])]);
        b[0] = 0xC0;
        assert_eq!(
            split_bundle(&b, Transport::Ip, &mut out),
            Err(BundleError::Malformed)
        );
    }

    #[test]
    fn e0_keys_reads_dest_key_and_src_id() {
        let b = bundle(&[entry(&[1u8; 4])]);
        let k = e0_keys(&b).unwrap();
        assert_eq!(k.dest_key, 0x1111_2222_3333_4444);
        assert_eq!(k.src_id, 0x5555_6666_7777_8888);
        assert!(e0_keys(&b[..BUNDLE_PREFIX]).is_some());
        assert!(e0_keys(&b[..BUNDLE_PREFIX - 1]).is_none());
        let mut c = b.clone();
        c[0] = 0xEA;
        assert!(e0_keys(&c).is_none());
    }

    #[test]
    fn handshake_fits_the_p2p_carrier() {
        assert_eq!((HS_MAX, IM_HDR, IM_P2P_CAP), (44, 2, 0x400));
        assert_eq!(IM_P2P_CAP.checked_sub(HS_MAX + IM_HDR), Some(978));
    }

    fn arb_entries() -> impl Strategy<Value = Vec<(usize, bool, u8)>> {
        prop::collection::vec((0usize..=FRAG_DATA, any::<bool>(), 1u8..=255), 1..12)
    }

    const GAME_BUNDLE_MAX: usize = 0x4E8;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(2048))]

        #[test]
        fn bundle_every_piece_frames(spec in arb_entries(), ip in any::<bool>()) {
            let tr = if ip { Transport::Ip } else { Transport::Demonware };
            let mut entries = Vec::new();
            let mut total = BUNDLE_PREFIX;
            for (len, full, fill) in spec {
                let data = if full { full_record() } else { vec![fill; len] };
                let e = entry(&data);
                if total + e.len() > GAME_BUNDLE_MAX { break; }
                total += e.len();
                entries.push(e);
            }
            prop_assume!(!entries.is_empty());
            let b = bundle(&entries);
            let mut out = [EntryRange::default(); BUNDLE_MAX_PIECES];
            let n = split_bundle(&b, tr, &mut out).unwrap();
            prop_assert!((1..=3).contains(&n));
            let mut at = BUNDLE_PREFIX;
            for r in &out[..n] {
                prop_assert_eq!(r.start, at);
                prop_assert!(r.end > r.start);
                at = r.end;
                prop_assert_ne!(frame_and_check(&piece(&b, *r), tr), SendFrame::Refuse);
            }
            prop_assert_eq!(at, b.len());
            if send_frame(&b, tr) != SendFrame::Refuse {
                prop_assert_eq!(n, 1);
            }
        }

        #[test]
        fn expand_compact_round_trip(t in 0usize..=8 * FRAG_STOCK, fill in any::<u8>()) {
            let src: Vec<u8> = (0..t).map(|i| fill.wrapping_add(i as u8)).collect();
            let mut scratch = vec![0u8; 9 * FRAG_STOCK];
            let e = expand(&src, &mut scratch).unwrap();
            prop_assert_eq!(Some(e), expanded_len(t));
            prop_assert_eq!(compacted_len(e), Some(t));
            let mut out = vec![0u8; t];
            prop_assert_eq!(compact(&scratch, e, &mut out), Ok(t));
            prop_assert_eq!(out, src);
        }

        #[test]
        fn proptest_geometry_never_panics(
            mut bytes in prop::collection::vec(any::<u8>(), 0..2600),
            n in any::<usize>(),
            small in 0usize..0x30000,
            within in any::<prop::sample::Index>(),
            small_within in any::<bool>(),
            e0 in any::<bool>(),
            dst_len in 0usize..4000,
            ip in any::<bool>(),
            which in 0u8..3,
        ) {
            if e0 {
                if let Some(b) = bytes.first_mut() {
                    *b = E0_MARKER;
                }
                if let Some(b) = bytes.get_mut(BUNDLE_PREFIX) {
                    *b = ENTRY_KIND_RECORD | (*b & !ENTRY_KIND_MASK);
                }
            }
            let small = if small_within { within.index(bytes.len() + 1) } else { small };
            let tr = if ip { Transport::Ip } else { Transport::Demonware };
            let frame = [SendFrame::Append, SendFrame::Slack, SendFrame::Refuse][which as usize];
            let _ = send_frame(&bytes, tr);
            let mut out = [0u8; DG_SEND_BUF];
            if let Some(len) = frame_into(&bytes, frame, tr, &TR, &mut out) {
                prop_assert!(len <= dg_limit(tr));
            }
            let _ = recv_precheck(n);
            let _ = expanded_len(n);
            let _ = expanded_len(small);
            let _ = compacted_len(n);
            let _ = compacted_len(small);
            let mut dst = vec![0u8; dst_len];
            if let Some(e) = expand(&bytes, &mut dst) {
                prop_assert!(e <= dst_len);
            }
            if let Ok(t) = compact(&bytes, small, &mut dst) {
                prop_assert!(t <= dst_len);
            }
            let _ = compact(&bytes, n, &mut dst);
            let mut ranges = [EntryRange::default(); BUNDLE_MAX_PIECES];
            if let Ok(k) = split_bundle(&bytes, tr, &mut ranges) {
                prop_assert!((1..=BUNDLE_MAX_PIECES).contains(&k));
                for r in &ranges[..k] {
                    prop_assert!(BUNDLE_PREFIX <= r.start && r.start < r.end && r.end <= bytes.len());
                }
            }
            let _ = e0_keys(&bytes);
        }
    }
}
