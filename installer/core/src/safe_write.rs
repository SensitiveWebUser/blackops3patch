// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub(crate) fn linked() -> io::Error {
    crate::ErrorCode::LinkedFile.io(io::ErrorKind::InvalidInput)
}

pub fn refuse_link(p: &Path) -> io::Result<()> {
    match crate::guard::not_found_ok(fs::symlink_metadata(p))? {
        None => Ok(()),
        Some(m) if m.file_type().is_symlink() => Err(linked()),
        Some(_) => refuse_link_os(p),
    }
}

#[cfg(not(windows))]
fn refuse_link_os(_p: &Path) -> io::Result<()> {
    Ok(())
}

/// Must check the open handle for any reparse point or hard link; `is_symlink` misses some.
#[cfg(windows)]
fn refuse_link_os(p: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = OpenOptions::new()
        .access_mode(0)
        .custom_flags(crate::win::OPEN_NO_FOLLOW)
        .open(p)?;
    refuse_linked_handle(&f)
}

#[cfg(windows)]
fn refuse_linked_handle(f: &File) -> io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    if f.metadata()?.file_attributes() & crate::win::ATTRIBUTE_REPARSE_POINT != 0
        || crate::win::link_count(f)? > 1
    {
        return Err(linked());
    }
    Ok(())
}

pub fn read(p: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    open_no_follow(p)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn read_capped(p: &Path, cap: u64) -> io::Result<(Vec<u8>, bool)> {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    open_no_follow(p)?
        .take(cap.saturating_add(1))
        .read_to_end(&mut bytes)?;
    let over = u64::try_from(bytes.len()).map_or(true, |n| n > cap);
    if over {
        bytes.truncate(usize::try_from(cap).unwrap_or(usize::MAX));
    }
    Ok((bytes, over))
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const O_NOFOLLOW: i32 = 0o100_000;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const O_NOFOLLOW: i32 = 0o400_000;
#[cfg(target_vendor = "apple")]
const O_NOFOLLOW: i32 = 0x100;

/// Refuses a link on the handle the caller reads from; must never check by name first.
#[cfg(unix)]
pub fn open_no_follow(p: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    match OpenOptions::new()
        .read(true)
        .custom_flags(O_NOFOLLOW)
        .open(p)
    {
        Ok(f) => Ok(f),
        Err(e) => match fs::symlink_metadata(p) {
            Ok(m) if m.file_type().is_symlink() => Err(linked()),
            _ => Err(e),
        },
    }
}

#[cfg(windows)]
pub fn open_no_follow(p: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(crate::win::OPEN_NO_FOLLOW)
        .open(p)?;
    refuse_linked_handle(&f)?;
    Ok(f)
}

fn temp_beside(dest: &Path) -> PathBuf {
    use std::hash::{BuildHasher, RandomState};
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let r = RandomState::new().hash_one(());
    dest.with_file_name(format!("{name}.{r:016x}.tmp"))
}

fn create_temp(tmp: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(tmp)
}

/// Readable by one account: the folder's owner when the file can be given to it, else the writer.
#[cfg(unix)]
fn create_private_temp(tmp: &Path) -> io::Result<File> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt, fchown};
    let f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(tmp)?;
    let folder = fs::metadata(tmp.parent().unwrap_or(Path::new(".")))?;
    if f.metadata()?.uid() != folder.uid() {
        let _ = fchown(&f, Some(folder.uid()), Some(folder.gid()));
    }
    Ok(f)
}

#[cfg(not(unix))]
fn create_private_temp(tmp: &Path) -> io::Result<File> {
    create_temp(tmp)
}

/// Replaces `dest` in one step, by a temp file and a rename. Never writes through a link.
pub fn replace(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_from(create_temp, dest, bytes)
}

pub fn replace_private(dest: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_from(create_private_temp, dest, bytes)
}

fn replace_from(
    create: fn(&Path) -> io::Result<File>,
    dest: &Path,
    bytes: &[u8],
) -> io::Result<()> {
    refuse_link(dest)?;
    let tmp = temp_beside(dest);
    let mut f = create(&tmp)?;
    let result = f
        .write_all(bytes)
        .and_then(|()| f.sync_all())
        .and_then(|()| {
            drop(f);
            rename_patiently(&tmp, dest)
        });
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Fails when `p` is a loaded DLL, or held by a program that does not let it be replaced, or a
/// link. A missing file or a folder is fine. Changes nothing, asks once.
#[cfg(windows)]
pub fn refuse_in_use(p: &Path) -> io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
        return Ok(());
    }
    let opened = OpenOptions::new()
        .access_mode(crate::win::WRITE_AND_DELETE)
        .custom_flags(crate::win::OPEN_NO_FOLLOW)
        .open(p);
    match crate::guard::not_found_ok(opened)? {
        Some(f) => refuse_linked_handle(&f),
        None => Ok(()),
    }
}

/// Fails only for a link. A file in use is fine.
#[cfg(not(windows))]
pub fn refuse_in_use(p: &Path) -> io::Result<()> {
    refuse_link(p)
}

pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    refuse_link(to)?;
    rename_patiently(from, to)
}

/// Retries while a program holds either file. One still held is reported as in use, not as access
/// denied.
fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    crate::guard::patiently(|| fs::rename(from, to)).map_err(|e| {
        let held = if to.exists() { to } else { from };
        if cfg!(windows) && e.raw_os_error() == Some(5) && held_by_another(held) {
            return io::Error::from_raw_os_error(32);
        }
        e
    })
}

fn held_by_another(p: &Path) -> bool {
    match OpenOptions::new().write(true).open(p) {
        Ok(_) => true,
        Err(e) => crate::guard::is_file_in_use(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use crate::test_support::tmpdir;

    #[test]
    fn replace_writes_and_leaves_no_temp_file() {
        let d = tmpdir("sw-plain");
        let p = d.join("a.conf");
        replace(&p, b"one").unwrap();
        replace(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
    }

    #[test]
    fn read_capped_says_when_the_file_held_more() {
        let d = tmpdir("sw-capped");
        let p = d.join("a");
        fs::write(&p, b"abcd").unwrap();
        assert_eq!(read_capped(&p, 4).unwrap(), (b"abcd".to_vec(), false));
        assert_eq!(read_capped(&p, 3).unwrap(), (b"abc".to_vec(), true));
        assert_eq!(read_capped(&p, 0).unwrap(), (Vec::new(), true));
        let e = read_capped(&d.join("missing"), 4).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn temp_names_differ_and_keep_the_sweep_shape() {
        let p = Path::new("/x/blackops3patch.conf");
        let (a, b) = (temp_beside(p), temp_beside(p));
        assert_ne!(a, b);
        let n = a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            n.starts_with("blackops3patch.conf.") && n.ends_with(".tmp"),
            "{n}"
        );
    }

    #[test]
    fn a_taken_temp_name_is_an_error_and_left_alone() {
        let d = tmpdir("sw-collide");
        let taken = d.join("a.conf.taken.tmp");
        fs::write(&taken, b"someone's").unwrap();
        let e = create_temp(&taken).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&taken).unwrap(), b"someone's");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_at_the_temp_name_is_taken_and_its_target_untouched() {
        let d = tmpdir("sw-temp-link");
        let target = d.join("target");
        fs::write(&target, b"precious").unwrap();
        let link = d.join("a.conf.link.tmp");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let e = create_temp(&link).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&target).unwrap(), b"precious");
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let nowhere = d.join("nowhere");
        let dangling = d.join("a.conf.dangling.tmp");
        std::os::unix::fs::symlink(&nowhere, &dangling).unwrap();
        let e = create_temp(&dangling).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert!(!nowhere.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_destination_is_refused_and_its_target_untouched() {
        let d = tmpdir("sw-link");
        let target = d.join("target.txt");
        fs::write(&target, b"precious").unwrap();
        let dest = d.join("blackops3patch.dll");
        std::os::unix::fs::symlink(&target, &dest).unwrap();

        let e = replace(&dest, b"payload").unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        let e = read(&dest).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        let e = rename(&d.join("missing"), &dest).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);

        assert_eq!(fs::read(&target).unwrap(), b"precious");
        assert!(
            fs::symlink_metadata(&dest)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_dir(&d).unwrap().count(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_refused_by_the_open_that_reads() {
        let d = tmpdir("sw-read-link");
        let target = d.join("secret");
        fs::write(&target, b"not yours").unwrap();
        let p = d.join("blackops3patch.conf");
        std::os::unix::fs::symlink(&target, &p).unwrap();
        let e = open_no_follow(&p).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        let r = read(&p);
        assert!(r.is_err(), "read returned {:?}", r.unwrap());
        fs::write(d.join("plain"), b"ok").unwrap();
        assert_eq!(read(&d.join("plain")).unwrap(), b"ok");
    }

    #[cfg(unix)]
    #[test]
    fn a_private_file_in_another_account_s_folder_stays_private() {
        use std::os::unix::fs::PermissionsExt;
        let dest = std::env::temp_dir().join(format!("bo3p-private-{}", std::process::id()));
        replace_private(&dest, b"secret").unwrap();
        let mode = fs::metadata(&dest).unwrap().permissions().mode() & 0o777;
        fs::remove_file(&dest).unwrap();
        assert_eq!(mode, 0o600);
    }

    #[cfg(windows)]
    #[test]
    fn a_hard_link_is_refused_and_the_other_name_untouched() {
        let d = tmpdir("sw-hard-link");
        let (victim, dest) = (d.join("victim"), d.join("blackops3patch.dll"));
        let new = d.join("new");
        fs::write(&victim, b"precious").unwrap();
        fs::write(&new, b"payload").unwrap();
        refuse_in_use(&victim).unwrap();
        fs::hard_link(&victim, &dest).unwrap();
        for refused in [
            replace(&dest, b"payload"),
            replace_private(&dest, b"payload"),
            rename(&new, &dest),
            read(&dest).map(drop),
            read_capped(&dest, 4).map(drop),
            refuse_link(&dest),
            refuse_in_use(&dest),
        ] {
            let e = refused.unwrap_err();
            assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        }
        assert_eq!(fs::read(&victim).unwrap(), b"precious");
        assert_eq!(fs::read(&dest).unwrap(), b"precious");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 3);
        fs::remove_file(&victim).unwrap();
        replace(&dest, b"payload").unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_a_reader_holds_is_reported_as_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        const READ: u32 = 1;
        const WRITE: u32 = 2;
        for share in [0, READ, READ | WRITE] {
            let d = tmpdir(&format!("sw-held-{share}"));
            let dest = d.join("a.conf");
            fs::write(&dest, b"old").unwrap();
            let reader = OpenOptions::new()
                .read(true)
                .share_mode(share)
                .open(&dest)
                .unwrap();
            let e = replace(&dest, b"new").unwrap_err();
            drop(reader);
            assert!(crate::guard::is_file_in_use(&e), "{share}: {e}");
            assert_eq!(fs::read(&dest).unwrap(), b"old");
            assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_is_refused_and_creates_nothing() {
        let d = tmpdir("sw-dangle");
        let target = d.join("nowhere");
        let dest = d.join("blackops3patch.conf");
        std::os::unix::fs::symlink(&target, &dest).unwrap();
        assert!(replace(&dest, b"x").is_err());
        assert!(!target.exists());
    }
}
