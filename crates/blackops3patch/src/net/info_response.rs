// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::info_response as resp;

use super::packager::{Packager, walk};
use crate::protections::Decision;
use crate::protections::sites::InfoResponseInput;

crate::protections::class_names! {
    pub fn info_response_class => [
        "info-response-header",
        "info-response-lobby-valid",
        "info-response-lobby-fields",
        "info-response-trailing-data",
        "info-response-extra-lobby",
    ];
}

// NET-018: Malformed lobby-list responses.
/// 0 = well formed, 1-5 = which check failed. `gate` is asked first; a Block is failure 1.
pub fn info_response_safe(
    p: &mut impl Packager,
    gate: impl FnOnce(&InfoResponseInput) -> Decision,
) -> i32 {
    if gate(&InfoResponseInput) == Decision::Block {
        return 1;
    }
    let ok = walk(p, 0, resp::HEADER);
    if !ok {
        return 1;
    }
    let _ = p.array_start(c"lobbies");
    let mut has_next = p.element(true);
    let mut c = 0usize;
    while has_next && c < resp::LOBBIES {
        let _ = p.array_start(c"lobbies");
        let mut has_next2 = p.element(true);
        let mut i = 0usize;
        let lobby = resp::LOBBY0.wrapping_add(resp::LOBBY_STRIDE.wrapping_mul(c));
        let at = |field: usize| lobby.wrapping_add(field);
        while has_next2 && i < resp::LOBBY_READS {
            if !p.boolean(c"valid", at(resp::IS_VALID)) {
                return 2;
            }
            if p.byte(at(resp::IS_VALID)) == 0 {
                has_next2 = p.element(true);
                i = i.wrapping_add(1);
                continue;
            }
            let ok = walk(p, lobby, resp::LOBBY);
            if !ok {
                return 3;
            }
            has_next2 = p.element(true);
            i = i.wrapping_add(1);
        }
        if has_next2 {
            return 5;
        }
        has_next = p.element(true);
        c = c.wrapping_add(1);
    }
    if has_next || p.overflowed() != 0 {
        return 4;
    }
    0
}

pub fn lobby_hosts(p: &impl Packager) -> [u64; resp::LOBBIES] {
    core::array::from_fn(|c| {
        let at = |field: usize| {
            resp::LOBBY0
                .wrapping_add(resp::LOBBY_STRIDE.wrapping_mul(c))
                .wrapping_add(field)
        };
        if p.byte(at(resp::IS_VALID)) == 0 {
            0
        } else {
            p.u64_at(at(resp::HOST_XUID))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::scripted::{Call, FnPackager};
    use std::collections::VecDeque;

    fn script(
        results: &[bool],
        valid: &[u8],
    ) -> FnPackager<Vec<u8>, impl FnMut(Call<'_>, &mut [u8]) -> bool> {
        let mut results: VecDeque<bool> = results.iter().copied().collect();
        let mut valid: VecDeque<u8> = valid.iter().copied().collect();
        FnPackager::new(vec![0; resp::SIZE], move |c, out: &mut [u8]| {
            match c {
                Call::ArrayStart(_) => return true,
                Call::Bool(_, o) => out[o] = valid.pop_front().unwrap_or(0),
                _ => {}
            }
            results.pop_front().expect("script ran out")
        })
    }

    const LOBBY_FIELDS: usize = 9;

    fn open(_: &InfoResponseInput) -> Decision {
        Decision::Continue
    }

    #[test]
    fn info_response_gate_block_takes_existing_drop_path() {
        let mut s = script(&[], &[]);
        assert_eq!(info_response_safe(&mut s, |_| Decision::Block), 1);
        assert!(s.log.is_empty(), "no package call: {:?}", s.log);
    }

    #[test]
    fn info_response_header_failure_is_1() {
        let mut s = script(&[true, false], &[]);
        assert_eq!(info_response_safe(&mut s, open), 1);
        assert_eq!(s.log, vec!["uint \"nonce\" 0x0", "int \"uiscreen\" 0x4"]);
    }

    #[test]
    fn info_response_empty_outer_array_is_0_and_overflow_is_4() {
        let mut s = script(&[true, true, true, false], &[]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let mut s = script(&[true, true, true, false], &[]);
        s.over = 0x31;
        assert_eq!(info_response_safe(&mut s, open), 4);
    }

    #[test]
    fn info_response_writes_lobby_c_for_both_inner_iterations() {
        let valid_offsets = |s: &[String]| -> Vec<String> {
            let valid = s.iter().filter(|l| l.starts_with("bool"));
            valid.cloned().collect()
        };
        let mut s = script(&[true; 9], &[0, 0]);
        assert_eq!(info_response_safe(&mut s, open), 5);
        assert_eq!(valid_offsets(&s.log), ["bool \"valid\" 0x10"; 2]);

        let mut r = vec![true, true, true, true];
        for more_lobbies in [true, false] {
            r.extend([true, true, true, true, false, more_lobbies]);
        }
        let mut s = script(&r, &[0, 0, 0, 0]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        assert_eq!(
            valid_offsets(&s.log),
            [
                "bool \"valid\" 0x10",
                "bool \"valid\" 0x10",
                "bool \"valid\" 0xb0",
                "bool \"valid\" 0xb0",
            ]
        );
        assert!(
            s.log
                .iter()
                .filter(|l| l.starts_with("element"))
                .all(|l| l == "element true")
        );
    }

    #[test]
    fn every_info_response_slot_fits_resp_size() {
        let mut r = vec![true, true, true, true];
        for c in 0..2 {
            r.push(true);
            for i in 0..2 {
                r.push(true);
                r.extend([true; LOBBY_FIELDS]);
                r.push(i == 0);
            }
            r.push(c == 0);
        }
        let mut s = script(&r, &[1, 1, 1, 1]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let end = |line: &String| -> Option<usize> {
            let mut it = line.split(' ');
            let kind = it.next()?;
            let off = usize::from_str_radix(it.nth(1)?.strip_prefix("0x")?, 16).ok()?;
            let width = match kind {
                "uint" | "int" => 4,
                "uchar" | "bool" => 1,
                "xuid" | "u64" => 8,
                "string" | "glob" => it.next()?.parse().ok()?,
                _ => return None,
            };
            Some(off + width)
        };
        let ends: Vec<usize> = s.log.iter().filter_map(end).collect();
        assert_eq!(ends.len(), 3 + 4 * (1 + LOBBY_FIELDS), "{:?}", s.log);
        let max = ends.into_iter().max().unwrap();
        assert!(max <= resp::SIZE, "{max:#x}");
        assert_eq!(
            max,
            resp::LOBBY0 + resp::LOBBY_STRIDE + resp::UGC_VERSION + 4
        );
    }

    #[test]
    fn info_response_well_formed_two_lobbies_is_0() {
        let mut r = vec![true, true, true, true, true, true];
        r.extend([true; LOBBY_FIELDS]);
        r.extend([false, true, false, false]);
        let mut s = script(&r, &[1]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        assert!(s.log.contains(&"xuid \"hostxuid\" 0x18".to_string()));
        assert!(s.log.contains(&"string \"hostname\" 0x20 32".to_string()));
        assert!(s.log.contains(&"int \"networkmode\" 0x80".to_string()));
        assert!(s.log.contains(&"int \"mainmode\" 0x84".to_string()));
        assert!(s.log.contains(&"glob \"secid\" 0x40 8".to_string()));
        assert!(s.log.contains(&"glob \"seckey\" 0x48 16".to_string()));
        assert!(s.log.contains(&"glob \"addrbuff\" 0x59 37".to_string()));
        assert!(s.log.contains(&"string \"ugcName\" 0x88 32".to_string()));
        assert!(s.log.contains(&"uint \"ugcVersion\" 0xa8".to_string()));
    }

    #[test]
    fn info_response_second_lobby_slot_is_used_for_c_1() {
        let mut r = vec![true, true, true, true];
        r.extend([true, true, false]);
        r.push(true);
        r.extend([true, true, false]);
        r.push(false);
        let mut s = script(&r, &[0, 0]);
        assert_eq!(info_response_safe(&mut s, open), 0);
        let v: Vec<_> = s
            .log
            .iter()
            .filter(|l| l.starts_with("bool"))
            .cloned()
            .collect();
        assert_eq!(v, vec!["bool \"valid\" 0x10", "bool \"valid\" 0xb0"]);
    }

    #[test]
    fn only_a_valid_lobby_names_its_host() {
        let mut p = FnPackager::new(vec![0; resp::SIZE], |_, _: &mut [u8]| false);
        for (c, valid) in [(0, 0), (1, 1)] {
            let lobby = resp::LOBBY0 + c * resp::LOBBY_STRIDE;
            p.out[lobby + resp::IS_VALID] = valid;
            p.out[lobby + resp::HOST_XUID] = 0x40 + c as u8;
        }
        assert_eq!(lobby_hosts(&p), [0, 0x41]);
    }

    #[test]
    fn info_response_field_failures() {
        let mut s = script(&[true, true, true, true, true, false], &[1]);
        assert_eq!(info_response_safe(&mut s, open), 2);
        let mut r = vec![true, true, true, true, true, true];
        r.extend([true, true, true, false]);
        let mut s = script(&r, &[1]);
        assert_eq!(info_response_safe(&mut s, open), 3);
        let r = vec![true, true, true, true, false, true, false, true];
        let mut s = script(&r, &[]);
        assert_eq!(info_response_safe(&mut s, open), 4);
    }

    proptest::proptest! {
        #[test]
        fn info_response_safe_never_panics(
            results in proptest::collection::vec(proptest::bool::ANY, 0..256),
            resp in proptest::collection::vec(proptest::num::u8::ANY, 0..4096),
            over: u8,
        ) {
            let mut bits = results.into_iter();
            let mut p = FnPackager::new(resp, move |_, _: &mut [u8]| bits.next().unwrap_or(false));
            p.over = over;
            let r = info_response_safe(&mut p, open);
            proptest::prop_assert!((0..=5).contains(&r));
        }
    }
}
