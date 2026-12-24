// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::fs;
use std::io::Read;
use std::path::Path;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct GameBuild {
    pub time_date_stamp: u32,
    pub size_of_image: u32,
    pub entry_point: u32,
    pub supported: bool,
}

pub const HEADER_READ_LIMIT: u64 = 4096;

pub fn game_build_from_header(head: &[u8]) -> Option<GameBuild> {
    let ids = pe::header_ids(head)?;
    Some(GameBuild {
        time_date_stamp: ids.time_date_stamp,
        size_of_image: ids.size_of_image,
        entry_point: ids.entry_point,
        supported: contracts::game_build::identify(ids.time_date_stamp, ids.size_of_image)
            .is_some(),
    })
}

pub fn game_build(exe: &Path) -> Option<GameBuild> {
    let mut head = Vec::with_capacity(HEADER_READ_LIMIT as usize);
    fs::File::open(exe)
        .ok()?
        .take(HEADER_READ_LIMIT)
        .read_to_end(&mut head)
        .ok()?;
    game_build_from_header(&head)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, tmpdir};
    use contracts::game_build::FINGERPRINTS;
    use std::path::PathBuf;

    fn pe64(ts: u32, size: u32, ep: u32) -> Vec<u8> {
        let mut v = vec![0u8; 0x200];
        v[0..2].copy_from_slice(b"MZ");
        v[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        v[0x80..0x84].copy_from_slice(b"PE\0\0");
        let coff = 0x84;
        v[coff..coff + 2].copy_from_slice(&0x8664u16.to_le_bytes());
        v[coff + 4..coff + 8].copy_from_slice(&ts.to_le_bytes());
        let opt = coff + 20;
        v[opt..opt + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        v[opt + 16..opt + 20].copy_from_slice(&ep.to_le_bytes());
        v[opt + 56..opt + 60].copy_from_slice(&size.to_le_bytes());
        v
    }

    fn ids(head: &[u8]) -> Option<(u32, u32, u32)> {
        game_build_from_header(head).map(|b| (b.time_date_stamp, b.size_of_image, b.entry_point))
    }

    fn write_tmp(tag: &str, bytes: &[u8]) -> (TempDir, PathBuf) {
        let d = tmpdir(&format!("gb-{tag}"));
        let p = d.join("BlackOps3.exe");
        fs::write(&p, bytes).unwrap();
        (d, p)
    }

    #[test]
    fn every_supported_pair_is_recognised_whatever_the_entry_point() {
        for f in FINGERPRINTS {
            for size in f.size_of_image {
                for ep in [0u32, 0x02BD40FC, 0x02BD334C, 0xDEADBEEF] {
                    let (_d, p) = write_tmp(
                        &format!("ok{size:x}-{ep:x}"),
                        &pe64(f.time_date_stamp, size, ep),
                    );
                    let b = game_build(&p).expect("valid x64 PE must parse");
                    assert_eq!(
                        b,
                        GameBuild {
                            time_date_stamp: f.time_date_stamp,
                            size_of_image: size,
                            entry_point: ep,
                            supported: true
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn the_september_2026_retail_exe_is_supported() {
        assert!(
            game_build_from_header(&pe64(0x6A7B6355, 0x1D75BC00, 0x02BD334C))
                .unwrap()
                .supported
        );
    }

    #[test]
    fn an_unknown_build_parses_but_is_not_supported() {
        let b = game_build_from_header(&pe64(0x11111111, 0x22222000, 0x00333333)).unwrap();
        assert_eq!(
            (b.time_date_stamp, b.size_of_image, b.entry_point),
            (0x11111111, 0x22222000, 0x00333333)
        );
        assert!(!b.supported);
    }

    #[test]
    fn a_near_miss_on_timestamp_or_size_is_unsupported() {
        for (tag, ts, size) in [
            ("ts", 0x6A7B6355 + 1, 0x1D75BC00),
            ("sz-below", 0x6A7B6355, 0x1D74AC00),
            ("sz-above", 0x6A7B6355, 0x1D75D000),
        ] {
            let b = game_build_from_header(&pe64(ts, size, 0)).expect("valid x64 PE must parse");
            assert!(!b.supported, "{tag} reported supported");
        }
    }

    #[test]
    fn truncated_headers_are_rejected_at_every_length() {
        let full = pe64(1, 2, 3);
        let need = 0x84 + 20 + 60;
        for len in 0..need {
            assert_eq!(ids(&full[..len]), None, "len {len}");
        }
        assert_eq!(ids(&full[..need]), Some((1, 2, 3)));
    }

    #[test]
    fn bad_signatures_and_non_amd64_are_rejected() {
        let mut no_mz = pe64(1, 2, 3);
        no_mz[0] = b'X';
        assert_eq!(ids(&no_mz), None);

        let mut no_pe = pe64(1, 2, 3);
        no_pe[0x81] = b'X';
        assert_eq!(ids(&no_pe), None);

        let mut i386 = pe64(1, 2, 3);
        i386[0x84..0x86].copy_from_slice(&0x014cu16.to_le_bytes());
        assert_eq!(ids(&i386), None);
    }

    #[test]
    fn e_lfanew_out_of_range_or_non_positive_is_rejected() {
        for lfanew in [
            0u32,
            0x200,
            0x1000,
            0x7fff_fff0,
            0x8000_0000,
            0xffff_fff0,
            u32::MAX,
        ] {
            let mut v = pe64(1, 2, 3);
            v[0x3c..0x40].copy_from_slice(&lfanew.to_le_bytes());
            assert_eq!(ids(&v), None, "e_lfanew {lfanew:#x}");
        }
    }

    #[test]
    fn headers_beyond_the_read_limit_yield_none_and_a_missing_file_too() {
        let mut v = vec![0u8; 0x3000];
        v[0..2].copy_from_slice(b"MZ");
        v[0x3c..0x40].copy_from_slice(&0x2000u32.to_le_bytes());
        v[0x2000..0x2004].copy_from_slice(b"PE\0\0");
        v[0x2004..0x2006].copy_from_slice(&0x8664u16.to_le_bytes());
        assert!(ids(&v).is_some(), "the fixture itself is well-formed");
        let (d, p) = write_tmp("far", &v);
        assert_eq!(game_build(&p), None);
        assert_eq!(game_build(&d.join("does-not-exist.exe")), None);
    }
}
