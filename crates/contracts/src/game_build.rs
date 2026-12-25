// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GameBuild {
    September2026,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Fingerprint {
    pub build: GameBuild,
    pub label: &'static str,
    /// The Steam build that first shipped this exe. Shown to people, never compared.
    pub steam_build: u32,
    pub time_date_stamp: u32,
    pub size_of_image: [u32; 2],
}

pub const FINGERPRINTS: [Fingerprint; 1] = [Fingerprint {
    build: GameBuild::September2026,
    label: "September 2026",
    steam_build: 24_784_313,
    time_date_stamp: 0x6A7B_6355,
    size_of_image: [0x1D75_BC00, 0x1D75_C000],
}];

pub const IMAGE_BASE: u64 = 0x1_4000_0000;

/// EntryPoint is not compared: only TimeDateStamp plus retail or dump SizeOfImage.
pub fn identify(time_date_stamp: u32, size_of_image: u32) -> Option<GameBuild> {
    FINGERPRINTS
        .iter()
        .find(|f| f.time_date_stamp == time_date_stamp && f.size_of_image.contains(&size_of_image))
        .map(|f| f.build)
}

pub fn supported_versions() -> String {
    FINGERPRINTS
        .map(|f| format!("{} (exe from Steam build {})", f.label, f.steam_build))
        .join(", ")
}

pub fn build_report_lines(ts: u32, size: u32, entry: u32) -> String {
    format!(
        "  TimeDateStamp: 0x{ts:08X}\n  SizeOfImage:   0x{size:08X}\n  EntryPoint:    0x{entry:08X}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEP_TS: u32 = 0x6A7B_6355;

    #[test]
    fn identifies_retail_and_dump_sizes() {
        assert_eq!(
            identify(SEP_TS, 0x1D75_BC00),
            Some(GameBuild::September2026)
        );
        assert_eq!(
            identify(SEP_TS, 0x1D75_C000),
            Some(GameBuild::September2026)
        );
    }

    #[test]
    fn rejects_near_misses_and_cross_build_sizes() {
        assert_eq!(identify(SEP_TS + 1, 0x1D75_BC00), None);
        assert_eq!(identify(SEP_TS - 1, 0x1D75_C000), None);
        assert_eq!(identify(SEP_TS, 0x1D74_AC00), None);
        assert_eq!(identify(SEP_TS, 0x1D75_BE00), None);
        assert_eq!(identify(0x1111_1111, 0x2222_2000), None);
    }

    #[test]
    fn every_fingerprint_identifies_only_by_its_own_stamp_and_sizes() {
        for f in FINGERPRINTS {
            for size in f.size_of_image {
                assert_eq!(identify(f.time_date_stamp, size), Some(f.build));
            }
            assert_eq!(identify(f.time_date_stamp, 0), None);
        }
    }

    #[test]
    fn supported_versions_read_as_text() {
        assert_eq!(
            supported_versions(),
            "September 2026 (exe from Steam build 24784313)"
        );
    }

    #[test]
    fn every_build_has_its_own_label() {
        for (i, f) in FINGERPRINTS.iter().enumerate() {
            assert!(!f.label.is_empty());
            assert!(FINGERPRINTS.iter().skip(i + 1).all(|o| o.label != f.label));
        }
    }

    #[test]
    fn report_lines_match_the_pinned_format() {
        assert_eq!(
            build_report_lines(0x6A7B_6355, 0x1D75_BC00, 0x02BD_334C),
            "  TimeDateStamp: 0x6A7B6355\n  SizeOfImage:   0x1D75BC00\n  EntryPoint:    0x02BD334C"
        );
        assert_eq!(
            build_report_lines(0, 0xABC, 0xFFFF_FFFF),
            "  TimeDateStamp: 0x00000000\n  SizeOfImage:   0x00000ABC\n  EntryPoint:    0xFFFFFFFF"
        );
    }
}
