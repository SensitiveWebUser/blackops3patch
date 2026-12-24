// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::HashMap;

use netauth::limits::HS_MAX;
use netauth_engine::engine::{Engine, HS_IM_TYPE};
use netauth_engine::prs::PrsState;
use netauth_engine::testkit::fixture::{LOBBY_IM, Packet, Side, init_bytes, to_of};
use netauth_engine::testkit::{A, B, T0, drain_jobs, e0};

use crate::input::Input;
use crate::run::Target;

pub const ENGINE: Target = Target {
    name: "engine",
    seeds,
    dict: &[&DELIVER, &[4, 0], &[5, 0], &[8, 0, 0xFF, 0xFF]],
    max_len: 600,
    gate_runs: 25,
    run: engine,
};

const DELIVER: [u8; 2] = [3, 0];

fn seeds() -> Vec<Vec<u8>> {
    let talk = [
        &[0, 0, 100, 0, 0][..],
        &[1, 1, 200, 0, 1],
        &DELIVER.repeat(8),
        &[0, 1, 0, 4, 0],
        &DELIVER.repeat(4),
        &[8, 0, 200, 0],
    ]
    .concat();
    let again: Vec<u8> = (0..40).flat_map(|k| [5, 0, k, 0, 0]).collect();
    (0..3)
        .map(|p| [&[p], &talk.repeat(4)[..], &again].concat())
        .collect()
}

struct Player {
    side: Option<Side>,
    engine: *mut Engine,
    prs: *mut PrsState,
}

impl Player {
    fn new(xuid: u64) -> Self {
        let prs = Box::into_raw(Box::new(PrsState::new()));
        // SAFETY: from `Box::into_raw`, freed only in `drop`.
        let prs_ref: &'static PrsState = unsafe { &*prs };
        let engine = Box::into_raw(Box::new(Engine::new(prs_ref)));
        // SAFETY: as above.
        let engine_ref: &'static Engine = unsafe { &*engine };
        Self {
            side: Some(Side::new((engine_ref, prs_ref), xuid)),
            engine,
            prs,
        }
    }

    fn side(&self) -> &Side {
        self.side.as_ref().unwrap()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.side = None;
        // SAFETY: the only references were in `side`; the engine, which borrows `prs`, goes first.
        unsafe {
            drop(Box::from_raw(self.engine));
            drop(Box::from_raw(self.prs));
        }
    }
}

fn edit(p: &mut Packet, i: &mut Input<'_>) {
    let (how, at, with) = (i.u8() % 3, usize::from(i.u16()), i.u8());
    let (Packet::Im { data, .. } | Packet::Dg { data, .. }) = p;
    let n = data.len().max(1);
    match how {
        0 => data.truncate(at % n),
        1 => data.push(with),
        _ => {
            if let Some(x) = data.get_mut(at % n) {
                *x ^= with;
            }
        }
    }
}

fn engine(b: &[u8]) {
    play(b);
}

fn play(b: &[u8]) -> [usize; 2] {
    let mut i = Input::new(b);
    let players = [Player::new(A), Player::new(B)];
    let sides = players.each_ref().map(Player::side);
    let passwords = i.u8() % 3;
    if passwords != 0 {
        sides[0].password(b"one");
        sides[1].password(if passwords == 1 { b"one" } else { b"two" });
    }
    let mut now = T0;
    let mut wire: Vec<Packet> = Vec::new();
    let mut seen: Vec<Packet> = Vec::new();
    let mut sent: [Vec<Vec<u8>>; 2] = Default::default();
    let mut n = 0u32;
    for _ in 0..160 {
        if i.is_empty() {
            break;
        }
        let op = i.u8() % 9;
        let who = usize::from(i.flag());
        let (me, peer) = (sides[who], sides[1 - who]);
        match op {
            0 | 1 => {
                n += 1;
                let body = [&n.to_le_bytes()[..], &vec![who as u8; i.below(1200)]].concat();
                let zeros = [&body[..], &[0; 32]].concat();
                let body = if i.flag() { zeros } else { body };
                if op == 0 {
                    let p = e0(peer.local(), me.local(), &body);
                    let _ = me.send_dg(peer.local(), &p, now);
                    sent[who].push(p);
                } else {
                    let _ = me.send_im(peer.local(), &body, now);
                    sent[who].push(body);
                }
            }
            2 => {
                let _ = me.ensure(peer.local(), now);
            }
            3 | 4 if !wire.is_empty() => {
                let at = if op == 3 { 0 } else { i.below(wire.len()) };
                let p = wire.remove(at);
                hand_over(&sides, p, now);
            }
            5 if !seen.is_empty() => {
                let mut p = seen[i.below(seen.len())].clone();
                if i.flag() {
                    edit(&mut p, &mut i);
                }
                hand_over(&sides, p, now);
            }
            6 if !wire.is_empty() => {
                wire.remove(i.below(wire.len()));
            }
            7 => {
                let from = [me.local(), peer.local(), 0x0110_0001_0000_0003][i.below(3)];
                let data = match i.u8() % 3 {
                    0 => init_bytes(i.u32().max(1)),
                    1 => i.take(HS_MAX).to_vec(),
                    _ => e0(peer.local(), from, i.take(64)),
                };
                let to = peer.local();
                let im_type = [HS_IM_TYPE, LOBBY_IM][usize::from(i.flag())];
                let p = if i.flag() {
                    let adr = netauth_engine::testkit::fixture::adr(to);
                    Packet::Dg { from, adr, data }
                } else {
                    Packet::Im {
                        from,
                        to,
                        im_type,
                        data,
                    }
                };
                hand_over(&sides, p, now);
            }
            _ => now += u64::from(i.u16()),
        }
        for s in sides {
            drain_jobs(s.e);
            s.flush(now);
            for p in s.env.take_out() {
                seen.push(p.clone());
                wire.push(p);
            }
        }
    }
    let mut arrived = [0; 2];
    for who in 0..2 {
        let env = &sides[1 - who].env;
        let datagrams = env.got_dg.lock().unwrap();
        let instants = env.got_im.lock().unwrap();
        arrived[0] += datagrams.len();
        arrived[1] += instants.len();
        if passwords == 2 {
            assert!(datagrams.is_empty() && instants.is_empty());
        }
        let mut times: HashMap<&[u8], u32> = HashMap::new();
        for d in datagrams.iter() {
            assert!(sent[who].contains(d), "a datagram the peer never sent");
            *times.entry(d).or_default() += 1;
        }
        assert!(times.values().all(|t| *t == 1), "a datagram came twice");
        for (from, im_type, data) in instants.iter() {
            assert!(*from == sides[who].local() && *im_type == LOBBY_IM);
            assert!(sent[who].contains(data), "a message the peer never sent");
        }
    }
    arrived
}

fn hand_over(sides: &[&Side; 2], p: Packet, now: u64) {
    let to = to_of(&p);
    if let Some(s) = sides.iter().find(|s| s.local() as u32 == to as u32) {
        s.receive(p, now);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_seeds_really_talk() {
        let got =
            crate::run::with_stack(|| super::seeds().iter().map(|s| super::play(s)).collect());
        let got: Vec<[usize; 2]> = got;
        assert!(got[0][0] > 5 && got[0][1] > 3, "{got:?}");
        assert!(got[1][0] > 5 && got[1][1] > 3, "{got:?}");
        assert_eq!(got[2], [0, 0]);
    }
}
