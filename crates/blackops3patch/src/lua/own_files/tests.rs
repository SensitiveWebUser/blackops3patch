// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::*;
use proptest::prelude::*;
use std::collections::HashMap;

const GAME: &str = r"C:\Games\Bo3";

struct FakeDisk {
    files: HashMap<String, (u64, u32, String)>,
    dangling: Vec<String>,
}

impl FakeDisk {
    fn new() -> Self {
        let mut d = FakeDisk {
            files: HashMap::new(),
            dangling: vec![r"c:\games\bo3\mods\dangling".into()],
        };
        for (i, p) in [
            r"C:\",
            r"C:\Games",
            GAME,
            r"C:\Games\Bo3\BlackOps3.exe",
            r"C:\Games\Bo3\blackops3patch.dll",
            r"C:\Games\Bo3\dsound.dll",
            r"C:\Games\Bo3\dsound.dll.before-blackops3patch",
            r"C:\Games\Bo3\mods",
            r"C:\Games\Bo3\mods\save.txt",
            r"C:\Games\Bo3\blackops3patch",
            r"C:\Games\Bo3\blackops3patch\blackops3patch.conf",
            r"C:\Games\Bo3\blackops3patch\blackops3patch.conf.12.tmp",
            r"C:\Games\Bo3\blackops3patch\blackops3patch-mods.conf",
            r"C:\Games\Bo3\blackops3patch\crash.log",
            r"C:\Games\Bo3\blackops3patch\old",
            r"C:\Games\Bo3\blackops3patch\old\x.log",
            r"C:\Other",
        ]
        .iter()
        .enumerate()
        {
            d.add(p, i as u64 + 1, 1, p);
        }
        d
    }

    fn add(&mut self, path: &str, index: u64, links: u32, real: &str) {
        let real = format!(r"\\?\{real}");
        self.files
            .insert(path.to_lowercase(), (index, links, real.clone()));
        self.files
            .insert(real.to_lowercase(), (index, links, real.clone()));
    }

    fn alias(&mut self, path: &str, real: &str) {
        let f = self.files[&real.to_lowercase()].clone();
        self.files.insert(path.to_lowercase(), f);
    }

    fn hard_link(&mut self, path: &str, real: &str) {
        let index = self.files[&real.to_lowercase()].0;
        self.add(real, index, 2, real);
        self.add(path, index, 2, path);
    }
}

impl Disk for FakeDisk {
    fn find(&self, path: &str) -> Option<Found> {
        let full = self.full(path)?.to_lowercase();
        let key = if full.ends_with(r":\") {
            full
        } else {
            full.trim_end_matches('\\').to_owned()
        };
        let (index, links, path) = self.files.get(&key)?.clone();
        Some(Found {
            id: FileId { volume: 7, index },
            links,
            path,
        })
    }
    fn exists_unfollowed(&self, path: &str) -> bool {
        let full = self.full(path).unwrap_or_default().to_lowercase();
        self.dangling.contains(&full) || self.find(path).is_some()
    }
    fn full(&self, path: &str) -> Option<String> {
        if path.starts_with(r"\\") {
            return Some(path.to_owned());
        }
        let p = path.replace('/', "\\");
        let joined = if p.get(1..3) == Some(r":\") {
            p
        } else {
            format!(r"{GAME}\{p}")
        };
        let mut out: Vec<&str> = Vec::new();
        for part in joined.split('\\') {
            match part {
                "" | "." => {}
                ".." => {
                    if out.len() > 1 {
                        out.pop();
                    }
                }
                _ => out.push(part.trim_end_matches(['.', ' '])),
            }
        }
        let mut s = out.join("\\");
        if out.len() == 1 {
            s.push('\\');
        }
        Some(s)
    }
    fn files_in(&self, dir: &str) -> Vec<String> {
        let dir = format!("{}\\", dir.to_lowercase());
        self.files
            .keys()
            .filter(|k| {
                k.strip_prefix(&dir)
                    .is_some_and(|rest| !rest.contains('\\'))
            })
            .cloned()
            .collect()
    }
}

fn at(d: &FakeDisk, path: &str, access: Access) -> Option<OwnFilesClass> {
    judge(d, GAME, Some(path), Some(access))
}

const CHANGES: [Access; 3] = [Access::Write, Access::Append, Access::Update];
const WRITE: Option<OwnFilesClass> = Some(OwnFilesClass::Write);
const CONF_READ: Option<OwnFilesClass> = Some(OwnFilesClass::ConfRead);

#[test]
fn every_spelling_of_an_own_file_is_refused_for_writing() {
    let mut d = FakeDisk::new();
    d.alias(r"C:\Games\Bo3\BLACKO~1", r"C:\Games\Bo3\blackops3patch");
    d.alias(
        r"C:\Games\Bo3\BLACKO~1\BLACKO~1.CON",
        r"C:\Games\Bo3\blackops3patch\blackops3patch.conf",
    );
    d.alias(r"C:\Games\Bo3\DSOUND~1.DLL", r"C:\Games\Bo3\dsound.dll");
    for share in [r"\\localhost\C$", r"\\?\UNC\localhost\C$"] {
        for below in ["", r"\dsound.dll", r"\blackops3patch"] {
            d.alias(
                &format!(r"{share}\Games\Bo3{below}"),
                &format!("{GAME}{below}"),
            );
        }
    }
    for path in [
        r"blackops3patch\blackops3patch.conf",
        "blackops3patch/blackops3patch.conf",
        r"BLACKOPS3PATCH\BlackOps3Patch.CONF",
        r"mods\..\.\blackops3patch\new.txt",
        r"blackops3patch\old\x.log",
        r"blackops3patch\blackops3patch.conf. .",
        r"blackops3patch\blackops3patch.conf::$DATA",
        r"\\?\C:\Games\Bo3\blackops3patch\crash.log",
        r"\\.\C:\Games\Bo3\dsound.dll",
        r"\??\C:\Games\Bo3\dsound.dll",
        r"\??\C:\Games\Bo3\blackops3patch\new.txt",
        r"\??\C:\Games\Bo3\blackops3patch.dll.new",
        "dsound.dll",
        "dsound.dll:x",
        "dsound.dll.before-blackops3patch",
        "blackops3patch.dll",
        r"BLACKO~1\BLACKO~1.CON",
        r"BLACKO~1\new.txt",
        "DSOUND~1.DLL",
        "DSOUND~1.DLL::$DATA",
        r"\\localhost\C$\Games\Bo3\dsound.dll",
        r"\\localhost\C$\Games\Bo3\blackops3patch.dll.new",
        r"\\localhost\C$\Games\Bo3\blackops3patch\new.txt",
        r"\\?\UNC\localhost\C$\Games\Bo3\dsound.dll",
        r"\\?\UNC\localhost\C$\Games\Bo3\blackops3patch.dll.new",
        r"\\?\UNC\localhost\C$\Games\Bo3\blackops3patch\new.txt",
    ] {
        for access in CHANGES {
            assert_eq!(at(&d, path, access), WRITE, "{path} {access:?}");
        }
    }
    for access in CHANGES {
        for path in [
            r"mods\save.txt",
            r"\\localhost\C$\Games\Bo3\new.txt",
            r"\\?\UNC\localhost\C$\Games\Bo3\new.txt",
        ] {
            assert_eq!(at(&d, path, access), None, "{path} {access:?}");
        }
    }
}

#[test]
fn a_link_to_an_own_file_or_folder_is_refused() {
    let mut d = FakeDisk::new();
    d.alias(r"C:\Other\j", GAME);
    d.alias(r"C:\Other\j\dsound.dll", r"C:\Games\Bo3\dsound.dll");
    d.alias(r"C:\Other\k", r"C:\Games\Bo3\blackops3patch\old");
    d.alias(
        r"C:\Other\conf",
        r"C:\Games\Bo3\blackops3patch\blackops3patch.conf",
    );
    d.hard_link(r"C:\Other\log", r"C:\Games\Bo3\blackops3patch\crash.log");
    for path in [
        r"C:\Other\j\dsound.dll",
        r"C:\Other\j\blackops3patch.dll.new",
        r"C:\Other\k\new",
        r"C:\Other\conf",
        r"C:\Other\log",
    ] {
        assert_eq!(at(&d, path, Access::Write), WRITE, "{path}");
    }
    assert_eq!(at(&d, r"C:\Other\j\new.txt", Access::Write), None);
}

#[test]
fn a_file_the_patch_replaces_is_still_refused_while_missing() {
    let mut d = FakeDisk::new();
    d.files.clear();
    d.add(GAME, 1, 1, GAME);
    for path in ["dsound.dll", r"blackops3patch\blackops3patch.conf"] {
        assert_eq!(at(&d, path, Access::Write), WRITE, "{path}");
    }
}

#[test]
fn a_dangling_link_or_an_unreadable_path_is_refused_for_writing() {
    let d = FakeDisk::new();
    let unresolved = Some(OwnFilesClass::Unresolved);
    assert_eq!(at(&d, r"mods\dangling", Access::Write), unresolved);
    assert_eq!(at(&d, r"mods\dangling", Access::Read), None);
    for access in [None, Some(Access::Read), Some(Access::Write)] {
        assert_eq!(judge(&d, GAME, None, access), unresolved);
    }
}

#[test]
fn without_its_own_folder_the_patch_guards_the_working_folder() {
    let d = FakeDisk::new();
    let judged = |dll: Option<&str>, cwd: Option<&str>, path| {
        let cwd = || cwd.map(PathBuf::from);
        judge_in(&d, dll.map(Path::new), cwd, Some(path), Some(Access::Write))
    };
    let conf = r"C:\Games\Bo3\blackops3patch\blackops3patch.conf";
    assert_eq!(judged(Some(GAME), Some(r"C:\Other"), conf), WRITE);
    assert_eq!(judged(Some(r"C:\Other"), Some(GAME), conf), None);
    assert_eq!(judged(None, Some(GAME), conf), WRITE);
    assert_eq!(judged(None, Some(GAME), r"mods\save.txt"), None);
    let unresolved = Some(OwnFilesClass::Unresolved);
    assert_eq!(judged(None, None, r"mods\save.txt"), unresolved);
}

#[test]
fn a_mode_that_is_not_understood_is_judged_as_a_write() {
    let d = FakeDisk::new();
    assert_eq!(judge(&d, GAME, Some("dsound.dll"), None), WRITE);
    assert_eq!(judge(&d, GAME, Some("x"), None), None);
}

#[test]
fn other_files_open_as_before() {
    let d = FakeDisk::new();
    for path in [
        "",
        "save.txt",
        r"mods\save.txt",
        r"mods\new.txt",
        r"mods\dsound.dll",
        r"mods\save.txt:stream",
        "BlackOps3.exe",
        r"C:\Other\blackops3patch.conf",
        r"missing\folder\x",
        r"D:\x",
        r"\\.\pipe\blackops3patch",
        r"\??\pipe\blackops3patch",
        r"\??\C:\Games\Bo3\mods\new.txt",
        r"\\server\pipe\x",
    ] {
        for access in CHANGES {
            assert_eq!(at(&d, path, access), None, "{path} {access:?}");
        }
        assert_eq!(at(&d, path, Access::Read), None, "{path}");
    }
}

#[test]
fn every_spelling_of_a_pipe_is_known() {
    for path in [
        r"\\.\pipe\x",
        r"\\?\pipe\x",
        r"\\server\pipe\x",
        r"\\?\UNC\server\pipe\x",
        r"\\.\UNC\server\pipe\x",
        "//./unc/server/PIPE/x",
    ] {
        assert!(is_pipe(path), "{path}");
    }
    for path in [
        r"\\.\UNC\server\share\pipe",
        r"\\server\share\pipe",
        r"C:\pipe\x",
    ] {
        assert!(!is_pipe(path), "{path}");
    }
}

#[test]
fn only_the_conf_is_refused_for_reading() {
    let mut d = FakeDisk::new();
    d.alias(
        r"C:\Other\conf",
        r"C:\Games\Bo3\blackops3patch\blackops3patch.conf",
    );
    d.alias(
        r"C:\Other\tmp",
        r"C:\Games\Bo3\blackops3patch\blackops3patch.conf.12.tmp",
    );
    d.hard_link(
        r"C:\Other\hard",
        r"C:\Games\Bo3\blackops3patch\blackops3patch.conf",
    );
    for path in [
        r"blackops3patch\blackops3patch.conf",
        r"blackops3patch\BLACKOPS3PATCH.CONF::$DATA",
        r"blackops3patch\blackops3patch.conf.12.tmp",
        r"C:\Other\conf",
        r"C:\Other\tmp",
        r"C:\Other\hard",
    ] {
        assert_eq!(at(&d, path, Access::Read), CONF_READ, "{path}");
    }
    for path in [
        "dsound.dll",
        "blackops3patch.dll",
        r"blackops3patch\crash.log",
        r"blackops3patch\blackops3patch-mods.conf",
        r"mods\save.txt",
    ] {
        assert_eq!(at(&d, path, Access::Read), None, "{path}");
    }
}

#[test]
fn a_path_splits_into_its_folder_and_name() {
    for (path, want) in [
        (r"C:\a\b", Some((r"C:\a", "b"))),
        (r"C:\a", Some((r"C:\", "a"))),
        (r"C:\", None),
        (r"\\?\C:\a", Some((r"\\?\C:\", "a"))),
        (r"\\?\C:\", None),
        (r"\\s\d\a", Some((r"\\s\d\", "a"))),
        (r"\\s\d", None),
        (r"\\?\UNC\s\d\a\b", Some((r"\\?\UNC\s\d\a", "b"))),
        (r"\\?\UNC\s\d", None),
        ("", None),
    ] {
        let want = want.map(|(d, n)| (d.to_owned(), n));
        assert_eq!(split_last(path), want, "{path}");
    }
}

proptest! {
    #[test]
    fn judge_never_panics(path in any::<String>(), slashes in r"[\\/?.:UNCunc a]{0,24}") {
        let d = FakeDisk::new();
        for p in [&path, &slashes] {
            for access in [Access::Read, Access::Write] {
                let _ = at(&d, p, access);
            }
        }
    }

    #[test]
    fn nothing_under_the_data_folder_can_be_written(
        up in r"((mods|\.|a|b)[\\/]\.\.[\\/]|\.[\\/]){0,4}",
        tail in r"[a-zA-Z0-9_]{1,8}([\\/][a-zA-Z0-9_]{1,8}){0,2}",
    ) {
        let path = format!("{}blackops3patch\\{tail}", up.replace(r".\..\", "").replace("./../", ""));
        let d = FakeDisk::new();
        let class = at(&d, &path, Access::Write);
        if d.full(&path).unwrap().to_lowercase().starts_with(r"c:\games\bo3\blackops3patch\") {
            prop_assert_eq!(class, WRITE);
        } else {
            prop_assert_eq!(class, None);
        }
    }
}
