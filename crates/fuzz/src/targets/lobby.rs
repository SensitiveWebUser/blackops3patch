// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::CStr;

use blackops3patch::net::info_response::{info_response_safe, lobby_hosts};
use blackops3patch::net::packager::Packager;
use blackops3patch::net::scratch::struct_for;
use blackops3patch::protections::Decision;
use blackops3patch::protections::net::lobby_inspect::inspect_with;
use game_data::layout::{MUTABLE_CLIENT_INFO_SIZE, info_response, join_party, lobby_state};
use game_data::netproto::lobby_mode;
use game_data::netproto::msg_type::{HOST_HEARTBEAT, JOIN_PARTY, LOBBY_STATE, LOBBY_STATE_GAME};

use crate::run::Target;

struct Message<'a> {
    from: Source<'a>,
    out: Vec<u8>,
    written: Vec<bool>,
    cleared: usize,
    once: bool,
    ended: bool,
    calls: usize,
    elements: usize,
}

enum Source<'a> {
    Bytes(&'a [u8]),
    Sender {
        mode: i32,
        over: &'static [u8],
        bytes: Vec<u8>,
    },
}

impl<'a> Message<'a> {
    fn new(from: Source<'a>, size: usize, cleared: usize, once: bool) -> Self {
        let mut out = vec![0xCC; size];
        out[..cleared].fill(0);
        Self {
            from,
            out,
            written: vec![false; size],
            cleared,
            once,
            ended: false,
            calls: 0,
            elements: 0,
        }
    }

    fn next(&mut self, sent: u8) -> Option<u8> {
        let b = match &mut self.from {
            Source::Bytes(b) => b.split_off_first().copied(),
            Source::Sender { bytes, .. } => {
                bytes.push(sent);
                Some(sent)
            }
        };
        self.ended |= b.is_none();
        b
    }

    fn field(&mut self, key: &CStr, off: usize, width: usize, int: bool) -> bool {
        self.calls += 1;
        assert!(self.calls < 20_000, "the reads must be bounded");
        let end = off.checked_add(width).unwrap();
        assert!(end <= self.out.len(), "a write past the struct");
        let slots = &mut self.written[off..end];
        assert!(
            !self.once || !slots.contains(&true),
            "a list ran into {key:?}"
        );
        slots.fill(true);
        let sent = match (&self.from, key.to_bytes()) {
            (Source::Sender { mode, over, .. }, key) => {
                let full = match key {
                    b"lobbymode" => *mode,
                    b"membercount" | b"clientcount" => 18,
                    b"votecount" => 216,
                    b"clvotecount" => 12,
                    _ => 1,
                };
                full + i32::from(key == *over)
            }
            _ => 0,
        };
        let short = i8::try_from(sent).map_or(WIDE, i8::cast_unsigned);
        let Some(b) = self.next(short) else {
            return false;
        };
        if int {
            let v = if b == WIDE {
                sent.to_le_bytes().map(|b| self.next(b).unwrap_or(0))
            } else {
                i32::from(b.cast_signed()).to_le_bytes()
            };
            self.out[off..end].copy_from_slice(&v);
        } else {
            self.out[off..end].fill(b);
        }
        !self.ended
    }

    fn sized(&mut self, key: &CStr, off: usize, len: i32) -> bool {
        self.field(key, off, usize::try_from(len).unwrap(), false)
    }
}

impl Packager for Message<'_> {
    fn uint(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 4, true)
    }
    fn int(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 4, true)
    }
    fn uchar(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 1, false)
    }
    fn boolean(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 1, false)
    }
    fn short(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 2, false)
    }
    fn u64(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 8, false)
    }
    fn float(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 4, false)
    }
    fn xuid(&mut self, key: &CStr, off: usize) -> bool {
        self.field(key, off, 8, false)
    }
    fn string(&mut self, key: &CStr, off: usize, max: i32) -> bool {
        self.sized(key, off, max)
    }
    fn glob(&mut self, key: &CStr, off: usize, len: i32) -> bool {
        self.sized(key, off, len)
    }
    fn mutable_client_info(&mut self, off: usize) -> bool {
        self.field(c"clientinfo", off, MUTABLE_CLIENT_INFO_SIZE, false)
    }
    fn array_start(&mut self, _: &CStr) -> bool {
        true
    }
    fn element(&mut self, expect: bool) -> bool {
        let more = self.next(u8::from(expect)).is_some_and(|b| b & 1 != 0);
        self.elements += usize::from(more);
        more
    }
    fn byte(&self, off: usize) -> u8 {
        assert!(
            off < self.cleared || self.written[off],
            "a read of what no one wrote"
        );
        self.out[off]
    }
    fn overflowed(&self) -> u8 {
        u8::from(self.ended)
    }
}

const WIDE: u8 = 0x80;

const TYPES: [i32; 4] = [JOIN_PARTY, LOBBY_STATE, LOBBY_STATE_GAME, HOST_HEARTBEAT];

pub const LOBBY: Target = Target {
    name: "lobby",
    seeds: || {
        let mut out = Vec::new();
        for (at, ty) in TYPES.into_iter().enumerate() {
            let full = (0..4).map(|mode| (mode, &b""[..]));
            let over = [
                (0, &b"membercount"[..]),
                (0, b"clientcount"),
                (1, b"votecount"),
                (3, b"votecount"),
                (1, b"clvotecount"),
                (3, b"clvotecount"),
            ];
            for (mode, over) in full.chain(over) {
                let (size, cleared) = struct_for(ty).unwrap();
                let bytes = vec![at as u8];
                let from = Source::Sender { mode, over, bytes };
                let mut m = Message::new(from, size, cleared, false);
                let verdict = inspect_with(&mut m, ty);
                assert!(
                    !over.is_empty() || verdict.is_none(),
                    "a full message must pass"
                );
                if let Source::Sender { bytes, .. } = m.from {
                    out.push(bytes);
                }
            }
        }
        out
    },
    dict: &[
        &[18],
        &[19],
        &[0x80, 0xD8, 0, 0, 0],
        &[0x80, 0xFF, 0xFF, 0xFF, 0xFF],
    ],
    max_len: 4096,
    gate_runs: 3_000,
    run: |b| {
        lobby(b);
    },
};

/// The message, when the inspector lets it pass.
fn lobby(b: &[u8]) -> Option<Message<'_>> {
    let (&ty, b) = b.split_first()?;
    let ty = TYPES[usize::from(ty) % TYPES.len()];
    let (size, cleared) = struct_for(ty).unwrap();
    let mut m = Message::new(Source::Bytes(b), size, cleared, true);
    if inspect_with(&mut m, ty).is_some() {
        return None;
    }
    let slots = join_party::MAX_MEMBERS;
    match ty {
        JOIN_PARTY => {
            let count = m.i32_at(join_party::MEMBER_COUNT);
            assert!(count <= slots && !m.ended);
            assert_eq!(m.elements, usize::try_from(count).unwrap_or(0));
        }
        HOST_HEARTBEAT => assert!(m.elements <= 18),
        _ => {
            assert!(m.i32_at(lobby_state::CLIENT_COUNT) <= slots);
            let mode = m.i32_at(lobby_state::LOBBY_MODE);
            if ty == LOBBY_STATE_GAME && matches!(mode, lobby_mode::CUSTOM | lobby_mode::ARENA) {
                let votes = m.i32_at(lobby_state::VOTE_COUNT);
                assert!((0..=216).contains(&votes));
                for c in 0..18 {
                    let at = lobby_state::CLIENTS18
                        + c * lobby_state::CLIENT18_STRIDE
                        + lobby_state::CLIENT18_VOTE_COUNT;
                    assert!((0..=12).contains(&m.i32_at(at)));
                }
            }
        }
    }
    Some(m)
}

pub const INFO_RESPONSE: Target = Target {
    name: "info-response",
    seeds: || {
        const ONES: &[u8] = &[1; info_response::LOBBY.len()];
        const TWOS: &[u8] = &[2; info_response::LOBBY.len()];
        vec![
            vec![1, 1, 1, 0],
            [&[1, 1, 1, 1, 1, 0, 0, 1, 1, 1][..], ONES, &[0, 0]].concat(),
            [&[1, 1, 1, 1, 1, 1][..], ONES, &[1, 1], TWOS, &[0, 0]].concat(),
        ]
    },
    dict: &[],
    max_len: 128,
    gate_runs: 50_000,
    run: |b| {
        info(b);
    },
};

/// The message, when the check lets it pass.
fn info(b: &[u8]) -> Option<Message<'_>> {
    let size = info_response::SIZE;
    let mut m = Message::new(Source::Bytes(b), size, size, false);
    let rc = info_response_safe(&mut m, |_| Decision::Continue);
    assert!((0..=5).contains(&rc));
    if rc == 0 {
        assert!(!m.ended, "a message cut short must not pass");
        assert!(m.elements <= info_response::LOBBIES * (1 + info_response::LOBBY_READS));
    }
    for (c, host) in lobby_hosts(&m).into_iter().enumerate() {
        let at = info_response::LOBBY0 + c * info_response::LOBBY_STRIDE;
        assert!(host == 0 || m.byte(at + info_response::IS_VALID) != 0);
    }
    (rc == 0).then_some(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elements_of_a_whole_read(m: Option<Message<'_>>) -> usize {
        let m = m.expect("the seed must pass");
        assert!(!m.ended && matches!(m.from, Source::Bytes([])));
        m.elements
    }

    #[test]
    fn the_full_lobby_seeds_pass_as_bytes() {
        let seeds = (LOBBY.seeds)();
        let per_type = seeds.chunks_exact(seeds.len() / TYPES.len());
        let got: Vec<Vec<usize>> = per_type
            .map(|s| {
                s[..4]
                    .iter()
                    .map(|s| elements_of_a_whole_read(lobby(s)))
                    .collect()
            })
            .collect();
        let want = [[18; 4], [36; 4], [54, 270, 36, 270], [18; 4]];
        assert_eq!(got, want);
    }

    #[test]
    fn the_info_response_seeds_pass() {
        let seeds = (INFO_RESPONSE.seeds)();
        let got: Vec<usize> = seeds
            .iter()
            .map(|s| elements_of_a_whole_read(info(s)))
            .collect();
        assert_eq!(got, [0, 4, 3]);
    }
}
