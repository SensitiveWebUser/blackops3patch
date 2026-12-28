// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::Answers;

const READ_CHUNK: usize = 64 * 1024;

pub fn hash_capped(r: &mut impl std::io::Read, cap: u64) -> Option<[u8; 32]> {
    let mut buf = vec![0u8; READ_CHUNK];
    let mut h = crate::sha256::Sha256::new();
    let mut total: u64 = 0;
    loop {
        let n = match r.read(&mut buf) {
            Ok(0) => return Some(h.finish()),
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        total = total.saturating_add(n as u64);
        if total > cap {
            return None;
        }
        h.update(buf.get(..n)?);
    }
}

pub const READ_CAP: u64 = 4 * 1024 * 1024;

/// A missing file is no answers; any other error, or a file past [`READ_CAP`], is returned so a
/// rewriter keeps what it had.
pub fn read_file(path: &std::path::Path) -> std::io::Result<Answers> {
    use std::io::Read as _;
    let mut file = match std::fs::File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Default::default()),
        r => r?,
    };
    let mut bytes = Vec::new();
    file.by_ref().take(READ_CAP).read_to_end(&mut bytes)?;
    if file.take(1).read_to_end(&mut Vec::new())? != 0 {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    Ok(Answers::parse(&bytes))
}

/// Temp file plus rename, so no reader sees half a file. The DLL and installer use different
/// suffixes so neither renames the other's half-written file.
pub fn write_file(path: &std::path::Path, a: &Answers, tmp_suffix: &str) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(tmp_suffix);
    let tmp = std::path::PathBuf::from(tmp);
    std::fs::write(&tmp, a.render())?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Answer, HASH_CAP, parse_hex};
    use super::*;
    use crate::sha256::sha256;

    const A: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const B: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn h(s: &str) -> [u8; 32] {
        parse_hex(s.as_bytes()).unwrap()
    }

    #[test]
    fn hash_capped_streams_and_stops_past_the_cap() {
        let data = vec![b'a'; 1000];
        assert_eq!(hash_capped(&mut &data[..], 1000), Some(sha256(&data)));
        assert_eq!(hash_capped(&mut &data[..], 999), None);
        assert_eq!(hash_capped(&mut &b""[..], 0), Some(sha256(b"")));

        struct Failing;
        impl std::io::Read for Failing {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("x"))
            }
        }
        assert_eq!(hash_capped(&mut Failing, HASH_CAP), None);

        struct Trickle<'a>(&'a [u8]);
        impl std::io::Read for Trickle<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                let Some((&b, rest)) = self.0.split_first() else {
                    return Ok(0);
                };
                buf[0] = b;
                self.0 = rest;
                Ok(1)
            }
        }
        assert_eq!(hash_capped(&mut Trickle(&data), 5000), Some(sha256(&data)));
        assert_eq!(HASH_CAP, 64 * 1024 * 1024);
    }

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("bo3p-modsanswers-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn read_file_treats_a_missing_file_as_no_answers() {
        let dir = temp_dir("missing");
        let a = read_file(&dir.join(crate::files::MODS_ANSWERS_FILE)).unwrap();
        assert_eq!(a, Answers::default());
        assert!(read_file(&dir).is_err());
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_an_error() {
        let dir = temp_dir("unopenable");
        let e = read_file(&dir.join("not\0a name")).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_interrupted_read_goes_on_and_a_failed_one_has_no_hash() {
        use std::io::{Error, ErrorKind, Read, Result};
        struct Reader(Vec<Result<&'static [u8]>>);
        impl Read for Reader {
            fn read(&mut self, out: &mut [u8]) -> Result<usize> {
                let part = self.0.pop().unwrap_or(Ok(b""))?;
                out[..part.len()].copy_from_slice(part);
                Ok(part.len())
            }
        }
        let hash = |kind| {
            let parts = vec![Ok(&b"def"[..]), Err(Error::from(kind)), Ok(&b"abc"[..])];
            hash_capped(&mut Reader(parts), HASH_CAP)
        };
        let whole = hash_capped(&mut &b"abcdef"[..], HASH_CAP);
        assert!(whole.is_some());
        assert_eq!(hash(ErrorKind::Interrupted), whole);
        assert_eq!(hash(ErrorKind::Other), None);
    }

    #[test]
    fn a_file_past_the_read_cap_is_an_error() {
        let dir = temp_dir("cap");
        let path = dir.join(crate::files::MODS_ANSWERS_FILE);
        let mut bytes = format!("sha256={A} allow name=x.dll\n").into_bytes();
        bytes.resize(usize::try_from(READ_CAP).unwrap(), b'\n');
        std::fs::write(&path, &bytes).unwrap();
        let whole = read_file(&path).unwrap();
        assert_eq!(whole.lookup(&h(A)), Some(Answer::Allow));

        bytes.push(b'\n');
        std::fs::write(&path, &bytes).unwrap();
        let e = read_file(&path).unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::FileTooLarge);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_file_then_read_file_round_trips_and_leaves_no_temp_file() {
        let dir = temp_dir("rt");
        let path = dir.join(crate::files::MODS_ANSWERS_FILE);
        let mut a = Answers::default();
        a.set(h(A), Answer::Allow, b"x.dll");
        write_file(&path, &a, ".dll.tmp").unwrap();
        assert_eq!(read_file(&path).unwrap(), a);
        a.set(h(B), Answer::Deny, b"y.dll");
        write_file(&path, &a, ".installer.tmp").unwrap();
        assert_eq!(read_file(&path).unwrap(), a);
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, [crate::files::MODS_ANSWERS_FILE]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
