// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::io;
use std::path::Path;

use contracts::files::{MODS_ANSWERS_FILE, data_file};
use contracts::mods_answers::{self, Answers};

use crate::error::ErrorCode;
use crate::guard::{ensure_data_dir, not_found_ok, require_game_dir};
use crate::safe_write;

fn read_answers(path: &Path) -> io::Result<(Answers, bool)> {
    let read = not_found_ok(safe_write::read_capped(path, mods_answers::READ_CAP))?;
    Ok(read.map_or_else(Default::default, |(bytes, over)| {
        (Answers::parse(&bytes), over)
    }))
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, Clone, Debug, PartialEq, Eq)]
pub struct ModAnswer {
    pub sha256: String,
    pub answer: &'static str,
    pub name: String,
}

pub fn list_mod_answers(dir: &Path) -> io::Result<Vec<ModAnswer>> {
    require_game_dir(dir)?;
    let (a, _) = read_answers(&data_file(dir, MODS_ANSWERS_FILE))?;
    Ok(a.entries()
        .iter()
        .map(|e| ModAnswer {
            sha256: mods_answers::hex(&e.sha256),
            answer: e.answer.as_str(),
            name: String::from_utf8_lossy(&e.name).into_owned(),
        })
        .collect())
}

/// False, file untouched, when there was no such answer. A file past the read cap is refused.
pub fn clear_mod_answer(dir: &Path, sha256: &str) -> io::Result<bool> {
    require_game_dir(dir)?;
    let Some(h) = mods_answers::parse_hex(sha256.as_bytes()) else {
        return Err(ErrorCode::InvalidHash.io(io::ErrorKind::InvalidInput));
    };
    let path = data_file(dir, MODS_ANSWERS_FILE);
    let (mut a, over) = read_answers(&path)?;
    if over {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    if !a.remove(&h) {
        return Ok(false);
    }
    let data = ensure_data_dir(dir)?;
    safe_write::replace(&data.join(MODS_ANSWERS_FILE), &a.render())?;
    Ok(true)
}

pub fn clear_mod_answers(dir: &Path) -> io::Result<()> {
    require_game_dir(dir)?;
    let path = data_file(dir, MODS_ANSWERS_FILE);
    safe_write::refuse_link(&path)?;
    if !path.exists() {
        return Ok(());
    }
    let data = ensure_data_dir(dir)?;
    safe_write::replace(&data.join(MODS_ANSWERS_FILE), &Answers::default().render())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ErrorCode;
    use crate::test_support::{TempDir, data_path, stub_game_dir};
    use std::fs;

    const A: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    const B: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

    fn tmp(tag: &str) -> TempDir {
        stub_game_dir(&format!("mods-{tag}"))
    }

    fn fixture(d: &Path) {
        fs::write(
            data_path(d, MODS_ANSWERS_FILE),
            format!(
                "# header\r\nsha256={A} allow name=T7Overcharged.dll\r\nsha256={B} deny name=b\u{e9}.dll\nnot an answer\n"
            ),
        )
        .unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn clears_never_write_through_a_link() {
        use crate::test_support::tmpdir;
        use std::os::unix::fs::symlink;
        let victim = tmpdir("mods-victim");
        let target = victim.join("v");
        let precious = format!("sha256={A} allow name=x.dll\n");

        let d = tmp("link");
        fs::write(&target, &precious).unwrap();
        symlink(&target, data_path(&d, MODS_ANSWERS_FILE)).unwrap();
        let e = clear_mod_answers(&d).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        let e = clear_mod_answer(&d, A).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        assert_eq!(fs::read_to_string(&target).unwrap(), precious);
    }

    #[cfg(unix)]
    #[test]
    fn list_never_reads_through_a_link() {
        let d = tmp("list-link");
        let target = d.join("elsewhere");
        fs::write(&target, format!("sha256={A} allow name=x.dll\n")).unwrap();
        std::os::unix::fs::symlink(&target, data_path(&d, MODS_ANSWERS_FILE)).unwrap();
        let e = list_mod_answers(&d).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
    }

    #[test]
    fn list_refuses_a_folder_that_is_not_the_game() {
        let d = crate::test_support::tmpdir("mods-not-game");
        fixture(&d);
        let e = list_mod_answers(&d).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::NotAGameDir);
    }

    #[test]
    fn list_reads_the_dll_s_file() {
        let d = tmp("list");
        assert_eq!(list_mod_answers(&d).unwrap(), []);
        fixture(&d);
        assert_eq!(
            list_mod_answers(&d).unwrap(),
            [
                ModAnswer {
                    sha256: A.into(),
                    answer: "allow",
                    name: "T7Overcharged.dll".into(),
                },
                ModAnswer {
                    sha256: B.into(),
                    answer: "deny",
                    name: "b\u{e9}.dll".into(),
                },
            ]
        );
    }

    #[test]
    fn clear_one_forgets_only_that_answer() {
        let d = tmp("one");
        fixture(&d);
        assert!(clear_mod_answer(&d, &A.to_uppercase()).unwrap());
        let left = list_mod_answers(&d).unwrap();
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].sha256, B);
        assert!(!clear_mod_answer(&d, A).unwrap());
        let e = clear_mod_answer(&d, "abc").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::InvalidHash);
        let a = mods_answers::read_file(&data_path(&d, MODS_ANSWERS_FILE)).unwrap();
        assert_eq!(a.entries().len(), 1);
        assert_eq!(a.bad_lines(), 0, "the rewrite drops the bad line");
    }

    #[test]
    fn clear_one_refuses_a_file_past_the_read_cap() {
        let d = tmp("oversized");
        fixture(&d);
        let path = data_path(&d, MODS_ANSWERS_FILE);
        let mut bytes = fs::read(&path).unwrap();
        let len = usize::try_from(mods_answers::READ_CAP).unwrap();
        bytes.resize(len, b'\n');
        bytes.extend_from_slice(format!("sha256={B} allow name=late.dll\n").as_bytes());
        fs::write(&path, &bytes).unwrap();
        let e = clear_mod_answer(&d, A).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::FileTooLarge);
        assert_eq!(fs::read(&path).unwrap(), bytes, "untouched");
        assert_eq!(list_mod_answers(&d).unwrap().len(), 2);
    }

    #[test]
    fn clear_one_without_a_file_is_nothing_to_clear() {
        let d = tmp("none");
        assert!(!clear_mod_answer(&d, A).unwrap());
        assert!(!data_path(&d, MODS_ANSWERS_FILE).exists());
    }

    #[test]
    fn clear_all_leaves_an_empty_file_or_none() {
        let d = tmp("all");
        clear_mod_answers(&d).unwrap();
        assert!(!data_path(&d, MODS_ANSWERS_FILE).exists());
        fixture(&d);
        clear_mod_answers(&d).unwrap();
        assert_eq!(list_mod_answers(&d).unwrap(), []);
        let text = fs::read_to_string(data_path(&d, MODS_ANSWERS_FILE)).unwrap();
        assert!(text.starts_with('#'));
    }
}
