// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fmt::Write as _;

use contracts::game_build::{GameBuild, identify};
use game_data::addr;
use pe::{Layout, Pe, RuntimeFunction, Section};

use super::redirects::{Unwind, frame_codes};
use super::{
    ENCRYPTED_ENTROPY, ENTROPY_WINDOW, IMAGE_SCN_MEM_EXECUTE, MAX_HITS, UNSUPPORTED_IMAGE,
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StringHit {
    pub rva: u32,
    pub xrefs: Vec<Xref>,
    pub xrefs_dropped: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Xref {
    pub disp_rva: u32,
    pub insn_rva: Option<u32>,
    pub function: Option<u32>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Site {
    Code {
        rva: u32,
        chunk: RuntimeFunction,
        unwind: Result<Unwind, String>,
    },
    Unverifiable {
        rva: u32,
        why: String,
    },
}

pub struct Image<'a> {
    bytes: &'a [u8],
    pe: Pe<'a, [u8]>,
    pub build: Option<GameBuild>,
}

impl<'a> Image<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, pe::Error> {
        let pe = Pe::parse(bytes, Layout::File)?;
        let cut = |s: &Section| {
            let end = u64::from(s.raw_offset).saturating_add(u64::from(s.raw_size));
            s.raw_size != 0 && usize::try_from(end).map_or(true, |end| end > bytes.len())
        };
        if pe.sections().iter().any(cut) {
            return Err(pe::Error::Truncated);
        }
        let build =
            pe::header_ids(bytes).and_then(|ids| identify(ids.time_date_stamp, ids.size_of_image));
        Ok(Self { bytes, pe, build })
    }

    pub fn image_base(&self) -> u64 {
        self.pe.image_base()
    }

    fn section_data(&self) -> impl Iterator<Item = (&Section, &'a [u8])> + '_ {
        let bytes = self.bytes;
        self.pe.sections().iter().filter_map(move |s| {
            let len = if s.virtual_size == 0 {
                s.raw_size
            } else {
                s.raw_size.min(s.virtual_size)
            };
            let start = usize::try_from(s.raw_offset).ok()?;
            let end = start.checked_add(usize::try_from(len).ok()?)?;
            let data = bytes.get(start..end.min(bytes.len()))?;
            Some((s, data))
        })
    }

    fn raw(&self, rva: u32, len: usize) -> Option<&'a [u8]> {
        self.section_data().find_map(|(s, data)| {
            let at = usize::try_from(rva.checked_sub(s.virtual_address)?).ok()?;
            data.get(at..at.checked_add(len)?)
        })
    }

    #[cfg(test)]
    pub(super) fn executable_sections(&self) -> Vec<(u32, &'a [u8])> {
        self.section_data()
            .filter(|(s, _)| Self::executable(s))
            .map(|(s, d)| (s.virtual_address, d))
            .collect()
    }

    #[cfg(test)]
    pub(super) fn cstr_copies(&self, s: &[u8]) -> Vec<u32> {
        let mut needle = s.to_vec();
        needle.push(0);
        self.section_data()
            .filter(|(sec, _)| !Self::executable(sec) && sec.characteristics & SCN_MEM_WRITE == 0)
            .flat_map(|(sec, data)| {
                data.windows(needle.len())
                    .enumerate()
                    .filter(|(_, w)| *w == needle.as_slice())
                    .filter_map(|(i, _)| rva_at(sec, i))
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn qword_slots(&self, value: u64) -> Vec<u32> {
        self.qword_slots_in(value, false)
    }

    #[cfg(test)]
    pub(super) fn qword_slots_in(&self, value: u64, writable: bool) -> Vec<u32> {
        let want = value.to_le_bytes();
        self.section_data()
            .filter(|(sec, _)| {
                !Self::executable(sec) && (writable || sec.characteristics & SCN_MEM_WRITE == 0)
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

    #[cfg(test)]
    pub(super) fn disp32_sites(
        &self,
        targets: &std::collections::HashSet<u32>,
    ) -> std::collections::HashMap<u32, Vec<u32>> {
        let mut out: std::collections::HashMap<u32, Vec<u32>> = Default::default();
        for (sec, data) in self.section_data().filter(|(s, _)| Self::executable(s)) {
            for (i, w) in data.windows(4).enumerate() {
                let (Some(disp_rva), Ok(disp)) = (
                    rva_at(sec, i),
                    <[u8; 4]>::try_from(w).map(i32::from_le_bytes),
                ) else {
                    continue;
                };
                let t = disp_rva.wrapping_add(4).wrapping_add_signed(disp);
                if targets.contains(&t) {
                    out.entry(t).or_default().push(disp_rva);
                }
            }
        }
        out
    }

    #[cfg(test)]
    pub(super) fn bytes_at(&self, rva: u32, len: usize) -> Option<&'a [u8]> {
        self.raw(rva, len)
    }

    fn extent(s: &Section) -> u32 {
        s.virtual_size.max(s.raw_size)
    }

    fn section_containing(&self, rva: u32) -> Option<&Section> {
        self.pe.sections().iter().find(|s| {
            rva.checked_sub(s.virtual_address)
                .is_some_and(|o| o < Self::extent(s))
        })
    }

    #[cfg(test)]
    pub(super) fn chunks_by_root(&self) -> std::collections::HashMap<u32, Vec<RuntimeFunction>> {
        let mut out = std::collections::HashMap::<u32, Vec<RuntimeFunction>>::new();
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

    #[cfg(test)]
    pub(super) fn section_at(&self, rva: u32) -> Option<(&Section, bool)> {
        self.section_containing(rva)
            .map(|s| (s, Self::executable(s)))
    }

    #[cfg(test)]
    pub(super) fn image_end(&self) -> u32 {
        self.pe
            .sections()
            .iter()
            .map(|s| s.virtual_address.saturating_add(Self::extent(s)))
            .max()
            .unwrap_or(0)
    }

    fn executable(s: &Section) -> bool {
        s.characteristics & IMAGE_SCN_MEM_EXECUTE != 0
    }

    pub fn find_pattern(&self, pat: &[Option<u8>]) -> Vec<u32> {
        let mut out = Vec::new();
        if pat.is_empty() {
            return out;
        }
        for (s, data) in self.section_data().filter(|(s, _)| Self::executable(s)) {
            for (i, w) in data.windows(pat.len()).enumerate() {
                if w.iter().zip(pat).all(|(b, p)| p.is_none_or(|p| p == *b)) {
                    out.extend(rva_at(s, i));
                    if out.len() > MAX_HITS {
                        return out;
                    }
                }
            }
        }
        out
    }

    pub fn string_xrefs(&self, s: &[u8]) -> (Vec<StringHit>, bool) {
        let mut hits: Vec<StringHit> = Vec::new();
        if s.is_empty() {
            return (hits, false);
        }
        let mut needle = s.to_vec();
        needle.push(0);
        let mut copies_dropped = false;
        'scan: for (sec, data) in self.section_data() {
            for (i, w) in data.windows(needle.len()).enumerate() {
                if w != needle.as_slice() {
                    continue;
                }
                if hits.len() == MAX_HITS {
                    copies_dropped = true;
                    break 'scan;
                }
                if let Some(rva) = rva_at(sec, i) {
                    hits.push(StringHit {
                        rva,
                        xrefs: Vec::new(),
                        xrefs_dropped: false,
                    });
                }
            }
        }
        if hits.is_empty() {
            return (hits, copies_dropped);
        }
        for (sec, data) in self.section_data().filter(|(s, _)| Self::executable(s)) {
            for (i, w) in data.windows(4).enumerate() {
                let Some(disp_rva) = rva_at(sec, i) else {
                    continue;
                };
                let Ok(disp) = <[u8; 4]>::try_from(w).map(i32::from_le_bytes) else {
                    continue;
                };
                let target = disp_rva.wrapping_add(4).wrapping_add_signed(disp);
                let Some(hit) = hits.iter_mut().find(|h| h.rva == target) else {
                    continue;
                };
                if hit.xrefs.len() == MAX_HITS {
                    hit.xrefs_dropped = true;
                    continue;
                }
                let insn_rva = i
                    .checked_sub(3)
                    .and_then(|start| data.get(start..i))
                    .filter(
                        |p| matches!(p, [0x48 | 0x4C, 0x8D | 0x8B, modrm] if modrm & 0xC7 == 0x05),
                    )
                    .map(|_| disp_rva.wrapping_sub(3));
                let function = self.function_of(insn_rva.unwrap_or(disp_rva));
                hit.xrefs.push(Xref {
                    disp_rva,
                    insn_rva,
                    function,
                });
            }
        }
        (hits, copies_dropped)
    }

    pub fn function_of(&self, rva: u32) -> Option<u32> {
        match self.site(rva) {
            Site::Code { unwind: Ok(u), .. } => Some(u.root.begin),
            _ => None,
        }
    }

    pub fn site(&self, rva: u32) -> Site {
        let why = |w: String| Site::Unverifiable { rva, why: w };
        let in_code = self.section_containing(rva).is_some_and(Self::executable);
        if !in_code {
            return why(String::from("not in an executable section"));
        }
        let chunk = match self.pe.runtime_function(rva) {
            Ok(Some(f)) => f,
            Ok(None) => {
                return why(String::from(
                    "no .pdata entry covers it (a leaf function, or code the table does not \
                     describe)",
                ));
            }
            Err(e) => return why(format!(".pdata: {e}")),
        };
        Site::Code {
            rva,
            chunk,
            unwind: self.unwind(chunk),
        }
    }

    fn unwind(&self, chunk: RuntimeFunction) -> Result<Unwind, String> {
        if let Some(why) = self.encrypted(chunk.unwind_info) {
            return Err(format!("unwind info unreadable ({why})"));
        }
        let unreadable = |e: pe::Error| format!("unwind info unreadable ({e})");
        let root = self.pe.primary_function(chunk).map_err(unreadable)?;
        let info = match self.pe.unwind_info(chunk) {
            Ok(i) => i,
            Err(_) if chunk != root => pe::UnwindInfo {
                size_of_prolog: 0,
                count_of_codes: 0,
                ..self.pe.unwind_info(root).map_err(unreadable)?
            },
            Err(e) => return Err(unreadable(e)),
        };
        let codes: Vec<[u8; 2]> = self
            .raw(
                chunk.unwind_info.wrapping_add(4),
                usize::from(info.count_of_codes) * 2,
            )
            .map(|b| b.as_chunks::<2>().0.to_vec())
            .unwrap_or_default();
        let decoded = if codes.len() == usize::from(info.count_of_codes) {
            frame_codes(info.version, &codes)
        } else {
            None
        };
        Ok(Unwind {
            root,
            size_of_prolog: info.size_of_prolog,
            frame_prolog: decoded.map_or(info.size_of_prolog, |(_, settled)| settled),
            chunk_changes_frame: chunk != root && decoded.is_none_or(|(any, _)| any),
        })
    }

    pub fn entropy_around(&self, rva: u32) -> Option<f64> {
        let (s, data) = self.section_data().find(|(s, d)| {
            rva.checked_sub(s.virtual_address)
                .and_then(|o| usize::try_from(o).ok())
                .is_some_and(|o| o < d.len())
        })?;
        let at = usize::try_from(rva.checked_sub(s.virtual_address)?).ok()?;
        let start = at.saturating_sub(ENTROPY_WINDOW / 2);
        let window = data.get(start..start.saturating_add(ENTROPY_WINDOW).min(data.len()))?;
        if window.len() < 256 {
            return None;
        }
        let mut counts = [0u32; 256];
        for &b in window {
            if let Some(c) = counts.get_mut(usize::from(b)) {
                *c = c.saturating_add(1);
            }
        }
        let n = f64::from(u32::try_from(window.len()).ok()?);
        Some(
            counts
                .iter()
                .filter(|&&c| c != 0)
                .map(|&c| {
                    let p = f64::from(c) / n;
                    -p * p.log2()
                })
                .sum(),
        )
    }

    pub(super) fn encrypted(&self, rva: u32) -> Option<String> {
        self.entropy_around(rva)
            .filter(|&e| e > ENCRYPTED_ENTROPY)
            .map(|e| format!("bytes encrypted on disk (entropy {e:.2} bits/byte)"))
    }

    pub fn require_supported(&self) -> Result<GameBuild, String> {
        self.build.ok_or_else(|| String::from(UNSUPPORTED_IMAGE))
    }

    pub fn named(&self, name: &str) -> Result<Option<(&'static addr::Entry, u32)>, String> {
        let Some(e) = addr::ALL.iter().find(|e| e.name.eq_ignore_ascii_case(name)) else {
            return Ok(None);
        };
        self.require_supported()?;
        Ok(Some((e, e.rva.0)))
    }

    pub fn report_name(&self, name: &str) -> Result<String, String> {
        let (e, rva) = self
            .named(name)?
            .ok_or_else(|| format!("`{name}` is not a game_data::addr name"))?;
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{}  ({:?}, {})\n  RVA ({})  0x{rva:07X}",
            e.name,
            e.kind,
            e.area,
            build_name(self.build),
        );
        let _ = writeln!(out, "  {}", self.describe_site(rva));
        Ok(out)
    }

    pub(super) fn describe_site(&self, rva: u32) -> String {
        let mut out = match self.site(rva) {
            Site::Code {
                chunk,
                unwind: Ok(u),
                ..
            } if u.root.begin == rva => {
                format!(
                    ".pdata: a function entry [0x{:X}, 0x{:X})",
                    chunk.begin, chunk.end
                )
            }
            Site::Code {
                chunk,
                unwind: Ok(u),
                ..
            } => format!(
                ".pdata: inside function 0x{:X} at +0x{:X} of chunk [0x{:X}, 0x{:X})",
                u.root.begin,
                rva.wrapping_sub(chunk.begin),
                chunk.begin,
                chunk.end
            ),
            Site::Code {
                chunk,
                unwind: Err(why),
                ..
            } => format!(
                ".pdata: entry [0x{:X}, 0x{:X}) at +0x{:X}; {why}, so whether it is a whole \
                 function or a chunk is unknown",
                chunk.begin,
                chunk.end,
                rva.wrapping_sub(chunk.begin)
            ),
            Site::Unverifiable { why, .. } => format!(".pdata: {why}"),
        };
        if let Some(e) = self.encrypted(rva) {
            out.push_str("; ");
            out.push_str(&e);
        }
        out
    }

    pub fn report_string(&self, s: &str) -> String {
        let mut out = String::new();
        if s.is_empty() {
            let _ = writeln!(
                out,
                "an empty string matches every NUL byte; give some text"
            );
            return out;
        }
        let (hits, copies_dropped) = self.string_xrefs(s.as_bytes());
        if hits.is_empty() {
            let _ = writeln!(out, "no NUL-terminated copy of the string in any section");
        }
        for h in &hits {
            let more = if h.xrefs_dropped {
                " (first ones only)"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "string at 0x{:07X}: {} xref(s){more}",
                h.rva,
                h.xrefs.len()
            );
            for x in &h.xrefs {
                let insn = x
                    .insn_rva
                    .map_or_else(|| String::from("?"), |r| format!("0x{r:07X}"));
                let func = x
                    .function
                    .map_or_else(|| String::from("not in .pdata"), |r| format!("0x{r:07X}"));
                let _ = writeln!(
                    out,
                    "  disp32 at 0x{:07X}  insn {insn}  function {func}",
                    x.disp_rva
                );
            }
        }
        if copies_dropped {
            let _ = writeln!(out, "(stopped at {MAX_HITS} copies)");
        }
        out
    }

    pub fn report_pattern(&self, pat: &[Option<u8>]) -> String {
        let hits = self.find_pattern(pat);
        let mut out = String::new();
        for &rva in hits.iter().take(MAX_HITS) {
            let _ = writeln!(out, "0x{rva:07X}  {}", self.describe_site(rva));
        }
        let _ = match hits.len() {
            0 => writeln!(out, "no match in executable sections"),
            n if n > MAX_HITS => writeln!(out, "more than {MAX_HITS} matches: too loose"),
            n => writeln!(out, "{n} match(es)"),
        };
        out
    }
}

pub(super) fn build_name(build: Option<GameBuild>) -> String {
    build.map_or_else(|| String::from("unknown build"), |b| format!("{b:?}"))
}

#[cfg(test)]
const SCN_MEM_WRITE: u32 = 0x8000_0000;

fn rva_at(s: &Section, i: usize) -> Option<u32> {
    s.virtual_address.checked_add(u32::try_from(i).ok()?)
}
