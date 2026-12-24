// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::netadr;
use netauth::geometry::{SendFrame, Transport, frame_into, send_frame};
use netauth::keys::ClassKey;
use netauth::limits::{DG_SEND_BUF, FLAG, IM_BUF, IM_DATA_MAX, TRAILER};
use netauth::session::{Class, Session};
use netauth::trailer::{self, Ad, OpenError, Trailer};

use crate::queue::NETADR_LEN;

pub fn adr_type(adr: &[u8; NETADR_LEN]) -> Option<u32> {
    adr.get(netadr::TYPE..)
        .and_then(|b| b.first_chunk::<4>())
        .map(|b| u32::from_le_bytes(*b))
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

/// Returns the sealed length, or `None` (no room on `t`, session cannot send, empty payload).
pub fn seal_datagram(
    s: &Session,
    payload: &[u8],
    t: Transport,
    now_ms: u64,
    out: &mut [u8; DG_SEND_BUF],
) -> Option<usize> {
    let frame = send_frame(payload, t);
    let before = match frame {
        SendFrame::Append => payload,
        SendFrame::Slack => payload.split_last_chunk::<TRAILER>()?.0,
        SendFrame::Refuse => return None,
    };
    let (&hdr, body) = before.split_first()?;
    let counter = s.next_counter(Class::Datagram)?;
    let counter = if frame == SendFrame::Slack {
        counter | FLAG
    } else {
        counter
    };
    let tr = trailer::seal(
        s.send_key(Class::Datagram),
        Ad::Datagram { hdr },
        s.idx_peer(),
        counter,
        body,
    )?;
    let n = frame_into(payload, frame, t, &tr.to_bytes(), out)?;
    s.note_send(now_ms);
    Some(n)
}

pub fn seal_im(
    s: &Session,
    im_type: u8,
    data: &[u8],
    resend: bool,
    now_ms: u64,
    out: &mut [u8; IM_BUF],
) -> Option<usize> {
    if data.len() > IM_DATA_MAX {
        return None;
    }
    let counter = resend
        .then(|| s.next_resend())
        .flatten()
        .or_else(|| s.next_counter(Class::Instant))?;
    let tr = trailer::seal(
        s.send_key(Class::Instant),
        Ad::Instant { im_type },
        s.idx_peer(),
        counter,
        data,
    )?;
    let n = data.len().checked_add(TRAILER)?;
    let (head, rest) = out.get_mut(..n)?.split_at_mut_checked(data.len())?;
    head.copy_from_slice(data);
    rest.copy_from_slice(&tr.to_bytes());
    s.note_send(now_ms);
    Some(n)
}

pub fn split(wire: &[u8]) -> Option<(Trailer, &[u8])> {
    Trailer::from_tail(wire)
}

pub fn open_datagram(key: &ClassKey, wire: &[u8]) -> Result<Trailer, OpenError> {
    let (t, before) = split(wire).ok_or(OpenError::Length)?;
    let (&hdr, body) = before.split_first().ok_or(OpenError::Tag)?;
    trailer::open(key, Ad::Datagram { hdr }, &t, body)?;
    Ok(t)
}

pub fn open_im(key: &ClassKey, im_type: u8, wire: &[u8]) -> Result<(Trailer, usize), OpenError> {
    let (t, data) = split(wire).ok_or(OpenError::Length)?;
    trailer::open(key, Ad::Instant { im_type }, &t, data)?;
    Ok((t, data.len()))
}

/// A slack-sealed datagram gets its zero tail back and keeps its length; an appended one loses it.
pub fn restore(wire: &mut [u8], t: &Trailer) -> usize {
    let n = wire.len();
    if t.flag() {
        if let Some((_, tail)) = wire.split_last_chunk_mut::<TRAILER>() {
            tail.fill(0);
        }
        n
    } else {
        n.saturating_sub(TRAILER)
    }
}
