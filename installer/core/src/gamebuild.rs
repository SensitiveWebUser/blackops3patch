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

const HEADER_READ_LIMIT: u64 = 4096;

fn game_build_from_header(head: &[u8]) -> Option<GameBuild> {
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
    use pe::test_image::header_only;
    use std::path::PathBuf;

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
                        &header_only(f.time_date_stamp, size, ep),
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
            game_build_from_header(&header_only(0x6A7B6355, 0x1D75BC00, 0x02BD334C))
                .unwrap()
                .supported
        );
    }

    #[test]
    fn an_unknown_build_parses_but_is_not_supported() {
        let b = game_build_from_header(&header_only(0x11111111, 0x22222000, 0x00333333)).unwrap();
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
            let b =
                game_build_from_header(&header_only(ts, size, 0)).expect("valid x64 PE must parse");
            assert!(!b.supported, "{tag} reported supported");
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
