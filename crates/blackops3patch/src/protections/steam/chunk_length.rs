// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use game_data::layout::fastfile_chunk::{BUFFER, RING};

use crate::protections::{Evidence, Protection, Switch, Telemetry, registry, sanitized};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Chunk {
    pub packing: i32,
    pub stored: i32,
    pub unpacked: i32,
    pub source: usize,
    pub ring: usize,
}

impl Chunk {
    pub fn cut(self) -> Chunk {
        let (source, room) = match self.room() {
            Some(room) => (self.source, room),
            None => (self.ring, RING),
        };
        let limit = if self.packing == 0 || self.stored < 0 {
            room.min(BUFFER)
        } else {
            room
        };
        Chunk {
            stored: if (0..=limit).contains(&self.stored) {
                self.stored
            } else {
                limit
            },
            unpacked: if fits(self.unpacked) {
                self.unpacked
            } else {
                BUFFER
            },
            source,
            ..self
        }
    }

    fn room(self) -> Option<i32> {
        let into = i32::try_from(self.source.checked_sub(self.ring)?).ok()?;
        RING.checked_sub(into).filter(|room| *room > 0)
    }

    fn stored_does_not_fit(self) -> bool {
        self.stored < 0 || (self.packing == 0 && !fits(self.stored))
    }

    fn leaves_the_ring(self) -> bool {
        self.room().is_none_or(|room| self.stored > room)
    }
}

fn fits(len: i32) -> bool {
    (0..=BUFFER).contains(&len)
}

input_class! {
    pub enum ChunkLengthClass {
        Stored => "chunk-stored-length",
        Unpacked => "chunk-unpacked-length",
        Ring => "chunk-past-ring",
    }
}

#[inline]
pub fn chunk_length(i: &Chunk, t: &impl Telemetry) -> Option<Chunk> {
    chunk_length_with(ChunkLength::switch(), i, t)
}

#[inline]
fn chunk_length_with(sw: &Switch, i: &Chunk, t: &impl Telemetry) -> Option<Chunk> {
    let misfit = ChunkLength::inspect(i);
    (sanitized(sw, misfit, t) && misfit.is_some()).then(|| i.cut())
}

pub struct ChunkLength;

impl Protection for ChunkLength {
    const ID: &'static str = "STEAM-039";
    type Input<'a> = Chunk;
    type Class = ChunkLengthClass;

    fn switch() -> &'static Switch {
        &registry::STEAM_039
    }

    // STEAM-039: Map file chunks larger than their buffers.
    #[inline]
    fn inspect(i: &Chunk) -> Option<Evidence<ChunkLengthClass>> {
        let class = if i.stored == 0 {
            return None;
        } else if i.stored_does_not_fit() {
            ChunkLengthClass::Stored
        } else if i.leaves_the_ring() {
            ChunkLengthClass::Ring
        } else if !fits(i.unpacked) {
            ChunkLengthClass::Unpacked
        } else {
            return None;
        };
        Some(Evidence::of(class))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protections::Mode;
    use crate::protections::recording::{Recording, switch};
    use proptest::prelude::*;

    const BASE: usize = 0x10_0000;

    fn chunk(packing: i32, stored: i32, unpacked: i32) -> Chunk {
        Chunk {
            packing,
            stored,
            unpacked,
            source: BASE + 0x10,
            ring: BASE,
        }
    }

    fn near_end(packing: i32, stored: i32, left: usize) -> Chunk {
        Chunk {
            source: BASE + RING as usize - left,
            ..chunk(packing, stored, 1)
        }
    }

    #[test]
    fn steam_039_cuts_a_chunk_at_the_end_of_the_ring() {
        use ChunkLengthClass::{Ring, Stored};
        let all = RING - 0x10;
        for (i, class, stored) in [
            (near_end(1, 0x100, 0x100), None, 0x100),
            (near_end(1, 0x101, 0x100), Some(Ring), 0x100),
            (near_end(0, 0x101, 0x100), Some(Ring), 0x100),
            (near_end(4, i32::MAX, 1), Some(Ring), 1),
            (near_end(1, -1, 0x100), Some(Stored), 0x100),
            (near_end(0, i32::MAX, 0x100), Some(Stored), 0x100),
            (chunk(1, all, 1), None, all),
            (chunk(2, all + 1, 1), Some(Ring), all),
            (chunk(4, i32::MAX, 1), Some(Ring), all),
        ] {
            assert_eq!(ChunkLength::inspect(&i).map(|e| e.class), class, "{i:?}");
            assert_eq!(i.cut(), Chunk { stored, ..i }, "{i:?}");
        }
    }

    #[test]
    fn steam_039_moves_a_chunk_that_starts_outside_the_ring_to_its_start() {
        for source in [0, BASE - 1, BASE + RING as usize, usize::MAX] {
            let i = Chunk {
                source,
                ..chunk(1, 0x100, 1)
            };
            assert_eq!(
                ChunkLength::inspect(&i).map(|e| e.class),
                Some(ChunkLengthClass::Ring)
            );
            assert_eq!(i.cut(), Chunk { source: BASE, ..i });
        }
        assert_eq!(
            ChunkLength::inspect(&near_end(1, 0, 0)).map(|e| e.class),
            None
        );
    }

    #[test]
    fn steam_039_length_boundary_table() {
        use ChunkLengthClass::{Stored, Unpacked};
        for (packing, stored, unpacked, want) in [
            (0, 1, 1, None),
            (0, BUFFER, BUFFER, None),
            (0, BUFFER + 1, BUFFER, Some(Stored)),
            (0, i32::MAX, 1, Some(Stored)),
            (0, -1, 1, Some(Stored)),
            (0, i32::MIN, i32::MIN, Some(Stored)),
            (0, 1, BUFFER + 1, Some(Unpacked)),
            (0, 1, -1, Some(Unpacked)),
            (0, 1, 0, None),
            (0, 0, i32::MAX, None),
            (1, BUFFER, BUFFER, None),
            (1, -1, BUFFER, Some(Stored)),
            (4, i32::MIN, 1, Some(Stored)),
            (9, -1, BUFFER, Some(Stored)),
            (1, 1, BUFFER + 1, Some(Unpacked)),
            (4, 1, i32::MIN, Some(Unpacked)),
            (9, 1, i32::MAX, Some(Unpacked)),
        ] {
            assert_eq!(
                ChunkLength::inspect(&chunk(packing, stored, unpacked)).map(|e| e.class),
                want,
                "{packing} {stored:#x} {unpacked:#x}"
            );
        }
    }

    #[test]
    fn steam_039_leaves_a_packed_chunk_a_little_longer_than_the_buffer() {
        for packing in 1..=4 {
            let i = chunk(packing, BUFFER + 0x100, BUFFER);
            assert_eq!(ChunkLength::inspect(&i).map(|e| e.class), None);
            assert_eq!(i.cut(), i);
        }
    }

    #[test]
    fn steam_039_cuts_both_lengths_and_nothing_else() {
        let t = Recording::new();
        assert_eq!(
            chunk_length(&chunk(0, i32::MAX, -1), &t),
            Some(chunk(0, BUFFER, BUFFER))
        );
        assert_eq!(
            chunk_length(&chunk(0, 7, i32::MAX), &t),
            Some(chunk(0, 7, BUFFER))
        );
        assert_eq!(
            chunk_length(&chunk(1, -1, 9), &t),
            Some(chunk(1, BUFFER, 9))
        );
        assert_eq!(chunk_length(&chunk(0, 7, 9), &t), None);
    }

    #[test]
    fn steam_039_says_it_repaired_a_chunk_only_when_it_cut_it() {
        let (bad, cut) = (chunk(0, i32::MAX, 1), chunk(0, BUFFER, 1));
        for (mode, want, said) in [
            (Mode::Off, None, None),
            (Mode::Observe, None, Some("observe: would sanitize")),
            (Mode::Enforce, Some(cut), Some("enforce: sanitized")),
        ] {
            let (sw, t) = (switch("STEAM-039", mode), Recording::new());
            assert_eq!(chunk_length_with(&sw, &cut, &t), None, "{mode:?}");
            assert_eq!(chunk_length_with(&sw, &bad, &t), want, "{mode:?}");
            let line =
                said.map(|s| format!("protect: STEAM-039 {s} class=chunk-stored-length (fired 1)"));
            assert_eq!(t.lines(), Vec::from_iter(line));
        }
    }

    proptest! {
        #[test]
        fn steam_039_what_is_unpacked_always_fits(
            packing in -1i32..6,
            stored in prop_oneof![any::<i32>(), (BUFFER - 4)..(BUFFER + 4)],
            unpacked in prop_oneof![any::<i32>(), (BUFFER - 4)..(BUFFER + 4)],
            source in prop_oneof![any::<usize>(), BASE..BASE + RING as usize + 0x20],
        ) {
            let i = Chunk { source, ..chunk(packing, stored, unpacked) };
            let used = chunk_length(&i, &Recording::new()).unwrap_or(i);
            if used.stored != 0 {
                prop_assert!((0..=BUFFER).contains(&used.unpacked));
                prop_assert!(used.stored > 0);
                prop_assert!(packing != 0 || used.stored <= BUFFER);
                prop_assert!(used.source >= BASE);
                prop_assert!(used.source + used.stored as usize <= BASE + RING as usize);
            }
            prop_assert_eq!(ChunkLength::inspect(&used).map(|e| e.class), None);
        }
    }
}
