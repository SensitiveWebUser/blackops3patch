// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use crate::hooks::Hook;
use crate::protections::sites::ImInput;
use crate::protections::{Decision, Telemetry, activity};

use game_data::caps::IM_P2P_CAP;
pub use game_data::layout::instant_message::LOBBY_MESSAGE as IM_LOBBY_MESSAGE;
use game_data::layout::instant_message::{
    BUFFER as IM_BUFFER, MARKER as TYPE_MARKER, MAX_CONTROLLER,
};

#[allow(clippy::cast_possible_truncation)]
pub const P2P_PAYLOAD_CAPACITY: u32 = IM_P2P_CAP as u32;
const _: () = assert!(P2P_PAYLOAD_CAPACITY as usize == IM_P2P_CAP);

const IM_OVER_CAPACITY: u8 = 0;
const IM_OVER_BUFFER: u8 = 1;
const IM_CLASSES: [&str; 2] = ["im-size-over-p2p-capacity", "im-body-over-buffer"];

pub fn im_class(code: u8) -> Option<&'static str> {
    activity::named(&IM_CLASSES, code)
}

pub fn report_over_capacity(t: &impl Telemetry) {
    activity::NET_015.acted(IM_OVER_CAPACITY, t);
}

pub fn payload_extent(null: bool, message_size: u32) -> Option<usize> {
    if message_size > P2P_PAYLOAD_CAPACITY {
        return None;
    }
    let len = usize::try_from(message_size).ok()?;
    Some(if null { 0 } else { len })
}

/// Over capacity (`None`) is counted and dropped; then peer authentication (`open`) consumes
/// handshakes and yields how much of the payload is the message. `None` is a drop.
pub fn admit_payload<'p>(
    claimed: Option<&'p [u8]>,
    open: impl FnOnce(&'p [u8]) -> Option<usize>,
    t: &impl Telemetry,
) -> Option<&'p [u8]> {
    let Some(payload) = claimed else {
        report_over_capacity(t);
        return None;
    };
    open(payload).and_then(|n| payload.get(..n))
}

pub trait ImReader {
    fn read_byte(&mut self) -> u8;
    fn unread(&self) -> u32;
    fn read_data(&mut self, out: &mut [u8]);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImVerdict {
    Drop,
    LobbyMessage,
}

pub fn classify_instant(r: &mut impl ImReader) -> ImVerdict {
    if r.read_byte() != TYPE_MARKER {
        return ImVerdict::Drop;
    }
    if r.read_byte() == IM_LOBBY_MESSAGE {
        ImVerdict::LobbyMessage
    } else {
        ImVerdict::Drop
    }
}

/// `handle_im` gets the receiving controller as the stock dispatcher passes it; one above the
/// game's bound is dropped unread, as stock. `gate` is asked before anything is read; a Block is
/// the classifier's drop. `gate_info` sees the same copy `handle_im` then gets; `true` drops it.
pub fn dispatch_instant(
    message: &[u8],
    controller: u32,
    r: &mut impl ImReader,
    gate_info: impl FnOnce(&mut [u8]) -> bool,
    handle_im: impl FnOnce(u32, &mut [u8]) -> i64,
    gate: impl FnOnce(&ImInput<'_>) -> Decision,
    t: &impl Telemetry,
) -> i64 {
    if gate(&ImInput { message }) == Decision::Block || controller > MAX_CONTROLLER {
        return 0;
    }
    let counting = t.may_log();
    let verdict = classify_instant(r);
    if counting {
        activity::NET_013.count(activity::verdict(verdict == ImVerdict::LobbyMessage, 0), t);
    }
    if verdict == ImVerdict::Drop {
        return 0;
    }
    let size = r.unread() as usize;
    let fits = size < IM_BUFFER;
    if counting {
        activity::NET_015.count(activity::verdict(fits, IM_OVER_BUFFER), t);
    }
    if !fits {
        return 0;
    }
    let mut buf = [0u8; IM_BUFFER];
    let Some(data) = buf.get_mut(..size) else {
        return 0;
    };
    r.read_data(data);
    if gate_info(data) {
        return 0;
    }
    handle_im(controller, data)
}

pub type InstantDispatchFn = unsafe extern "system" fn(i64, u32, *const u8, u32) -> i64;
pub type MsgInitReadOnlyFn = unsafe extern "system" fn(*mut c_void, *const u8, i32);
pub type MsgBeginReadingFn = unsafe extern "system" fn(*mut c_void);
pub type MsgReadDataFn = unsafe extern "system" fn(*mut c_void, *mut c_void, i32);
pub type MsgReadByteFn = unsafe extern "system" fn(*mut c_void) -> u8;
pub type HandleImFn = unsafe extern "system" fn(u32, i64, *mut c_void, i32) -> usize;

pub static DW_INSTANT_DISPATCH_MESSAGE: Hook<InstantDispatchFn> = Hook::new(
    "hkdwInstantDispatchMessage",
    game_data::addr::DW_INSTANT_DISPATCH_MESSAGE,
)
.protective();

#[cfg(windows)]
pub use sys::hk_dw_instant_dispatch_message;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::hooks::game_fn;
    use crate::net::msg::MsgBuf;
    use crate::protections::LiveTelemetry;
    use game_data::addr;

    struct LiveReader<'m> {
        msg: &'m mut MsgBuf,
        read_byte: Option<MsgReadByteFn>,
        read_data: Option<MsgReadDataFn>,
    }

    impl ImReader for LiveReader<'_> {
        fn read_byte(&mut self) -> u8 {
            match self.read_byte {
                // SAFETY: `msg` was initialised by MSG_InitReadOnly over the dispatched payload.
                Some(f) => unsafe { f((self.msg as *mut MsgBuf).cast()) },
                None => 0,
            }
        }
        fn unread(&self) -> u32 {
            self.msg.unread()
        }
        fn read_data(&mut self, out: &mut [u8]) {
            let Ok(n) = i32::try_from(out.len()) else {
                return;
            };
            if let Some(f) = self.read_data {
                // SAFETY: `out` is writable for `n` bytes; the game bounds reads by its msg_t.
                unsafe { f((self.msg as *mut MsgBuf).cast(), out.as_mut_ptr().cast(), n) };
            }
        }
    }

    /// `None` past the capacity; checked before any slice exists.
    ///
    /// # Safety
    /// A non-null `message` must be readable for `min(message_size, P2P_PAYLOAD_CAPACITY)` bytes.
    unsafe fn claimed_payload<'a>(message: *const u8, message_size: u32) -> Option<&'a [u8]> {
        let len = payload_extent(message.is_null(), message_size)?;
        if len == 0 {
            return Some(&[]);
        }
        // SAFETY: non-null and `len <= P2P_PAYLOAD_CAPACITY`, the readable extent guaranteed.
        Some(unsafe { core::slice::from_raw_parts(message, len) })
    }

    struct LiveGame {
        init: MsgInitReadOnlyFn,
        begin: MsgBeginReadingFn,
        read_byte: Option<MsgReadByteFn>,
        read_data: Option<MsgReadDataFn>,
        handle: HandleImFn,
    }

    impl LiveGame {
        fn resolve() -> Option<Self> {
            // SAFETY: each RVA names the game function with the declared signature.
            unsafe {
                Some(Self {
                    init: game_fn::<MsgInitReadOnlyFn>(addr::MSG_INIT_READ_ONLY)?,
                    begin: game_fn::<MsgBeginReadingFn>(addr::MSG_BEGIN_READING)?,
                    read_byte: game_fn::<MsgReadByteFn>(addr::MSG_READ_BYTE),
                    read_data: game_fn::<MsgReadDataFn>(addr::MSG_READ_DATA),
                    handle: game_fn::<HandleImFn>(addr::LOBBY_MSG_HANDLE_IM)?,
                })
            }
        }

        /// # Safety
        /// `message` must be readable for `len` bytes while the reader lives (null only with 0).
        unsafe fn reader<'m>(
            &self,
            m: &'m mut MsgBuf,
            message: *const u8,
            len: u32,
        ) -> LiveReader<'m> {
            *m = MsgBuf::zeroed();
            // SAFETY: `m` is a zeroed `msg_t`; the caller makes `message` readable for `len`.
            unsafe {
                (self.init)((m as *mut MsgBuf).cast(), message, len.cast_signed());
                (self.begin)((m as *mut MsgBuf).cast());
            }
            LiveReader {
                msg: m,
                read_byte: self.read_byte,
                read_data: self.read_data,
            }
        }
    }

    // NET-013: Instant messages other than lobby messages.
    // NET-015: Oversized instant messages.
    pub unsafe extern "system" fn hk_dw_instant_dispatch_message(
        sender_xuid: i64,
        controller_index: u32,
        message: *const u8,
        message_size: u32,
    ) -> i64 {
        let _scope = crate::net::auth::dedicated::DispatchScope::new();
        // SAFETY: the payload is readable for its size, and at most that is read.
        let claimed = unsafe { claimed_payload(message, message_size) };
        let Some(payload) = admit_payload(
            claimed,
            |p| crate::net::auth::im::open_from_dispatch(sender_xuid.cast_unsigned(), p),
            &LiveTelemetry,
        ) else {
            return 0;
        };
        let _sender = crate::net::auth::sender::SenderScope::new(sender_xuid.cast_unsigned());
        let (Ok(len), Some(game)) = (u32::try_from(payload.len()), LiveGame::resolve()) else {
            return 0;
        };
        let mut m = MsgBuf::zeroed();
        // SAFETY: `payload` is a prefix of the claimed slice and outlives `r`.
        let mut r = unsafe { game.reader(&mut m, message, len) };
        dispatch_instant(
            payload,
            controller_index,
            &mut r,
            |body| crate::net::info::gate_info_live(sender_xuid, body),
            |controller, bytes| {
                let n = i32::try_from(bytes.len()).unwrap_or(0);
                // SAFETY: `bytes` is our 2048-byte stack copy (the game may write into it).
                unsafe {
                    (game.handle)(controller, sender_xuid, bytes.as_mut_ptr().cast(), n) as i64
                }
            },
            |i| crate::protections::sites::instant_dispatch(i, &LiveTelemetry),
            &LiveTelemetry,
        )
    }

    #[cfg(test)]
    mod tests {
        use super::claimed_payload;

        #[test]
        fn claimed_payload_views_the_game_buffer() {
            let buf = vec![7u8; 0x400];
            for size in [0x400u32, 0x10] {
                // SAFETY: `buf` is readable for 0x400 bytes.
                let got = unsafe { claimed_payload(buf.as_ptr(), size) }.unwrap();
                assert_eq!((got.as_ptr(), got.len()), (buf.as_ptr(), size as usize));
            }
        }

        #[test]
        fn claimed_payload_past_the_capacity_or_null_reads_nothing() {
            let buf = vec![7u8; 0x400];
            // SAFETY: `buf` is readable for 0x400 bytes; a refusal touches nothing.
            assert!(unsafe { claimed_payload(buf.as_ptr(), 0x401) }.is_none());
            // SAFETY: a null pointer is never read.
            unsafe {
                assert_eq!(claimed_payload(core::ptr::null(), 0x10), Some(&[][..]));
                assert!(claimed_payload(core::ptr::null(), u32::MAX).is_none());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::CountOnly;
    use core::cell::Cell;

    struct Model<'a> {
        bytes: &'a [u8],
        pos: usize,
        reads: usize,
    }
    impl<'a> Model<'a> {
        fn new(bytes: &'a [u8]) -> Self {
            Self {
                bytes,
                pos: 0,
                reads: 0,
            }
        }
    }
    impl ImReader for Model<'_> {
        fn read_byte(&mut self) -> u8 {
            self.reads += 1;
            match self.bytes.get(self.pos) {
                Some(&b) => {
                    self.pos += 1;
                    b
                }
                None => 0,
            }
        }
        fn unread(&self) -> u32 {
            (self.bytes.len() as u32).wrapping_sub(self.pos as u32)
        }
        fn read_data(&mut self, out: &mut [u8]) {
            let end = (self.pos + out.len()).min(self.bytes.len());
            let src = &self.bytes[self.pos..end];
            out[..src.len()].copy_from_slice(src);
            self.pos = end;
        }
    }

    fn run(payload: &[u8], drop_info: bool) -> (i64, Option<Vec<u8>>, bool) {
        let mut r = Model::new(payload);
        let got = Cell::new(None);
        let asked = Cell::new(false);
        let res = dispatch_instant(
            payload,
            0,
            &mut r,
            |_| {
                asked.set(true);
                drop_info
            },
            |_, b| {
                got.set(Some(b.to_vec()));
                77
            },
            |_| Decision::Continue,
            &CountOnly,
        );
        (res, got.into_inner(), asked.get())
    }

    #[test]
    fn instant_reports_activity() {
        use crate::protections::recording::{Recording, counts};
        let t = Recording::new();
        let _ = (activity::NET_013.take(), activity::NET_015.take());
        let run = |p: &[u8]| {
            let mut r = Model::new(p);
            dispatch_instant(
                p,
                0,
                &mut r,
                |_| false,
                |_, _| 1,
                |_| Decision::Continue,
                &t,
            )
        };
        assert_eq!(run(&[b'1', 0x68, 9, 9]), 1);
        assert_eq!(run(&[b'1', 0x66, 9, 9]), 0);
        assert_eq!(run(&[b'1', 0x65, 9, 9]), 0);
        assert_eq!(counts(&activity::NET_013), (3, 1, 2, 0));
        let mut big = vec![b'1', 0x68];
        big.resize(2 + IM_BUFFER, 0);
        assert_eq!(run(&big), 0);
        assert_eq!(admit_payload(None, |_| None, &t), None);
        let s = activity::NET_015.take();
        assert_eq!((s.checked, s.passed, s.acted), (3, 1, 2));
        assert_eq!((s.reasons[0], s.reasons[1]), (1, 1));
        assert!(t.lines().is_empty());
    }

    #[test]
    fn instant_dispatch_gate_block_takes_existing_drop_path() {
        let p = [b'1', 0x68, 9, 9];
        let mut r = Model::new(&p);
        let seen = Cell::new(0);
        let res = dispatch_instant(
            &p,
            0,
            &mut r,
            |_| panic!("the info gate must not run"),
            |_, _| panic!("HandleIM must not run"),
            |i| {
                seen.set(i.message.len());
                Decision::Block
            },
            &CountOnly,
        );
        assert_eq!(res, 0);
        assert_eq!(seen.get(), p.len());
        assert_eq!(r.reads, 0);
    }

    #[test]
    fn join_request_is_always_dropped() {
        for len in [0usize, 1, 2, 3, 0x20, 0x28, 0x64, 0x100, 0x400, 2049, 2050] {
            let mut p = vec![0u8; len];
            for (i, b) in p.iter_mut().enumerate() {
                *b = (i as u8).wrapping_mul(31).wrapping_add(5);
            }
            if len > 0 {
                p[0] = b'1';
            }
            if len > 1 {
                p[1] = 0x66;
            }
            assert_eq!(run(&p, false), (0, None, false), "len={len}");
            assert_eq!(run(&p, true), (0, None, false), "len={len}");
        }
    }

    #[test]
    fn only_lobby_messages_reach_handle_im() {
        for t in 0..=0xFFu8 {
            let (res, got, asked) = run(&[b'1', t, 1, 2, 3], false);
            if t == IM_LOBBY_MESSAGE {
                assert_eq!(
                    (res, got, asked),
                    (77, Some(vec![1, 2, 3]), true),
                    "t={t:#x}"
                );
            } else {
                assert_eq!((res, got, asked), (0, None, false), "t={t:#x}");
            }
        }
        for m in (0..=0xFFu8).filter(|&m| m != TYPE_MARKER) {
            assert_eq!(run(&[m, 0x68, 1, 2], false), (0, None, false), "m={m:#x}");
        }
    }

    #[test]
    fn handshake_type_is_consumed_before_classification() {
        use crate::net::auth::im::{HS_IM_TYPE, IM_MARKER, ImOpen, Route, dispatch_len};
        assert_eq!(IM_MARKER, TYPE_MARKER);
        let hs = [IM_MARKER, HS_IM_TYPE, 1, 2, 3];
        let opened = dispatch_len(Route::Auth(1), hs.len(), |_| ImOpen::Handshake);
        assert_eq!(opened, None, "the open step consumes it");
        assert_eq!(run(&hs, false), (0, None, false));
    }

    #[test]
    fn the_info_gate_sees_the_copy_handle_im_gets() {
        let p = [b'1', 0x68, 9, 8, 7];
        let mut r = Model::new(&p);
        let seen = Cell::new(None);
        let res = dispatch_instant(
            &p,
            0,
            &mut r,
            |b| {
                seen.set(Some((b.as_ptr() as usize, b.to_vec())));
                false
            },
            |_, b| {
                let (at, bytes) = seen.take().expect("the gate ran first");
                assert_eq!((at, bytes.as_slice()), (b.as_ptr() as usize, &b[..]));
                77
            },
            |_| Decision::Continue,
            &CountOnly,
        );
        assert_eq!(res, 77);
    }

    #[test]
    fn an_info_gate_drop_never_reaches_handle_im() {
        let (res, got, asked) = run(&[b'1', 0x68, 9, 9], true);
        assert!(asked);
        assert_eq!((res, got), (0, None));
        let (res, got, asked) = run(&[b'1', 0x68, 9, 9], false);
        assert!(asked);
        assert_eq!((res, got), (77, Some(vec![9, 9])));
    }

    #[test]
    fn handle_im_gets_the_hook_controller_and_one_past_the_bound_is_dropped_unread() {
        let p = [b'1', 0x68, 9, 9];
        for c in [0, 1, MAX_CONTROLLER] {
            let mut r = Model::new(&p);
            let got = Cell::new(None);
            let res = dispatch_instant(
                &p,
                c,
                &mut r,
                |_| false,
                |controller, _| {
                    got.set(Some(controller));
                    77
                },
                |_| Decision::Continue,
                &CountOnly,
            );
            assert_eq!((res, got.get()), (77, Some(c)), "controller {c}");
        }
        for c in [MAX_CONTROLLER + 1, u32::MAX] {
            let mut r = Model::new(&p);
            let res = dispatch_instant(
                &p,
                c,
                &mut r,
                |_| panic!("the info gate must not run"),
                |_, _| panic!("HandleIM must not run"),
                |_| Decision::Continue,
                &CountOnly,
            );
            assert_eq!((res, r.reads), (0, 0), "controller {c:#x}");
        }
    }

    #[test]
    fn the_info_gate_is_not_asked_for_other_types() {
        for p in [&[b'1', 0x41, 1][..], &[b'2', 0x68, 1], &[b'1', 0x65]] {
            assert!(!run(p, true).2, "{p:?}");
        }
    }

    #[test]
    fn size_boundary_2048() {
        let mut p = vec![7u8; 2049];
        p[0] = b'1';
        p[1] = IM_LOBBY_MESSAGE;
        let (res, got, _) = run(&p, false);
        assert_eq!(res, 77);
        assert_eq!(got.unwrap().len(), 2047);
        let mut p = vec![7u8; 2050];
        p[0] = b'1';
        p[1] = IM_LOBBY_MESSAGE;
        assert_eq!(run(&p, false), (0, None, false));
    }

    #[test]
    fn empty_and_one_byte_payloads_are_dropped() {
        assert_eq!(run(&[], false), (0, None, false));
        assert_eq!(run(b"1", false), (0, None, false));
    }

    #[test]
    fn underflowed_unread_is_dropped() {
        struct Under(u8);
        impl ImReader for Under {
            fn read_byte(&mut self) -> u8 {
                self.0 += 1;
                if self.0 == 1 { b'1' } else { IM_LOBBY_MESSAGE }
            }
            fn unread(&self) -> u32 {
                u32::MAX
            }
            fn read_data(&mut self, _: &mut [u8]) {
                panic!("must not read");
            }
        }
        let r = dispatch_instant(
            &[0],
            0,
            &mut Under(0),
            |_| panic!("the info gate must not run"),
            |_, _| 1,
            |_| Decision::Continue,
            &CountOnly,
        );
        assert_eq!(r, 0);
    }

    #[test]
    fn classify_reads_the_type_only_after_the_marker() {
        let mut r = Model::new(&[b'x', 0x68]);
        assert_eq!(classify_instant(&mut r), ImVerdict::Drop);
        assert_eq!(r.reads, 1);
        let mut r = Model::new(&[b'1', 0x68]);
        assert_eq!(classify_instant(&mut r), ImVerdict::LobbyMessage);
        assert_eq!(r.reads, 2);
        let mut r = Model::new(&[b'1', 0x66]);
        assert_eq!(classify_instant(&mut r), ImVerdict::Drop);
        assert_eq!(r.reads, 2);
    }

    proptest::proptest! {
        #[test]
        fn dispatch_instant_never_panics(tail in proptest::collection::vec(proptest::num::u8::ANY, 0..4096), lobby: bool, dropped: bool) {
            let mut bytes = if lobby { vec![b'1', IM_LOBBY_MESSAGE] } else { Vec::new() };
            bytes.extend(tail);
            let mut r = Model::new(&bytes);
            let handled = Cell::new(None);
            let _ = dispatch_instant(&bytes, 0, &mut r, |_| dropped, |_, b| {
                handled.set(Some(b.len()));
                0
            }, |_| Decision::Continue, &CountOnly);
            if let Some(n) = handled.get() {
                proptest::prop_assert!(n < IM_BUFFER);
                proptest::prop_assert_eq!(n, bytes.len() - 2);
            }
            if lobby && !dropped && bytes.len() - 2 < IM_BUFFER {
                proptest::prop_assert!(handled.get().is_some());
            }
        }

        #[test]
        fn classify_instant_never_panics(bytes in proptest::collection::vec(proptest::num::u8::ANY, 0..4096)) {
            let mut r = Model::new(&bytes);
            let _ = classify_instant(&mut r);
        }
    }

    #[test]
    fn a_claimed_size_up_to_the_capacity_is_accepted() {
        assert_eq!(payload_extent(false, 0x400), Some(0x400));
        assert_eq!(payload_extent(false, 0x10), Some(0x10));
    }

    #[test]
    fn a_claimed_size_past_the_capacity_is_dropped() {
        for size in [0x401u32, 0x7FC, 0x800, u32::MAX] {
            assert_eq!(payload_extent(false, size), None, "{size:#x}");
            assert_eq!(payload_extent(true, size), None, "{size:#x}");
        }
    }

    #[test]
    fn a_null_or_empty_payload_is_empty() {
        assert_eq!(payload_extent(true, 0x10), Some(0));
        assert_eq!(payload_extent(true, 0), Some(0));
        assert_eq!(payload_extent(false, 0), Some(0));
    }

    #[test]
    fn over_capacity_is_dropped_before_the_open_step() {
        let got = admit_payload(None, |_| panic!("open must not run"), &CountOnly);
        assert_eq!(got, None);
    }

    #[test]
    fn admit_payload_keeps_what_the_open_step_returns() {
        let p = [b'1', 0x68, 1, 2, 3];
        let seen = &Cell::new(0);
        let open = |n: Option<usize>| {
            move |b: &[u8]| {
                seen.set(b.len());
                n
            }
        };
        assert_eq!(
            admit_payload(Some(&p), open(Some(5)), &CountOnly),
            Some(&p[..])
        );
        assert_eq!(seen.get(), 5);
        assert_eq!(
            admit_payload(Some(&p), open(Some(3)), &CountOnly),
            Some(&p[..3])
        );
        assert_eq!(
            admit_payload(Some(&p), open(Some(0)), &CountOnly),
            Some(&p[..0])
        );
        assert_eq!(admit_payload(Some(&p), open(None), &CountOnly), None);
        assert_eq!(admit_payload(Some(&p), open(Some(6)), &CountOnly), None);
        assert_eq!(
            admit_payload(Some(&[]), open(Some(0)), &CountOnly),
            Some(&[][..])
        );
    }
}
