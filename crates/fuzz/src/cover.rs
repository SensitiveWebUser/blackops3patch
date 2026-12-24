// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[cfg(feature = "coverage")]
mod imp {
    unsafe extern "C" {
        safe fn __llvm_profile_begin_counters() -> *mut u64;
        safe fn __llvm_profile_end_counters() -> *mut u64;
    }

    pub struct Cover(Vec<u8>);

    fn class(hits: u64) -> u8 {
        match hits {
            1..=3 => 1 << (hits - 1),
            4..=7 => 8,
            8..=15 => 16,
            16..=31 => 32,
            32..=127 => 64,
            _ => 128,
        }
    }

    impl Cover {
        pub fn new() -> Self {
            let bytes = (__llvm_profile_end_counters() as usize)
                .saturating_sub(__llvm_profile_begin_counters() as usize);
            Self(vec![0; bytes / size_of::<u64>()])
        }

        pub fn take(&mut self) -> bool {
            let base = __llvm_profile_begin_counters();
            let mut new = false;
            for (i, seen) in self.0.iter_mut().enumerate() {
                // SAFETY: `i` is within the runtime's counters; other threads only add to them.
                let hits = unsafe {
                    let c = base.add(i);
                    let hits = c.read_volatile();
                    if hits != 0 {
                        c.write_volatile(0);
                    }
                    hits
                };
                if hits != 0 && *seen & class(hits) == 0 {
                    *seen |= class(hits);
                    new = true;
                }
            }
            new
        }

        pub fn reached(&self) -> Option<usize> {
            Some(self.0.iter().filter(|s| **s != 0).count())
        }
    }
}

#[cfg(not(feature = "coverage"))]
mod imp {
    pub struct Cover;

    impl Cover {
        pub fn new() -> Self {
            Self
        }

        pub fn take(&mut self) -> bool {
            false
        }

        pub fn reached(&self) -> Option<usize> {
            None
        }
    }
}

pub use imp::Cover;
