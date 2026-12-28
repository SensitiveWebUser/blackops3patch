// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = 0x0021;

const DEFLATE: u16 = 8;

fn deflate(bytes: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write as _;
    let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    out.write_all(bytes)
        .and_then(|()| out.finish())
        .map_err(|e| format!("zip: {e}"))
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let lsb = crc & 1;
            crc >>= 1;
            if lsb != 0 {
                crc ^= 0xEDB8_8320;
            }
        }
    }
    !crc
}

fn u16le(v: &mut Vec<u8>, n: u16) {
    v.extend_from_slice(&n.to_le_bytes());
}

fn u32le(v: &mut Vec<u8>, n: u32) {
    v.extend_from_slice(&n.to_le_bytes());
}

/// The same files always give the same bytes: no times, and one pinned compressor.
pub fn deflated_zip(files: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let too_big = |what: &str| format!("zip: {what} does not fit a non-zip64 archive");
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = u32::try_from(out.len()).map_err(|_| too_big("offset"))?;
        let len = u32::try_from(data.len()).map_err(|_| too_big("file"))?;
        let name_len = u16::try_from(name.len()).map_err(|_| too_big("name"))?;
        let crc = crc32(data);
        let packed = deflate(data)?;
        let packed_len = u32::try_from(packed.len()).map_err(|_| too_big("file"))?;
        u32le(&mut out, 0x0403_4B50);
        u16le(&mut out, 20);
        u16le(&mut out, 0x0800);
        u16le(&mut out, DEFLATE);
        u16le(&mut out, DOS_TIME);
        u16le(&mut out, DOS_DATE);
        u32le(&mut out, crc);
        u32le(&mut out, packed_len);
        u32le(&mut out, len);
        u16le(&mut out, name_len);
        u16le(&mut out, 0);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&packed);
        u32le(&mut central, 0x0201_4B50);
        u16le(&mut central, 20);
        u16le(&mut central, 20);
        u16le(&mut central, 0x0800);
        u16le(&mut central, DEFLATE);
        u16le(&mut central, DOS_TIME);
        u16le(&mut central, DOS_DATE);
        u32le(&mut central, crc);
        u32le(&mut central, packed_len);
        u32le(&mut central, len);
        u16le(&mut central, name_len);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u16le(&mut central, 0);
        u32le(&mut central, 0);
        u32le(&mut central, offset);
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = u32::try_from(out.len()).map_err(|_| too_big("offset"))?;
    let cd_len = u32::try_from(central.len()).map_err(|_| too_big("directory"))?;
    let count = u16::try_from(files.len()).map_err(|_| too_big("entry count"))?;
    out.extend_from_slice(&central);
    u32le(&mut out, 0x0605_4B50);
    u16le(&mut out, 0);
    u16le(&mut out, 0);
    u16le(&mut out, count);
    u16le(&mut out, count);
    u32le(&mut out, cd_len);
    u32le(&mut out, cd_offset);
    u16le(&mut out, 0);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    fn le16(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_le_bytes([b[at], b[at + 1]]))
    }
    fn le32(b: &[u8], at: usize) -> usize {
        u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]) as usize
    }

    fn read_back(zip: &[u8]) -> Vec<(String, Vec<u8>)> {
        let eocd = zip.len() - 22;
        assert_eq!(le32(zip, eocd), 0x0605_4B50);
        let count = le16(zip, eocd + 10);
        let mut at = le32(zip, eocd + 16);
        let mut out = Vec::new();
        for _ in 0..count {
            assert_eq!(le32(zip, at), 0x0201_4B50);
            let (crc, packed) = (le32(zip, at + 16), le32(zip, at + 20));
            let len = le32(zip, at + 24);
            assert_eq!(le16(zip, at + 10), usize::from(DEFLATE));
            let (nlen, xlen, clen) = (le16(zip, at + 28), le16(zip, at + 30), le16(zip, at + 32));
            let local = le32(zip, at + 42);
            let name = String::from_utf8(zip[at + 46..at + 46 + nlen].to_vec()).unwrap();
            assert_eq!(le32(zip, local), 0x0403_4B50);
            let data_at = local + 30 + le16(zip, local + 26) + le16(zip, local + 28);
            let mut data = Vec::new();
            flate2::read::DeflateDecoder::new(&zip[data_at..data_at + packed])
                .read_to_end(&mut data)
                .unwrap();
            assert_eq!(data.len(), len, "{name}");
            assert_eq!(crc32(&data) as usize, crc, "{name}");
            out.push((name, data));
            at += 46 + nlen + xlen + clen;
        }
        out
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn a_zip_reads_back_and_is_reproducible() {
        let files: [(&str, &[u8]); 2] = [("a.dll", b"abc"), ("b.dll", b"")];
        let z = deflated_zip(&files).unwrap();
        assert_eq!(
            read_back(&z),
            vec![("a.dll".into(), b"abc".to_vec()), ("b.dll".into(), vec![])]
        );
        assert_eq!(z, deflated_zip(&files).unwrap());
    }

    #[test]
    fn dist_zip_contents() {
        let members = crate::plan::dll_zip_members();
        assert_eq!(members, ["blackops3patch.dll", "dsound.dll"]);
        let entries = crate::plan::zip_entries(|name, is_dll| match (name, is_dll) {
            ("LICENSE", false) => Ok(include_bytes!("../../LICENSE").to_vec()),
            ("NOTICE", false) => Ok(include_bytes!("../../NOTICE").to_vec()),
            ("THIRD-PARTY-NOTICES.txt", false) => {
                Ok(include_bytes!("../../THIRD-PARTY-NOTICES.txt").to_vec())
            }
            (n, true) => Ok(format!("{n}-bytes").into_bytes()),
            (n, false) => Err(format!("unexpected licence file {n}")),
        })
        .unwrap();
        let files: Vec<(&str, &[u8])> = entries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let z = deflated_zip(&files).unwrap();
        let back = read_back(&z);
        let names: Vec<&str> = back.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "blackops3patch.dll",
                "dsound.dll",
                "LICENSE",
                "NOTICE",
                "THIRD-PARTY-NOTICES.txt"
            ]
        );
        let url = include_str!("../../Cargo.toml")
            .lines()
            .find_map(|l| l.strip_prefix("repository = \""))
            .and_then(|l| l.split('"').next())
            .expect("workspace repository");
        let notice = String::from_utf8(back[3].1.clone()).unwrap();
        assert!(notice.contains(url), "NOTICE lacks {url}");
        assert!(String::from_utf8_lossy(&back[2].1).contains("GNU AFFERO GENERAL PUBLIC LICENSE"));
    }

    #[test]
    fn dist_zip_refuses_a_missing_or_empty_licence_file() {
        let missing = crate::plan::zip_entries(|n, d| {
            if n == "NOTICE" {
                Err("gone".into())
            } else {
                Ok(vec![d.into()])
            }
        });
        assert!(missing.is_err());
        let empty = crate::plan::zip_entries(|n, d| {
            Ok(if n == "LICENSE" {
                vec![]
            } else {
                vec![d.into()]
            })
        });
        assert!(empty.unwrap_err().contains("LICENSE"));
    }
}
