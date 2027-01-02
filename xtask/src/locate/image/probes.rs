// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{HashMap, HashSet};

use game_data::memory::executable_section;
use pe::{RuntimeFunction, Section};

use super::{Image, rva_at};

const SCN_MEM_WRITE: u32 = 0x8000_0000;

impl<'a> Image<'a> {
    pub(in crate::locate) fn executable_sections(&self) -> Vec<(u32, &'a [u8])> {
        self.section_data()
            .filter(|(s, _)| executable_section(s))
            .map(|(s, d)| (s.virtual_address, d))
            .collect()
    }

    /// The image offset that the pointer at `rva` holds.
    pub(in crate::locate) fn ptr_at(&self, rva: u32) -> Option<u32> {
        let va = u64::from_le_bytes(self.raw(rva, 8)?.try_into().ok()?);
        u32::try_from(va.checked_sub(self.image_base())?).ok()
    }

    /// The string at `rva`, without its NUL; `None` when it has more than 63 bytes.
    pub(in crate::locate) fn c_str(&self, rva: u32) -> Option<&'a [u8]> {
        let window = (1..=64).rev().find_map(|n| self.raw(rva, n))?;
        window.get(..window.iter().position(|&c| c == 0)?)
    }

    pub(in crate::locate) fn cstr_copies(&self, s: &[u8]) -> Vec<u32> {
        let mut needle = s.to_vec();
        needle.push(0);
        self.section_data()
            .filter(|(sec, _)| !executable_section(sec) && sec.characteristics & SCN_MEM_WRITE == 0)
            .flat_map(|(sec, data)| {
                data.windows(needle.len())
                    .enumerate()
                    .filter(|(_, w)| *w == needle.as_slice())
                    .filter_map(|(i, _)| rva_at(sec, i))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(in crate::locate) fn qword_slots(&self, value: u64) -> Vec<u32> {
        self.qword_slots_in(value, false)
    }

    pub(in crate::locate) fn qword_slots_in(&self, value: u64, writable: bool) -> Vec<u32> {
        let want = value.to_le_bytes();
        self.section_data()
            .filter(|(sec, _)| {
                !executable_section(sec) && (writable || sec.characteristics & SCN_MEM_WRITE == 0)
            })
            .flat_map(|(sec, data)| {
                data.as_chunks::<8>()
                    .0
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| **w == want)
                    .filter_map(|(i, _)| rva_at(sec, i.checked_mul(8)?))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(in crate::locate) fn disp32_sites(&self, targets: &HashSet<u32>) -> HashMap<u32, Vec<u32>> {
        let mut out: HashMap<u32, Vec<u32>> = HashMap::new();
        for (_, _, disp_rva, target) in self.disp32s() {
            if targets.contains(&target) {
                out.entry(target).or_default().push(disp_rva);
            }
        }
        out
    }

    pub(in crate::locate) fn chunks_by_root(&self) -> HashMap<u32, Vec<RuntimeFunction>> {
        let mut out = HashMap::<u32, Vec<RuntimeFunction>>::new();
        let Some((dir, size)) = self.pe.exception_directory() else {
            return out;
        };
        for i in 0..size / 12 {
            let Some(row) = self.raw(dir + i * 12, 12) else {
                break;
            };
            let field = |o: usize| {
                row.get(o..o + 4)
                    .and_then(|b| b.try_into().ok())
                    .map_or(0, u32::from_le_bytes)
            };
            let chunk = RuntimeFunction {
                begin: field(0),
                end: field(4),
                unwind_info: field(8),
            };
            if let Ok(root) = self.pe.primary_function(chunk) {
                out.entry(root.begin).or_default().push(chunk);
            }
        }
        for chunks in out.values_mut() {
            chunks.sort_by_key(|c| c.begin);
        }
        out
    }

    pub(in crate::locate) fn section_at(&self, rva: u32) -> Option<(&Section, bool)> {
        self.section_containing(rva)
            .map(|s| (s, executable_section(s)))
    }

    pub(in crate::locate) fn image_end(&self) -> u32 {
        self.pe
            .sections()
            .iter()
            .map(|s| s.virtual_address.saturating_add(Self::extent(s)))
            .max()
            .unwrap_or(0)
    }
}
