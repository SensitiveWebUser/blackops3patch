// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
use std::path::Path;

use contracts::conf::{self, Conf, Eol, PASSWORD_MAX, PLAYERNAME_MAX, SecretBytes};
use contracts::files::{CONF_FILE, data_file};
use contracts::protect;

use crate::guard::not_found_ok;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq, Eq)]
#[serde(default)]
pub struct PatchConfig {
    pub playername: String,
    pub networkpassword: String,
    pub isfriendsonly: bool,
    pub autoinstallmods: bool,
    pub debuglog: bool,
    pub privacymode: bool,
    pub allowdedicatedservers: bool,
    pub allowincomingvoice: bool,
}

impl core::fmt::Debug for PatchConfig {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let password = if self.networkpassword.is_empty() {
            ""
        } else {
            "<redacted>"
        };
        f.debug_struct("PatchConfig")
            .field("playername", &self.playername)
            .field("networkpassword", &password)
            .field("isfriendsonly", &self.isfriendsonly)
            .field("autoinstallmods", &self.autoinstallmods)
            .field("debuglog", &self.debuglog)
            .field("privacymode", &self.privacymode)
            .field("allowdedicatedservers", &self.allowdedicatedservers)
            .field("allowincomingvoice", &self.allowincomingvoice)
            .finish()
    }
}

impl Default for PatchConfig {
    fn default() -> Self {
        Self::from_conf(&Conf::default())
    }
}

pub(crate) fn strip_line_breakers(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0' | '\u{1a}'))
        .collect()
}

/// The output must be a fixed point of `contracts::conf::clean_value`.
fn sanitize(s: &str, max: usize) -> String {
    let flat = strip_line_breakers(s);
    let trimmed = conf::trim_outer_str(&flat);
    let cut = trimmed.get(..trimmed.floor_char_boundary(max));
    conf::trim_outer_str(cut.unwrap_or_default()).to_string()
}

/// The previous bytes when the user did not change the shown (lossy) text, else `fresh`. An
/// unchanged value must never be sanitised again.
fn preserve(previous: Option<&[u8]>, shown: &str, fresh: String) -> Vec<u8> {
    match previous {
        Some(old) if String::from_utf8_lossy(old) == shown => old.to_vec(),
        _ => fresh.into_bytes(),
    }
}

impl PatchConfig {
    fn from_conf(c: &Conf) -> Self {
        Self {
            playername: String::from_utf8_lossy(&c.playername).into_owned(),
            networkpassword: String::from_utf8_lossy(c.networkpassword.expose_bytes()).into_owned(),
            isfriendsonly: c.isfriendsonly,
            autoinstallmods: c.autoinstallmods,
            debuglog: c.debuglog,
            privacymode: c.privacymode,
            allowdedicatedservers: c.allowdedicatedservers,
            allowincomingvoice: c.allowincomingvoice,
        }
    }

    pub fn from_bytes(file: &[u8]) -> Self {
        let mut c = Conf::default();
        c.load_into(file);
        Self::from_conf(&c)
    }

    /// The defaults only when there is no file; an unreadable one must be an error.
    pub fn load(dir: &Path) -> std::io::Result<Self> {
        crate::guard::require_game_dir(dir)?;
        Ok(read_current(dir)?.map_or_else(Self::default, |bytes| Self::from_bytes(&bytes)))
    }

    pub fn to_bytes(&self, previous: Option<&[u8]>) -> Vec<u8> {
        let old = previous.map(|bytes| {
            let mut c = Conf::default();
            c.load_into(bytes);
            c
        });
        let c = Conf {
            playername: preserve(
                old.as_ref().map(|c| c.playername.as_slice()),
                &self.playername,
                sanitize(&self.playername, PLAYERNAME_MAX),
            ),
            isfriendsonly: self.isfriendsonly,
            autoinstallmods: self.autoinstallmods,
            networkpassword: SecretBytes::new(preserve(
                old.as_ref().map(|c| c.networkpassword.expose_bytes()),
                &self.networkpassword,
                sanitize(&self.networkpassword, PASSWORD_MAX),
            )),
            debuglog: self.debuglog,
            protections: Default::default(),
            privacymode: self.privacymode,
            allowdedicatedservers: self.allowdedicatedservers,
            allowincomingvoice: self.allowincomingvoice,
        };
        let mut out = c.to_bytes(Eol::Lf);
        for l in conf::lines(previous.unwrap_or_default()) {
            if conf::key_value(l).is_some_and(|(key, _)| key.starts_with(protect::KEY_PREFIX)) {
                out.extend_from_slice(l);
                out.push(b'\n');
            }
        }
        out
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        crate::guard::require_game_dir(dir)?;
        let previous = read_current(dir)?;
        write_conf_atomic(dir, &self.to_bytes(previous.as_deref()))
    }
}

/// Replaces the conf in one step: a reader must never see half a file.
pub(crate) fn write_conf_atomic(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let data = crate::guard::ensure_data_dir(dir)?;
    crate::safe_write::replace_private(&data.join(CONF_FILE), bytes)
}

/// The conf is private to an account other than the one that owns the game folder.
#[cfg(unix)]
pub(crate) fn conf_hidden_from_owner(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let conf = std::fs::metadata(data_file(dir, CONF_FILE));
    let (Ok(conf), Ok(folder)) = (conf, std::fs::metadata(dir)) else {
        return false;
    };
    hidden_from(folder.uid(), conf.uid(), conf.mode())
}

#[cfg(not(unix))]
pub(crate) fn conf_hidden_from_owner(_dir: &Path) -> bool {
    false
}

#[cfg(unix)]
fn hidden_from(account: u32, file_owner: u32, mode: u32) -> bool {
    account != 0 && account != file_owner && mode & 0o044 == 0
}

pub(crate) fn read_current(dir: &Path) -> std::io::Result<Option<Vec<u8>>> {
    not_found_ok(crate::safe_write::read(&data_file(dir, CONF_FILE)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{names, stub_game_dir, tmpdir};
    use contracts::files::{DATA_DIR, GAME_EXE, data_dir};

    fn load_text(text: &[u8]) -> PatchConfig {
        PatchConfig::from_bytes(text)
    }

    fn saved_text(c: &PatchConfig) -> String {
        String::from_utf8(c.to_bytes(None)).unwrap()
    }

    #[test]
    fn save_refuses_to_overwrite_an_unreadable_conf() {
        let dir = stub_game_dir("unreadable");
        std::fs::create_dir_all(data_file(&dir, CONF_FILE)).unwrap();
        assert!(PatchConfig::load(&dir).is_err(), "not the defaults");
        let err = PatchConfig::default().save(&dir).unwrap_err();
        assert_ne!(err.kind(), std::io::ErrorKind::NotFound);
        assert!(
            data_file(&dir, CONF_FILE).is_dir(),
            "the unreadable conf was replaced"
        );
        assert_eq!(names(&data_dir(&dir)), [CONF_FILE]);
    }

    #[test]
    fn save_preserves_protection_lines_in_order() {
        let prev = b"playername=Bob\r\nprotection.beta=observe\r\nisfriendsonly=0\r\nprotection.NET-034=off\r\n";
        let out = PatchConfig::from_bytes(prev).to_bytes(Some(prev));
        let tail = b"allowincomingvoice=0\nprotection.beta=observe\nprotection.NET-034=off\n";
        assert!(out.ends_with(tail), "{}", String::from_utf8_lossy(&out));
        let mut dll = Conf::default();
        dll.load_into(&out);
        assert_eq!(dll.playername, b"Bob");
        assert_eq!(dll.protections, contracts::protect::parse_overrides(prev));
    }

    #[test]
    fn installer_drops_devdump_line() {
        let key = String::from_utf8_lossy(contracts::conf::DEVDUMP_KEY).into_owned();
        let fresh = saved_text(&PatchConfig::default());
        assert!(!fresh.contains(&key), "{fresh}");
        let prev = b"playername=Bob\r\ndevdump=1\r\nprotection.beta=observe\r\n";
        let out = PatchConfig::from_bytes(prev).to_bytes(Some(prev));
        let out = String::from_utf8(out).unwrap();
        assert!(!out.contains(&key), "{out}");
        assert!(out.contains("playername=Bob\n") && out.contains("protection.beta=observe\n"));
    }

    #[test]
    fn from_bytes_ignores_protection_lines() {
        let with = b"playername=Bob\nprotection.beta=observe\nprotection.NET-034=off\n";
        assert_eq!(
            PatchConfig::from_bytes(with),
            PatchConfig::from_bytes(b"playername=Bob\n")
        );
    }

    #[test]
    fn save_without_protection_lines_is_unchanged() {
        let c = PatchConfig::default();
        assert_eq!(
            saved_text(&c),
            "playername=Unknown Soldier\nisfriendsonly=1\nautoinstallmods=0\nnetworkpassword=\n\
             debuglog=0\nprivacymode=0\nallowdedicatedservers=1\nallowincomingvoice=0\n"
        );
        let prev = b"toolautolaunchgame=1\nplayername=Unknown Soldier\nfoo=bar\nprotectionx=1\n";
        assert_eq!(c.to_bytes(Some(prev)), c.to_bytes(None));
    }

    #[test]
    fn defaults_are_the_dlls() {
        let c = PatchConfig::default();
        assert_eq!(c.playername, "Unknown Soldier");
        assert_eq!(c.networkpassword, "");
        assert!(c.isfriendsonly);
        assert!(!c.autoinstallmods);
        assert!(!c.debuglog);
        assert_eq!(
            PatchConfig::load(&stub_game_dir("missing")).unwrap(),
            c,
            "a missing file is the defaults"
        );
    }

    #[test]
    fn name_and_password_lose_their_outer_whitespace_on_save() {
        let dir = stub_game_dir("pwtrim");
        let mut c = PatchConfig::default();
        for (typed, want) in [
            (" pw", "pw"),
            ("pw ", "pw"),
            ("\tpw\t", "pw"),
            ("\r\npw\r\n", "pw"),
            ("\u{b}\u{c} pw \u{c}\u{b}", "pw"),
            ("  spaced out  ", "spaced out"),
            ("a \t b", "a \t b"),
            ("\u{a0}pw\u{a0}", "\u{a0}pw\u{a0}"),
        ] {
            c.networkpassword = typed.into();
            c.playername = typed.into();
            c.save(&dir).unwrap();
            let text = std::fs::read_to_string(data_file(&dir, CONF_FILE)).unwrap();
            assert!(
                text.contains(&format!("networkpassword={want}\n")),
                "{typed:?}: {text}"
            );
            assert!(
                text.starts_with(&format!("playername={want}\n")),
                "{typed:?}: {text}"
            );
            let back = PatchConfig::load(&dir).unwrap();
            assert_eq!(back.networkpassword, want, "round trip of {typed:?}");
            assert_eq!(back.playername, want, "round trip of {typed:?}");
        }
        c.networkpassword = "a\r\nb".into();
        c.save(&dir).unwrap();
        assert_eq!(PatchConfig::load(&dir).unwrap().networkpassword, "ab");
    }

    #[test]
    fn whitespace_only_values_are_empty() {
        let c = PatchConfig {
            playername: " \t ".into(),
            networkpassword: "\t \r\n ".into(),
            ..PatchConfig::default()
        };
        let text = saved_text(&c);
        assert!(text.starts_with("playername=\n"), "{text}");
        assert!(text.contains("\nnetworkpassword=\n"), "{text}");
        let mut dll = Conf::default();
        dll.load_into(b"playername=Tester\nnetworkpassword=secret\n");
        dll.load_into(text.as_bytes());
        assert_eq!(dll.playername, b"Tester", "the DLL keeps its current name");
        assert!(
            dll.networkpassword.expose_bytes().is_empty(),
            "the password is cleared"
        );
        assert_eq!(load_text(text.as_bytes()).playername, "Unknown Soldier");
    }

    #[test]
    fn caps_apply_after_trimming_and_the_dll_reads_back_what_was_written() {
        let c = PatchConfig {
            playername: format!("   {}   ", "n".repeat(15)),
            networkpassword: format!("{}{}{}", " ".repeat(40), "z".repeat(1023), "\t".repeat(40)),
            ..PatchConfig::default()
        };
        let back = load_text(saved_text(&c).as_bytes());
        assert_eq!(back.playername, "n".repeat(15));
        assert_eq!(back.networkpassword, "z".repeat(PASSWORD_MAX));
        let c = PatchConfig {
            playername: "ABCDEFGHIJKLMN Z".into(),
            ..PatchConfig::default()
        };
        assert!(saved_text(&c).starts_with("playername=ABCDEFGHIJKLMN\n"));
        for typed in [" a ", "\t\u{b}x y\u{c}", "   ", "é é é é é é é é ", "p\rw"] {
            let c = PatchConfig {
                playername: typed.into(),
                networkpassword: typed.into(),
                ..PatchConfig::default()
            };
            let out = c.to_bytes(None);
            let mut dll = Conf::default();
            dll.load_into(&out);
            let text = String::from_utf8(out).unwrap();
            let written = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).unwrap();
            assert_eq!(
                dll.networkpassword.expose_bytes(),
                written("networkpassword=").as_bytes()
            );
            if !written("playername=").is_empty() {
                assert_eq!(
                    dll.playername,
                    written("playername=").as_bytes(),
                    "{typed:?}"
                );
            }
        }
    }

    #[test]
    fn round_trips_through_the_dll_format() {
        let dir = stub_game_dir("rt");
        let c = PatchConfig {
            playername: "Tester".into(),
            networkpassword: "pa=ss word".into(),
            isfriendsonly: false,
            autoinstallmods: true,
            debuglog: true,
            ..PatchConfig::default()
        };
        c.save(&dir).unwrap();

        let text = std::fs::read_to_string(data_file(&dir, CONF_FILE)).unwrap();
        assert_eq!(
            text,
            "playername=Tester\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pa=ss word\n\
             debuglog=1\nprivacymode=0\nallowdedicatedservers=1\nallowincomingvoice=0\n"
        );
        assert_eq!(PatchConfig::load(&dir).unwrap(), c);
        assert_eq!(names(&data_dir(&dir)), [CONF_FILE]);
    }

    #[test]
    fn save_creates_the_patch_folder_and_writes_only_inside_it() {
        let dir = stub_game_dir("folder");
        PatchConfig::default().save(&dir).unwrap();
        assert_eq!(names(&dir), [GAME_EXE, DATA_DIR]);
        assert!(data_file(&dir, CONF_FILE).is_file());
        assert!(!dir.join(CONF_FILE).exists());
    }

    #[test]
    fn each_switch_is_read_and_written_once() {
        type Read = fn(&PatchConfig) -> bool;
        let switches: [(&str, bool, Read); 6] = [
            ("isfriendsonly", true, |c| c.isfriendsonly),
            ("autoinstallmods", false, |c| c.autoinstallmods),
            ("debuglog", false, |c| c.debuglog),
            ("privacymode", false, |c| c.privacymode),
            ("allowdedicatedservers", true, |c| c.allowdedicatedservers),
            ("allowincomingvoice", false, |c| c.allowincomingvoice),
        ];
        for (key, default, read) in switches {
            assert_eq!(read(&PatchConfig::default()), default, "{key}");
            assert_eq!(read(&load_text(b"playername=A\n")), default, "{key}");
            for on in [false, true] {
                let file = format!("playername=A\n{key}={}\n", u8::from(on));
                let c = load_text(file.as_bytes());
                assert_eq!(read(&c), on, "{file}");
                let others = switches.iter().filter(|(k, ..)| *k != key);
                assert!(others.into_iter().all(|(_, d, r)| r(&c) == *d), "{file}");
                let text = String::from_utf8(c.to_bytes(Some(file.as_bytes()))).unwrap();
                let line = format!("{key}={}", u8::from(on));
                let lines: Vec<&str> = text.lines().filter(|l| l.starts_with(key)).collect();
                assert_eq!(lines, [line]);
                assert_eq!(read(&load_text(text.as_bytes())), on, "{text}");
            }
        }
    }

    #[test]
    fn caps_are_the_dlls_byte_caps() {
        let c = PatchConfig {
            playername: "é".repeat(8),
            ..PatchConfig::default()
        };
        assert!(saved_text(&c).starts_with(&format!("playername={}\n", "é".repeat(7))));
        let c = PatchConfig {
            networkpassword: "y".repeat(2000),
            ..PatchConfig::default()
        };
        assert!(
            saved_text(&c).contains(&format!("networkpassword={}\n", "y".repeat(PASSWORD_MAX)))
        );
    }

    #[test]
    fn one_bad_byte_does_not_reset_the_other_settings() {
        let c = load_text(b"playername=Caf\xC3\nnetworkpassword=hunter2\nisfriendsonly=0\n");
        assert_eq!(c.networkpassword, "hunter2");
        assert!(!c.isfriendsonly);
        assert!(c.playername.starts_with("Caf"), "got {:?}", c.playername);
    }

    #[test]
    fn unchanged_non_utf8_values_are_written_back_byte_for_byte() {
        let original = b"playername=Caf\xE9\nnetworkpassword=p\xFF \xFEw\n".to_vec();
        let mut c = PatchConfig::from_bytes(&original);
        c.isfriendsonly = false;
        let out = c.to_bytes(Some(&original));
        let mut want_pw = b"networkpassword=p\xFF \xFEw\n".to_vec();
        assert!(
            out.windows(want_pw.len()).any(|w| w == want_pw.as_slice()),
            "{out:?}"
        );
        assert!(
            out.windows(15).any(|w| w == b"playername=Caf\xE9"),
            "{out:?}"
        );

        c.networkpassword = "new".into();
        let out = c.to_bytes(Some(&original));
        want_pw = b"networkpassword=new\n".to_vec();
        assert!(out.windows(want_pw.len()).any(|w| w == want_pw.as_slice()));
    }

    #[test]
    fn an_unchanged_value_with_a_lone_cr_is_written_back_byte_for_byte() {
        let original = b"playername=A\rB\nnetworkpassword=a\rb\n".to_vec();
        let mut c = PatchConfig::from_bytes(&original);
        assert_eq!(c.networkpassword, "a\rb");
        c.isfriendsonly = false;
        let out = c.to_bytes(Some(&original));
        let mut dll = Conf::default();
        dll.load_into(&out);
        assert_eq!(dll.networkpassword.expose_bytes(), b"a\rb", "{out:?}");
        assert_eq!(dll.playername, b"A\rB", "{out:?}");
        assert!(!dll.isfriendsonly);

        c.networkpassword = "a\rbc".into();
        let mut dll = Conf::default();
        dll.load_into(&c.to_bytes(Some(&original)));
        assert_eq!(dll.networkpassword.expose_bytes(), b"abc");
    }

    #[test]
    fn ctrl_z_and_nul_are_removed_from_a_typed_password() {
        for pw in ["x\u{1a}y", "x\0y"] {
            let c = PatchConfig {
                networkpassword: pw.into(),
                debuglog: true,
                ..PatchConfig::default()
            };
            let out = c.to_bytes(None);
            assert!(!out.contains(&0x1A) && !out.contains(&0), "{pw:?}: {out:?}");
            let mut dll = Conf::default();
            dll.load_into(&out);
            assert_eq!(dll.networkpassword.expose_bytes(), b"xy", "{pw:?}");
            assert!(dll.debuglog, "{pw:?}: the lines after the password survive");
            assert_eq!(PatchConfig::from_bytes(&out).networkpassword, "xy");
        }
    }

    #[test]
    fn debug_output_never_shows_the_password() {
        let c = PatchConfig {
            playername: "Name".into(),
            networkpassword: "hunter2-pw".into(),
            ..PatchConfig::default()
        };
        for text in [format!("{c:?}"), format!("{c:#?}")] {
            assert!(!text.contains("hunter2"), "{text}");
            assert!(
                text.contains("Name") && text.contains("networkpassword"),
                "{text}"
            );
        }
        let empty = format!("{:?}", PatchConfig::default());
        assert!(
            empty.contains("networkpassword: \"\""),
            "an unset password reads as unset: {empty}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_saved_conf_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = stub_game_dir("conf-private");
        let conf = data_file(&dir, CONF_FILE);
        let mode = || std::fs::metadata(&conf).unwrap().permissions().mode() & 0o777;
        PatchConfig::default().save(&dir).unwrap();
        assert_eq!(mode(), 0o600);
        crate::test_support::set_mode(&conf, 0o644);
        PatchConfig::default().save(&dir).unwrap();
        assert_eq!(mode(), 0o600);
        assert_eq!(std::fs::read_dir(data_dir(&dir)).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_private_conf_is_hidden_from_every_other_account() {
        assert!(hidden_from(1000, 1001, 0o100_600));
        assert!(!hidden_from(1000, 1000, 0o100_600));
        assert!(!hidden_from(1000, 1001, 0o100_644));
        assert!(!hidden_from(0, 1001, 0o100_600), "root reads every file");
        let dir = stub_game_dir("conf-hidden");
        assert!(!conf_hidden_from_owner(&dir), "no conf");
        PatchConfig::default().save(&dir).unwrap();
        assert!(!conf_hidden_from_owner(&dir));
    }

    #[test]
    fn load_refuses_a_folder_that_is_not_the_game() {
        use crate::error::ErrorCode;
        let dir = tmpdir("conf-not-game");
        let e = PatchConfig::load(&dir).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::NotAGameDir);
    }

    #[cfg(unix)]
    #[test]
    fn save_never_writes_through_a_link() {
        use crate::error::ErrorCode;
        use std::os::unix::fs::symlink;
        let victim_dir = tmpdir("conf-victim");
        let target = victim_dir.join("victim");
        let precious = b"networkpassword=someone else's\n".to_vec();
        std::fs::write(&target, &precious).unwrap();

        let dir = stub_game_dir("conf-link");
        std::fs::create_dir(data_dir(&dir)).unwrap();
        symlink(&target, data_file(&dir, CONF_FILE)).unwrap();
        let e = PatchConfig::default().save(&dir).unwrap_err();
        assert_eq!(ErrorCode::from_io(&e), ErrorCode::LinkedFile);
        assert_eq!(std::fs::read(&target).unwrap(), precious);
    }
}
