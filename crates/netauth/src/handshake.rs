// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::fmt;

use blake2::Blake2bMac;
use blake2::digest::consts::{U16, U32};
use blake2::digest::{FixedOutput, KeyInit, Update};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, Zeroizing};

use crate::cpace::{self, CpaceError, Isk, Mode, Public, Scalar32};
use crate::keys::ClassKey;
use crate::limits::{HS_ACCEPT, HS_CONFIRM, HS_INIT, HS_MAX, HS_REJECT, HS_REPLY};

pub const HS_VERSION: u8 = 2;

pub const LABEL_CONFIRM_I: &[u8] = b"bo3p hs v2 confirm i";
pub const LABEL_CONFIRM_R: &[u8] = b"bo3p hs v2 confirm r";
pub const LABEL_DG_I2R: &[u8] = b"bo3p hs v2 dg i2r";
pub const LABEL_DG_R2I: &[u8] = b"bo3p hs v2 dg r2i";
pub const LABEL_IM_I2R: &[u8] = b"bo3p hs v2 im i2r";
pub const LABEL_IM_R2I: &[u8] = b"bo3p hs v2 im r2i";

const KIND_INIT: u8 = 1;
const KIND_REPLY: u8 = 2;
const KIND_CONFIRM: u8 = 3;
const KIND_ACCEPT: u8 = 4;
const KIND_REJECT: u8 = 5;
const HDR: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RejectReason {
    ConfirmNoPassword = 1,
    Busy = 2,
    Version = 3,
    ConfirmPassword = 4,
}

impl RejectReason {
    fn from_u8(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::ConfirmNoPassword),
            2 => Some(Self::Busy),
            3 => Some(Self::Version),
            4 => Some(Self::ConfirmPassword),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HsMsg {
    Init {
        idx_i: u32,
        ya: Public,
    },
    Reply {
        idx_i: u32,
        idx_r: u32,
        yb: Public,
    },
    Confirm {
        idx_i: u32,
        idx_r: u32,
        mac: [u8; 16],
    },
    Accept {
        idx_i: u32,
        idx_r: u32,
        mac: [u8; 16],
    },
    Reject {
        idx_i: u32,
        idx_r: u32,
        reason: RejectReason,
    },
}

impl fmt::Debug for HsMsg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Init { .. } => f.write_str("Init"),
            Self::Reply { .. } => f.write_str("Reply"),
            Self::Confirm { .. } => f.write_str("Confirm"),
            Self::Accept { .. } => f.write_str("Accept"),
            Self::Reject { reason, .. } => write!(f, "Reject({reason:?})"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum HsError {
    Length,
    Version,
    Kind,
    Reserved,
    ZeroIndex,
    Reason,
}

struct Writer<'a> {
    buf: &'a mut [u8; HS_MAX],
    at: usize,
}

impl Writer<'_> {
    fn put(&mut self, b: &[u8]) {
        let end = self.at.saturating_add(b.len());
        if let Some(dst) = self.buf.get_mut(self.at..end) {
            dst.copy_from_slice(b);
            self.at = end;
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], HsError> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or(HsError::Length)?;
        self.0 = rest;
        Ok(*head)
    }

    fn index(&mut self) -> Result<u32, HsError> {
        match u32::from_le_bytes(self.take()?) {
            0 => Err(HsError::ZeroIndex),
            i => Ok(i),
        }
    }
}

impl HsMsg {
    pub fn encode(&self, out: &mut [u8; HS_MAX]) -> usize {
        let mut w = Writer { buf: out, at: 0 };
        match *self {
            Self::Init { idx_i, ya } => {
                w.put(&[HS_VERSION, KIND_INIT, 0, 0]);
                w.put(&idx_i.to_le_bytes());
                w.put(&ya.0);
            }
            Self::Reply { idx_i, idx_r, yb } => {
                w.put(&[HS_VERSION, KIND_REPLY, 0, 0]);
                w.put(&idx_i.to_le_bytes());
                w.put(&idx_r.to_le_bytes());
                w.put(&yb.0);
            }
            Self::Confirm { idx_i, idx_r, mac } | Self::Accept { idx_i, idx_r, mac } => {
                let kind = if matches!(self, Self::Confirm { .. }) {
                    KIND_CONFIRM
                } else {
                    KIND_ACCEPT
                };
                w.put(&[HS_VERSION, kind, 0, 0]);
                w.put(&idx_i.to_le_bytes());
                w.put(&idx_r.to_le_bytes());
                w.put(&mac);
            }
            Self::Reject {
                idx_i,
                idx_r,
                reason,
            } => {
                w.put(&[HS_VERSION, KIND_REJECT, 0, 0]);
                w.put(&idx_i.to_le_bytes());
                w.put(&idx_r.to_le_bytes());
                w.put(&[reason as u8]);
            }
        }
        w.at
    }

    pub fn decode(b: &[u8]) -> Result<HsMsg, HsError> {
        let (hdr, body) = b.split_first_chunk::<HDR>().ok_or(HsError::Length)?;
        let [version, kind, r0, r1] = *hdr;
        if version != HS_VERSION {
            return Err(HsError::Version);
        }
        let want = match kind {
            KIND_INIT => HS_INIT,
            KIND_REPLY => HS_REPLY,
            KIND_CONFIRM => HS_CONFIRM,
            KIND_ACCEPT => HS_ACCEPT,
            KIND_REJECT => HS_REJECT,
            _ => return Err(HsError::Kind),
        };
        if r0 != 0 || r1 != 0 {
            return Err(HsError::Reserved);
        }
        if b.len() != want {
            return Err(HsError::Length);
        }
        let mut r = Reader(body);
        let idx_i = r.index()?;
        if kind == KIND_INIT {
            return Ok(Self::Init {
                idx_i,
                ya: Public(r.take()?),
            });
        }
        let idx_r = r.index()?;
        Ok(match kind {
            KIND_REPLY => Self::Reply {
                idx_i,
                idx_r,
                yb: Public(r.take()?),
            },
            KIND_CONFIRM => Self::Confirm {
                idx_i,
                idx_r,
                mac: r.take()?,
            },
            KIND_ACCEPT => Self::Accept {
                idx_i,
                idx_r,
                mac: r.take()?,
            },
            _ => {
                let [reason] = r.take()?;
                Self::Reject {
                    idx_i,
                    idx_r,
                    reason: RejectReason::from_u8(reason).ok_or(HsError::Reason)?,
                }
            }
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Initiator,
    Responder,
}

#[derive(Debug)]
pub struct SessionKeys {
    pub dg_send: ClassKey,
    pub dg_recv: ClassKey,
    pub im_send: ClassKey,
    pub im_recv: ClassKey,
}

type Tag = Zeroizing<[u8; 16]>;

/// `M(key, parts...)` for a keyed MAC with an `N`-byte output; `None` fails the handshake, never
/// a default. The library's copy of the output is wiped.
fn keyed<M: KeyInit + Update + FixedOutput, const N: usize>(
    key: &[u8],
    parts: &[&[u8]],
) -> Option<Zeroizing<[u8; N]>> {
    let mut m = <M as KeyInit>::new_from_slice(key).ok()?;
    for p in parts {
        Update::update(&mut m, p);
    }
    let mut t = m.finalize_fixed();
    let out = <[u8; N]>::try_from(t.as_slice()).ok().map(Zeroizing::new);
    t.as_mut_slice().zeroize();
    out
}

fn kdf(isk: &Isk, label: &[u8]) -> Option<Zeroizing<[u8; 32]>> {
    keyed::<Blake2bMac<U32>, 32>(isk.bytes(), &[label])
}

fn confirm_tag(key: &[u8; 32], ya: &Public, yb: &Public) -> Option<Tag> {
    keyed::<Blake2bMac<U16>, 16>(key, &[&ya.0, &yb.0])
}

fn class_key(isk: &Isk, label: &[u8]) -> Option<ClassKey> {
    Some(ClassKey::from_bytes(*kdf(isk, label)?.first_chunk::<16>()?))
}

pub fn expand(
    isk: &Isk,
    ya: &Public,
    yb: &Public,
    role: Role,
) -> Result<(SessionKeys, Tag, Tag), HsFail> {
    let derive = || {
        let mac_i = confirm_tag(&*kdf(isk, LABEL_CONFIRM_I)?, ya, yb)?;
        let mac_r = confirm_tag(&*kdf(isk, LABEL_CONFIRM_R)?, ya, yb)?;
        let dg_i2r = class_key(isk, LABEL_DG_I2R)?;
        let dg_r2i = class_key(isk, LABEL_DG_R2I)?;
        let im_i2r = class_key(isk, LABEL_IM_I2R)?;
        let im_r2i = class_key(isk, LABEL_IM_R2I)?;
        let keys = match role {
            Role::Initiator => SessionKeys {
                dg_send: dg_i2r,
                dg_recv: dg_r2i,
                im_send: im_i2r,
                im_recv: im_r2i,
            },
            Role::Responder => SessionKeys {
                dg_send: dg_r2i,
                dg_recv: dg_i2r,
                im_send: im_r2i,
                im_recv: im_i2r,
            },
        };
        Some((keys, mac_i, mac_r))
    };
    derive().ok_or(HsFail::Kdf)
}

pub fn confirm_eq(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.ct_eq(b).into()
}

/// On a collision (both sent `Init`) the lower XUID stays initiator.
pub fn initiator_wins(local: u64, peer: u64) -> bool {
    local < peer
}

pub struct Established {
    pub role: Role,
    pub peer: u64,
    pub idx_local: u32,
    pub idx_peer: u32,
    pub keys: SessionKeys,
}

impl fmt::Debug for Established {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Established")
            .field("role", &self.role)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum HsFail {
    Malformed(HsError),
    Unexpected,
    Cpace(CpaceError),
    Kdf,
    Confirm,
    Rejected(RejectReason),
}

#[derive(Debug)]
#[must_use = "NotMine carries the live handshake state; put it back"]
pub enum Routed<S, F> {
    NotMine(S),
    Failed(F),
}

pub struct InitStart {
    peer: u64,
    idx_i: u32,
    y_a: Scalar32,
    ya: Public,
    sid: [u8; 24],
}

impl fmt::Debug for InitStart {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InitStart(..)")
    }
}

pub fn initiator_start(
    local: u64,
    peer: u64,
    idx_i: u32,
    mode: Mode,
    prs: &[u8],
    y: Scalar32,
) -> (InitStart, HsMsg) {
    let sid = cpace::sid(local, peer, idx_i);
    let g = cpace::generator(mode, prs, &sid);
    let ya = cpace::public(&y, &g);
    let st = InitStart {
        peer,
        idx_i,
        y_a: y,
        ya,
        sid,
    };
    (st, HsMsg::Init { idx_i, ya })
}

fn isk_for(sid: &[u8; 24], k: &cpace::SharedK, ya: &Public, yb: &Public, idx_r: u32) -> Isk {
    cpace::isk(sid, k, ya, b"", yb, &idx_r.to_le_bytes())
}

impl InitStart {
    pub fn peer(&self) -> u64 {
        self.peer
    }

    pub fn on_reply(self, reply: &HsMsg) -> Result<(HsMsg, AwaitAccept), Routed<Self, HsFail>> {
        let (idx_r, yb) = match *reply {
            HsMsg::Reply { idx_i, idx_r, yb } if idx_i == self.idx_i && idx_r != 0 => (idx_r, yb),
            HsMsg::Reject { idx_i, reason, .. } if idx_i == self.idx_i => {
                return Err(Routed::Failed(HsFail::Rejected(reason)));
            }
            _ => return Err(Routed::NotMine(self)),
        };
        let fail = Routed::Failed;
        let k = cpace::shared(&self.y_a, &yb).map_err(|e| fail(HsFail::Cpace(e)))?;
        let isk = isk_for(&self.sid, &k, &self.ya, &yb, idx_r);
        let (keys, mac_i, mac_r) = expand(&isk, &self.ya, &yb, Role::Initiator).map_err(fail)?;
        let st = AwaitAccept {
            peer: self.peer,
            idx_i: self.idx_i,
            idx_r,
            keys,
            mac_i,
            mac_r,
        };
        Ok((st.confirm_bytes(), st))
    }
}

pub struct AwaitAccept {
    peer: u64,
    idx_i: u32,
    idx_r: u32,
    keys: SessionKeys,
    mac_i: Tag,
    mac_r: Tag,
}

impl fmt::Debug for AwaitAccept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AwaitAccept(..)")
    }
}

impl AwaitAccept {
    pub fn idx(&self) -> (u32, u32) {
        (self.idx_i, self.idx_r)
    }

    pub fn peer(&self) -> u64 {
        self.peer
    }

    /// A tag verifying under these on our index proves the responder installed: implicit `Accept`.
    pub fn recv_keys(&self) -> (&ClassKey, &ClassKey) {
        (&self.keys.dg_recv, &self.keys.im_recv)
    }

    pub fn confirm_bytes(&self) -> HsMsg {
        HsMsg::Confirm {
            idx_i: self.idx_i,
            idx_r: self.idx_r,
            mac: *self.mac_i,
        }
    }

    pub fn on_accept(self, m: &HsMsg) -> Result<Established, Routed<Self, HsFail>> {
        match *m {
            HsMsg::Accept { idx_i, idx_r, mac } if (idx_i, idx_r) == self.idx() => {
                if confirm_eq(&mac, &self.mac_r) {
                    Ok(self.implicit())
                } else {
                    Err(Routed::Failed(HsFail::Confirm))
                }
            }
            HsMsg::Reject {
                idx_i,
                idx_r,
                reason,
            } if (idx_i, idx_r) == self.idx() => Err(Routed::Failed(HsFail::Rejected(reason))),
            _ => Err(Routed::NotMine(self)),
        }
    }

    pub fn implicit(self) -> Established {
        Established {
            role: Role::Initiator,
            peer: self.peer,
            idx_local: self.idx_i,
            idx_peer: self.idx_r,
            keys: self.keys,
        }
    }
}

pub struct AwaitConfirm {
    peer: u64,
    idx_i: u32,
    idx_r: u32,
    keys: SessionKeys,
    yb: Public,
    mac_i: Tag,
    mac_r: Tag,
}

impl fmt::Debug for AwaitConfirm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AwaitConfirm(..)")
    }
}

pub fn respond(
    local: u64,
    peer: u64,
    init: &HsMsg,
    idx_r: u32,
    mode: Mode,
    prs: &[u8],
    y: Scalar32,
) -> Result<(HsMsg, AwaitConfirm), HsFail> {
    let HsMsg::Init { idx_i, ya } = *init else {
        return Err(HsFail::Unexpected);
    };
    if idx_i == 0 || idx_r == 0 {
        return Err(HsFail::Malformed(HsError::ZeroIndex));
    }
    let sid = cpace::sid(peer, local, idx_i);
    let k = cpace::shared(&y, &ya).map_err(HsFail::Cpace)?;
    let g = cpace::generator(mode, prs, &sid);
    let yb = cpace::public(&y, &g);
    let isk = isk_for(&sid, &k, &ya, &yb, idx_r);
    let (keys, mac_i, mac_r) = expand(&isk, &ya, &yb, Role::Responder)?;
    let st = AwaitConfirm {
        peer,
        idx_i,
        idx_r,
        keys,
        yb,
        mac_i,
        mac_r,
    };
    Ok((st.reply_bytes(), st))
}

impl AwaitConfirm {
    pub fn idx(&self) -> (u32, u32) {
        (self.idx_i, self.idx_r)
    }

    pub fn peer(&self) -> u64 {
        self.peer
    }

    pub fn reply_bytes(&self) -> HsMsg {
        HsMsg::Reply {
            idx_i: self.idx_i,
            idx_r: self.idx_r,
            yb: self.yb,
        }
    }

    pub fn accept_bytes(&self) -> HsMsg {
        HsMsg::Accept {
            idx_i: self.idx_i,
            idx_r: self.idx_r,
            mac: *self.mac_r,
        }
    }

    /// Checks the `Confirm`; a failing tag ends it with a `Reject` revealing whether we have a
    /// password. The state rides back in the error and cannot be boxed without an allocator.
    #[allow(clippy::result_large_err)]
    pub fn on_confirm(
        self,
        m: &HsMsg,
        has_password: bool,
    ) -> Result<(HsMsg, Established), Routed<Self, (HsMsg, HsFail)>> {
        let mac = match *m {
            HsMsg::Confirm { idx_i, idx_r, mac } if (idx_i, idx_r) == self.idx() => mac,
            _ => return Err(Routed::NotMine(self)),
        };
        if !confirm_eq(&mac, &self.mac_i) {
            let reject = HsMsg::Reject {
                idx_i: self.idx_i,
                idx_r: self.idx_r,
                reason: if has_password {
                    RejectReason::ConfirmPassword
                } else {
                    RejectReason::ConfirmNoPassword
                },
            };
            return Err(Routed::Failed((reject, HsFail::Confirm)));
        }
        let accept = self.accept_bytes();
        Ok((
            accept,
            Established {
                role: Role::Responder,
                peer: self.peer,
                idx_local: self.idx_r,
                idx_peer: self.idx_i,
                keys: self.keys,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpace::tests::{B3_YA_SCALAR, B3_YB_SCALAR, hex, hex32};
    use proptest::prelude::*;

    const XUID_I: u64 = 0x0110_0001_0000_0001;
    const XUID_R: u64 = 0x0110_0001_0000_0002;
    const IDX_I: u32 = 0x1122_3344;
    const IDX_R: u32 = 0x5566_7788;
    const SID: &str = "626f33700100000001001001020000000100100144332211";

    fn ya() -> Scalar32 {
        Scalar32::from_random(hex32(B3_YA_SCALAR))
    }
    fn yb() -> Scalar32 {
        Scalar32::from_random(hex32(B3_YB_SCALAR))
    }
    fn other_scalar() -> Scalar32 {
        Scalar32::from_random([0x42; 32])
    }

    fn failed<S: fmt::Debug, F>(r: Routed<S, F>) -> F {
        match r {
            Routed::Failed(f) => f,
            Routed::NotMine(s) => panic!("handed back: {s:?}"),
        }
    }

    fn not_mine<S, F: fmt::Debug>(r: Routed<S, F>) -> S {
        match r {
            Routed::NotMine(s) => s,
            Routed::Failed(f) => panic!("failed: {f:?}"),
        }
    }

    struct Tv {
        g: &'static str,
        ya: &'static str,
        yb: &'static str,
        k: &'static str,
        isk: &'static str,
        mac_i: &'static str,
        mac_r: &'static str,
        dg_i2r: &'static str,
        dg_r2i: &'static str,
        im_i2r: &'static str,
        im_r2i: &'static str,
    }

    const TV_MODE0: Tv = Tv {
        g: "e2f2ae0a6abc4e71a884a961c500515f58e30b6aa582dd8db6a65945e08d2d76",
        ya: "58df6126d92fb32e3751e69a14213ddb30191489b7f4f1c288128c5a69859853",
        yb: "1e3fdfd919b4f928a2de9a64ddfd8d6dbda6a8b2d79c8066c97c1c8cb161e62e",
        k: "406c9ffe7361a334e8d34c6bccca3fdd9f53790beeb85920be96868dca28ef49",
        isk: "d6bced8078c18fb76023c0a93726508cbe58a0c1e9ff23488e55ca9fcd319d4f\
              5a63efd350b3f59f0cfa17ffccd8558056068ed7f7759b4495ea480ba1774ef8",
        mac_i: "7b3f8a1876cd0c5e9b7f2ac8af28a364",
        mac_r: "45b00a96c230a67e2bfb77950e169ec3",
        dg_i2r: "c22c85c3b6f20a73f7e84478a1f07459",
        dg_r2i: "3953148e15f13d5ef8d20408c485e123",
        im_i2r: "5617e95dedf0d821ced99dd669747690",
        im_r2i: "69a33b4803dd718d8e32981211e37517",
    };

    const TV_MODE1: Tv = Tv {
        g: "4eb69dc75fa6990a1190e4678360bc2b502a39864da09f9d555beeb48946ee47",
        ya: "363d45570f1d731de762facdbb3330b2f146ea98d4b52f7194b0ea8b5d05a920",
        yb: "1e5233abd798d75853192074d376eab0bc87a4a1e4ca197388fbdd1d532c5c4e",
        k: "240221dbb56ec17d9006710e7b5ac99f1d0f6bdc7dbf3cff8abbcae5b7055e3f",
        isk: "07f70f8602de42a4adf5c12d18d33d3861fb80d9b3326f0e1af4a10832529f51\
              17947ada7cb0fcc1e017eb48061b5041cfcabf85146af5c677dbd7203ea5d7bd",
        mac_i: "214b528da5af0c10d712eb7bc3c65041",
        mac_r: "f47f48dc3e429134ab271927229f5d58",
        dg_i2r: "3d86151eecba93d0d063c2cd3b1365a5",
        dg_r2i: "f420e8523de1eb88972aeaa0ea9365fe",
        im_i2r: "17a8369431e596297d2e2f17056e8f23",
        im_r2i: "ef962a5b236b771393c333c79a97f08b",
    };

    fn check_tv(mode: Mode, prs: &[u8], tv: &Tv) {
        let sid = cpace::sid(XUID_I, XUID_R, IDX_I);
        assert_eq!(sid.to_vec(), hex(SID));
        let g = cpace::generator(mode, prs, &sid);
        assert_eq!(g.expose(), hex32(tv.g));
        let pa = cpace::public(&ya(), &g);
        let pb = cpace::public(&yb(), &g);
        assert_eq!(pa.0, hex32(tv.ya));
        assert_eq!(pb.0, hex32(tv.yb));
        let ka = cpace::shared(&ya(), &pb).unwrap();
        let kb = cpace::shared(&yb(), &pa).unwrap();
        assert_eq!(ka.expose(), hex32(tv.k));
        assert_eq!(kb.expose(), hex32(tv.k));
        let isk = isk_for(&sid, &ka, &pa, &pb, IDX_R);
        assert_eq!(isk.expose().to_vec(), hex(tv.isk));
        let (ki, mac_i, mac_r) = expand(&isk, &pa, &pb, Role::Initiator).unwrap();
        let (kr, mac_i2, mac_r2) = expand(&isk, &pa, &pb, Role::Responder).unwrap();
        assert_eq!(mac_i.to_vec(), hex(tv.mac_i));
        assert_eq!(mac_r.to_vec(), hex(tv.mac_r));
        assert_eq!((mac_i, mac_r), (mac_i2, mac_r2));
        assert_eq!(ki.dg_send.expose().to_vec(), hex(tv.dg_i2r));
        assert_eq!(ki.dg_recv.expose().to_vec(), hex(tv.dg_r2i));
        assert_eq!(ki.im_send.expose().to_vec(), hex(tv.im_i2r));
        assert_eq!(ki.im_recv.expose().to_vec(), hex(tv.im_r2i));
        assert_eq!(kr.dg_send.expose().to_vec(), hex(tv.dg_r2i));
        assert_eq!(kr.dg_recv.expose().to_vec(), hex(tv.dg_i2r));
        assert_eq!(kr.im_send.expose().to_vec(), hex(tv.im_r2i));
        assert_eq!(kr.im_recv.expose().to_vec(), hex(tv.im_i2r));
    }

    #[test]
    fn tv_hs_mode0() {
        check_tv(Mode::NoPassword, b"", &TV_MODE0);
        check_tv(Mode::NoPassword, b"password", &TV_MODE0);
    }

    #[test]
    fn tv_hs_mode1() {
        check_tv(Mode::Password, b"password", &TV_MODE1);
    }

    fn enc(m: &HsMsg) -> Vec<u8> {
        let mut buf = [0u8; HS_MAX];
        let n = m.encode(&mut buf);
        buf[..n].to_vec()
    }

    fn mac16(s: &str) -> [u8; 16] {
        hex(s).try_into().unwrap()
    }

    fn all_kinds() -> [HsMsg; 5] {
        let ya = Public(hex32(TV_MODE1.ya));
        let yb = Public(hex32(TV_MODE1.yb));
        [
            HsMsg::Init { idx_i: IDX_I, ya },
            HsMsg::Reply {
                idx_i: IDX_I,
                idx_r: IDX_R,
                yb,
            },
            HsMsg::Confirm {
                idx_i: IDX_I,
                idx_r: IDX_R,
                mac: mac16(TV_MODE1.mac_i),
            },
            HsMsg::Accept {
                idx_i: IDX_I,
                idx_r: IDX_R,
                mac: mac16(TV_MODE1.mac_r),
            },
            HsMsg::Reject {
                idx_i: IDX_I,
                idx_r: IDX_R,
                reason: RejectReason::ConfirmPassword,
            },
        ]
    }

    #[test]
    fn tv_hs_encodings() {
        let [init, reply, confirm, accept, reject] = all_kinds();
        assert_eq!(enc(&init), hex(&format!("0201000044332211{}", TV_MODE1.ya)));
        assert_eq!(
            enc(&reply),
            hex(&format!("020200004433221188776655{}", TV_MODE1.yb))
        );
        assert_eq!(
            enc(&confirm),
            hex(&format!("020300004433221188776655{}", TV_MODE1.mac_i))
        );
        assert_eq!(
            enc(&accept),
            hex(&format!("020400004433221188776655{}", TV_MODE1.mac_r))
        );
        assert_eq!(enc(&reject), hex("02050000443322118877665504"));
        let lens = [HS_INIT, HS_REPLY, HS_CONFIRM, HS_ACCEPT, HS_REJECT];
        for (m, len) in all_kinds().iter().zip(lens) {
            let b = enc(m);
            assert_eq!(b.len(), len);
            assert_eq!(HsMsg::decode(&b), Ok(*m));
        }
        for reason in [
            RejectReason::ConfirmNoPassword,
            RejectReason::Busy,
            RejectReason::Version,
            RejectReason::ConfirmPassword,
        ] {
            let m = HsMsg::Reject {
                idx_i: 1,
                idx_r: 2,
                reason,
            };
            assert_eq!(HsMsg::decode(&enc(&m)), Ok(m));
        }
    }

    #[test]
    fn version_2_labels() {
        assert_eq!(HS_VERSION, 2);
        assert_eq!(cpace::CI, b"bo3p net v2");
        for l in [
            LABEL_CONFIRM_I,
            LABEL_CONFIRM_R,
            LABEL_DG_I2R,
            LABEL_DG_R2I,
            LABEL_IM_I2R,
            LABEL_IM_R2I,
        ] {
            assert!(l.starts_with(b"bo3p hs v2 "));
        }
    }

    #[test]
    fn decode_rejects() {
        assert_eq!(HsMsg::decode(&[]), Err(HsError::Length));
        assert_eq!(HsMsg::decode(&[2, 1, 0]), Err(HsError::Length));
        for m in all_kinds() {
            let b = enc(&m);
            assert_eq!(HsMsg::decode(&b[..b.len() - 1]), Err(HsError::Length));
            let mut long = b.clone();
            long.push(0);
            assert_eq!(HsMsg::decode(&long), Err(HsError::Length));
            for v in [0u8, 1, 3, 0xff] {
                let mut x = b.clone();
                x[0] = v;
                assert_eq!(HsMsg::decode(&x), Err(HsError::Version));
            }
            for at in [2, 3] {
                let mut x = b.clone();
                x[at] = 1;
                assert_eq!(HsMsg::decode(&x), Err(HsError::Reserved));
            }
            let mut x = b.clone();
            x[4..8].fill(0);
            assert_eq!(HsMsg::decode(&x), Err(HsError::ZeroIndex));
            if !matches!(m, HsMsg::Init { .. }) {
                let mut x = b.clone();
                x[8..12].fill(0);
                assert_eq!(HsMsg::decode(&x), Err(HsError::ZeroIndex));
            }
        }
        let reply = enc(&all_kinds()[1]);
        for k in [0u8, 6, 0x7b, 0xff] {
            let mut x = reply.clone();
            x[1] = k;
            assert_eq!(HsMsg::decode(&x), Err(HsError::Kind));
        }
        let reject = enc(&all_kinds()[4]);
        for r in [0u8, 5, 0xff] {
            let mut x = reject.clone();
            x[12] = r;
            assert_eq!(HsMsg::decode(&x), Err(HsError::Reason));
        }
    }

    proptest! {
        #[test]
        fn proptest_decode_never_panics(b in proptest::collection::vec(any::<u8>(), 0..=96)) {
            let _ = HsMsg::decode(&b);
        }

        #[test]
        fn proptest_decode_roundtrips(
            kind in 0u8..=7,
            tail in proptest::collection::vec(any::<u8>(), 0..=60),
        ) {
            let mut b = vec![HS_VERSION, kind, 0, 0];
            b.extend_from_slice(&tail);
            if let Ok(m) = HsMsg::decode(&b) {
                prop_assert_eq!(enc(&m), b);
            }
        }
    }

    type Outcome = (
        Result<Established, HsFail>,
        Result<(HsMsg, Established), (HsMsg, HsFail)>,
    );

    fn run(mode_i: Mode, prs_i: &[u8], mode_r: Mode, prs_r: &[u8]) -> Outcome {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, mode_i, prs_i, ya());
        let init = HsMsg::decode(&enc(&init)).unwrap();
        let (reply, st_r) = respond(XUID_R, XUID_I, &init, IDX_R, mode_r, prs_r, yb()).unwrap();
        let reply = HsMsg::decode(&enc(&reply)).unwrap();
        let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
        let confirm = HsMsg::decode(&enc(&confirm)).unwrap();
        match st_r.on_confirm(&confirm, mode_r == Mode::Password) {
            Ok((accept, est_r)) => {
                let accept = HsMsg::decode(&enc(&accept)).unwrap();
                (st_a.on_accept(&accept).map_err(failed), Ok((accept, est_r)))
            }
            Err(r) => {
                let (reject, fail) = failed(r);
                let reject = HsMsg::decode(&enc(&reject)).unwrap();
                (st_a.on_accept(&reject).map_err(failed), Err((reject, fail)))
            }
        }
    }

    fn assert_mirrored(i: &Established, r: &Established) {
        assert_eq!(i.role, Role::Initiator);
        assert_eq!(r.role, Role::Responder);
        assert_eq!((i.peer, r.peer), (XUID_R, XUID_I));
        assert_eq!((i.idx_local, i.idx_peer), (IDX_I, IDX_R));
        assert_eq!((r.idx_local, r.idx_peer), (IDX_R, IDX_I));
        assert_eq!(i.keys.dg_send.expose(), r.keys.dg_recv.expose());
        assert_eq!(i.keys.dg_recv.expose(), r.keys.dg_send.expose());
        assert_eq!(i.keys.im_send.expose(), r.keys.im_recv.expose());
        assert_eq!(i.keys.im_recv.expose(), r.keys.im_send.expose());
        let all = [
            i.keys.dg_send.expose(),
            i.keys.dg_recv.expose(),
            i.keys.im_send.expose(),
            i.keys.im_recv.expose(),
        ];
        for (n, x) in all.iter().enumerate() {
            for y in &all[n + 1..] {
                assert_ne!(x, y);
            }
        }
    }

    #[test]
    fn full_flow_mode0() {
        let (i, r) = run(Mode::NoPassword, b"", Mode::NoPassword, b"");
        let (_, r) = r.unwrap();
        let i = i.unwrap();
        assert_mirrored(&i, &r);
        assert_eq!(i.keys.dg_send.expose().to_vec(), hex(TV_MODE0.dg_i2r));
    }

    #[test]
    fn full_flow_mode1() {
        let (i, r) = run(Mode::Password, b"password", Mode::Password, b"password");
        let (_, r) = r.unwrap();
        let i = i.unwrap();
        assert_mirrored(&i, &r);
        assert_eq!(i.keys.dg_send.expose().to_vec(), hex(TV_MODE1.dg_i2r));
    }

    fn macs_at_responder(
        mode_i: Mode,
        prs_i: &[u8],
        mode_r: Mode,
        prs_r: &[u8],
    ) -> ([u8; 16], [u8; 16]) {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, mode_i, prs_i, ya());
        let (reply, st_r) = respond(XUID_R, XUID_I, &init, IDX_R, mode_r, prs_r, yb()).unwrap();
        let (confirm, _) = st_i.on_reply(&reply).unwrap();
        let mac = mac_of(&confirm);
        (mac, *st_r.mac_i)
    }

    #[test]
    fn wrong_password_fails_at_responder() {
        let (sent, want) =
            macs_at_responder(Mode::Password, b"Password", Mode::Password, b"password");
        assert_eq!(sent, mac16("8047a259882155283edb0c9f4c7936c0"));
        assert_eq!(want, mac16("ea09486c18152537b132e285b49189a2"));
        let (i, r) = run(Mode::Password, b"Password", Mode::Password, b"password");
        let (reject, fail) = r.unwrap_err();
        assert_eq!(fail, HsFail::Confirm);
        assert_eq!(
            reject,
            HsMsg::Reject {
                idx_i: IDX_I,
                idx_r: IDX_R,
                reason: RejectReason::ConfirmPassword
            }
        );
        assert_eq!(
            i.unwrap_err(),
            HsFail::Rejected(RejectReason::ConfirmPassword)
        );
    }

    #[test]
    fn mode_mismatch_fails_at_responder() {
        let (sent, want) = macs_at_responder(Mode::NoPassword, b"", Mode::Password, b"password");
        assert_eq!(sent, mac16("e92186102136e91e271072ec647ce0a7"));
        assert_eq!(want, mac16("a3b23e6edb2cf677d6ca136acc829a84"));
        let (i, r) = run(Mode::NoPassword, b"", Mode::Password, b"password");
        assert_eq!(r.unwrap_err().1, HsFail::Confirm);
        assert_eq!(
            i.unwrap_err(),
            HsFail::Rejected(RejectReason::ConfirmPassword)
        );
        let (i, r) = run(Mode::Password, b"password", Mode::NoPassword, b"");
        let (reject, fail) = r.unwrap_err();
        assert_eq!(fail, HsFail::Confirm);
        assert!(matches!(
            reject,
            HsMsg::Reject {
                reason: RejectReason::ConfirmNoPassword,
                ..
            }
        ));
        assert_eq!(
            i.unwrap_err(),
            HsFail::Rejected(RejectReason::ConfirmNoPassword)
        );
    }

    #[test]
    fn reply_has_no_flags_and_is_identical_shape_for_both_modes() {
        let reply_for = |mode, prs: &[u8]| {
            let (_, init) = initiator_start(XUID_I, XUID_R, IDX_I, mode, prs, ya());
            let (reply, _) = respond(XUID_R, XUID_I, &init, IDX_R, mode, prs, yb()).unwrap();
            enc(&reply)
        };
        let r0 = reply_for(Mode::NoPassword, b"");
        let r1 = reply_for(Mode::Password, b"password");
        assert_eq!(r0.len(), HS_REPLY);
        assert_eq!(r1.len(), HS_REPLY);
        assert_eq!(r0[..12], r1[..12]);
        assert_eq!(&r0[..4], &[HS_VERSION, KIND_REPLY, 0, 0]);
        assert_eq!(r0[12..].to_vec(), hex(TV_MODE0.yb));
        assert_eq!(r1[12..].to_vec(), hex(TV_MODE1.yb));
    }

    fn mac_of(m: &HsMsg) -> [u8; 16] {
        match *m {
            HsMsg::Confirm { mac, .. } | HsMsg::Accept { mac, .. } => mac,
            _ => panic!("not a Confirm or Accept"),
        }
    }

    fn ya_of(init: &HsMsg) -> Public {
        let HsMsg::Init { ya, .. } = *init else {
            panic!("not an Init");
        };
        ya
    }

    fn yb_of(reply: &HsMsg) -> Public {
        let HsMsg::Reply { yb, .. } = *reply else {
            panic!("not a Reply");
        };
        yb
    }

    fn with_yb(reply: &HsMsg, yb: Public) -> HsMsg {
        let HsMsg::Reply { idx_i, idx_r, .. } = *reply else {
            panic!("not a Reply");
        };
        HsMsg::Reply { idx_i, idx_r, yb }
    }

    fn as_accept(confirm: &HsMsg) -> HsMsg {
        let HsMsg::Confirm { idx_i, idx_r, mac } = *confirm else {
            panic!("not a Confirm");
        };
        HsMsg::Accept { idx_i, idx_r, mac }
    }

    #[test]
    fn mitm_substitution_detected() {
        for (mode, prs) in [
            (Mode::NoPassword, &b""[..]),
            (Mode::Password, &b"password"[..]),
        ] {
            let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, mode, prs, ya());
            let (reply, st_r) = respond(XUID_R, XUID_I, &init, IDX_R, mode, prs, yb()).unwrap();
            let g = cpace::generator(mode, prs, &cpace::sid(XUID_I, XUID_R, IDX_I));
            let fake = cpace::public(&other_scalar(), &g);
            let (confirm, _) = st_i.on_reply(&with_yb(&reply, fake)).unwrap();
            assert_eq!(
                failed(
                    st_r.on_confirm(&confirm, mode == Mode::Password)
                        .unwrap_err()
                )
                .1,
                HsFail::Confirm
            );
        }

        for (guess, wins) in [(&b"letmein"[..], false), (&b"password"[..], true)] {
            let (st_i, init) =
                initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, b"password", ya());
            let (reply, att) = respond(
                XUID_R,
                XUID_I,
                &init,
                IDX_R,
                Mode::Password,
                guess,
                other_scalar(),
            )
            .unwrap();
            let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
            let forged = att.accept_bytes();
            match att.on_confirm(&confirm, true) {
                Ok((accept, _)) => {
                    assert!(wins);
                    st_a.on_accept(&accept).unwrap();
                }
                Err(r) => {
                    let (_, fail) = failed(r);
                    assert!(!wins);
                    assert_eq!(fail, HsFail::Confirm);
                    assert_eq!(
                        failed(st_a.on_accept(&forged).unwrap_err()),
                        HsFail::Confirm
                    );
                }
            }
        }
    }

    #[test]
    fn one_guess_per_transcript() {
        let truth: &[u8] = b"hunter2";
        let candidates: [&[u8]; 5] = [b"hunter1", b"hunter2", b"password", b"", b"Hunter2"];
        let y_m = || Scalar32::from_random([0x37; 32]);
        for g1 in [&b"password"[..], b"hunter2"] {
            let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, truth, ya());
            let (reply, _) =
                respond(XUID_R, XUID_I, &init, IDX_R, Mode::Password, g1, y_m()).unwrap();
            let (confirm, _) = st_i.on_reply(&reply).unwrap();
            let observed = mac_of(&confirm);
            let pa = ya_of(&init);
            let sid = cpace::sid(XUID_I, XUID_R, IDX_I);
            let matches: Vec<&[u8]> = candidates
                .iter()
                .copied()
                .filter(|c| {
                    let g = cpace::generator(Mode::Password, c, &sid);
                    let pb = cpace::public(&y_m(), &g);
                    let k = cpace::shared(&y_m(), &pa).unwrap();
                    let isk = isk_for(&sid, &k, &pa, &pb, IDX_R);
                    let (_, mac_i, _) = expand(&isk, &pa, &pb, Role::Responder).unwrap();
                    confirm_eq(&mac_i, &observed)
                })
                .collect();
            if g1 == truth {
                assert_eq!(matches, vec![truth]);
            } else {
                assert!(matches.is_empty());
            }
        }
    }

    #[test]
    fn sid_binds_identities() {
        let isk_with = |xi: u64, xr: u64, idx: u32| {
            let sid = cpace::sid(xi, xr, idx);
            let g = cpace::generator(Mode::NoPassword, b"", &sid);
            let pa = cpace::public(&ya(), &g);
            let pb = cpace::public(&yb(), &g);
            let k = cpace::shared(&ya(), &pb).unwrap();
            isk_for(&sid, &k, &pa, &pb, IDX_R).expose()
        };
        let base = isk_with(XUID_I, XUID_R, IDX_I);
        assert_eq!(base.to_vec(), hex(TV_MODE0.isk));
        assert_ne!(isk_with(XUID_R, XUID_I, IDX_I), base);
        assert_ne!(isk_with(XUID_I, XUID_R, IDX_I ^ 1), base);
        assert_ne!(isk_with(XUID_I, XUID_R + 1, IDX_I), base);

        for (mode, prs) in [
            (Mode::NoPassword, &b""[..]),
            (Mode::Password, &b"password"[..]),
        ] {
            let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, mode, prs, ya());
            let (reply, st_r) = respond(XUID_R, XUID_I + 1, &init, IDX_R, mode, prs, yb()).unwrap();
            let (confirm, _) = st_i.on_reply(&reply).unwrap();
            assert_eq!(
                failed(st_r.on_confirm(&confirm, false).unwrap_err()).1,
                HsFail::Confirm
            );
        }
    }

    #[test]
    fn transcript_binds_idx_r() {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        let pb = yb_of(&reply);
        let moved = HsMsg::Reply {
            idx_i: IDX_I,
            idx_r: IDX_R + 1,
            yb: pb,
        };
        let (confirm, _) = st_i.on_reply(&moved).unwrap();
        let mac = mac_of(&confirm);
        let relabelled = HsMsg::Confirm {
            idx_i: IDX_I,
            idx_r: IDX_R,
            mac,
        };
        assert_eq!(
            failed(st_r.on_confirm(&relabelled, false).unwrap_err()).1,
            HsFail::Confirm
        );
    }

    #[test]
    fn reflection_refused() {
        let (st_i, init) =
            initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, b"password", ya());
        let (reply, _) = respond(
            XUID_R,
            XUID_I,
            &init,
            IDX_R,
            Mode::Password,
            b"password",
            yb(),
        )
        .unwrap();
        let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
        assert_eq!(
            failed(st_a.on_accept(&as_accept(&confirm)).unwrap_err()),
            HsFail::Confirm
        );

        let (st_i, init) =
            initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, b"password", ya());
        let pa = ya_of(&init);
        let mirrored = HsMsg::Reply {
            idx_i: IDX_I,
            idx_r: IDX_I,
            yb: pa,
        };
        let (confirm, st_a) = st_i.on_reply(&mirrored).unwrap();
        assert_eq!(
            failed(st_a.on_accept(&as_accept(&confirm)).unwrap_err()),
            HsFail::Confirm
        );

        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
        let st_a = not_mine(st_a.on_accept(&confirm).unwrap_err());
        st_a.on_accept(&st_r.accept_bytes()).unwrap();
    }

    #[test]
    fn role_confusion_refused() {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        let mac_r = mac_of(&st_r.accept_bytes());
        let swapped = HsMsg::Confirm {
            idx_i: IDX_I,
            idx_r: IDX_R,
            mac: mac_r,
        };
        assert_eq!(
            failed(st_r.on_confirm(&swapped, false).unwrap_err()).1,
            HsFail::Confirm
        );

        let sid = cpace::sid(XUID_I, XUID_R, IDX_I);
        let g = cpace::generator(Mode::NoPassword, b"", &sid);
        let pa = cpace::public(&ya(), &g);
        let pb = cpace::public(&yb(), &g);
        let k = cpace::shared(&ya(), &pb).unwrap();
        let isk = isk_for(&sid, &k, &pa, &pb, IDX_R);
        let (a, _, _) = expand(&isk, &pa, &pb, Role::Initiator).unwrap();
        let (b, _, _) = expand(&isk, &pa, &pb, Role::Initiator).unwrap();
        assert_ne!(a.dg_send.expose(), b.dg_recv.expose());
        assert_ne!(a.im_send.expose(), b.im_recv.expose());

        assert_eq!(
            respond(XUID_R, XUID_I, &reply, IDX_R, Mode::NoPassword, b"", yb()).unwrap_err(),
            HsFail::Unexpected
        );
        let st_i = not_mine(st_i.on_reply(&init).unwrap_err());
        st_i.on_reply(&reply).unwrap();
    }

    #[test]
    fn invalid_public_values_abort() {
        for (bad, want) in [
            ([0u8; 32], CpaceError::Identity),
            ([0xff; 32], CpaceError::Decode),
        ] {
            let init = HsMsg::Init {
                idx_i: IDX_I,
                ya: Public(bad),
            };
            assert_eq!(
                respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap_err(),
                HsFail::Cpace(want)
            );
            let (st_i, _) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
            let reply = HsMsg::Reply {
                idx_i: IDX_I,
                idx_r: IDX_R,
                yb: Public(bad),
            };
            assert_eq!(
                failed(st_i.on_reply(&reply).unwrap_err()),
                HsFail::Cpace(want)
            );
        }
    }

    #[test]
    fn reply_and_reject_routing() {
        let (st_i, _) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let other = HsMsg::Reply {
            idx_i: IDX_I + 1,
            idx_r: IDX_R,
            yb: Public(hex32(TV_MODE0.yb)),
        };
        let st_i = not_mine(st_i.on_reply(&other).unwrap_err());
        assert_eq!(st_i.peer(), XUID_R);
        let other_reject = HsMsg::Reject {
            idx_i: IDX_I + 1,
            idx_r: IDX_R,
            reason: RejectReason::Busy,
        };
        let st_i = not_mine(st_i.on_reply(&other_reject).unwrap_err());
        let busy = HsMsg::Reject {
            idx_i: IDX_I,
            idx_r: IDX_R,
            reason: RejectReason::Busy,
        };
        assert_eq!(
            failed(st_i.on_reply(&busy).unwrap_err()),
            HsFail::Rejected(RejectReason::Busy)
        );
        let init = HsMsg::Init {
            idx_i: IDX_I,
            ya: Public(hex32(TV_MODE0.ya)),
        };
        assert_eq!(
            respond(XUID_R, XUID_I, &init, 0, Mode::NoPassword, b"", yb()).unwrap_err(),
            HsFail::Malformed(HsError::ZeroIndex)
        );
    }

    fn await_accept() -> (AwaitAccept, HsMsg) {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        let (_, st_a) = st_i.on_reply(&reply).unwrap();
        (st_a, st_r.accept_bytes())
    }

    #[test]
    fn accept_wrong_mac_fails() {
        let (st_a, accept) = await_accept();
        let HsMsg::Accept {
            idx_i,
            idx_r,
            mut mac,
        } = accept
        else {
            panic!("not an Accept");
        };
        mac[15] ^= 1;
        assert_eq!(
            failed(
                st_a.on_accept(&HsMsg::Accept { idx_i, idx_r, mac })
                    .unwrap_err()
            ),
            HsFail::Confirm
        );
    }

    #[test]
    fn accept_other_indices_not_mine() {
        let (_, accept) = await_accept();
        let HsMsg::Accept { idx_i, idx_r, mac } = accept else {
            panic!("not an Accept");
        };
        for (a, b) in [(idx_i + 1, idx_r), (idx_i, idx_r + 1), (idx_r, idx_i)] {
            let (st_a, accept) = await_accept();
            let m = HsMsg::Accept {
                idx_i: a,
                idx_r: b,
                mac,
            };
            let st_a = not_mine(st_a.on_accept(&m).unwrap_err());
            st_a.on_accept(&accept).unwrap();
        }
        let (st_a, accept) = await_accept();
        assert_eq!(st_a.peer(), XUID_R);
        let reject = HsMsg::Reject {
            idx_i: idx_i + 1,
            idx_r,
            reason: RejectReason::ConfirmNoPassword,
        };
        let st_a = not_mine(st_a.on_accept(&reject).unwrap_err());
        let late_reply = HsMsg::Reply {
            idx_i,
            idx_r,
            yb: Public(hex32(TV_MODE0.yb)),
        };
        let st_a = not_mine(st_a.on_accept(&late_reply).unwrap_err());
        st_a.on_accept(&accept).unwrap();
    }

    #[test]
    fn confirm_routing_errors_send_nothing() {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, b"pw", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::Password, b"pw", yb()).unwrap();
        assert_eq!(st_r.peer(), XUID_I);
        let (confirm, _) = st_i.on_reply(&reply).unwrap();
        let mac = mac_of(&confirm);
        let mut st_r = st_r;
        for m in [
            HsMsg::Confirm {
                idx_i: IDX_I + 1,
                idx_r: IDX_R,
                mac,
            },
            HsMsg::Confirm {
                idx_i: IDX_I,
                idx_r: IDX_R + 1,
                mac: [0; 16],
            },
            init,
            reply,
            st_r.accept_bytes(),
        ] {
            st_r = not_mine(st_r.on_confirm(&m, true).unwrap_err());
        }
        st_r.on_confirm(&confirm, true).unwrap();
    }

    #[test]
    fn implicit_accept_yields_same_keys() {
        let (st_a, accept) = await_accept();
        assert_eq!(st_a.idx(), (IDX_I, IDX_R));
        let (dg, im) = st_a.recv_keys();
        let (dg, im) = (dg.expose(), im.expose());
        let explicit = st_a.on_accept(&accept).unwrap();
        let (st_a, _) = await_accept();
        let implicit = st_a.implicit();
        assert_eq!(implicit.keys.dg_recv.expose(), dg);
        assert_eq!(implicit.keys.im_recv.expose(), im);
        for (x, y) in [
            (&explicit.keys.dg_send, &implicit.keys.dg_send),
            (&explicit.keys.dg_recv, &implicit.keys.dg_recv),
            (&explicit.keys.im_send, &implicit.keys.im_send),
            (&explicit.keys.im_recv, &implicit.keys.im_recv),
        ] {
            assert_eq!(x.expose(), y.expose());
        }
        assert_eq!(
            (
                explicit.role,
                explicit.peer,
                explicit.idx_local,
                explicit.idx_peer
            ),
            (
                implicit.role,
                implicit.peer,
                implicit.idx_local,
                implicit.idx_peer
            )
        );
    }

    #[test]
    fn resends_are_the_same_messages() {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        assert_eq!(st_r.reply_bytes(), reply);
        assert_eq!(st_r.idx(), (IDX_I, IDX_R));
        let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
        assert_eq!(st_a.confirm_bytes(), confirm);
    }

    #[test]
    fn stored_accept_bytes_equal_the_accept_sent() {
        let (st_i, init) = initiator_start(XUID_I, XUID_R, IDX_I, Mode::NoPassword, b"", ya());
        let (reply, st_r) =
            respond(XUID_R, XUID_I, &init, IDX_R, Mode::NoPassword, b"", yb()).unwrap();
        let (confirm, _) = st_i.on_reply(&reply).unwrap();
        let stored = st_r.accept_bytes();
        let (accept, _) = st_r.on_confirm(&confirm, false).unwrap();
        assert_eq!(accept, stored);
        assert_eq!(enc(&accept), enc(&stored));
    }

    #[test]
    fn confirm_eq_is_exact() {
        let a = [0x5au8; 16];
        assert!(confirm_eq(&a, &a));
        for byte in 0..16 {
            for bit in 0..8 {
                let mut b = a;
                b[byte] ^= 1 << bit;
                assert!(!confirm_eq(&a, &b));
            }
        }
    }

    #[test]
    fn initiator_wins_is_antisymmetric() {
        let xs = [0u64, 1, XUID_I, XUID_R, u64::MAX - 1, u64::MAX];
        for &a in &xs {
            assert!(!initiator_wins(a, a));
            for &b in &xs {
                if a != b {
                    assert_ne!(initiator_wins(a, b), initiator_wins(b, a));
                }
            }
        }
        assert!(initiator_wins(XUID_I, XUID_R));
    }

    #[test]
    fn secrets_debug_redacted() {
        let (st_i, init) =
            initiator_start(XUID_I, XUID_R, IDX_I, Mode::Password, b"password", ya());
        let (reply, st_r) = respond(
            XUID_R,
            XUID_I,
            &init,
            IDX_R,
            Mode::Password,
            b"password",
            yb(),
        )
        .unwrap();
        assert_eq!(format!("{st_i:?}"), "InitStart(..)");
        assert_eq!(format!("{st_r:?}"), "AwaitConfirm(..)");
        let (confirm, st_a) = st_i.on_reply(&reply).unwrap();
        assert_eq!(format!("{st_a:?}"), "AwaitAccept(..)");
        let (accept, est) = st_r.on_confirm(&confirm, true).unwrap();
        assert_eq!(format!("{est:?}"), "Established { role: Responder, .. }");
        assert_eq!(
            format!("{:?}", est.keys),
            "SessionKeys { dg_send: <redacted>, dg_recv: <redacted>, \
             im_send: <redacted>, im_recv: <redacted> }"
        );
        for (m, want) in [
            (init, "Init"),
            (reply, "Reply"),
            (confirm, "Confirm"),
            (accept, "Accept"),
        ] {
            assert_eq!(format!("{m:?}"), want);
        }
        let reject = HsMsg::Reject {
            idx_i: IDX_I,
            idx_r: IDX_R,
            reason: RejectReason::Busy,
        };
        assert_eq!(format!("{reject:?}"), "Reject(Busy)");
    }
}
