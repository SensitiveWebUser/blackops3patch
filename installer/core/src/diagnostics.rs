// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use contracts::files::{CRASH_LOG, PROXY_LOG, TRACE_LOG, data_file};

use crate::error::ErrorCode;
use crate::guard::require_game_dir;

pub const INSTALLER_ERROR_LOG: &str = "blackops3patch-installer-error.log";

pub const TAIL_BYTES: u64 = 32 * 1024;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Deserialize, serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenTarget {
    GameFolder,
    TraceLog,
    CrashLog,
    DsoundLog,
    InstallerLog,
}

pub fn resolve(target: OpenTarget, dir: Option<&Path>, exe_dir: &Path) -> io::Result<PathBuf> {
    let game_dir = || -> io::Result<&Path> {
        let dir =
            dir.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, crate::guard::NotAGameDir))?;
        require_game_dir(dir)?;
        Ok(dir)
    };
    Ok(match target {
        OpenTarget::InstallerLog => exe_dir.join(INSTALLER_ERROR_LOG),
        OpenTarget::GameFolder => game_dir()?.to_path_buf(),
        OpenTarget::TraceLog => data_file(game_dir()?, TRACE_LOG),
        OpenTarget::CrashLog => data_file(game_dir()?, CRASH_LOG),
        OpenTarget::DsoundLog => data_file(game_dir()?, PROXY_LOG),
    })
}

pub fn read_log(
    target: OpenTarget,
    dir: Option<&Path>,
    exe_dir: &Path,
) -> Result<String, ErrorCode> {
    if target == OpenTarget::GameFolder {
        return Err(ErrorCode::NotALog);
    }
    let path = resolve(target, dir, exe_dir).map_err(|e| ErrorCode::from_io(&e))?;
    read_tail(&path, TAIL_BYTES).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => ErrorCode::LogMissing,
        _ => ErrorCode::from_io(&e),
    })
}

pub fn read_tail(path: &Path, max: u64) -> io::Result<String> {
    let mut file = crate::safe_write::open_no_follow(path)?;
    let start = file.metadata()?.len().saturating_sub(max);
    file.seek(SeekFrom::Start(start))?;
    let mut buf = Vec::new();
    file.take(max).read_to_end(&mut buf)?;
    let mut from = 0;
    if start > 0 {
        let body = buf.get(..buf.len().saturating_sub(1)).unwrap_or_default();
        from = match body.iter().position(|&b| b == b'\n') {
            Some(i) => i + 1,
            None => buf
                .iter()
                .take_while(|&&b| b & 0b1100_0000 == 0b1000_0000)
                .count(),
        };
    }
    Ok(String::from_utf8_lossy(buf.get(from..).unwrap_or_default()).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{stub_game_dir, tmpdir};
    use contracts::files::DATA_DIR;
    use std::fs;

    #[test]
    fn resolve_maps_each_target_to_one_fixed_file() {
        let g = stub_game_dir("diag");
        let exe = tmpdir("exe");
        assert_eq!(
            resolve(OpenTarget::TraceLog, Some(&*g), &exe).unwrap(),
            g.join(DATA_DIR).join(TRACE_LOG)
        );
        assert_eq!(
            resolve(OpenTarget::CrashLog, Some(&*g), &exe).unwrap(),
            g.join(DATA_DIR).join(CRASH_LOG)
        );
        assert_eq!(
            resolve(OpenTarget::DsoundLog, Some(&*g), &exe).unwrap(),
            g.join(DATA_DIR).join(PROXY_LOG)
        );
        assert_eq!(
            resolve(OpenTarget::GameFolder, Some(&*g), &exe).unwrap(),
            *g
        );
        assert_eq!(
            resolve(OpenTarget::InstallerLog, None, &exe).unwrap(),
            exe.join(INSTALLER_ERROR_LOG)
        );
        assert!(resolve(OpenTarget::TraceLog, Some(&*tmpdir("plain")), &exe).is_err());
        assert!(resolve(OpenTarget::TraceLog, None, &exe).is_err());
    }

    #[test]
    fn resolve_refusal_is_not_a_game_dir() {
        let exe = tmpdir("exe-refuse");
        let e = resolve(OpenTarget::GameFolder, Some(&*tmpdir("plain2")), &exe).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::NotAGameDir);
        let e = resolve(OpenTarget::CrashLog, None, &exe).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::NotAGameDir);
    }

    #[test]
    fn read_tail_returns_whole_lines_from_the_end() {
        let d = tmpdir("tail1");
        let f = d.join("log");
        fs::write(
            &f,
            (0..10_000)
                .map(|i| format!("line {i}\n"))
                .collect::<String>(),
        )
        .unwrap();
        let t = read_tail(&f, 1024).unwrap();
        assert!(t.len() <= 1024 && t.starts_with("line ") && t.ends_with("line 9999\n"));
        fs::write(&f, b"ok\n\xff\n").unwrap();
        assert_eq!(read_tail(&f, 1024).unwrap(), "ok\n\u{fffd}\n");
    }

    #[test]
    fn read_tail_is_bounded_on_a_16_mib_log_and_a_log_without_newlines() {
        let d = tmpdir("tail2");
        let f = d.join("log");
        fs::write(&f, vec![b'x'; 16 * 1024 * 1024 + 7]).unwrap();
        let t = read_tail(&f, TAIL_BYTES).unwrap();
        assert!(
            t.len() as u64 <= TAIL_BYTES,
            "never more than the cap, even with no line break to cut at"
        );
        assert!(!t.is_empty());
    }

    #[test]
    fn read_tail_never_starts_mid_character() {
        let d = tmpdir("tail3");
        let f = d.join("log");
        fs::write(&f, "é".repeat(600)).unwrap();
        let t = read_tail(&f, 101).unwrap();
        assert!(!t.contains('\u{fffd}') && t.len() <= 101 && !t.is_empty());
        fs::write(&f, b"").unwrap();
        assert_eq!(read_tail(&f, 1024).unwrap(), "");
    }

    #[test]
    fn read_tail_of_a_missing_log_is_not_found() {
        let d = tmpdir("tail4");
        let e = read_tail(&d.join("nope"), 1024).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[cfg(unix)]
    #[test]
    fn read_tail_refuses_a_symlinked_log() {
        let d = tmpdir("tail-link");
        let target = d.join("secret");
        fs::write(&target, b"not yours\n").unwrap();
        let log = d.join("trace.log");
        std::os::unix::fs::symlink(&target, &log).unwrap();
        let e = read_tail(&log, 1024).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::LinkedFile);
    }

    #[test]
    fn resolve_keeps_a_non_ascii_folder_exactly() {
        let exe = tmpdir("exe-uni");
        let g = stub_game_dir("Zoë – Black Ops Ⅲ");
        assert_eq!(
            resolve(OpenTarget::GameFolder, Some(&*g), &exe).unwrap(),
            *g
        );
    }

    #[test]
    fn read_log_names_each_refusal() {
        let g = stub_game_dir("read-log");
        let exe = tmpdir("exe-read-log");
        assert_eq!(
            read_log(OpenTarget::GameFolder, Some(&*g), &exe),
            Err(ErrorCode::NotALog)
        );
        assert_eq!(
            read_log(OpenTarget::TraceLog, Some(&*g), &exe),
            Err(ErrorCode::LogMissing)
        );
        assert_eq!(
            read_log(OpenTarget::InstallerLog, None, &exe),
            Err(ErrorCode::LogMissing)
        );
        assert_eq!(
            read_log(OpenTarget::TraceLog, None, &exe),
            Err(ErrorCode::NotAGameDir)
        );
        assert_eq!(
            read_log(OpenTarget::CrashLog, Some(&*tmpdir("read-log-plain")), &exe),
            Err(ErrorCode::NotAGameDir)
        );
        fs::create_dir(g.join(DATA_DIR)).unwrap();
        fs::write(data_file(&g, TRACE_LOG), "a\nb\n").unwrap();
        assert_eq!(
            read_log(OpenTarget::TraceLog, Some(&*g), &exe).as_deref(),
            Ok("a\nb\n")
        );
    }
}
