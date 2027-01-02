// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use core::ffi::c_void;

use crate::hooks::Hook;
use crate::protections::Decision;
use crate::protections::once::VOICE_PACKET;
use crate::protections::sites::{VoicePacketInput, VoiceSubpacketInput};
use game_data::layout::voice_packet::{
    NUM_PACKETS, SIZE, SIZE_OF_VOICE_DATA, TALKER, VOICE_DATA, VOICE_DATA_CAP,
};

pub fn voice_filter(
    length: u32,
    gate: impl FnOnce(&VoiceSubpacketInput) -> Decision,
    original: impl FnOnce(),
) -> Decision {
    gate(&VoiceSubpacketInput { length }).then(original)
}

pub fn packet_input(packet: &[u8; SIZE]) -> VoicePacketInput<'_> {
    VoicePacketInput {
        talker: packet[TALKER],
        declared: packet[SIZE_OF_VOICE_DATA..]
            .first_chunk()
            .map_or(u16::MAX, |b| u16::from_le_bytes(*b)),
        count: packet[NUM_PACKETS],
        data: &packet[VOICE_DATA..VOICE_DATA + VOICE_DATA_CAP],
    }
}

pub fn voice_dispatch_filter(
    input: &VoicePacketInput<'_>,
    gate: impl FnOnce(&VoicePacketInput<'_>) -> Decision,
    original: impl FnOnce() -> u8,
) -> u8 {
    VOICE_PACKET.next();
    match gate(input) {
        Decision::Continue => original(),
        Decision::Block => 0,
    }
}

pub type VoiceProcessFn = unsafe extern "system" fn(i32, *mut c_void, *mut c_void, *const u8, u32);
pub type VoiceDispatchFn = unsafe extern "system" fn(i32, *mut c_void, *const u8) -> u8;

pub static VOICE_PROCESS: Hook<VoiceProcessFn> = Hook::new(
    "hkVoicePacketProcess",
    game_data::addr::VOICE_PACKET_PROCESS,
)
.protective();

pub static VOICE_DISPATCH: Hook<VoiceDispatchFn> = Hook::new(
    "hkVoicePacketDispatch",
    game_data::addr::VOICE_PACKET_DISPATCH,
)
.protective();

#[cfg(windows)]
pub use sys::{hk_voice_packet_dispatch, hk_voice_packet_process};

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::protections::{LiveTelemetry, sites};

    pub unsafe extern "system" fn hk_voice_packet_process(
        controller: i32,
        session: *mut c_void,
        voice_data: *mut c_void,
        subpacket: *const u8,
        length: u32,
    ) {
        let Some(original) = VOICE_PROCESS.original() else {
            return;
        };
        let _ = voice_filter(
            length,
            |i| sites::voice_subpacket(i, &LiveTelemetry),
            // SAFETY: trampoline call with the game's own arguments.
            || unsafe { original(controller, session, voice_data, subpacket, length) },
        );
    }

    pub unsafe extern "system" fn hk_voice_packet_dispatch(
        controller: i32,
        session: *mut c_void,
        packet: *const u8,
    ) -> u8 {
        let Some(original) = VOICE_DISPATCH.original() else {
            return 0;
        };
        // SAFETY: trampoline call with the game's own arguments.
        let call = || unsafe { original(controller, session, packet) };
        if packet.is_null() {
            return call();
        }
        // SAFETY: both callers pass a filled stack struct of this size.
        let packet = unsafe { &*packet.cast::<[u8; SIZE]>() };
        voice_dispatch_filter(
            &packet_input(packet),
            |i| sites::voice_packet(i, &LiveTelemetry),
            call,
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::protections::recording::serial;
        use crate::state::locked;
        use std::sync::Mutex;

        type Args = (i32, usize, usize, usize, u32);
        static SEEN: Mutex<Vec<Args>> = Mutex::new(Vec::new());

        unsafe extern "system" fn process(
            controller: i32,
            session: *mut c_void,
            voice_data: *mut c_void,
            subpacket: *const u8,
            length: u32,
        ) {
            let (session, data) = (session as usize, voice_data as usize);
            locked(&SEEN).push((controller, session, data, subpacket as usize, length));
        }

        unsafe extern "system" fn dispatch(c: i32, session: *mut c_void, packet: *const u8) -> u8 {
            locked(&SEEN).push((c, session as usize, packet as usize, 0, 0));
            7
        }

        #[test]
        fn the_voice_hooks_pass_their_arguments_on_and_skip_the_game_on_a_refusal() {
            let _serial = serial();
            let _originals = (
                VOICE_PROCESS.stand_in(process),
                VOICE_DISPATCH.stand_in(dispatch),
            );
            let at = core::ptr::without_provenance_mut::<c_void>;
            for (length, want) in [(5, vec![(1, 2, 3, 4, 5)]), (0, vec![])] {
                // SAFETY: the stand-in reads none of the pointers.
                unsafe { hk_voice_packet_process(1, at(2), at(3), at(4).cast(), length) };
                assert_eq!(core::mem::take(&mut *locked(&SEEN)), want, "{length}");
            }

            let mut good = [0u8; SIZE];
            good[NUM_PACKETS] = 1;
            good[SIZE_OF_VOICE_DATA] = 2;
            good[VOICE_DATA..][..2].copy_from_slice(&[2, 7]);
            let mut past_the_data = good;
            past_the_data[VOICE_DATA] = 3;
            for (packet, runs) in [
                (good.as_ptr(), true),
                (past_the_data.as_ptr(), false),
                (core::ptr::null(), true),
            ] {
                // SAFETY: null, or a whole packet that outlives the call.
                let got = unsafe { hk_voice_packet_dispatch(1, at(2), packet) };
                assert_eq!(got, if runs { 7 } else { 0 }, "{packet:?}");
                let seen = core::mem::take(&mut *locked(&SEEN));
                let want = (1, 2, packet as usize, 0, 0);
                assert_eq!(seen, if runs { vec![want] } else { vec![] }, "{packet:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    fn run(length: u32, gate: impl FnOnce(&VoiceSubpacketInput) -> Decision) -> (Decision, bool) {
        let ran = Cell::new(false);
        let d = voice_filter(length, gate, || ran.set(true));
        (d, ran.get())
    }

    fn site(i: &VoiceSubpacketInput) -> Decision {
        crate::protections::sites::voice_subpacket(i, &crate::protections::CountOnly)
    }

    #[test]
    fn a_zero_length_is_blocked_and_skips_the_processor() {
        assert_eq!(run(0, site), (Decision::Block, false));
    }

    #[test]
    fn the_zero_length_pieces_of_one_packet_add_one_to_the_total() {
        use crate::protections::recording::{Recording, serial};
        use crate::protections::sites::{voice_packet, voice_subpacket};
        let _serial = serial();
        let t = Recording::new();
        let input = VoicePacketInput {
            talker: 0,
            declared: 1,
            count: u8::MAX,
            data: &[0],
        };
        let before = crate::protections::registry::NET_049.fired();
        for packets in 1..=2 {
            let walk = || {
                for _ in 0..input.count {
                    let d = voice_filter(0, |i| voice_subpacket(i, &t), || panic!("processed"));
                    assert_eq!(d, Decision::Block);
                }
                1
            };
            assert_eq!(
                voice_dispatch_filter(&input, |i| voice_packet(i, &t), walk),
                1
            );
            assert_eq!(t.total(), packets);
        }
        let fired = crate::protections::registry::NET_049.fired() - before;
        assert!(fired >= 2 * u32::from(u8::MAX), "each piece is recorded");
    }

    #[test]
    fn a_non_zero_length_reaches_the_processor() {
        assert_eq!(run(5, site), (Decision::Continue, true));
    }

    #[test]
    fn a_blocking_gate_skips_the_processor() {
        assert_eq!(run(5, |_| Decision::Block), (Decision::Block, false));
    }

    fn dispatch(declared: u16, count: u8, data: &[u8]) -> (u8, bool) {
        dispatch_from(0, declared, count, data)
    }

    fn dispatch_from(talker: u8, declared: u16, count: u8, data: &[u8]) -> (u8, bool) {
        let ran = Cell::new(false);
        let r = voice_dispatch_filter(
            &VoicePacketInput {
                talker,
                declared,
                count,
                data,
            },
            |i| crate::protections::sites::voice_packet(i, &crate::protections::CountOnly),
            || {
                ran.set(true);
                1
            },
        );
        (r, ran.get())
    }

    #[test]
    fn a_walk_past_the_declared_data_is_refused_without_the_dispatch() {
        assert_eq!(dispatch(2, 1, &[9, 0, 0, 0]), (0, false));
    }

    #[test]
    fn a_walk_inside_the_declared_data_reaches_the_dispatch_and_keeps_its_result() {
        assert_eq!(dispatch(5, 2, &[2, 7, 3, 7, 7, 0]), (1, true));
    }

    #[test]
    fn a_talker_that_is_no_client_slot_is_refused_without_the_dispatch() {
        assert_eq!(dispatch_from(17, 2, 1, &[2, 7]), (1, true));
        assert_eq!(dispatch_from(18, 2, 1, &[2, 7]), (0, false));
        assert_eq!(dispatch_from(u8::MAX, 2, 1, &[2, 7]), (0, false));
    }

    #[test]
    fn the_gate_sees_each_field_of_the_packet_struct() {
        let mut p = [0u8; SIZE];
        p[4] = 0x11;
        p[0xC..0xE].copy_from_slice(&[0x34, 0x02]);
        p[0xE] = 0x55;
        p[0xF] = 0x66;
        p[0xF + 0x4AE - 1] = 0x77;
        let i = packet_input(&p);
        assert_eq!((i.talker, i.declared, i.count), (0x11, 0x234, 0x55));
        assert_eq!(i.data.len(), 0x4AE);
        assert_eq!((i.data.first(), i.data.last()), (Some(&0x66), Some(&0x77)));
    }

    #[test]
    fn a_blocking_dispatch_gate_returns_the_refusal() {
        let ran = Cell::new(false);
        let input = VoicePacketInput {
            talker: 0,
            declared: 0,
            count: 0,
            data: &[],
        };
        let r = voice_dispatch_filter(
            &input,
            |_| Decision::Block,
            || {
                ran.set(true);
                1
            },
        );
        assert_eq!((r, ran.get()), (0, false));
    }
}
