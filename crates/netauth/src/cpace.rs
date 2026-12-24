// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;
use core::ops::Mul;

use curve25519_dalek::constants::RISTRETTO_BASEPOINT_POINT;
use curve25519_dalek::ristretto::{CompressedRistretto, RistrettoPoint};
use curve25519_dalek::scalar::Scalar;
use curve25519_dalek::traits::IsIdentity;
use sha2::{Digest, Sha512};
use zeroize::{Zeroize, Zeroizing};

pub const DSI: &[u8] = b"CPaceRistretto255";
pub const CI: &[u8] = b"bo3p net v2";

const S_IN_BYTES: usize = 128;
const ZEROS: [u8; S_IN_BYTES] = [0; S_IN_BYTES];

trait Sink {
    fn put(&mut self, b: &[u8]);
}

impl Sink for Sha512 {
    fn put(&mut self, b: &[u8]) {
        Digest::update(self, b);
    }
}

fn leb128(mut n: usize) -> ([u8; 10], usize) {
    let mut buf = [0u8; 10];
    let mut used = 0usize;
    for slot in buf.iter_mut() {
        let low = n.to_le_bytes().first().copied().unwrap_or(0) & 0x7f;
        n >>= 7;
        *slot = if n == 0 { low } else { low | 0x80 };
        used = used.saturating_add(1);
        if n == 0 {
            break;
        }
    }
    (buf, used)
}

fn put_lv(sink: &mut impl Sink, parts: &[&[u8]]) {
    let total = parts
        .iter()
        .fold(0usize, |acc, p| acc.saturating_add(p.len()));
    let (buf, used) = leb128(total);
    sink.put(buf.get(..used).unwrap_or(&[]));
    for p in parts {
        sink.put(p);
    }
}

fn put_lv_cat(sink: &mut impl Sink, parts: &[&[u8]]) {
    for p in parts {
        put_lv(sink, &[p]);
    }
}

fn lv_len(data: &[u8]) -> usize {
    leb128(data.len()).1.saturating_add(data.len())
}

fn put_generator_string(sink: &mut impl Sink, prs: &[u8], ci: &[u8], sid: &[u8]) {
    let zpad = S_IN_BYTES
        .saturating_sub(1)
        .saturating_sub(lv_len(prs))
        .saturating_sub(lv_len(DSI));
    let zeros = ZEROS.get(..zpad).unwrap_or(&[]);
    put_lv_cat(sink, &[DSI, prs, zeros, ci, sid]);
}

fn put_transcript_ir(sink: &mut impl Sink, ya: &[u8], ada: &[u8], yb: &[u8], adb: &[u8]) {
    put_lv_cat(sink, &[ya, ada]);
    put_lv_cat(sink, &[yb, adb]);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    NoPassword,
    Password,
}

pub struct Generator(Zeroizing<RistrettoPoint>);

fn calculate_generator(prs: &[u8], ci: &[u8], sid: &[u8]) -> RistrettoPoint {
    let mut h = Sha512::new();
    put_generator_string(&mut h, prs, ci, sid);
    let mut digest: [u8; 64] = h.finalize().into();
    let g = RistrettoPoint::from_uniform_bytes(&digest);
    digest.zeroize();
    g
}

pub fn generator(mode: Mode, prs: &[u8], sid: &[u8; 24]) -> Generator {
    let g = match mode {
        Mode::NoPassword => RISTRETTO_BASEPOINT_POINT,
        Mode::Password => calculate_generator(prs, CI, sid),
    };
    Generator(Zeroizing::new(g))
}

pub struct Scalar32(Zeroizing<[u8; 32]>);

impl Scalar32 {
    pub fn from_random(mut bytes: [u8; 32]) -> Self {
        let mut s = Zeroizing::new(bytes);
        bytes.zeroize();
        if let Some(top) = s.last_mut() {
            *top &= 0x0f;
        }
        Self(s)
    }

    fn scalar(&self) -> Zeroizing<Scalar> {
        Zeroizing::new(Scalar::from_bytes_mod_order(*self.0))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Public(pub [u8; 32]);

impl fmt::Debug for Public {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Public(..)")
    }
}

macro_rules! redacted_debug {
    ($($t:ty),*) => {$(
        impl fmt::Debug for $t {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("<redacted>")
            }
        }
    )*};
}

redacted_debug!(Generator, Scalar32, SharedK, Isk);

pub fn public(y: &Scalar32, g: &Generator) -> Public {
    let p = Mul::mul(&*g.0, &*y.scalar());
    Public(p.compress().to_bytes())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpaceError {
    Decode,
    Identity,
}

pub struct SharedK(Zeroizing<[u8; 32]>);

/// The draft's `scalar_mult_vfy`: refuses an undecodable value and an identity result.
pub fn shared(y: &Scalar32, peer: &Public) -> Result<SharedK, CpaceError> {
    let p = CompressedRistretto(peer.0)
        .decompress()
        .ok_or(CpaceError::Decode)?;
    let k = Zeroizing::new(Mul::mul(&p, &*y.scalar()));
    if k.is_identity() {
        return Err(CpaceError::Identity);
    }
    let mut c = k.compress();
    let out = SharedK(Zeroizing::new(c.to_bytes()));
    c.zeroize();
    Ok(out)
}

pub struct Isk(Zeroizing<[u8; 64]>);

impl Isk {
    pub(crate) fn bytes(&self) -> &[u8; 64] {
        &self.0
    }
}

/// `ISK = SHA-512(lv_cat(DSI || "_ISK", sid, K) || transcript_ir(Y_a, AD_a, Y_b, AD_b))`.
pub fn isk(sid: &[u8], k: &SharedK, ya: &Public, ada: &[u8], yb: &Public, adb: &[u8]) -> Isk {
    let mut h = Sha512::new();
    put_lv(&mut h, &[DSI, b"_ISK"]);
    put_lv_cat(&mut h, &[sid, k.0.as_slice()]);
    put_transcript_ir(&mut h, &ya.0, ada, &yb.0, adb);
    let mut digest: [u8; 64] = h.finalize().into();
    let out = Isk(Zeroizing::new(digest));
    digest.zeroize();
    out
}

/// The session id from each side's own view of who talks to whom, so a wrong peer diverges.
pub fn sid(xuid_i: u64, xuid_r: u64, idx_i: u32) -> [u8; 24] {
    let mut out = [0u8; 24];
    for (dst, src) in out.iter_mut().zip(
        b"bo3p"
            .iter()
            .chain(xuid_i.to_le_bytes().iter())
            .chain(xuid_r.to_le_bytes().iter())
            .chain(idx_i.to_le_bytes().iter()),
    ) {
        *dst = *src;
    }
    out
}

#[cfg(test)]
impl Generator {
    pub fn expose(&self) -> [u8; 32] {
        self.0.compress().to_bytes()
    }
}

#[cfg(test)]
impl SharedK {
    pub fn expose(&self) -> [u8; 32] {
        *self.0
    }
}

#[cfg(test)]
impl Isk {
    pub fn expose(&self) -> [u8; 64] {
        *self.0
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    struct ExtendSink<'a, E: Extend<u8>>(&'a mut E);

    impl<E: Extend<u8>> Sink for ExtendSink<'_, E> {
        fn put(&mut self, b: &[u8]) {
            self.0.extend(b.iter().copied());
        }
    }

    fn prepend_len(data: &[u8], out: &mut impl Extend<u8>) {
        put_lv(&mut ExtendSink(out), &[data]);
    }

    fn lv_cat(parts: &[&[u8]], out: &mut impl Extend<u8>) {
        put_lv_cat(&mut ExtendSink(out), parts);
    }

    fn generator_string(prs: &[u8], ci: &[u8], sid: &[u8], out: &mut impl Extend<u8>) {
        put_generator_string(&mut ExtendSink(out), prs, ci, sid);
    }

    pub(crate) fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(s.len().is_multiple_of(2));
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    pub(crate) fn hex32(s: &str) -> [u8; 32] {
        hex(s).try_into().unwrap()
    }

    const B3_PRS: &[u8] = b"Password";
    const B3_CI: &str = "6f630b425f726573706f6e6465720b415f696e69746961746f72";
    const B3_SID: &str = "7e4b4791d6a8ef019b936c79fb7f2c57";
    const B3_GEN_STRING: &str = "
        11435061636552697374726574746f3235350850617373776f726464
        00000000000000000000000000000000000000000000000000000000
        00000000000000000000000000000000000000000000000000000000
        00000000000000000000000000000000000000000000000000000000
        000000000000000000000000000000001a6f630b425f726573706f6e
        6465720b415f696e69746961746f72107e4b4791d6a8ef019b936c79
        fb7f2c57";
    const B3_GEN_HASH: &str = "
        c63a5750e2439c17ccd8213be14fde2f87e1bc637001a97f5929c77b
        30ea0e08afbc75ace5d3d73b2842a79d01488c5fd7ea30d475ee6095
        45af1bfd1ff77c8e";
    const B3_G: &str = "a6fc82c3b8968fbb2e06fee81ca858586dea50d248f0c7ca6a18b0902a30b36b";
    pub(crate) const B3_YA_SCALAR: &str =
        "da3d23700a9e5699258aef94dc060dfda5ebb61f02a5ea77fad53f4ff0976d08";
    pub(crate) const B3_YB_SCALAR: &str =
        "d2316b454718c35362d83d69df6320f38578ed5984651435e2949762d900b80d";
    const B3_YA: &str = "d40fb265a7abeaee7939d91a585fe59f7053f982c296ec413c624c669308f87a";
    const B3_YB: &str = "08bcf6e9777a9c313a3db6daa510f2d398403319c2341bd506a92e672eb7e307";
    const B3_K: &str = "e22b1ef7788f661478f3cddd4c600774fc0f41e6b711569190ff88fa0e607e09";
    const B3_ISK: &str = "
        4c5469a16b2364c4b944ebc1a79e51d1674ad47db26e8718154f59fa
        ebfaa52d8346f30aa58377117eb20d527f2cbc5c76381f7fd372e89d
        f8239f87f2e02ed1";
    const B3_TRANSCRIPT: &str = "
        20d40fb265a7abeaee7939d91a585fe59f7053f982c296ec413c624c
        669308f87a034144612008bcf6e9777a9c313a3db6daa510f2d39840
        3319c2341bd506a92e672eb7e30703414462";

    fn b3_generator() -> Generator {
        Generator(Zeroizing::new(calculate_generator(
            B3_PRS,
            &hex(B3_CI),
            &hex(B3_SID),
        )))
    }

    #[test]
    fn prepend_len_vectors() {
        let cases: [(Vec<u8>, &str); 2] = [(vec![], "00"), (b"1234".to_vec(), "0431323334")];
        for (input, want) in cases {
            let mut out = Vec::new();
            prepend_len(&input, &mut out);
            assert_eq!(out, hex(want));
        }
        let r127: Vec<u8> = (0..127u8).collect();
        let mut out = Vec::new();
        prepend_len(&r127, &mut out);
        assert_eq!(out[0], 0x7f);
        assert_eq!(&out[1..], &r127[..]);
        let r128: Vec<u8> = (0..128u8).collect();
        let mut out = Vec::new();
        prepend_len(&r128, &mut out);
        assert_eq!(&out[..2], &[0x80, 0x01]);
        assert_eq!(&out[2..], &r128[..]);
        assert_eq!(leb128(usize::MAX).1, 10);
    }

    #[test]
    fn lv_cat_vector() {
        let mut out = Vec::new();
        lv_cat(&[b"1234", b"5", b"", b"678"], &mut out);
        assert_eq!(out, hex("043132333401350003363738"));
    }

    #[test]
    fn transcript_ir_vectors() {
        let mut out = Vec::new();
        put_transcript_ir(
            &mut ExtendSink(&mut out),
            b"123",
            b"PartyA",
            b"234",
            b"PartyB",
        );
        assert_eq!(out, hex("03313233065061727479410332333406506172747942"));
        let mut out = Vec::new();
        put_transcript_ir(
            &mut ExtendSink(&mut out),
            b"3456",
            b"PartyA",
            b"2345",
            b"PartyB",
        );
        assert_eq!(out, hex("043334353606506172747941043233343506506172747942"));
        let mut out = Vec::new();
        put_transcript_ir(
            &mut ExtendSink(&mut out),
            &hex(B3_YA),
            b"ADa",
            &hex(B3_YB),
            b"ADb",
        );
        assert_eq!(out, hex(B3_TRANSCRIPT));
    }

    #[test]
    fn draft_b3_generator_string_and_hash() {
        let mut out = Vec::new();
        generator_string(B3_PRS, &hex(B3_CI), &hex(B3_SID), &mut out);
        assert_eq!(out.len(), 172);
        assert_eq!(out, hex(B3_GEN_STRING));
        let digest: [u8; 64] = Sha512::digest(&out).into();
        assert_eq!(digest.to_vec(), hex(B3_GEN_HASH));
    }

    #[test]
    fn draft_b3_generator() {
        assert_eq!(b3_generator().expose(), hex32(B3_G));
    }

    #[test]
    fn draft_b3_ya_yb() {
        let g = b3_generator();
        let ya = Scalar32::from_random(hex32(B3_YA_SCALAR));
        let yb = Scalar32::from_random(hex32(B3_YB_SCALAR));
        assert_eq!(public(&ya, &g).0, hex32(B3_YA));
        assert_eq!(public(&yb, &g).0, hex32(B3_YB));
    }

    #[test]
    fn draft_b3_k_both_ways() {
        let ya = Scalar32::from_random(hex32(B3_YA_SCALAR));
        let yb = Scalar32::from_random(hex32(B3_YB_SCALAR));
        let ka = shared(&ya, &Public(hex32(B3_YB))).unwrap();
        let kb = shared(&yb, &Public(hex32(B3_YA))).unwrap();
        assert_eq!(ka.expose(), hex32(B3_K));
        assert_eq!(kb.expose(), hex32(B3_K));
    }

    #[test]
    fn draft_b3_isk_ir() {
        let ya = Scalar32::from_random(hex32(B3_YA_SCALAR));
        let k = shared(&ya, &Public(hex32(B3_YB))).unwrap();
        let i = isk(
            &hex(B3_SID),
            &k,
            &Public(hex32(B3_YA)),
            b"ADa",
            &Public(hex32(B3_YB)),
            b"ADb",
        );
        assert_eq!(i.expose().to_vec(), hex(B3_ISK));
    }

    #[test]
    fn draft_b3_scalar_mult_valid() {
        let s = Scalar32::from_random(hex32(
            "7cd0e075fa7955ba52c02759a6c90dbbfc10e6d40aea8d283e407d88cf538a05",
        ));
        let x = Public(hex32(
            "2c3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c",
        ));
        assert_eq!(
            shared(&s, &x).unwrap().expose(),
            hex32("7c13645fe790a468f62c39beb7388e541d8405d1ade69d1778c5fe3e7f6b600e")
        );
    }

    #[test]
    fn identity_and_undecodable_rejected() {
        let s = Scalar32::from_random(hex32(
            "7cd0e075fa7955ba52c02759a6c90dbbfc10e6d40aea8d283e407d88cf538a05",
        ));
        assert_eq!(
            shared(&s, &Public([0; 32])).unwrap_err(),
            CpaceError::Identity
        );
        assert_eq!(
            shared(&s, &Public([0xff; 32])).unwrap_err(),
            CpaceError::Decode
        );
        let y_i1 = Public(hex32(
            "2b3c6b8c4f3800e7aef6864025b4ed79bd599117e427c41bd47d93d654b4a51c",
        ));
        assert_eq!(shared(&s, &y_i1).unwrap_err(), CpaceError::Decode);
        let zero = Scalar32::from_random([0; 32]);
        assert_eq!(
            shared(&zero, &Public(hex32(B3_YA))).unwrap_err(),
            CpaceError::Identity
        );
        let mut p_plus_1 = [0xffu8; 32];
        p_plus_1[0] = 0xee;
        p_plus_1[31] = 0x7f;
        assert_eq!(
            shared(&s, &Public(p_plus_1)).unwrap_err(),
            CpaceError::Decode
        );
    }

    #[test]
    fn scalar_top_bits_cleared() {
        let s = Scalar32::from_random([0xff; 32]);
        assert_eq!(s.0[31], 0x0f);
        assert!(s.0[..31].iter().all(|&b| b == 0xff));
        let t = Scalar32::from_random(hex32(B3_YA_SCALAR));
        assert_eq!(*t.0, hex32(B3_YA_SCALAR));
    }

    #[test]
    fn no_password_generator_is_the_base_point() {
        let s = sid(1, 2, 3);
        assert_eq!(
            generator(Mode::NoPassword, b"ignored", &s).expose(),
            RISTRETTO_BASEPOINT_POINT.compress().to_bytes()
        );
        assert_eq!(
            generator(Mode::NoPassword, b"", &s).expose(),
            generator(Mode::NoPassword, b"other", &sid(4, 5, 6)).expose()
        );
        let g = generator(Mode::Password, b"password", &s).expose();
        assert_ne!(g, generator(Mode::Password, b"Password", &s).expose());
        assert_ne!(
            g,
            generator(Mode::Password, b"password", &sid(2, 1, 3)).expose()
        );
    }

    #[test]
    fn sid_layout() {
        assert_eq!(
            sid(0x0110_0001_0000_0001, 0x0110_0001_0000_0002, 0x1122_3344).to_vec(),
            hex("626f33700100000001001001020000000100100144332211")
        );
    }

    #[test]
    fn isk_binds_every_input() {
        let ya = Scalar32::from_random(hex32(B3_YA_SCALAR));
        let k = shared(&ya, &Public(hex32(B3_YB))).unwrap();
        let k2 = shared(&ya, &Public(hex32(B3_YA))).unwrap();
        let (pa, pb) = (Public(hex32(B3_YA)), Public(hex32(B3_YB)));
        let sid = hex(B3_SID);
        let base = isk(&sid, &k, &pa, b"ADa", &pb, b"ADb").expose();
        let variants = [
            isk(&sid[1..], &k, &pa, b"ADa", &pb, b"ADb").expose(),
            isk(&sid, &k2, &pa, b"ADa", &pb, b"ADb").expose(),
            isk(&sid, &k, &pb, b"ADa", &pa, b"ADb").expose(),
            isk(&sid, &k, &pa, b"ADb", &pb, b"ADa").expose(),
            isk(&sid, &k, &pa, b"AD", &pb, b"aADb").expose(),
            isk(&sid, &k, &pa, b"ADa", &pb, b"").expose(),
        ];
        for v in variants {
            assert_ne!(v, base);
        }
    }

    #[test]
    fn secrets_debug_redacted() {
        let s = Scalar32::from_random([7; 32]);
        let g = generator(Mode::Password, b"password", &sid(1, 2, 3));
        let k = shared(&s, &Public(hex32(B3_YA))).unwrap();
        let i = isk(b"sid", &k, &Public([1; 32]), b"", &Public([2; 32]), b"");
        for d in [
            format!("{s:?}"),
            format!("{g:?}"),
            format!("{k:?}"),
            format!("{i:?}"),
        ] {
            assert_eq!(d, "<redacted>");
        }
        assert_eq!(format!("{:?}", Public([9; 32])), "Public(..)");
    }
}
