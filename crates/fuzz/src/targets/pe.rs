// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::cell::Cell;

use pe::test_image::{ImportSpec, Spec, TEXT_RVA, build};
use pe::{ImportedFunction, Layout, MAX_ENTRIES, MAX_NAME, Pe, Source, header_ids};

use crate::run::Target;

pub const PE: Target = Target {
    name: "pe",
    seeds: || {
        let spec = Spec {
            imports: vec![
                ImportSpec::new("KERNEL32.dll", &["CreateFileW", "#7", "ReadFile"]),
                ImportSpec::new("WS2_32.dll", &["#3"]),
            ],
            text: [
                [0x1000u32, 0x1010, 0x1030, 0x1010, 0x1020, 0x1034].map(u32::to_le_bytes),
                [0; 6].map(u32::to_le_bytes),
                [1, 0x21, 0x1000, 0x1010, 0x1030, 0].map(u32::to_le_bytes),
            ]
            .as_flattened()
            .as_flattened()
            .to_vec(),
            exception_directory: Some((TEXT_RVA, 24)),
            load_config: Some((80, 0x800)),
            ..Spec::with_exports(&[("one", 0x1000), ("two", 0x1010)])
        };
        [(Layout::File, 0), (Layout::Mapped, 1)]
            .map(|(layout, tag)| {
                let mut b = vec![tag];
                b.extend(build(&spec, layout).bytes);
                b
            })
            .to_vec()
    },
    dict: &[
        b"MZ",
        b"PE\0\0",
        &[0x00, 0x20, 0, 0],
        &[0x00, 0x10, 0, 0],
        &[0xFF; 4],
    ],
    max_len: 0x6000,
    gate_runs: 3_000,
    run: pe,
};

struct Counted<'a> {
    bytes: &'a [u8],
    read: Cell<usize>,
}

impl Source for Counted<'_> {
    fn read_at(&self, offset: usize, out: &mut [u8]) -> bool {
        self.read.set(self.read.get() + out.len());
        assert!(self.read.get() < READ_MAX, "too much read for one call");
        self.bytes.read_at(offset, out)
    }
}

const READ_MAX: usize = 512 << 20;

fn pe(b: &[u8]) {
    let Some((&tag, bytes)) = b.split_first() else {
        return;
    };
    let layout = [Layout::File, Layout::Mapped][usize::from(tag & 1)];
    let src = Counted {
        bytes,
        read: Cell::new(0),
    };
    let Ok(pe) = Pe::parse(&src, layout) else {
        return;
    };
    let ids = header_ids(&src).expect("a parsed image has header ids");
    assert_eq!(ids.size_of_image, pe.size_of_image());
    for rva in [0, 0x1000, 0x2000, u32::MAX] {
        if layout == Layout::Mapped {
            assert_eq!(pe.rva_to_offset(rva).is_ok(), rva < pe.size_of_image());
        }
    }

    src.read.set(0);
    if let Ok(exports) = pe.exports() {
        assert!(exports.len() <= MAX_ENTRIES);
        assert!(exports.iter().all(|e| e.name.len() < MAX_NAME));
    }
    src.read.set(0);
    if let Ok(imports) = pe.imports() {
        assert!(imports.len() <= MAX_ENTRIES);
        let functions: usize = imports.iter().map(|i| i.functions.len()).sum();
        assert!(functions <= MAX_ENTRIES);
        for i in &imports {
            assert!(i.dll.len() < MAX_NAME && !i.dll.contains(&0));
            for f in &i.functions {
                assert!(!matches!(f, ImportedFunction::Name(n) if n.len() >= MAX_NAME));
            }
        }
    }
    src.read.set(0);
    let _ = pe.dependent_load_flags();
    src.read.set(0);
    if let Ok(Some(slot)) = pe.iat_slot(b"ReadFile") {
        assert!(pe.rva_to_offset(slot).is_ok());
    }
    src.read.set(0);
    for rva in [0x1000, 0x1010, 0x101F, 0x2000] {
        if let Ok(Some(f)) = pe.runtime_function(rva) {
            assert!(f.begin <= rva && rva < f.end);
            if let Ok(p) = pe.primary_function(f) {
                assert!(pe.unwind_info(p).is_ok_and(|u| u.chained.is_none()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seeds_reach_the_chained_unwind_walk() {
        for (seed, layout) in (PE.seeds)().iter().zip([Layout::File, Layout::Mapped]) {
            let pe = Pe::parse(&seed[1..], layout).unwrap();
            let primary = pe.runtime_function(0x1000).unwrap().unwrap();
            let chained = pe.runtime_function(0x1010).unwrap().unwrap();
            assert_ne!(chained, primary);
            assert_eq!(pe.primary_function(primary), Ok(primary), "{layout:?}");
            assert_eq!(pe.primary_function(chained), Ok(primary), "{layout:?}");
        }
    }
}
