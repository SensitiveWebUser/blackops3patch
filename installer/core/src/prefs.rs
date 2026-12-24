// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::io;
use std::path::Path;

use contracts::conf;

use crate::config::strip_line_breakers;

pub const PREFS_FILE: &str = "preferences.conf";
pub const PREFS_MAX_BYTES: u64 = 64 * 1024;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Prefs {
    pub locale: Option<String>,
    pub theme: Option<Theme>,
    pub checkupdatesonlaunch: Option<bool>,
    pub autolaunchgame: Option<bool>,
    pub lastseentag: Option<String>,
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Light,
    Dark,
    System,
}

impl Theme {
    fn word(self) -> &'static str {
        match self {
            Theme::Light => "light",
            Theme::Dark => "dark",
            Theme::System => "system",
        }
    }

    fn parse(v: &str) -> Option<Self> {
        [Theme::Light, Theme::Dark, Theme::System]
            .into_iter()
            .find(|t| t.word() == v)
    }
}

const LOCALE: &[u8] = b"locale";
const THEME: &[u8] = b"theme";
const CHECK_UPDATES: &[u8] = b"checkupdatesonlaunch";
const AUTOLAUNCH: &[u8] = b"autolaunchgame";
const LAST_TAG: &[u8] = b"lastseentag";

fn text(file: &[u8], key: &[u8]) -> Option<String> {
    let v = std::str::from_utf8(conf::last_value(file, key)?).ok()?;
    let v = conf::trim_outer_str(v);
    (!v.is_empty()).then(|| v.to_string())
}

fn on_off(file: &[u8], key: &[u8]) -> Option<bool> {
    match text(file, key)?.as_str() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn from_bytes(file: &[u8]) -> Prefs {
    Prefs {
        locale: text(file, LOCALE),
        theme: text(file, THEME).and_then(|v| Theme::parse(&v)),
        checkupdatesonlaunch: on_off(file, CHECK_UPDATES),
        autolaunchgame: on_off(file, AUTOLAUNCH),
        lastseentag: text(file, LAST_TAG),
    }
}

pub fn to_bytes(p: &Prefs) -> Vec<u8> {
    let mut out = Vec::new();
    let mut line = |key: &[u8], value: &str| {
        out.extend_from_slice(key);
        out.push(b'=');
        out.extend_from_slice(strip_line_breakers(value).as_bytes());
        out.push(b'\n');
    };
    let word = |b: bool| if b { "on" } else { "off" };
    if let Some(v) = &p.locale {
        line(LOCALE, v);
    }
    if let Some(v) = p.theme {
        line(THEME, v.word());
    }
    if let Some(v) = p.checkupdatesonlaunch {
        line(CHECK_UPDATES, word(v));
    }
    if let Some(v) = p.autolaunchgame {
        line(AUTOLAUNCH, word(v));
    }
    if let Some(v) = &p.lastseentag {
        line(LAST_TAG, v);
    }
    out
}

fn load(path: &Path) -> Prefs {
    match crate::safe_write::read_capped(path, PREFS_MAX_BYTES) {
        Ok((bytes, false)) => from_bytes(&bytes),
        _ => Prefs::default(),
    }
}

fn save(path: &Path, p: &Prefs) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    crate::safe_write::replace(path, &to_bytes(p))
}

pub fn load_as(path: &Path, elevated: bool) -> Prefs {
    if elevated {
        return Prefs::default();
    }
    load(path)
}

/// Elevated, nothing is written and the save reports success.
pub fn save_as(path: &Path, p: &Prefs, elevated: bool) -> io::Result<()> {
    if elevated {
        return Ok(());
    }
    save(path, p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::test_support::set_mode;
    use crate::test_support::tmpdir;

    #[test]
    fn round_trip() {
        let p = Prefs {
            locale: Some("de".into()),
            theme: Some(Theme::Dark),
            checkupdatesonlaunch: Some(false),
            autolaunchgame: Some(true),
            lastseentag: Some("v1.2.0".into()),
        };
        assert_eq!(
            to_bytes(&p),
            b"locale=de\ntheme=dark\ncheckupdatesonlaunch=off\nautolaunchgame=on\nlastseentag=v1.2.0\n"
        );
        assert_eq!(from_bytes(&to_bytes(&p)), p);
    }

    #[test]
    fn unset_stays_unset() {
        assert_eq!(from_bytes(b""), Prefs::default());
        assert_eq!(to_bytes(&Prefs::default()), b"");
    }

    #[test]
    fn bad_values_are_ignored() {
        assert_eq!(
            from_bytes(b"theme=purple\ncheckupdatesonlaunch=1\n"),
            Prefs::default()
        );
    }

    #[test]
    fn values_cannot_split_lines() {
        let p = Prefs {
            lastseentag: Some("v1\nlocale=xx".into()),
            ..Default::default()
        };
        assert_eq!(from_bytes(&to_bytes(&p)).locale, None);
    }

    #[test]
    fn odd_files_never_panic_and_give_defaults() {
        for f in [
            &b"\xff\xfe\x00l\x00o"[..],
            b"\0\0\0",
            b"=\n==\nlocale\n",
            &vec![b'x'; 70_000][..],
        ] {
            let _ = from_bytes(f);
        }
        assert_eq!(from_bytes(b"locale=\xff\xfe\n"), Prefs::default());
        assert_eq!(
            from_bytes(b"\xEF\xBB\xBFtheme=dark\r\n").theme,
            Some(Theme::Dark)
        );
        assert_eq!(
            from_bytes(b"theme=dark\ntheme=light\n").theme,
            Some(Theme::Light)
        );
        assert_eq!(
            from_bytes(b"locale=zh-Hant-TW\n").locale.as_deref(),
            Some("zh-Hant-TW")
        );
    }

    #[test]
    fn load_never_fails() {
        let d = tmpdir("prefs-load");
        assert_eq!(load(&d.join("missing/preferences.conf")), Prefs::default());
        std::fs::create_dir_all(d.join("isadir/preferences.conf")).unwrap();
        assert_eq!(load(&d.join("isadir/preferences.conf")), Prefs::default());
        let big = d.join("big.conf");
        let mut bytes = b"theme=dark\n".to_vec();
        bytes.resize((PREFS_MAX_BYTES + 1) as usize, b'a');
        std::fs::write(&big, bytes).unwrap();
        assert_eq!(load(&big), Prefs::default());
    }

    #[cfg(unix)]
    #[test]
    fn save_into_an_unwritable_folder_is_an_error_not_a_panic() {
        let d = tmpdir("prefs-ro");
        set_mode(&d, 0o555);
        if std::fs::write(d.join("probe"), b"").is_ok() {
            eprintln!("skipped: this user can write a 0o555 folder (running as root)");
            return;
        }
        let err = save(&d.join(PREFS_FILE), &Prefs::default()).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn save_leaves_no_temp_file() {
        let d = tmpdir("prefs-tmp");
        let p = d.join("a/b").join(PREFS_FILE);
        let dark = Prefs {
            theme: Some(Theme::Dark),
            ..Default::default()
        };
        save(&p, &dark).unwrap();
        let light = Prefs {
            theme: Some(Theme::Light),
            ..Default::default()
        };
        save(&p, &light).unwrap();
        assert_eq!(load(&p).theme, Some(Theme::Light));
        let names: Vec<_> = std::fs::read_dir(p.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
        assert_eq!(names, [PREFS_FILE]);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_preferences_file_is_refused_and_its_target_untouched() {
        let d = tmpdir("prefs-link");
        let target = d.join("target");
        std::fs::write(&target, b"theme=dark\n").unwrap();
        let p = d.join(PREFS_FILE);
        std::os::unix::fs::symlink(&target, &p).unwrap();
        let e = save(&p, &Prefs::default()).unwrap_err();
        assert_eq!(
            crate::ErrorCode::from_prefs_io(&e),
            crate::ErrorCode::LinkedFile
        );
        assert_eq!(std::fs::read(&target).unwrap(), b"theme=dark\n");
        assert_eq!(load(&p), Prefs::default());
    }

    #[test]
    fn an_elevated_copy_never_touches_the_preferences_file() {
        let d = tmpdir("prefs-elevated");
        let p = d.join("sub").join(PREFS_FILE);
        let dark = Prefs {
            theme: Some(Theme::Dark),
            ..Default::default()
        };
        save_as(&p, &dark, true).unwrap();
        assert!(
            !d.join("sub").exists(),
            "an elevated save created the folder"
        );
        save_as(&p, &dark, false).unwrap();
        assert_eq!(load_as(&p, false).theme, Some(Theme::Dark));
        assert_eq!(load_as(&p, true), Prefs::default());
        let before = std::fs::read(&p).unwrap();
        save_as(&p, &Prefs::default(), true).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), before);
    }
}
