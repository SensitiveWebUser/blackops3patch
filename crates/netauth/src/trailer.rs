// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::keys::ClassKey;
use crate::limits::{COUNTER_MAX, FLAG, TRAILER};
use crate::mac::{mac, tag_eq};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Trailer {
    pub idx: u32,
    pub counter: u32,
    pub tag: u64,
}

impl Trailer {
    pub fn to_bytes(&self) -> [u8; TRAILER] {
        let mut b = [0u8; TRAILER];
        let (idx, rest) = b.split_at_mut(4);
        let (counter, tag) = rest.split_at_mut(4);
        idx.copy_from_slice(&self.idx.to_le_bytes());
        counter.copy_from_slice(&self.counter.to_le_bytes());
        tag.copy_from_slice(&self.tag.to_le_bytes());
        b
    }

    pub fn from_tail(buf: &[u8]) -> Option<(Trailer, &[u8])> {
        let (body, tail) = buf.split_last_chunk::<TRAILER>()?;
        let (idx, rest) = tail.split_first_chunk::<4>()?;
        let (counter, tag) = rest.split_first_chunk::<4>()?;
        let tag: [u8; 8] = (*tag).try_into().ok()?;
        let t = Trailer {
            idx: u32::from_le_bytes(*idx),
            counter: u32::from_le_bytes(*counter),
            tag: u64::from_le_bytes(tag),
        };
        Some((t, body))
    }

    pub fn value(&self) -> u32 {
        self.counter & COUNTER_MAX
    }

    pub fn flag(&self) -> bool {
        self.counter & FLAG != 0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ad {
    Datagram { hdr: u8 },
    Instant { im_type: u8 },
    Control { ctl: u8 },
}

/// The tag over `ad`, `idx`, `counter` (flag included) and `body`; `None` if the body is too long.
/// Every MAC input must have a class byte and fixed-width fields before the body.
fn tag(key: &ClassKey, ad: Ad, idx: u32, counter: u32, body: &[u8]) -> Option<u64> {
    let idx = idx.to_le_bytes();
    let counter = counter.to_le_bytes();
    Some(match ad {
        Ad::Datagram { hdr } => {
            let len = u16::try_from(body.len()).ok()?.to_le_bytes();
            mac(key, &[&[b'D', hdr], &idx, &counter, &len, body])
        }
        Ad::Instant { im_type } => {
            let len = u32::try_from(body.len()).ok()?.to_le_bytes();
            mac(key, &[&[b'I', im_type], &idx, &counter, &len, body])
        }
        Ad::Control { ctl } => {
            let len = u16::try_from(body.len()).ok()?.to_le_bytes();
            mac(key, &[&[b'C', ctl], &idx, &counter, &len, body])
        }
    })
}

/// The checks that need no MAC; `seal` and `open` must both use them. Only datagrams may be
/// flagged.
fn check_structure(ad: Ad, counter: u32) -> Result<(), OpenError> {
    if counter & COUNTER_MAX == 0 {
        return Err(OpenError::ZeroCounter);
    }
    if counter & FLAG != 0 && !matches!(ad, Ad::Datagram { .. }) {
        return Err(OpenError::FlagNotAllowed);
    }
    Ok(())
}

pub fn seal(key: &ClassKey, ad: Ad, idx: u32, counter: u32, body: &[u8]) -> Option<Trailer> {
    check_structure(ad, counter).ok()?;
    let tag = tag(key, ad, idx, counter, body)?;
    Some(Trailer { idx, counter, tag })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpenError {
    ZeroCounter,
    FlagNotAllowed,
    Length,
    Tag,
}

/// Verifies `t` over `body`. A malformed trailer must cost no MAC.
pub fn open(key: &ClassKey, ad: Ad, t: &Trailer, body: &[u8]) -> Result<(), OpenError> {
    check_structure(ad, t.counter)?;
    let want = tag(key, ad, t.idx, t.counter, body).ok_or(OpenError::Length)?;
    if tag_eq(want, t.tag) {
        Ok(())
    } else {
        Err(OpenError::Tag)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpace::tests::hex;
    use proptest::prelude::*;

    const KEY: [u8; 16] = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
        0x0f,
    ];

    fn key() -> ClassKey {
        ClassKey::from_bytes(KEY)
    }

    #[test]
    fn tv_dg_1_append() {
        let input = hex("441088776655010000000300616263");
        assert_eq!(mac(&key(), &[&input]), 0x2d55_18c7_0552_029c);
        let ad = Ad::Datagram { hdr: 0x10 };
        assert_eq!(
            tag(&key(), ad, 0x5566_7788, 1, b"abc"),
            Some(0x2d55_18c7_0552_029c)
        );
        let t = seal(&key(), ad, 0x5566_7788, 1, b"abc").unwrap();
        assert!(t.tag == 0x2d55_18c7_0552_029c && !t.flag() && t.value() == 1);
        assert_eq!(open(&key(), ad, &t, b"abc"), Ok(()));
    }

    #[test]
    fn tv_dg_2_slack() {
        let ad = Ad::Datagram { hdr: 0x10 };
        let c = FLAG | 2;
        assert_eq!(
            tag(&key(), ad, 0x5566_7788, c, b"abc"),
            Some(0xfc10_072e_0140_815f)
        );
        let t = seal(&key(), ad, 0x5566_7788, c, b"abc").unwrap();
        assert!(t.flag() && t.value() == 2);
        assert_eq!(open(&key(), ad, &t, b"abc"), Ok(()));
    }

    #[test]
    fn tv_dg_3_empty() {
        let ad = Ad::Datagram { hdr: 0 };
        assert_eq!(tag(&key(), ad, 1, 1, b""), Some(0x6145_6df2_96c7_a440));
        let t = seal(&key(), ad, 1, 1, b"").unwrap();
        assert_eq!(open(&key(), ad, &t, b""), Ok(()));
    }

    #[test]
    fn tv_im_1() {
        let ad = Ad::Instant { im_type: 0x68 };
        let body = [1, 2, 3, 4, 5];
        assert_eq!(
            tag(&key(), ad, 0x1122_3344, 1, &body),
            Some(0x293f_bad6_3269_7f15)
        );
        let t = seal(&key(), ad, 0x1122_3344, 1, &body).unwrap();
        assert_eq!(open(&key(), ad, &t, &body), Ok(()));
    }

    #[test]
    fn tv_im_2_ctr2() {
        let ad = Ad::Instant { im_type: 0x68 };
        let body = [1, 2, 3, 4, 5];
        assert_eq!(
            tag(&key(), ad, 0x1122_3344, 2, &body),
            Some(0x6490_c6a7_0b4c_b56f)
        );
    }

    #[test]
    fn trailer_bytes_round_trip() {
        let t = Trailer {
            idx: 0xA1B2_C3D4,
            counter: FLAG | 0x1234,
            tag: 0x0102_0304_0506_0708,
        };
        let mut buf = b"body".to_vec();
        buf.extend_from_slice(&t.to_bytes());
        let (back, body) = Trailer::from_tail(&buf).unwrap();
        assert!(back == t);
        assert_eq!(body, b"body");
        let only = t.to_bytes();
        let (back, body) = Trailer::from_tail(&only).unwrap();
        assert!(back == t && body.is_empty());
    }

    #[test]
    fn trailer_is_little_endian() {
        let t = Trailer {
            idx: 0x5566_7788,
            counter: 0x8000_0001,
            tag: 0x2d55_18c7_0552_029c,
        };
        assert_eq!(
            t.to_bytes().to_vec(),
            hex("88776655010000809c025205c718552d")
        );
    }

    #[test]
    fn from_tail_short_is_none() {
        for n in 0..TRAILER {
            assert!(Trailer::from_tail(&vec![0; n]).is_none(), "n = {n}");
        }
    }

    #[test]
    fn every_single_bit_flip_rejected() {
        for ad in [
            Ad::Datagram { hdr: 0x10 },
            Ad::Instant { im_type: 0x68 },
            Ad::Control { ctl: 1 },
        ] {
            let body = b"authenticated body";
            let t = seal(&key(), ad, 0x5566_7788, 7, body).unwrap();
            let mut wire = body.to_vec();
            wire.extend_from_slice(&t.to_bytes());
            for bit in 0..wire.len() * 8 {
                let mut w = wire.clone();
                w[bit / 8] ^= 1 << (bit % 8);
                let (t2, b2) = Trailer::from_tail(&w).unwrap();
                assert!(open(&key(), ad, &t2, b2).is_err(), "{ad:?}, bit {bit}");
            }
            let other = match ad {
                Ad::Datagram { hdr } => Ad::Datagram { hdr: hdr ^ 1 },
                Ad::Instant { im_type } => Ad::Instant {
                    im_type: im_type ^ 1,
                },
                Ad::Control { ctl } => Ad::Control { ctl: ctl ^ 3 },
            };
            assert_eq!(open(&key(), other, &t, body), Err(OpenError::Tag));
        }
    }

    #[test]
    fn classes_are_domain_separated() {
        let body = [1, 2, 3];
        let d = tag(&key(), Ad::Datagram { hdr: 0x68 }, 1, 1, &body).unwrap();
        let i = tag(&key(), Ad::Instant { im_type: 0x68 }, 1, 1, &body).unwrap();
        let c = tag(&key(), Ad::Control { ctl: 0x68 }, 1, 1, &body).unwrap();
        assert!(d != i && d != c && i != c);
        let t = seal(&key(), Ad::Control { ctl: 2 }, 1, 1, &body).unwrap();
        assert_eq!(
            open(&key(), Ad::Datagram { hdr: 2 }, &t, &body),
            Err(OpenError::Tag)
        );
        assert_eq!(
            open(&key(), Ad::Instant { im_type: 2 }, &t, &body),
            Err(OpenError::Tag)
        );
        let t = seal(&key(), Ad::Datagram { hdr: 2 }, 1, 1, &body).unwrap();
        assert_eq!(
            open(&key(), Ad::Control { ctl: 2 }, &t, &body),
            Err(OpenError::Tag)
        );
    }

    #[test]
    fn tv_control_input() {
        let input = hex("4302887766550100000008000102030405060708");
        let token = hex("0102030405060708");
        assert_eq!(
            tag(&key(), Ad::Control { ctl: 2 }, 0x5566_7788, 1, &token),
            Some(mac(&key(), &[&input]))
        );
        assert!(seal(&key(), Ad::Control { ctl: 1 }, 1, FLAG | 1, &token).is_none());
    }

    #[test]
    fn zero_counter_rejected() {
        for ad in [
            Ad::Datagram { hdr: 0 },
            Ad::Instant { im_type: 0 },
            Ad::Control { ctl: 1 },
        ] {
            for c in [0, FLAG] {
                assert!(seal(&key(), ad, 1, c, b"x").is_none());
                let t = Trailer {
                    idx: 1,
                    counter: c,
                    tag: tag(&key(), ad, 1, c, b"x").unwrap(),
                };
                assert_eq!(open(&key(), ad, &t, b"x"), Err(OpenError::ZeroCounter));
            }
        }
    }

    #[test]
    fn only_a_datagram_may_be_flagged() {
        for ad in [Ad::Instant { im_type: 0x68 }, Ad::Control { ctl: 1 }] {
            assert!(seal(&key(), ad, 1, FLAG | 1, b"x").is_none());
            let t = Trailer {
                idx: 1,
                counter: FLAG | 1,
                tag: tag(&key(), ad, 1, FLAG | 1, b"x").unwrap(),
            };
            assert_eq!(open(&key(), ad, &t, b"x"), Err(OpenError::FlagNotAllowed));
        }
        let ad = Ad::Datagram { hdr: 0 };
        let t = seal(&key(), ad, 1, FLAG | 1, b"x").unwrap();
        assert_eq!(open(&key(), ad, &t, b"x"), Ok(()));
    }

    #[test]
    fn wrong_key_rejected() {
        let ad = Ad::Datagram { hdr: 0x10 };
        let t = seal(&key(), ad, 0x5566_7788, 1, b"abc").unwrap();
        let mut k = KEY;
        k[15] ^= 1;
        assert_eq!(
            open(&ClassKey::from_bytes(k), ad, &t, b"abc"),
            Err(OpenError::Tag)
        );
    }

    #[test]
    fn datagram_body_over_u16_is_length() {
        let max = vec![0u8; usize::from(u16::MAX)];
        let over = vec![0u8; usize::from(u16::MAX) + 1];
        let ad = Ad::Datagram { hdr: 0 };
        assert!(tag(&key(), ad, 1, 1, &max).is_some());
        assert!(tag(&key(), ad, 1, 1, &over).is_none());
        assert!(seal(&key(), ad, 1, 1, &over).is_none());
        let t = Trailer {
            idx: 1,
            counter: 1,
            tag: 0,
        };
        assert_eq!(open(&key(), ad, &t, &over), Err(OpenError::Length));
        let ad = Ad::Instant { im_type: 0 };
        let t = seal(&key(), ad, 1, 1, &over).unwrap();
        assert_eq!(open(&key(), ad, &t, &over), Ok(()));
    }

    fn any_ad() -> impl Strategy<Value = Ad> {
        (0..3, any::<u8>()).prop_map(|(class, b)| match class {
            0 => Ad::Datagram { hdr: b },
            1 => Ad::Instant { im_type: b },
            _ => Ad::Control { ctl: b },
        })
    }

    proptest! {
        #[test]
        fn proptest_open_never_panics(
            k in any::<[u8; 16]>(),
            ad in any_ad(),
            wire in proptest::collection::vec(any::<u8>(), 0..1300),
        ) {
            if let Some((t, body)) = Trailer::from_tail(&wire) {
                let _ = open(&ClassKey::from_bytes(k), ad, &t, body);
                let _ = (t.value(), t.flag(), t.to_bytes());
            }
        }

        #[test]
        fn proptest_seal_then_open(
            k in any::<[u8; 16]>(),
            ad in any_ad(),
            idx in any::<u32>(),
            counter in prop_oneof![any::<u32>(), Just(0), Just(FLAG), Just(FLAG | 1), Just(1)],
            body in proptest::collection::vec(any::<u8>(), 0..=1300),
        ) {
            let key = ClassKey::from_bytes(k);
            match seal(&key, ad, idx, counter, &body) {
                Some(t) => {
                    prop_assert!(t.idx == idx && t.counter == counter);
                    let mut wire = body.clone();
                    wire.extend_from_slice(&t.to_bytes());
                    let (back, rest) = Trailer::from_tail(&wire).unwrap();
                    prop_assert!(back == t);
                    prop_assert_eq!(rest, &body[..]);
                    prop_assert_eq!(open(&key, ad, &back, rest), Ok(()));
                }
                None => {
                    let t = Trailer { idx, counter, tag: 0 };
                    let e = open(&key, ad, &t, &body).unwrap_err();
                    prop_assert!(
                        matches!(e, OpenError::ZeroCounter | OpenError::FlagNotAllowed),
                        "{e:?}"
                    );
                    let dg = matches!(ad, Ad::Datagram { .. });
                    prop_assert!(
                        counter & COUNTER_MAX == 0 || (counter & FLAG != 0 && !dg)
                    );
                }
            }
        }
    }
}
