// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fmt::Write as _;

use game_data::addr;
use game_data::exceptions::{REDIRECTS, RedirectAction};
use pe::RuntimeFunction;

use super::NOT_A_BOUNDARY;
use super::image::{Image, Site, build_name};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Unwind {
    pub root: RuntimeFunction,
    pub size_of_prolog: u8,
    pub frame_prolog: u8,
    pub chunk_changes_frame: bool,
}

impl Unwind {
    fn in_prolog(&self, rva: u32, chunk: RuntimeFunction) -> bool {
        rva.wrapping_sub(chunk.begin) < u32::from(self.frame_prolog)
    }
}

/// `(any code changes the frame, prologue end)`. Register saves do not count: a shrink-wrapped
/// chunk's prologue can be only saves. `None` when unsure (unknown op, bad slot count, v2 op 6).
pub(super) fn frame_codes(version: u8, codes: &[[u8; 2]]) -> Option<(bool, u8)> {
    let mut any = false;
    let mut settled = 0u8;
    let mut i = 0;
    while let Some(&[offset, op_info]) = codes.get(i) {
        let (op, info) = (op_info & 0xF, op_info >> 4);
        let (slots, frame) = match op {
            0 | 2 | 3 | 10 => (1, true),
            1 if info == 0 => (2, true),
            1 if info == 1 => (3, true),
            4 | 8 => (2, false),
            5 | 9 => (3, false),
            6 if version == 1 => (2, false),
            7 if version == 1 => (3, false),
            _ => return None,
        };
        if i + slots > codes.len() {
            return None;
        }
        if frame {
            any = true;
            settled = settled.max(offset);
        }
        i += slots;
    }
    Some((any, settled))
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Verdict {
    SameFunction,
    SameChainedRoot,
    InPrologue,
    CrossFunction {
        fault_function: u32,
        resume_function: u32,
    },
    Unverifiable(String),
}

fn structural(a: RuntimeFunction, b: RuntimeFunction) -> String {
    if a == b {
        format!(
            ".pdata alone: both in entry [0x{:X}, 0x{:X})",
            a.begin, a.end
        )
    } else {
        format!(
            ".pdata alone: entries [0x{:X}, 0x{:X}) and [0x{:X}, 0x{:X}), so another function or \
             a chunk of the same split function",
            a.begin, a.end, b.begin, b.end
        )
    }
}

pub fn verdict(fault: &Site, resume: &Site) -> Verdict {
    let (rva_a, chunk_a, unwind_a, rva_b, chunk_b, unwind_b) = match (fault, resume) {
        (Site::Unverifiable { rva, why }, _) => {
            return Verdict::Unverifiable(format!("fault 0x{rva:X}: {why}"));
        }
        (_, Site::Unverifiable { rva, why }) => {
            return Verdict::Unverifiable(format!("resume 0x{rva:X}: {why}"));
        }
        (
            Site::Code {
                rva: rva_a,
                chunk: chunk_a,
                unwind: unwind_a,
            },
            Site::Code {
                rva: rva_b,
                chunk: chunk_b,
                unwind: unwind_b,
            },
        ) => (rva_a, chunk_a, unwind_a, rva_b, chunk_b, unwind_b),
    };
    let (a, b) = match (unwind_a, unwind_b) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(why), _) | (_, Err(why)) => {
            return Verdict::Unverifiable(format!("{why}; {}", structural(*chunk_a, *chunk_b)));
        }
    };
    if a.root != b.root {
        Verdict::CrossFunction {
            fault_function: a.root.begin,
            resume_function: b.root.begin,
        }
    } else if a.in_prolog(*rva_a, *chunk_a) || b.in_prolog(*rva_b, *chunk_b) {
        Verdict::InPrologue
    } else if chunk_a == chunk_b {
        Verdict::SameFunction
    } else if a.chunk_changes_frame || b.chunk_changes_frame {
        Verdict::Unverifiable(String::from(
            "a chained chunk changes the frame (or has codes this tool cannot decode); stack \
             depths not compared",
        ))
    } else {
        Verdict::SameChainedRoot
    }
}

pub fn downgrade(v: Verdict, fault: Option<bool>, resume: Option<bool>) -> Verdict {
    match v {
        Verdict::Unverifiable(_) => v,
        _ if fault == Some(false) || resume == Some(false) => {
            Verdict::Unverifiable(String::from(NOT_A_BOUNDARY))
        }
        _ => v,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
    Resume(u32),
    RipUnchanged,
    CallEntry(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RedirectSite {
    pub row: usize,
    pub fault: u32,
    pub target: Target,
}

pub fn redirect_sites() -> Vec<RedirectSite> {
    let mut out = Vec::new();
    for (i, r) in REDIRECTS.iter().enumerate() {
        let target = match r.action {
            RedirectAction::Jump { rip, .. } => Target::Resume(rip.0),
            RedirectAction::EmptyStringInto(_) => Target::RipUnchanged,
            RedirectAction::ScriptRuntimeError { .. } => {
                Target::CallEntry(addr::SCRVM_RUNTIME_ERROR.0)
            }
        };
        for &f in r.faults {
            out.push(RedirectSite {
                row: i.saturating_add(1),
                fault: f.0,
                target,
            });
        }
    }
    out
}

#[derive(Default)]
pub(super) struct Tally {
    pub(super) same: usize,
    pub(super) cross: usize,
    pub(super) unverifiable: usize,
}

impl Tally {
    pub(super) fn add(&mut self, v: &Verdict) {
        let t = match v {
            Verdict::SameFunction | Verdict::SameChainedRoot => &mut self.same,
            Verdict::CrossFunction { .. } | Verdict::InPrologue => &mut self.cross,
            Verdict::Unverifiable(_) => &mut self.unverifiable,
        };
        *t = t.saturating_add(1);
    }
}

impl<'a> Image<'a> {
    pub fn check_pair(
        &self,
        fault: u32,
        resume: u32,
        boundary: &dyn Fn(u32, u32) -> Option<bool>,
    ) -> Verdict {
        let (f, r) = (self.site(fault), self.site(resume));
        let v = verdict(&f, &r);
        if let (Site::Code { chunk: a, .. }, Site::Code { chunk: b, .. }) = (&f, &r)
            && let Some(why) = self.encrypted(fault).or_else(|| self.encrypted(resume))
        {
            return Verdict::Unverifiable(format!("{why}; {}", structural(*a, *b)));
        }
        let check = |s: &Site| match s {
            Site::Code { rva, chunk, .. } => boundary(chunk.begin, *rva),
            Site::Unverifiable { .. } => None,
        };
        downgrade(v, check(&f), check(&r))
    }

    pub fn report_redirects(
        &self,
        boundary: &dyn Fn(u32, u32) -> Option<bool>,
    ) -> Result<String, String> {
        self.require_supported()?;
        let mut out = String::new();
        let _ = writeln!(out, "build: {}", build_name(self.build));
        let mut tally = Tally::default();
        for s in redirect_sites() {
            let what = match s.target {
                Target::Resume(resume) => {
                    let v = self.check_pair(s.fault, resume, boundary);
                    tally.add(&v);
                    format!("-> 0x{resume:07X}  {}", describe_verdict(&v))
                }
                Target::RipUnchanged => {
                    format!("rip unchanged; fault {}", self.describe_site(s.fault))
                }
                Target::CallEntry(entry) => format!(
                    "call-style to 0x{entry:07X} ({}); fault {}",
                    self.describe_site(entry),
                    self.describe_site(s.fault)
                ),
            };
            let _ = writeln!(out, "row {:2}  fault 0x{:07X}  {what}", s.row, s.fault);
        }
        let _ = writeln!(
            out,
            "\njump sites: same function {}, cross-function or prologue {}, unverifiable {}",
            tally.same, tally.cross, tally.unverifiable
        );
        Ok(out)
    }
}

pub(super) fn describe_verdict(v: &Verdict) -> String {
    match v {
        Verdict::SameFunction => {
            String::from("same function, same depth (callee-saved registers not compared)")
        }
        Verdict::SameChainedRoot => String::from(
            "same function (chained chunks), same depth (callee-saved registers not compared)",
        ),
        Verdict::InPrologue => String::from("CROSS-FRAME: same function, but inside the prologue"),
        Verdict::CrossFunction {
            fault_function,
            resume_function,
        } => format!(
            "CROSS-FUNCTION: fault in 0x{fault_function:07X}, resume in 0x{resume_function:07X}"
        ),
        Verdict::Unverifiable(why) => format!("UNVERIFIABLE: {why}"),
    }
}
