// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use blackops3patch::net::auth::fragment::{assemble_local_only, on_fragment_assemble_from};
use game_data::layout::{MsgT, netadr};
use netauth::geometry::expand;
use netauth::limits::{ASSEMBLE_SCRATCH, FRAG_CAP_KEYED, FRAG_DATA, FRAG_RECORD_CAP, FRAG_STOCK};

use crate::input::Input;
use crate::run::Target;

pub const FRAGMENT: Target = Target {
    name: "fragment",
    seeds: || {
        vec![
            vec![0, 0, 100, 0, 1, 0, 100, 0, 9, 1],
            vec![0, 0, 0, 10, 1, 0, 0, 16, 9, 1],
            vec![1, 0, 200, 0, 1, 3, 0, 198, 4, 7, 1, 198, 4, 7, 2, 9, 0, 7],
        ]
    },
    dict: &[&[0xFF], &[0xC6, 0x04], &[0xE8, 0x04]],
    max_len: 256,
    gate_runs: 400,
    run: |b| {
        fragment(b);
    },
};

type Record = (u8, Vec<u8>);

fn stock_assemble(records: &[Record], m: &mut MsgT) -> bool {
    m.cursize = 0;
    // SAFETY: the hook's scratch buffer, valid for `maxsize` bytes.
    let buf = unsafe { core::slice::from_raw_parts_mut(m.data as *mut u8, m.maxsize as usize) };
    place(records, buf);
    m.cursize = records.iter().map(|r| r.1.len() as u32).sum();
    true
}

fn place(records: &[Record], buf: &mut [u8]) {
    for (at, r) in records {
        buf[usize::from(*at) * FRAG_STOCK..][..r.len()].copy_from_slice(r);
    }
}

fn unspaced(all: &[u8], len: usize, cap: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    for f in all.get(..len)?.chunks(FRAG_STOCK) {
        let last = f.len() < FRAG_STOCK || out.len() / FRAG_DATA == (len - 1) / FRAG_STOCK;
        let (data, gap) = f.split_at(f.len().min(FRAG_DATA));
        if gap.iter().any(|x| *x != 0) || (last && !gap.is_empty()) {
            return None;
        }
        out.extend_from_slice(data);
    }
    (out.len() <= cap.min(FRAG_CAP_KEYED)).then_some(out)
}

fn fragment(b: &[u8]) -> Vec<(usize, Option<Vec<u8>>)> {
    const GUARD: usize = 32;
    let mut i = Input::new(b);
    let mut scratch: Box<[u8; ASSEMBLE_SCRATCH]> = vec![0; ASSEMBLE_SCRATCH]
        .into_boxed_slice()
        .try_into()
        .unwrap();
    let mut played = Vec::new();
    for _ in 0..8 {
        if i.is_empty() {
            break;
        }
        let whole = !i.flag();
        let local_only = i.u8() % 4 == 3;
        let cap = (usize::from(i.u16()) * 8).min(FRAG_CAP_KEYED);
        let stock_source = i.u8().is_multiple_of(4);
        let count = usize::from(i.u8());
        let mut message = Vec::new();
        let mut records: Vec<Record> = Vec::new();
        if whole {
            let n = (i.below(0x8000) * 5).min(FRAG_CAP_KEYED);
            let (first, step) = (i.u8(), i.u8());
            message.extend((0..n).map(|k| first.wrapping_add(step.wrapping_mul(k as u8))));
            let mut spaced = vec![0; ASSEMBLE_SCRATCH];
            let e = expand(&message, &mut spaced).unwrap();
            let runs = spaced[..e].chunks(FRAG_STOCK).enumerate();
            records.extend(runs.map(|(at, r)| (at as u8, r.to_vec())));
        } else {
            let mut total = 0;
            for _ in 0..count {
                if i.is_empty() {
                    break;
                }
                let (at, n, fill) = (i.u8(), i.below(FRAG_RECORD_CAP + 1), i.u8());
                total += n;
                if total > ASSEMBLE_SCRATCH {
                    break;
                }
                records.push((at, vec![fill; n]));
            }
        }
        let mut all = vec![0; ASSEMBLE_SCRATCH];
        place(&records, &mut all);
        let len = records.iter().map(|r| r.1.len()).sum::<usize>();

        let mut dst = vec![0x5A; cap + GUARD];
        let data = dst.as_mut_ptr();
        let mut m = MsgT {
            data: data as usize,
            maxsize: cap as u32,
            ..MsgT::default()
        };
        // SAFETY: `dst` is valid for its first `cap` bytes and not otherwise used in the call.
        let buffer = |_: &MsgT| Some(unsafe { core::slice::from_raw_parts_mut(data, cap) });
        let run = |m: &mut MsgT| stock_assemble(&records, m);
        let (got, want) = if local_only {
            let mut from = [0; 16];
            let kind = if stock_source {
                netadr::TYPE_LOOPBACK
            } else {
                netadr::TYPE_IP
            };
            from[netadr::TYPE..netadr::TYPE + 4].copy_from_slice(&kind.to_le_bytes());
            let got = assemble_local_only(&mut m, &mut scratch, run, buffer, || Some(from));
            let fits = stock_source && len <= cap;
            (got, fits.then(|| all[..len].to_vec()))
        } else {
            let from = || stock_source;
            let got = on_fragment_assemble_from(&mut m, &mut scratch, run, buffer, from);
            let want = if stock_source {
                (len <= cap).then(|| all[..len].to_vec())
            } else {
                unspaced(&all, len, cap)
            };
            assert!(!whole || stock_source || want.is_none() || want.as_ref() == Some(&message));
            assert!(!whole || stock_source || message.len() > cap || want.is_some());
            (got, want)
        };
        assert_eq!(got, want.is_some());
        played.push((records.len(), want.clone()));
        let want = want.unwrap_or_default();
        assert_eq!(m.cursize as usize, want.len());
        assert!(
            dst[..want.len()] == want[..],
            "not the message the records carry"
        );
        assert!(dst[want.len()..].iter().all(|x| *x == 0x5A));
        assert_eq!((m.data, m.maxsize as usize), (data as usize, cap));
        assert!(
            scratch.iter().all(|x| *x == 0),
            "an earlier message's bytes stay in the scratch buffer"
        );
    }
    played
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seeds_hold_the_messages_they_are_meant_to() {
        let got: Vec<_> = (FRAGMENT.seeds)().iter().map(|b| fragment(b)).collect();
        let counting = |n: usize| {
            (0..n)
                .map(|k| 9u8.wrapping_add(k as u8))
                .collect::<Vec<_>>()
        };
        assert_eq!(got[0], [(1, Some(counting(500)))]);
        assert_eq!(got[1], [(17, Some(counting(20_480)))]);
        assert_eq!(got[2], [(3, None)]);
    }
}
