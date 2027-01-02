// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::Path;

use contracts::files::{
    CONF_FILE, CRASH_LOG, CRASH_LOG_BEFORE, GAME_EXE, PATCH_DLL, PROXY_BACKUP, PROXY_DLL,
    PROXY_MARKER, data_dir, data_file,
};

use crate::error::ErrorCode;
use crate::gamebuild::{GameBuild, game_build};
use crate::guard::{
    ensure_data_dir, is_file_in_use, is_link, looks_like_game_dir, not_found_ok, patiently,
    remove_entry, require_game_dir,
};
use crate::payload::{Payload, digests, embedded_payload, verify_payload};
use crate::scan::contains;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wrapper {
    Missing,
    Ours,
    Linked,
    CutShort,
    Foreign,
}

fn wrapper_at(path: &Path) -> io::Result<Wrapper> {
    let Some(meta) = not_found_ok(fs::metadata(path))? else {
        return Ok(Wrapper::Missing);
    };
    if meta.is_dir() {
        return Ok(Wrapper::Foreign);
    }
    let Some(bytes) = not_found_ok(patiently(|| fs::read(path)))? else {
        return Ok(Wrapper::Missing);
    };
    Ok(if contains(&bytes, PROXY_MARKER) {
        Wrapper::Ours
    } else if is_cut_short(&bytes) {
        Wrapper::CutShort
    } else {
        Wrapper::Foreign
    })
}

pub(crate) fn is_our_dsound(path: &Path) -> io::Result<bool> {
    Ok(wrapper_at(path)? == Wrapper::Ours)
}

fn is_cut_short(bytes: &[u8]) -> bool {
    if bytes.iter().all(|b| *b == 0) {
        return true;
    }
    match pe::Pe::parse(bytes, pe::Layout::File) {
        Ok(image) => image.sections().iter().any(|s| {
            let end = u64::from(s.raw_offset).saturating_add(u64::from(s.raw_size));
            s.raw_offset != 0
                && s.raw_size != 0
                && u64::try_from(bytes.len()).is_ok_and(|len| end > len)
        }),
        Err(e) => e == pe::Error::Truncated,
    }
}

/// A cut-short file counts as ours only when a wrapper is already backed up.
fn is_ours_to_replace(dsound: Wrapper, backup: Wrapper) -> bool {
    match dsound {
        Wrapper::Missing | Wrapper::Ours => true,
        Wrapper::CutShort => matches!(backup, Wrapper::CutShort | Wrapper::Foreign),
        Wrapper::Foreign | Wrapper::Linked => false,
    }
}

fn remove_if_present(p: &Path) -> io::Result<()> {
    not_found_ok(patiently(|| fs::remove_file(p))).map(drop)
}

fn data_dir_is_link(dir: &Path) -> bool {
    is_link(&data_dir(dir))
}

fn backup_at(dir: &Path) -> io::Result<Wrapper> {
    let backup = data_file(dir, PROXY_BACKUP);
    match fs::symlink_metadata(&backup) {
        Ok(m) if m.file_type().is_symlink() || data_dir_is_link(dir) => Ok(Wrapper::Linked),
        Ok(_) => wrapper_at(&backup),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(Wrapper::Missing)
        }
        Err(e) => Err(e),
    }
}

fn free_backup_name(data: &Path, kind: &str) -> io::Result<String> {
    for n in 1..1000 {
        let name = if n == 1 {
            format!("{PROXY_BACKUP}.{kind}")
        } else {
            format!("{PROXY_BACKUP}.{kind}-{n}")
        };
        if not_found_ok(fs::symlink_metadata(data.join(&name)))?.is_none() {
            return Ok(name);
        }
    }
    Err(io::Error::from(io::ErrorKind::AlreadyExists))
}

fn is_set_aside(name: &OsStr) -> bool {
    name.to_str()
        .and_then(|n| n.strip_prefix(PROXY_BACKUP))
        .is_some_and(|rest| rest.starts_with('.'))
}

/// Removes the patch's folder, or all but the wrappers that are not ours to delete. A linked
/// folder is never listed: it is unlinked, or left alone when a backup is behind it.
fn remove_data_dir(dir: &Path, keep_backup: bool) -> io::Result<()> {
    let data = data_dir(dir);
    if data_dir_is_link(dir) || !data.is_dir() {
        return if keep_backup {
            Ok(())
        } else {
            remove_entry(&data)
        };
    }
    let mut kept = false;
    for entry in fs::read_dir(&data)? {
        let entry = entry?;
        let name = entry.file_name();
        if is_set_aside(&name) || (keep_backup && name == PROXY_BACKUP) {
            kept = true;
        } else {
            patiently(|| remove_entry(&entry.path()))?;
        }
    }
    if kept {
        Ok(())
    } else {
        patiently(|| remove_entry(&data))
    }
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct InstallReport {
    pub displaced_dsound: Option<String>,
    pub older_backup: Option<String>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct UninstallReport {
    pub restored_dsound: bool,
    pub foreign_dsound_left: bool,
    pub damaged_backup: Option<String>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct InstallState {
    pub dsound_installed: bool,
    pub patch_installed: bool,
    pub conf_exists: bool,
    pub conf_hidden_from_owner: bool,
    pub is_game_dir: bool,
    pub foreign_dsound: bool,
    pub game_build: Option<GameBuild>,
    pub patch_matches_payload: Option<bool>,
    pub dsound_matches_payload: Option<bool>,
}

pub fn install(dir: &Path, payload: Option<&Payload>) -> Result<InstallReport, ErrorCode> {
    let io_code = |e: io::Error| ErrorCode::from_install_io(&e);
    require_game_dir(dir).map_err(io_code)?;
    let payload = payload.ok_or(ErrorCode::EmbeddedPayloadMissing)?;
    verify_payload(payload)?;
    install_hijack(dir, payload).map_err(io_code)
}

pub(crate) fn install_hijack(dir: &Path, payload: &Payload) -> io::Result<InstallReport> {
    install_hijack_with(dir, payload, crate::safe_write::replace)
}

fn install_hijack_with(
    dir: &Path,
    payload: &Payload,
    write: fn(&Path, &[u8]) -> io::Result<()>,
) -> io::Result<InstallReport> {
    require_game_dir(dir)?;
    let mut report = InstallReport::default();

    let dsound = dir.join(PROXY_DLL);
    let patch = dir.join(PATCH_DLL);
    let found = wrapper_at(&dsound)?;
    let displaces = !is_ours_to_replace(found, backup_at(dir)?);
    patiently(|| {
        crate::safe_write::refuse_in_use(&patch)?;
        match crate::safe_write::refuse_in_use(&dsound) {
            Err(e) if displaces && !is_file_in_use(&e) => Ok(()),
            checked => checked,
        }
    })?;

    let data = ensure_data_dir(dir);
    let data = if displaces {
        let data = data?;
        if is_link(&dsound) || is_link(&data) {
            return Err(crate::safe_write::linked());
        }
        crate::safe_write::refuse_link(&data.join(PROXY_BACKUP))?;
        Some(data)
    } else {
        None
    };

    let previous = not_found_ok(patiently(|| crate::safe_write::read(&patch)));
    write(&patch, payload.patch_dll)?;
    let restore_patch = || {
        let _ = match &previous {
            Ok(None) if found == Wrapper::Ours => Ok(()),
            Ok(None) => remove_if_present(&patch),
            Ok(Some(bytes)) => write(&patch, bytes),
            Err(_) => Ok(()),
        };
    };
    if let Some(data) = &data {
        report.older_backup = displace(&dsound, data).inspect_err(|_| restore_patch())?;
        report.displaced_dsound = Some(PROXY_BACKUP.into());
    }
    if let Err(e) = write(&dsound, payload.proxy_dll) {
        restore_patch();
        if let Some(data) = &data {
            let _ = remove_if_present(&dsound);
            let _ = put_back(&dsound, data, report.older_backup.as_deref());
        }
        return Err(e);
    }
    tidy_logs(dir);
    Ok(report)
}

/// Keeps the crash log of an older version, and removes logs under names this version no longer
/// writes. Failures are ignored.
fn tidy_logs(dir: &Path) {
    let data = data_dir(dir);
    if is_link(&data) {
        return;
    }
    let _ = keep_crash_log(&data);
    for name in contracts::files::RETIRED_FILES {
        let _ = remove_if_present(&data.join(name));
    }
}

/// Moves an older version's crash log to the new name. It is removed when there is a crash log
/// already or when it is a link, and stays when it cannot be moved.
fn keep_crash_log(data: &Path) -> io::Result<()> {
    let (old, new) = (data.join(CRASH_LOG_BEFORE), data.join(CRASH_LOG));
    crate::safe_write::refuse_link(&new)?;
    match crate::safe_write::refuse_link(&old) {
        Err(e) if ErrorCode::from_io(&e) == ErrorCode::LinkedFile => {
            return remove_if_present(&old);
        }
        checked => checked?,
    }
    if not_found_ok(fs::symlink_metadata(&new))?.is_some() {
        remove_if_present(&old)
    } else if old.is_file() {
        crate::safe_write::rename(&old, &new)
    } else {
        Ok(())
    }
}

/// Moves `dsound` to the backup name. An earlier backup is overwritten only by the same bytes or
/// when it is our own loader; otherwise it is kept, under the returned name.
fn displace(dsound: &Path, data: &Path) -> io::Result<Option<String>> {
    let backup = data.join(PROXY_BACKUP);
    let worthless = match wrapper_at(&backup)? {
        Wrapper::Missing | Wrapper::Ours => true,
        _ => backup.is_file() && dsound.is_file() && fs::read(&backup)? == fs::read(dsound)?,
    };
    let older = if worthless {
        None
    } else {
        let name = free_backup_name(data, "older")?;
        crate::safe_write::rename(&backup, &data.join(&name))?;
        Some(name)
    };
    if let Err(e) = crate::safe_write::rename(dsound, &backup) {
        if let Some(name) = &older {
            let _ = crate::safe_write::rename(&data.join(name), &backup);
        }
        return Err(e);
    }
    Ok(older)
}

fn put_back(dsound: &Path, data: &Path, older: Option<&str>) -> io::Result<()> {
    let backup = data.join(PROXY_BACKUP);
    crate::safe_write::rename(&backup, dsound)?;
    match older {
        Some(name) => crate::safe_write::rename(&data.join(name), &backup),
        None => Ok(()),
    }
}

/// Removes everything install put there and restores a displaced wrapper. Idempotent.
pub fn uninstall_hijack(dir: &Path) -> io::Result<UninstallReport> {
    uninstall_hijack_with(dir, crate::safe_write::refuse_in_use)
}

fn uninstall_hijack_with(
    dir: &Path,
    check: fn(&Path) -> io::Result<()>,
) -> io::Result<UninstallReport> {
    require_game_dir(dir)?;
    let mut report = UninstallReport::default();
    let dsound = dir.join(PROXY_DLL);
    let patch = dir.join(PATCH_DLL);
    let data = data_dir(dir);
    let backup = data.join(PROXY_BACKUP);
    let backed_up = backup_at(dir)?;
    let dsound_is_ours = is_ours_to_replace(wrapper_at(&dsound)?, backed_up);
    if dsound_is_ours && backed_up == Wrapper::Linked {
        return Err(crate::safe_write::linked());
    }
    let mut touched = vec![&patch];
    if dsound_is_ours {
        touched.push(&dsound);
        if backed_up != Wrapper::Missing {
            touched.push(&backup);
        }
    }
    match patiently(|| touched.iter().try_for_each(|p| check(p))) {
        Err(e) if is_file_in_use(&e) => return Err(e),
        _ => {}
    }
    if dsound_is_ours {
        remove_if_present(&dsound)?;
        match backed_up {
            Wrapper::Foreign => {
                crate::safe_write::rename(&backup, &dsound)?;
                report.restored_dsound = true;
            }
            Wrapper::CutShort => {
                let name = free_backup_name(&data, "damaged")?;
                crate::safe_write::rename(&backup, &data.join(&name))?;
                report.damaged_backup = Some(name);
            }
            Wrapper::Missing | Wrapper::Ours | Wrapper::Linked => {}
        }
    } else {
        report.foreign_dsound_left = backed_up != Wrapper::Missing;
    }

    remove_if_present(&patch)?;
    remove_data_dir(dir, report.foreign_dsound_left)?;

    let prefixes = [format!("{PATCH_DLL}."), format!("{PROXY_DLL}.")];
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.ends_with(".tmp") && prefixes.iter().any(|p| name.starts_with(p.as_str())) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(report)
}

pub fn install_state(dir: &Path) -> InstallState {
    install_state_with(dir, embedded_payload())
}

fn matches_digest(bytes: Option<&io::Result<Vec<u8>>>, want: Option<&[u8; 32]>) -> Option<bool> {
    let (bytes, want) = (bytes?, want?);
    Some(
        bytes
            .as_ref()
            .is_ok_and(|b| contracts::sha256::sha256(b) == *want),
    )
}

fn read_file(path: &Path) -> Option<io::Result<Vec<u8>>> {
    path.is_file().then(|| patiently(|| fs::read(path)))
}

fn install_state_with(dir: &Path, payload: Option<&Payload>) -> InstallState {
    let want = payload.map(digests);
    let dsound = read_file(&dir.join(PROXY_DLL));
    let ours = matches!(&dsound, Some(Ok(b)) if contains(b, PROXY_MARKER));
    InstallState {
        dsound_installed: ours,
        foreign_dsound: matches!(&dsound, Some(Ok(_))) && !ours,
        patch_installed: dir.join(PATCH_DLL).is_file(),
        conf_exists: data_file(dir, CONF_FILE).is_file(),
        conf_hidden_from_owner: crate::config::conf_hidden_from_owner(dir),
        is_game_dir: looks_like_game_dir(dir),
        game_build: game_build(&dir.join(GAME_EXE)),
        patch_matches_payload: matches_digest(
            read_file(&dir.join(PATCH_DLL)).as_ref(),
            want.as_ref().map(|w| &w.patch),
        ),
        dsound_matches_payload: matches_digest(dsound.as_ref(), want.as_ref().map(|w| &w.proxy)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PatchConfig;
    use crate::mods::clear_mod_answers;
    #[cfg(windows)]
    use crate::test_support::held_briefly;
    use crate::test_support::{TempDir, names, payload, stub_game_dir, tmpdir};
    use contracts::files::{
        DATA_DIR, DEVDUMP_FILE, MODS_ANSWERS_FILE, RETIRED_FILES, TRACE_LOG, TRACE_LOG_ROTATED,
    };

    fn tmp(tag: &str) -> TempDir {
        stub_game_dir(&format!("inst-{tag}"))
    }

    #[test]
    fn install_state_reports_whether_our_files_match_the_payload() {
        let d = stub_game_dir("verify");
        let p = payload();
        assert_eq!(install_state_with(&d, Some(p)).patch_matches_payload, None);
        install_hijack(&d, p).unwrap();
        let s = install_state_with(&d, Some(p));
        assert_eq!(
            (s.patch_matches_payload, s.dsound_matches_payload),
            (Some(true), Some(true))
        );
        let mut b = fs::read(d.join(PATCH_DLL)).unwrap();
        b[100] ^= 1;
        fs::write(d.join(PATCH_DLL), b).unwrap();
        assert_eq!(
            install_state_with(&d, Some(p)).patch_matches_payload,
            Some(false)
        );
        assert_eq!(install_state_with(&d, None).patch_matches_payload, None);
        fs::write(d.join(PROXY_DLL), b"someone else's wrapper").unwrap();
        let s = install_state_with(&d, Some(p));
        assert!(s.foreign_dsound && !s.dsound_installed);
        assert_eq!(s.dsound_matches_payload, Some(false));
        fs::remove_file(d.join(PROXY_DLL)).unwrap();
        let s = install_state_with(&d, Some(p));
        assert!(!s.foreign_dsound && !s.dsound_installed);
        assert_eq!(s.dsound_matches_payload, None);
    }

    #[test]
    fn ownership_is_the_marker_never_the_bytes() {
        let d = tmp("own");
        let p = d.join(PROXY_DLL);
        let mut older = payload().proxy_dll.to_vec();
        older.extend_from_slice(b"\0\0padding from an older link\0\0");
        fs::write(&p, &older).unwrap();
        assert!(
            is_our_dsound(&p).unwrap(),
            "a rebuilt proxy must still be recognised as ours"
        );
        fs::write(&p, b"MZ...LoadLibraryA t7patch.dll ...").unwrap();
        assert!(!is_our_dsound(&p).unwrap());
        fs::write(
            &p,
            b"MZ\x90\x00...DSOAL dsound wrapper...DirectSoundCreate...",
        )
        .unwrap();
        assert!(!is_our_dsound(&p).unwrap());
        fs::write(&p, b"").unwrap();
        assert!(!is_our_dsound(&p).unwrap(), "an empty file is not ours");
        fs::remove_file(&p).unwrap();
        assert!(!is_our_dsound(&p).unwrap());
        fs::create_dir(&p).unwrap();
        assert!(!is_our_dsound(&p).unwrap());
    }

    #[test]
    fn a_clean_install_writes_both_dlls_under_their_contract_names_and_round_trips() {
        let d = tmp("clean");
        let report = install_hijack(&d, payload()).unwrap();
        assert_eq!(report, InstallReport::default());
        assert_eq!(
            names(&d),
            [GAME_EXE, DATA_DIR, PATCH_DLL, PROXY_DLL].map(String::from),
            "the two DLLs and the patch's folder, nothing else"
        );
        assert!(data_dir(&d).is_dir());
        assert_eq!(names(&data_dir(&d)), Vec::<String>::new());
        assert_eq!(fs::read(d.join(PATCH_DLL)).unwrap(), payload().patch_dll);
        assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), payload().proxy_dll);
        assert!(is_our_dsound(&d.join(PROXY_DLL)).unwrap());

        let state = install_state(&d);
        assert!(state.dsound_installed && state.patch_installed && state.is_game_dir);
        assert!(!state.foreign_dsound && !state.conf_exists);
        assert_eq!(state.game_build, None, "a stub exe has no build ids");

        assert_eq!(uninstall_hijack(&d).unwrap(), UninstallReport::default());
        assert_eq!(
            names(&d),
            vec![GAME_EXE.to_string()],
            "no stray backup from a clean run"
        );
    }

    #[test]
    fn every_writer_refuses_a_folder_without_the_game_exe() {
        let d = tmpdir("nogame");
        assert_eq!(install(&d, Some(payload())), Err(ErrorCode::NotAGameDir));
        let refused = |e| assert_eq!(ErrorCode::from_io(&e), ErrorCode::NotAGameDir);
        refused(install_hijack(&d, payload()).unwrap_err());
        refused(uninstall_hijack(&d).unwrap_err());
        assert!(PatchConfig::default().save(&d).is_err());
        assert!(clear_mod_answers(&d).is_err());
        assert!(crate::mods::clear_mod_answer(&d, &"0".repeat(64)).is_err());
        let s = d.to_str().unwrap();
        assert!(
            crate::relaunch_elevated(s, crate::ResumeAction::Install, false).is_err(),
            "no elevation without a game folder"
        );
        assert_eq!(names(&d), Vec::<String>::new(), "nothing written");
    }

    #[test]
    fn a_non_ascii_game_folder_is_a_game_folder() {
        let g = stub_game_dir("Spiele \u{2013} Black Ops \u{2162} \u{fc} \u{65e5}\u{672c}");
        assert!(require_game_dir(&g).is_ok());
        install(&g, Some(payload())).unwrap();
        PatchConfig::default().save(&g).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_unc_and_long_paths_are_game_folders() {
        let g = stub_game_dir("verbatim");
        let v = fs::canonicalize(&g).unwrap();
        assert!(v.as_os_str().to_string_lossy().starts_with(r"\\?\"));
        require_game_dir(&v).unwrap();
        PatchConfig::default().save(&v).unwrap();
        let mut slash = g.as_os_str().to_owned();
        slash.push(r"\");
        require_game_dir(Path::new(&slash)).unwrap();
        let top = stub_game_dir(&"x".repeat(120));
        let long = top.join("y".repeat(120)).join("z".repeat(40));
        fs::create_dir_all(&long).unwrap();
        fs::write(long.join(GAME_EXE), b"").unwrap();
        install(&long, Some(payload())).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn install_refuses_a_link_at_a_file_it_writes_and_leaves_the_target_alone() {
        use std::os::unix::fs::symlink;
        let ours = payload().proxy_dll;
        type Case<'a> = (&'a str, &'a [u8], Option<&'a [u8]>);
        let cases: [Case; 4] = [
            (PATCH_DLL, b"precious", None),
            (PROXY_DLL, ours, None),
            (PROXY_DLL, b"their wrapper", None),
            (PROXY_BACKUP, b"precious", Some(b"someone else's wrapper")),
        ];
        for (i, (at, target_bytes, foreign)) in cases.into_iter().enumerate() {
            let d = tmp(&format!("filelink{i}"));
            let victim = tmpdir(&format!("inst-victim{i}"));
            let target = victim.join("victim");
            fs::write(&target, target_bytes).unwrap();
            if let Some(f) = foreign {
                fs::write(d.join(PROXY_DLL), f).unwrap();
            }
            let at = if at == PROXY_BACKUP {
                fs::create_dir(data_dir(&d)).unwrap();
                data_file(&d, at)
            } else {
                d.join(at)
            };
            symlink(&target, &at).unwrap();
            let e = install_hijack(&d, payload()).unwrap_err();
            let shown = at.display();
            assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile, "{shown}");
            assert!(fs::symlink_metadata(&at).unwrap().file_type().is_symlink());
            assert_eq!(fs::read(&target).unwrap(), target_bytes, "{shown}");
            if at != d.join(PATCH_DLL) {
                assert!(!d.join(PATCH_DLL).exists(), "{shown}: nothing written");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn install_never_moves_a_wrapper_through_a_linked_patch_folder() {
        let d = tmp("in-link");
        let elsewhere = tmpdir("in-link-target");
        std::os::unix::fs::symlink(&elsewhere, data_dir(&d)).unwrap();
        fs::write(d.join(PROXY_DLL), b"their wrapper").unwrap();
        let e = install_hijack(&d, payload()).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), b"their wrapper");
        assert_eq!(names(&elsewhere), Vec::<String>::new());
        assert!(!d.join(PATCH_DLL).exists());

        fs::remove_file(d.join(PROXY_DLL)).unwrap();
        install_hijack(&d, payload()).unwrap();
    }

    #[test]
    fn a_foreign_dsound_is_displaced_not_destroyed_and_is_restored_on_uninstall() {
        let d = tmp("foreign");
        let theirs = b"NOT OUR DSOUND - somebody else's audio wrapper".to_vec();
        fs::write(d.join(PROXY_DLL), &theirs).unwrap();
        assert!(install_state(&d).foreign_dsound);

        let report = install_hijack(&d, payload()).unwrap();
        assert_eq!(report.displaced_dsound.as_deref(), Some(PROXY_BACKUP));
        assert_eq!(
            fs::read(data_file(&d, PROXY_BACKUP)).unwrap(),
            theirs,
            "verbatim, in the patch's folder"
        );
        assert!(!d.join(PROXY_BACKUP).exists());
        assert!(is_our_dsound(&d.join(PROXY_DLL)).unwrap());

        let un = uninstall_hijack(&d).unwrap();
        assert!(un.restored_dsound);
        assert_eq!(
            fs::read(d.join(PROXY_DLL)).unwrap(),
            theirs,
            "theirs must be put back"
        );
        assert!(!d.join(PATCH_DLL).exists());
        assert_eq!(names(&d), [GAME_EXE, PROXY_DLL].map(String::from));
    }

    fn fail_on(name: &'static str) -> fn(&Path, &[u8]) -> io::Result<()> {
        fn fail_patch(p: &Path, b: &[u8]) -> io::Result<()> {
            if p.ends_with(PATCH_DLL) {
                return Err(io::Error::from_raw_os_error(32));
            }
            crate::safe_write::replace(p, b)
        }
        fn fail_proxy(p: &Path, b: &[u8]) -> io::Result<()> {
            if p.ends_with(PROXY_DLL) {
                fs::write(p, b"half")?;
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            crate::safe_write::replace(p, b)
        }
        if name == PATCH_DLL {
            fail_patch
        } else {
            fail_proxy
        }
    }

    fn cut_short() -> Vec<u8> {
        let whole = payload().patch_dll;
        whole[..whole.len() - 1].to_vec()
    }

    #[test]
    fn an_interrupted_write_never_replaces_the_backup_and_is_cleared_away() {
        for (i, left) in [cut_short(), b"MZ".to_vec(), Vec::new(), vec![0; 4096]]
            .into_iter()
            .enumerate()
        {
            for uninstall_first in [false, true] {
                let d = tmp(&format!("interrupted{i}-{uninstall_first}"));
                fs::write(d.join(PROXY_DLL), b"their wrapper").unwrap();
                install_hijack(&d, payload()).unwrap();
                fs::write(d.join(PROXY_DLL), &left).unwrap();

                if !uninstall_first {
                    let report = install_hijack(&d, payload()).unwrap();
                    assert_eq!(report.displaced_dsound, None, "case {i}");
                    assert!(is_our_dsound(&d.join(PROXY_DLL)).unwrap());
                    assert_eq!(
                        fs::read(data_file(&d, PROXY_BACKUP)).unwrap(),
                        b"their wrapper",
                        "case {i}"
                    );
                }
                assert!(uninstall_hijack(&d).unwrap().restored_dsound, "case {i}");
                assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), b"their wrapper");
                assert_eq!(names(&d), [GAME_EXE, PROXY_DLL].map(String::from));
            }
        }
    }

    #[test]
    fn without_a_backup_a_cut_short_dsound_is_kept_like_any_other() {
        let d = tmp("cut-short-only");
        fs::write(d.join(PROXY_DLL), cut_short()).unwrap();
        let report = install_hijack(&d, payload()).unwrap();
        assert_eq!(report.displaced_dsound.as_deref(), Some(PROXY_BACKUP));
        assert_eq!(fs::read(data_file(&d, PROXY_BACKUP)).unwrap(), cut_short());
    }

    #[test]
    fn a_whole_foreign_dll_is_never_taken_for_an_interrupted_write() {
        let d = tmp("whole");
        let p = d.join(PROXY_DLL);
        let mut x86 = payload().patch_dll.to_vec();
        let nt = usize::try_from(pe::test_image::E_LFANEW).unwrap();
        x86[nt + 4..nt + 6].copy_from_slice(&0x14cu16.to_le_bytes());
        for whole in [payload().patch_dll.to_vec(), x86, b"not a DLL".to_vec()] {
            fs::write(&p, &whole).unwrap();
            assert_eq!(wrapper_at(&p).unwrap(), Wrapper::Foreign);
        }
        fs::remove_file(&p).unwrap();
        assert_eq!(wrapper_at(&p).unwrap(), Wrapper::Missing);
    }

    fn snapshot(d: &Path) -> Vec<(String, Vec<u8>)> {
        [d.to_path_buf(), data_dir(d)]
            .iter()
            .flat_map(|at| names(at).into_iter().map(|n| (at.join(&n), n)))
            .filter(|(p, _)| p.is_file())
            .map(|(p, n)| (n, fs::read(p).unwrap()))
            .collect()
    }

    fn installed_over_a_wrapper(tag: &str) -> TempDir {
        let d = tmp(tag);
        fs::write(d.join(PROXY_DLL), b"their wrapper").unwrap();
        install_hijack(&d, payload()).unwrap();
        fs::write(data_file(&d, CONF_FILE), b"networkpassword=pw\n").unwrap();
        d
    }

    #[test]
    fn uninstall_stops_only_for_a_dll_in_use() {
        fn in_use(p: &Path) -> io::Result<()> {
            if p.ends_with(PATCH_DLL) {
                return Err(io::Error::from_raw_os_error(32));
            }
            Ok(())
        }
        fn denied(_: &Path) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        }
        let d = installed_over_a_wrapper("un-in-use");
        let before = snapshot(&d);
        let r = uninstall_hijack_with(&d, in_use);
        if cfg!(windows) {
            assert_eq!(
                ErrorCode::from_install_io(&r.unwrap_err()),
                ErrorCode::GameIsRunning
            );
            assert_eq!(snapshot(&d), before, "nothing was removed");
        } else {
            assert!(r.is_ok());
        }

        let d = installed_over_a_wrapper("un-denied");
        assert!(uninstall_hijack_with(&d, denied).unwrap().restored_dsound);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "helper process"]
    fn hold_until_stdin_closes() {
        println!("holding");
        let _ = io::stdin().read_line(&mut String::new());
    }

    #[cfg(windows)]
    #[test]
    fn a_loaded_dll_blocks_install_and_uninstall_and_changes_nothing() {
        use std::io::BufRead;
        use std::process::{Command, Stdio};
        for held in [PATCH_DLL, PROXY_DLL] {
            let d = installed_over_a_wrapper(&format!("loaded-{held}"));
            let mut image = fs::read(std::env::current_exe().unwrap()).unwrap();
            image.extend_from_slice(PROXY_MARKER);
            fs::write(d.join(held), image).unwrap();
            let mut child = Command::new(d.join(held))
                .args(["--exact", "install::tests::hold_until_stdin_closes"])
                .args(["--ignored", "--nocapture"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut out = io::BufReader::new(child.stdout.take().unwrap()).lines();
            assert!(out.any(|l| l.unwrap().contains("holding")));

            let before = snapshot(&d);
            let running = ErrorCode::GameIsRunning;
            assert_eq!(
                ErrorCode::from_install_io(&uninstall_hijack(&d).unwrap_err()),
                running,
                "{held}"
            );
            assert_eq!(snapshot(&d), before, "{held}");
            assert_eq!(
                ErrorCode::from_install_io(&install_hijack(&d, payload()).unwrap_err()),
                running,
                "{held}"
            );
            assert_eq!(snapshot(&d), before, "{held}");

            drop(child.stdin.take());
            child.wait().unwrap();
            assert!(uninstall_hijack(&d).unwrap().restored_dsound, "{held}");
        }
    }

    #[test]
    fn a_failed_dll_write_leaves_the_foreign_dsound_in_place() {
        for at in [PATCH_DLL, PROXY_DLL] {
            let d = tmp(&format!("rollback-{at}"));
            let theirs = b"someone else's wrapper";
            fs::write(d.join(PROXY_DLL), theirs).unwrap();
            assert!(install_hijack_with(&d, payload(), fail_on(at)).is_err());
            assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), theirs, "{at}");
            assert!(!data_file(&d, PROXY_BACKUP).exists(), "{at}");
            assert!(!d.join(PATCH_DLL).exists(), "{at}");
            assert!(install_state(&d).foreign_dsound, "{at}");
        }
    }

    #[test]
    fn a_failed_loader_write_leaves_the_patch_as_it_was() {
        fn held_loader(p: &Path, b: &[u8]) -> io::Result<()> {
            if p.ends_with(PROXY_DLL) {
                return Err(io::Error::from_raw_os_error(32));
            }
            crate::safe_write::replace(p, b)
        }
        let d = tmp("half-update");
        install_hijack(&d, payload()).unwrap();
        fs::write(d.join(PATCH_DLL), b"the version before").unwrap();
        let before = snapshot(&d);
        assert!(install_hijack_with(&d, payload(), held_loader).is_err());
        assert_eq!(snapshot(&d), before, "update");

        let d = tmp("half-install");
        assert!(install_hijack_with(&d, payload(), held_loader).is_err());
        assert!(!d.join(PATCH_DLL).exists(), "first install");

        let d = tmp("half-repair");
        install_hijack(&d, payload()).unwrap();
        fs::remove_file(d.join(PATCH_DLL)).unwrap();
        assert!(install_hijack_with(&d, payload(), held_loader).is_err());
        assert_eq!(
            fs::read(d.join(PATCH_DLL)).unwrap(),
            payload().patch_dll,
            "repair"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_wrapper_that_cannot_be_moved_leaves_the_patch_as_it_was() {
        let d = tmp("cannot-move");
        fs::write(d.join(PATCH_DLL), b"the version before").unwrap();
        fs::write(d.join(PROXY_DLL), b"theirs").unwrap();
        fs::create_dir(data_dir(&d)).unwrap();
        let mode = |m| crate::test_support::set_mode(&data_dir(&d), m);
        let before = snapshot(&d);
        mode(0o555);
        if fs::write(data_dir(&d).join("probe"), b"").is_ok() {
            mode(0o755);
            eprintln!("skipped: this user can write a 0o555 folder (running as root)");
            return;
        }
        let result = install_hijack(&d, payload());
        mode(0o755);
        assert!(result.is_err());
        assert_eq!(snapshot(&d), before);
    }

    #[test]
    fn a_blocked_patch_folder_fails_only_an_install_that_must_back_up() {
        let d = tmp("blocked");
        fs::write(data_dir(&d), b"a file where the folder goes").unwrap();
        install_hijack(&d, payload()).unwrap();
        assert!(is_our_dsound(&d.join(PROXY_DLL)).unwrap());

        let d = tmp("blocked-foreign");
        fs::write(data_dir(&d), b"a file where the folder goes").unwrap();
        fs::write(d.join(PROXY_DLL), b"theirs").unwrap();
        assert!(install_hijack(&d, payload()).is_err());
        assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), b"theirs", "untouched");
    }

    #[test]
    fn a_new_foreign_dsound_sets_an_existing_backup_aside() {
        let d = tmp("backup-older");
        fs::create_dir(data_dir(&d)).unwrap();
        let older = format!("{PROXY_BACKUP}.older");
        fs::write(data_file(&d, PROXY_BACKUP), b"an older wrapper").unwrap();
        fs::write(d.join(PROXY_DLL), b"the wrapper in use now").unwrap();

        let report = install_hijack(&d, payload()).unwrap();
        assert_eq!(report.displaced_dsound.as_deref(), Some(PROXY_BACKUP));
        assert_eq!(report.older_backup.as_deref(), Some(older.as_str()));
        assert_eq!(
            fs::read(data_file(&d, PROXY_BACKUP)).unwrap(),
            b"the wrapper in use now"
        );
        assert!(is_our_dsound(&d.join(PROXY_DLL)).unwrap());

        assert!(uninstall_hijack(&d).unwrap().restored_dsound);
        assert_eq!(
            fs::read(d.join(PROXY_DLL)).unwrap(),
            b"the wrapper in use now"
        );
        assert_eq!(names(&data_dir(&d)), [older.as_str()].map(String::from));
        assert_eq!(
            fs::read(data_file(&d, &older)).unwrap(),
            b"an older wrapper"
        );
    }

    #[test]
    fn uninstall_leaves_a_foreign_dsound_and_its_backup_alone() {
        let d = tmp("leave");
        fs::write(d.join(PATCH_DLL), b"ours").unwrap();
        fs::write(d.join(PROXY_DLL), b"someone else's").unwrap();
        fs::create_dir(data_dir(&d)).unwrap();
        fs::write(data_file(&d, PROXY_BACKUP), b"an older someone else's").unwrap();
        fs::write(data_file(&d, CONF_FILE), b"networkpassword=secret\n").unwrap();
        fs::write(data_file(&d, TRACE_LOG), b"x").unwrap();

        let un = uninstall_hijack(&d).unwrap();
        assert!(un.foreign_dsound_left && !un.restored_dsound);
        assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), b"someone else's");
        assert_eq!(
            fs::read(data_file(&d, PROXY_BACKUP)).unwrap(),
            b"an older someone else's"
        );
        assert!(!d.join(PATCH_DLL).exists(), "ours still goes");
        assert_eq!(
            names(&data_dir(&d)),
            [PROXY_BACKUP].map(String::from),
            "the conf and the logs still go; the backup stays alone in the folder"
        );

        fs::remove_file(data_file(&d, PROXY_BACKUP)).unwrap();
        fs::write(data_file(&d, CRASH_LOG), b"x").unwrap();
        assert_eq!(
            uninstall_hijack(&d).unwrap(),
            UninstallReport::default(),
            "no word of a backup that is not there"
        );
        assert_eq!(names(&d), [GAME_EXE, PROXY_DLL].map(String::from));
    }

    #[test]
    fn an_install_removes_the_logs_of_older_versions_and_nothing_else() {
        let d = tmp("retired");
        fs::create_dir(data_dir(&d)).unwrap();
        for f in RETIRED_FILES
            .iter()
            .chain(&[CRASH_LOG_BEFORE, CONF_FILE, TRACE_LOG])
            .chain(&[CRASH_LOG, "mine.txt"])
        {
            fs::write(data_file(&d, f), b"x").unwrap();
        }
        install_hijack(&d, payload()).unwrap();
        let left = names(&data_dir(&d));
        let mut want = [CONF_FILE, TRACE_LOG, CRASH_LOG, "mine.txt"].map(String::from);
        want.sort();
        assert_eq!(left, want);
    }

    #[test]
    fn an_update_keeps_the_crash_log_of_an_older_version() {
        let d = tmp("crash-kept");
        let (old, new) = (data_file(&d, CRASH_LOG_BEFORE), data_file(&d, CRASH_LOG));
        fs::create_dir(data_dir(&d)).unwrap();
        fs::write(&old, b"before").unwrap();
        install_hijack(&d, payload()).unwrap();
        assert_eq!(names(&data_dir(&d)), [CRASH_LOG]);
        assert_eq!(fs::read(&new).unwrap(), b"before");

        fs::write(&old, b"older").unwrap();
        install_hijack(&d, payload()).unwrap();
        assert_eq!(names(&data_dir(&d)), [CRASH_LOG]);
        assert_eq!(fs::read(&new).unwrap(), b"before", "the new one is kept");

        fs::remove_file(&new).unwrap();
        fs::create_dir(&old).unwrap();
        install_hijack(&d, payload()).unwrap();
        assert!(old.is_dir() && !new.exists(), "a folder is no crash log");
    }

    #[test]
    fn a_linked_crash_log_is_never_moved_or_replaced() {
        let d = tmp("crash-link");
        let elsewhere = tmpdir("crash-link-target");
        let (old, new) = (data_file(&d, CRASH_LOG_BEFORE), data_file(&d, CRASH_LOG));
        let target = elsewhere.join("target");
        fs::write(&target, b"precious").unwrap();
        fs::create_dir(data_dir(&d)).unwrap();
        #[cfg(unix)]
        let link = |at| std::os::unix::fs::symlink(&target, at).unwrap();
        #[cfg(windows)]
        let link = |at| fs::hard_link(&target, at).unwrap();

        link(&old);
        install_hijack(&d, payload()).unwrap();
        assert!(names(&data_dir(&d)).is_empty(), "only the link went");

        link(&new);
        fs::write(&old, b"before").unwrap();
        install_hijack(&d, payload()).unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"before", "not lost");
        assert_eq!(fs::read(&new).unwrap(), b"precious");
        assert_eq!(fs::read(&target).unwrap(), b"precious");
    }

    #[test]
    fn uninstall_removes_everything_it_claims_to_including_scratch_files() {
        let d = tmp("un");
        install_hijack(&d, payload()).unwrap();
        for f in [
            CONF_FILE,
            MODS_ANSWERS_FILE,
            RETIRED_FILES[0],
            TRACE_LOG,
            TRACE_LOG_ROTATED,
            CRASH_LOG,
            DEVDUMP_FILE,
            "blackops3patch.threads",
            "blackops3patch.conf.4321.tmp",
            "blackops3patch-mods.conf.dll.tmp",
            "blackops3patch-mods.conf.installer.tmp",
        ] {
            fs::write(data_file(&d, f), b"x").unwrap();
        }
        fs::create_dir(data_file(&d, "nested")).unwrap();
        fs::write(data_file(&d, "nested").join("file"), b"x").unwrap();
        for f in ["blackops3patch.dll.4321.tmp", "dsound.dll.4321.tmp"] {
            fs::write(d.join(f), b"x").unwrap();
        }
        for f in [
            "dsound.dll.4321.bak",
            "t7patch.conf",
            "t7patch.dll",
            "t7patch.conf.4321.tmp",
        ] {
            fs::write(d.join(f), b"x").unwrap();
        }

        uninstall_hijack(&d).unwrap();
        assert_eq!(
            names(&d),
            vec![
                GAME_EXE.to_string(),
                "dsound.dll.4321.bak".to_string(),
                "t7patch.conf".to_string(),
                "t7patch.conf.4321.tmp".to_string(),
                "t7patch.dll".to_string(),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn uninstall_removes_a_linked_patch_folder_but_not_its_target() {
        let d = tmp("un-link");
        let elsewhere = tmpdir("un-link-target");
        fs::write(elsewhere.join(CONF_FILE), b"precious").unwrap();
        std::os::unix::fs::symlink(&elsewhere, data_dir(&d)).unwrap();
        uninstall_hijack(&d).unwrap();
        assert!(fs::symlink_metadata(data_dir(&d)).is_err());
        assert_eq!(fs::read(elsewhere.join(CONF_FILE)).unwrap(), b"precious");
    }

    #[cfg(unix)]
    #[test]
    fn uninstall_never_sweeps_or_reads_through_a_linked_patch_folder() {
        let d = tmp("un-link-keep");
        fs::write(d.join(PROXY_DLL), b"someone else's wrapper").unwrap();
        let elsewhere = tmpdir("un-link-keep-target");
        fs::write(elsewhere.join("system-file"), b"precious").unwrap();
        fs::write(elsewhere.join(PROXY_BACKUP), b"not ours to move").unwrap();
        std::os::unix::fs::symlink(&elsewhere, data_dir(&d)).unwrap();
        let report = uninstall_hijack(&d).unwrap();
        assert!(report.foreign_dsound_left);
        assert!(!report.restored_dsound);
        assert!(is_link(&data_dir(&d)), "a backup is behind it");
        assert_eq!(
            fs::read(elsewhere.join("system-file")).unwrap(),
            b"precious"
        );
        assert_eq!(
            fs::read(elsewhere.join(PROXY_BACKUP)).unwrap(),
            b"not ours to move"
        );
        assert_eq!(
            fs::read(d.join(PROXY_DLL)).unwrap(),
            b"someone else's wrapper"
        );

        let d = tmp("un-link-restore");
        fs::write(d.join(PROXY_DLL), PROXY_MARKER).unwrap();
        let elsewhere = tmpdir("un-link-restore-target");
        fs::write(elsewhere.join(PROXY_BACKUP), b"not ours to move").unwrap();
        std::os::unix::fs::symlink(&elsewhere, data_dir(&d)).unwrap();
        let e = uninstall_hijack(&d).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        assert!(d.join(PROXY_DLL).exists() && is_link(&data_dir(&d)));
        assert_eq!(
            fs::read(elsewhere.join(PROXY_BACKUP)).unwrap(),
            b"not ours to move"
        );
    }

    #[cfg(unix)]
    #[test]
    fn uninstall_never_restores_or_deletes_a_linked_backup() {
        use std::os::unix::fs::symlink;
        let elsewhere = tmpdir("un-backup-link-target");
        let target = elsewhere.join("wrapper");
        fs::write(&target, b"not ours to move").unwrap();

        let d = tmp("un-backup-link");
        fs::write(d.join(PROXY_DLL), PROXY_MARKER).unwrap();
        fs::create_dir(data_dir(&d)).unwrap();
        for to in [&target, &elsewhere.join("missing")] {
            let link = data_file(&d, PROXY_BACKUP);
            symlink(to, &link).unwrap();
            let e = uninstall_hijack(&d).unwrap_err();
            assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
            assert!(d.join(PROXY_DLL).exists() && is_link(&link));
            fs::remove_file(&link).unwrap();
        }
        uninstall_hijack(&d).unwrap();
        assert_eq!(names(&d), [GAME_EXE].map(String::from));

        let d = tmp("un-backup-link-foreign");
        fs::write(d.join(PROXY_DLL), b"someone else's wrapper").unwrap();
        fs::create_dir(data_dir(&d)).unwrap();
        symlink(&target, data_file(&d, PROXY_BACKUP)).unwrap();
        let report = uninstall_hijack(&d).unwrap();
        assert!(report.foreign_dsound_left && !report.restored_dsound);
        assert!(is_link(&data_file(&d, PROXY_BACKUP)));
        assert_eq!(fs::read(&target).unwrap(), b"not ours to move");
    }

    #[test]
    fn uninstall_is_idempotent_and_does_not_fail_on_a_clean_folder() {
        let d = tmp("un2");
        uninstall_hijack(&d).unwrap();
        uninstall_hijack(&d).unwrap();
        assert_eq!(names(&d), vec![GAME_EXE.to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn reinstall_replaces_the_dll_inode_instead_of_truncating_a_mapped_one() {
        use std::io::Read;
        use std::os::unix::fs::MetadataExt;
        let d = tmp("mapped");
        let old = b"an older blackops3patch.dll that the running game has mapped".to_vec();
        fs::write(d.join(PATCH_DLL), &old).unwrap();
        let mut held = fs::File::open(d.join(PATCH_DLL)).unwrap();
        let old_ino = fs::metadata(d.join(PATCH_DLL)).unwrap().ino();

        install_hijack(&d, payload()).unwrap();

        let mut seen = Vec::new();
        held.read_to_end(&mut seen).unwrap();
        assert_eq!(seen, old, "the in-use file was modified in place");
        assert_ne!(fs::metadata(d.join(PATCH_DLL)).unwrap().ino(), old_ino);
        assert_eq!(fs::read(d.join(PATCH_DLL)).unwrap(), payload().patch_dll);
        assert!(
            names(&d).iter().all(|n| !n.ends_with(".tmp")),
            "{:?}",
            names(&d)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_replace_cleans_up_its_temp_file_and_writes_the_loader_last() {
        let d = tmp("failrename");
        fs::create_dir_all(d.join(PATCH_DLL).join("blocker")).unwrap();
        assert!(install_hijack(&d, payload()).is_err());
        assert_eq!(names(&d), [GAME_EXE, DATA_DIR, PATCH_DLL].map(String::from));
    }

    #[test]
    fn install_verifies_the_payload_before_touching_the_folder() {
        let d = tmp("verify");
        fs::write(d.join(PROXY_DLL), b"theirs").unwrap();
        assert_eq!(install(&d, None), Err(ErrorCode::EmbeddedPayloadMissing));
        let bad = Payload {
            patch_dll: b"not a PE",
            proxy_dll: payload().proxy_dll,
        };
        assert_eq!(install(&d, Some(&bad)), Err(ErrorCode::PayloadUnreadable));
        assert_eq!(
            names(&d),
            vec![GAME_EXE.to_string(), PROXY_DLL.to_string()],
            "nothing written, nothing displaced"
        );

        let r = install(&d, Some(payload())).unwrap();
        assert_eq!(r.displaced_dsound.as_deref(), Some(PROXY_BACKUP));
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_wrapper_or_backup_stops_both_and_changes_nothing() {
        use crate::test_support::set_mode;
        for locked in [PROXY_DLL, PROXY_BACKUP] {
            let d = installed_over_a_wrapper(&format!("unreadable-{locked}"));
            let at = if locked == PROXY_DLL {
                d.join(PROXY_DLL)
            } else {
                data_file(&d, PROXY_BACKUP)
            };
            let before = snapshot(&d);
            set_mode(&at, 0o000);
            assert!(!install_state(&d).foreign_dsound, "{locked}");
            if fs::read(&at).is_ok() {
                return;
            }
            let installed = install_hijack(&d, payload());
            let removed = uninstall_hijack(&d);
            set_mode(&at, 0o644);
            assert_eq!(snapshot(&d), before, "{locked}");
            assert!(removed.is_err(), "{locked}");
            assert!(installed.is_err(), "{locked}");
        }
    }

    #[test]
    fn a_cut_short_wrapper_is_kept_under_another_name_and_never_restored() {
        let d = tmp("damaged");
        let damaged = format!("{PROXY_BACKUP}.damaged");
        fs::write(d.join(PROXY_DLL), cut_short()).unwrap();
        for name in [damaged.clone(), format!("{damaged}-2")] {
            install_hijack(&d, payload()).unwrap();
            let un = uninstall_hijack(&d).unwrap();
            assert!(!un.restored_dsound && !un.foreign_dsound_left);
            assert_eq!(un.damaged_backup.as_deref(), Some(name.as_str()));
            assert_eq!(names(&d), [GAME_EXE, DATA_DIR].map(String::from));
            assert_eq!(fs::read(data_file(&d, &name)).unwrap(), cut_short());
            fs::write(d.join(PROXY_DLL), cut_short()).unwrap();
        }
        assert_eq!(names(&data_dir(&d)).len(), 2, "neither is ever deleted");
    }

    #[test]
    fn a_backup_holding_our_own_loader_is_not_restored() {
        let d = installed_over_a_wrapper("ours-in-backup");
        fs::write(data_file(&d, PROXY_BACKUP), payload().proxy_dll).unwrap();
        assert_eq!(uninstall_hijack(&d).unwrap(), UninstallReport::default());
        assert_eq!(names(&d), [GAME_EXE].map(String::from));
    }

    #[cfg(unix)]
    #[test]
    fn a_second_uninstall_after_a_failed_one_does_not_mention_a_backup() {
        use crate::test_support::set_mode;
        let d = installed_over_a_wrapper("un-retry");
        let stuck = data_file(&d, "stuck");
        fs::create_dir(&stuck).unwrap();
        fs::write(stuck.join("file"), b"x").unwrap();
        set_mode(&stuck, 0o500);
        let first = uninstall_hijack(&d);
        if stuck.exists() {
            set_mode(&stuck, 0o700);
        }
        assert_eq!(fs::read(d.join(PROXY_DLL)).unwrap(), b"their wrapper");
        if first.is_err() {
            assert_eq!(uninstall_hijack(&d).unwrap(), UninstallReport::default());
        }
        assert_eq!(names(&d), [GAME_EXE, PROXY_DLL].map(String::from));
    }

    #[cfg(windows)]
    #[test]
    fn uninstall_waits_for_a_program_reading_a_log() {
        let d = installed_over_a_wrapper("un-log-held");
        let log = data_file(&d, CRASH_LOG);
        fs::write(&log, b"x").unwrap();
        let let_go = held_briefly(&log);
        assert!(uninstall_hijack(&d).unwrap().restored_dsound);
        let_go.join().unwrap();
        assert!(!data_dir(&d).exists());
    }

    #[cfg(windows)]
    #[test]
    fn the_state_waits_for_a_program_reading_a_dll() {
        let d = tmp("state-held");
        fs::write(d.join(PROXY_DLL), b"another wrapper").unwrap();
        let let_go = held_briefly(&d.join(PROXY_DLL));
        assert!(install_state(&d).foreign_dsound);
        let_go.join().unwrap();
        install_hijack(&d, payload()).unwrap();
        for held in [PROXY_DLL, PATCH_DLL] {
            let let_go = held_briefly(&d.join(held));
            let s = install_state_with(&d, Some(payload()));
            assert!(s.dsound_installed && !s.foreign_dsound);
            let matches = (s.patch_matches_payload, s.dsound_matches_payload);
            assert_eq!(matches, (Some(true), Some(true)), "{held}");
            let_go.join().unwrap();
        }
    }

    #[test]
    fn a_failed_loader_write_puts_both_wrappers_back() {
        let d = tmp("rollback-older");
        fs::create_dir(data_dir(&d)).unwrap();
        fs::write(data_file(&d, PROXY_BACKUP), b"an older wrapper").unwrap();
        fs::write(d.join(PROXY_DLL), b"the wrapper in use now").unwrap();
        assert!(install_hijack_with(&d, payload(), fail_on(PROXY_DLL)).is_err());
        assert_eq!(
            fs::read(d.join(PROXY_DLL)).unwrap(),
            b"the wrapper in use now"
        );
        assert_eq!(
            fs::read(data_file(&d, PROXY_BACKUP)).unwrap(),
            b"an older wrapper"
        );
        assert_eq!(names(&data_dir(&d)), [PROXY_BACKUP].map(String::from));
    }

    #[test]
    fn the_same_wrapper_moved_aside_twice_is_one_backup() {
        let d = installed_over_a_wrapper("same-twice");
        fs::write(d.join(PROXY_DLL), b"their wrapper").unwrap();
        assert_eq!(install_hijack(&d, payload()).unwrap().older_backup, None);
        assert_eq!(
            names(&data_dir(&d)),
            [CONF_FILE, PROXY_BACKUP].map(String::from)
        );
    }

    #[test]
    fn a_section_without_file_bytes_is_not_cut_short() {
        let mut bss = payload().patch_dll.to_vec();
        let at = bss.windows(5).position(|w| w == b".bss\0").unwrap();
        bss[at + 16..at + 20].copy_from_slice(&0x0010_0000u32.to_le_bytes());
        assert_eq!(bss[at + 20..at + 24], [0; 4]);
        assert!(!is_cut_short(&bss));
        bss[at + 16..at + 20].fill(0);
        bss[at + 20..at + 24].copy_from_slice(&0x0010_0000u32.to_le_bytes());
        assert!(!is_cut_short(&bss));
    }

    #[cfg(windows)]
    #[test]
    fn a_reader_holding_a_dll_is_waited_for_then_reported_as_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        const READ: u32 = 1;
        const WRITE: u32 = 2;
        const DELETE: u32 = 4;
        let hold = |p: &Path, share: u32| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(share)
                .open(p)
                .unwrap()
        };
        let running = ErrorCode::GameIsRunning;
        for held in [PATCH_DLL, PROXY_DLL] {
            for share in [0, READ, READ | WRITE, READ | WRITE | DELETE] {
                let d = installed_over_a_wrapper(&format!("reader-{held}-{share}"));
                fs::write(d.join(PATCH_DLL), b"an older build").unwrap();
                let before = snapshot(&d);
                let reader = hold(&d.join(held), share);
                let results = [
                    install_hijack(&d, payload()).map(drop),
                    uninstall_hijack(&d).map(drop),
                ];
                drop(reader);
                if share & DELETE != 0 {
                    for r in results.iter().filter_map(|r| r.as_ref().err()) {
                        assert_eq!(ErrorCode::from_install_io(r), running, "{held} {share}");
                    }
                    continue;
                }
                for r in &results {
                    assert_eq!(
                        ErrorCode::from_install_io(r.as_ref().unwrap_err()),
                        running,
                        "{held} {share}"
                    );
                }
                assert_eq!(snapshot(&d), before, "{held} {share}");

                let reader = hold(&d.join(held), share);
                let let_go = std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    drop(reader);
                });
                install_hijack(&d, payload()).unwrap();
                let_go.join().unwrap();
                assert!(uninstall_hijack(&d).unwrap().restored_dsound);
            }
        }
    }
}
