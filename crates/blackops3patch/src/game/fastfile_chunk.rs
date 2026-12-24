// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::fastfile_chunk as layout;
use game_data::{Memory, MemoryExt};

use crate::hooks::Hook;
use crate::protections::steam::chunk_length::Chunk;

pub type ChunkUnpackFn = unsafe extern "system" fn(usize);

pub static CHUNK_UNPACK: Hook<ChunkUnpackFn> = Hook::new(
    "hkFastfile_ChunkUnpack",
    game_data::addr::FASTFILE_CHUNK_UNPACK,
)
.protective();

pub fn describe(mem: &impl Memory, job: usize) -> Option<(usize, Chunk)> {
    let slot = mem.ptr(job.checked_add(layout::JOB_SLOT)?).ok()?;
    let i32_at = |base: usize, off| mem.i32(base.checked_add(off)?).ok();
    Some((
        slot,
        Chunk {
            packing: i32_at(job, layout::JOB_PACKING)?,
            stored: i32_at(slot, layout::STORED)?,
            unpacked: i32_at(slot, layout::UNPACKED)?,
            source: mem.ptr(slot.checked_add(layout::SOURCE)?).ok()?,
            ring: mem.ptr(job.checked_add(layout::JOB_RING)?).ok()?,
        },
    ))
}

#[cfg(windows)]
pub use sys::hk_fastfile_chunk_unpack;

#[cfg(windows)]
mod sys {
    use super::*;
    use crate::mem::DirectMemory;
    use crate::protections::{LiveTelemetry, steam};

    // STEAM-039: Map file chunks larger than their buffers.
    pub unsafe extern "system" fn hk_fastfile_chunk_unpack(job: usize) {
        let Some(original) = CHUNK_UNPACK.original() else {
            return;
        };
        // SAFETY: the job and slot the game itself is about to read.
        let mem = unsafe { DirectMemory::trusting() };
        if let Some((slot, chunk)) = describe(&mem, job)
            && let Some(cut) = steam::chunk_length::chunk_length(&chunk, &LiveTelemetry)
        {
            for (at, len) in [
                (layout::STORED, cut.stored),
                (layout::UNPACKED, cut.unpacked),
            ] {
                // SAFETY: a field just read, in a slot marked busy, so nothing else uses it.
                unsafe { (slot.wrapping_add(at) as *mut i32).write_unaligned(len) };
            }
            if cut.source != chunk.source {
                // SAFETY: as above. The loading thread may read this field meanwhile, so one aligned store.
                unsafe {
                    core::sync::atomic::AtomicUsize::from_ptr(
                        slot.wrapping_add(layout::SOURCE) as *mut usize
                    )
                }
                .store(cut.source, core::sync::atomic::Ordering::Release);
            }
        }
        // SAFETY: trampoline call with the game's own argument.
        unsafe { original(job) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::Slot;
    use game_data::memory::fake::FakeMemory;

    const JOB: usize = 0x1000;
    const SLOT: usize = 0x10_0000;

    #[test]
    fn describe_reads_each_length_from_its_own_place() {
        let mut m = FakeMemory::new();
        m.map(JOB, &[0; 0x28]);
        m.map(SLOT + layout::BUFFER as usize, &[0; 0x80]);
        assert_eq!(describe(&m, JOB), None);
        m.write(JOB + layout::JOB_PACKING, &3i32.to_le_bytes());
        m.write(JOB + layout::JOB_SLOT, &SLOT.to_le_bytes());
        m.write(SLOT + layout::STORED, &(-5i32).to_le_bytes());
        m.write(SLOT + layout::UNPACKED, &7i32.to_le_bytes());
        m.write(SLOT + layout::SOURCE, &0x77usize.to_le_bytes());
        m.write(JOB + layout::JOB_RING, &0x55usize.to_le_bytes());
        assert_eq!(
            describe(&m, JOB),
            Some((
                SLOT,
                Chunk {
                    packing: 3,
                    stored: -5,
                    unpacked: 7,
                    source: 0x77,
                    ring: 0x55,
                }
            ))
        );
    }

    #[test]
    fn the_hook_targets_the_unpacker_and_is_protective() {
        assert_eq!(
            CHUNK_UNPACK.target(),
            game_data::addr::FASTFILE_CHUNK_UNPACK
        );
        assert!(Slot::protective(&CHUNK_UNPACK));
    }

    #[cfg(windows)]
    #[test]
    fn the_detour_cuts_the_slot_before_the_game_sees_it() {
        use std::sync::Mutex;
        static SEEN: Mutex<Option<Chunk>> = Mutex::new(None);
        unsafe extern "system" fn game(job: usize) {
            // SAFETY: the test's own live job and slot.
            let (_, c) = describe(&unsafe { crate::mem::DirectMemory::trusting() }, job).unwrap();
            *SEEN.lock().unwrap() = Some(c);
        }
        const RING_AT: usize = 0x10_0000;
        // SAFETY: `game` has the hooked function's signature, and no other test publishes here.
        unsafe { Slot::publish(&CHUNK_UNPACK, game as *mut core::ffi::c_void) };
        let mut slot = vec![0u64; layout::SLOT_STRIDE / 8];
        let at = slot.as_mut_ptr() as usize;
        let mut run = |source: usize| {
            let mut put = |off: usize, bytes: &[u8]| {
                // SAFETY: inside `slot`, which nothing else uses here.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        bytes.as_ptr(),
                        slot.as_mut_ptr().cast::<u8>().add(off),
                        bytes.len(),
                    )
                };
            };
            put(layout::STORED, &i32::MAX.to_le_bytes());
            put(layout::UNPACKED, &(-1i32).to_le_bytes());
            put(layout::SOURCE, &source.to_le_bytes());
            let mut job = [0u8; 0x28];
            job[layout::JOB_SLOT..][..8].copy_from_slice(&at.to_le_bytes());
            job[layout::JOB_RING..][..8].copy_from_slice(&RING_AT.to_le_bytes());
            // SAFETY: the job and slot above outlive the call.
            unsafe { sys::hk_fastfile_chunk_unpack(job.as_mut_ptr() as usize) };
            SEEN.lock().unwrap().take().unwrap()
        };
        let want = |source| Chunk {
            packing: 0,
            stored: layout::BUFFER,
            unpacked: layout::BUFFER,
            source,
            ring: RING_AT,
        };
        assert_eq!(run(RING_AT + 0x10), want(RING_AT + 0x10));
        assert_eq!(run(RING_AT - 1), want(RING_AT), "outside the ring");
    }
}
