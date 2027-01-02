// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use contracts::files::GAME_EXE;

use crate::launch::STEAM_APP_ID;
use crate::vdf;

const GAME_FOLDER: &str = "Call of Duty Black Ops III";

pub const LINUX_ROOTS: [&str; 5] = [
    ".steam/steam",
    ".local/share/Steam",
    ".var/app/com.valvesoftware.Steam/data/Steam",
    ".var/app/com.valvesoftware.Steam/.local/share/Steam",
    "snap/steam/common/.local/share/Steam",
];

fn app_manifest() -> String {
    format!("appmanifest_{STEAM_APP_ID}.acf")
}

fn unique_by_target(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(std::fs::canonicalize(p).unwrap_or_else(|_| p.clone())))
        .collect()
}

pub fn steam_roots_under_home(home: &Path) -> Vec<PathBuf> {
    unique_by_target(
        LINUX_ROOTS
            .iter()
            .map(|c| home.join(c))
            .filter(|p| p.is_dir()),
    )
}

pub fn windows_fallback_roots(pf_x86: Option<&OsStr>, pf: Option<&OsStr>) -> Vec<PathBuf> {
    [pf_x86, pf]
        .into_iter()
        .flatten()
        .filter(|v| !v.is_empty())
        .map(|v| PathBuf::from(v).join("Steam"))
        .collect()
}

pub fn windows_roots(
    registry: Vec<PathBuf>,
    pf_x86: Option<&OsStr>,
    pf: Option<&OsStr>,
) -> Vec<PathBuf> {
    let key = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    let mut seen = HashSet::new();
    registry
        .into_iter()
        .chain(windows_fallback_roots(pf_x86, pf))
        .map(|p| p.components().collect::<PathBuf>())
        .filter(|p| seen.insert(key(p)))
        .collect()
}

fn steam_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        let roots = windows_roots(
            crate::win::steam_roots_from_registry(),
            std::env::var_os("PROGRAMFILES(X86)").as_deref(),
            std::env::var_os("PROGRAMFILES").as_deref(),
        );
        unique_by_target(roots.into_iter().filter(|p| p.is_dir()))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .map(|home| steam_roots_under_home(Path::new(&home)))
            .unwrap_or_default()
    }
}

fn libraries_of(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let file = root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(text) = std::fs::read_to_string(file) {
        out.extend(
            vdf::library_paths(&text)
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute()),
        );
    }
    out
}

fn steam_libraries() -> Vec<PathBuf> {
    steam_roots().iter().flat_map(|r| libraries_of(r)).collect()
}

fn find_games_in(libraries: &[PathBuf]) -> Vec<PathBuf> {
    let hits = libraries.iter().filter_map(|lib| {
        let game = lib.join("steamapps").join("common").join(GAME_FOLDER);
        game.join(GAME_EXE).is_file().then_some(game)
    });
    let mut games = unique_by_target(hits);
    games.sort_by_key(|game| {
        let steamapps = game.parent().and_then(Path::parent);
        !steamapps.is_some_and(|s| s.join(app_manifest()).is_file())
    });
    games
}

pub fn find_games() -> Vec<PathBuf> {
    find_games_in(&steam_libraries())
}

pub fn steam_starts(dir: &Path) -> bool {
    steam_starts_in(dir, &find_games())
}

fn steam_starts_in(dir: &Path, found: &[PathBuf]) -> bool {
    let Some(first) = found.first() else {
        return true;
    };
    first == dir
        || match (std::fs::canonicalize(first), std::fs::canonicalize(dir)) {
            (Ok(a), Ok(b)) if cfg!(windows) => {
                a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
            }
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{TempDir, tmpdir};
    use std::ffi::OsStr;
    use std::fs;

    fn tmp(tag: &str) -> TempDir {
        tmpdir(&format!("steam-{tag}"))
    }

    fn make_game(lib: &Path) -> PathBuf {
        let game = lib.join("steamapps").join("common").join(GAME_FOLDER);
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join(GAME_EXE), b"stub").unwrap();
        game
    }

    #[test]
    fn every_existing_linux_root_is_returned_once() {
        let home = tmp("home");
        assert_eq!(steam_roots_under_home(&home), Vec::<PathBuf>::new());
        fs::create_dir_all(home.join(LINUX_ROOTS[1])).unwrap();
        fs::create_dir_all(home.join(LINUX_ROOTS[4])).unwrap();
        assert_eq!(
            steam_roots_under_home(&home),
            vec![home.join(LINUX_ROOTS[1]), home.join(LINUX_ROOTS[4])]
        );
        #[cfg(unix)]
        {
            fs::create_dir_all(home.join(".steam")).unwrap();
            std::os::unix::fs::symlink(home.join(LINUX_ROOTS[1]), home.join(".steam/steam"))
                .unwrap();
            let roots = steam_roots_under_home(&home);
            assert_eq!(roots.len(), 2, "a symlinked root is the same root");
            assert_eq!(
                roots[0],
                home.join(LINUX_ROOTS[0]),
                "the first spelling is kept"
            );
        }
    }

    #[test]
    fn the_flatpak_and_snap_roots_are_searched() {
        assert!(LINUX_ROOTS.contains(&".var/app/com.valvesoftware.Steam/.local/share/Steam"));
        assert!(LINUX_ROOTS.contains(&"snap/steam/common/.local/share/Steam"));
    }

    #[test]
    fn libraries_are_the_root_then_the_vdf_paths() {
        let root = tmp("root");
        assert_eq!(
            libraries_of(&root),
            vec![root.to_path_buf()],
            "no vdf: just the root"
        );

        let other = tmp("lib2");
        let vdf_text = format!(
            "\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}\n",
            root.display().to_string().replace('\\', r"\\"),
            other.display().to_string().replace('\\', r"\\")
        );
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::write(root.join("steamapps/libraryfolders.vdf"), vdf_text).unwrap();
        let libs = libraries_of(&root);
        assert_eq!(
            libs,
            vec![root.to_path_buf(), root.to_path_buf(), other.to_path_buf()]
        );

        assert_eq!(find_games_in(&libs), Vec::<PathBuf>::new());
        let game = other.join("steamapps/common").join(GAME_FOLDER);
        fs::create_dir_all(&game).unwrap();
        assert_eq!(
            find_games_in(&libs),
            Vec::<PathBuf>::new(),
            "a folder without the exe is not the game"
        );
        fs::write(game.join(GAME_EXE), b"stub").unwrap();
        assert_eq!(find_games_in(&libs), vec![game]);

        fs::write(
            root.join("steamapps/libraryfolders.vdf"),
            b"\"path\" \"\xff\"",
        )
        .unwrap();
        assert_eq!(libraries_of(&root), vec![root.to_path_buf()]);
    }

    #[test]
    fn a_library_path_that_is_not_absolute_is_dropped() {
        let root = tmp("relative");
        fs::create_dir_all(root.join("steamapps")).unwrap();
        for value in [r#""""#, r#"""#, r#""C""#, r#""a/b""#] {
            let text = format!("\"path\" {value}");
            fs::write(root.join("steamapps/libraryfolders.vdf"), &text).unwrap();
            assert_eq!(libraries_of(&root), vec![root.to_path_buf()], "{text}");
        }
    }

    #[test]
    fn every_library_with_the_game_is_a_candidate_in_order_without_repeats() {
        let (a, b) = (tmp("cand-a"), tmp("cand-b"));
        let (a_game, b_game) = (make_game(&a), make_game(&b));
        let libs = vec![a.to_path_buf(), a.to_path_buf(), b.to_path_buf()];
        assert_eq!(find_games_in(&libs), vec![a_game, b_game]);
    }

    #[test]
    fn the_library_steam_knows_comes_first() {
        let (a, b) = (tmp("known-a"), tmp("known-b"));
        let (a_game, b_game) = (make_game(&a), make_game(&b));
        fs::write(b.join("steamapps/appmanifest_311210.acf"), b"").unwrap();
        assert_eq!(
            find_games_in(&[a.to_path_buf(), b.to_path_buf()]),
            vec![b_game, a_game]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_library_keeps_the_spelling_it_was_found_under() {
        let a = tmp("spell-a");
        make_game(&a);
        let link = tmp("spell-link");
        std::os::unix::fs::symlink(&a, link.join("lib")).unwrap();
        let found = find_games_in(&[link.join("lib"), a.to_path_buf()]);
        assert_eq!(
            found,
            vec![link.join("lib").join("steamapps/common").join(GAME_FOLDER)],
            "first spelling, not the target"
        );
    }

    #[test]
    fn steam_starts_only_its_first_copy_however_the_folder_is_spelled() {
        let (a, b) = (tmp("starts-a"), tmp("starts-b"));
        let (first, second) = (make_game(&a), make_game(&b));
        let found = [first.clone(), second.clone()];
        assert!(steam_starts_in(&first, &found));
        assert!(!steam_starts_in(&second, &found));
        assert!(!steam_starts_in(&second, &found[..1]), "one copy found");
        assert!(steam_starts_in(&second, &[]), "nothing to differ from");
        assert!(steam_starts_in(&first.join("..").join(GAME_FOLDER), &found));
        let gone = b.join("gone");
        assert!(!steam_starts_in(&gone, &found));
        assert!(steam_starts_in(&gone, std::slice::from_ref(&gone)));
        #[cfg(windows)]
        {
            let upper = first.to_string_lossy().to_uppercase().replace('\\', "/");
            assert!(steam_starts_in(Path::new(&upper), &found));
        }
        #[cfg(unix)]
        {
            let link = tmp("starts-link");
            std::os::unix::fs::symlink(&a, link.join("lib")).unwrap();
            let linked = link.join("lib/steamapps/common").join(GAME_FOLDER);
            assert!(steam_starts_in(&linked, &found));
            assert!(steam_starts_in(&first, &[linked]));
        }
    }

    #[test]
    fn non_ascii_library_paths_are_found() {
        let u = tmp("Bibliothèque Steam 日本");
        let game = make_game(&u);
        assert_eq!(find_games_in(&[u.to_path_buf()]), vec![game]);
    }

    #[cfg(windows)]
    #[test]
    fn no_verbatim_prefix_leaves_discovery() {
        let a = tmp("verbatim");
        make_game(&a);
        let found = find_games_in(&[a.to_path_buf()]);
        assert_eq!(found.len(), 1);
        assert!(
            found
                .iter()
                .all(|p| !p.as_os_str().to_string_lossy().starts_with(r"\\?\"))
        );
    }

    #[test]
    fn windows_fallback_roots_from_env() {
        assert_eq!(
            windows_fallback_roots(Some(OsStr::new(r"C:\Program Files (x86)")), None),
            vec![PathBuf::from(r"C:\Program Files (x86)").join("Steam")]
        );
        assert_eq!(
            windows_fallback_roots(Some(OsStr::new("")), Some(OsStr::new(r"D:\PF"))),
            vec![PathBuf::from(r"D:\PF").join("Steam")],
            "an empty variable is no root"
        );
        assert_eq!(windows_fallback_roots(None, None), Vec::<PathBuf>::new());
    }

    #[test]
    fn windows_roots_are_registry_then_fallbacks_without_case_repeats() {
        let roots = windows_roots(
            vec![
                PathBuf::from("c:/program files (x86)/steam"),
                PathBuf::from(r"E:\Steam"),
            ],
            Some(OsStr::new(r"C:\Program Files (x86)")),
            Some(OsStr::new(r"C:\Program Files")),
        );
        assert_eq!(
            roots,
            vec![
                PathBuf::from("c:/program files (x86)/steam"),
                PathBuf::from(r"E:\Steam"),
                PathBuf::from(r"C:\Program Files").join("Steam"),
            ]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_registry_root_is_spelled_with_backslashes() {
        let roots = windows_roots(vec![PathBuf::from("c:/games/steam")], None, None);
        assert_eq!(roots[0].as_os_str(), r"c:\games\steam");
    }
}
