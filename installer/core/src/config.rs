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

fn truncate_utf8_bytes(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end = end.saturating_sub(1);
    }
    s.get(..end).unwrap_or_default()
}

/// Output must be a fixed point of `contracts::conf::clean_value`, so the DLL reads back what was
/// written.
fn sanitize(s: &str, max: usize) -> String {
    let flat = strip_line_breakers(s);
    let trimmed = conf::trim_outer_str(&flat);
    conf::trim_outer_str(truncate_utf8_bytes(trimmed, max)).to_string()
}

/// The previous bytes when the user did not change the shown (lossy) text, else `fresh`.
/// Re-sanitising an unchanged value (non-UTF-8, or a lone CR) would change its lobby hash.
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

    /// The defaults only when there is no file: shown for an unreadable one, they would be saved
    /// over it.
    pub fn load(dir: &Path) -> std::io::Result<Self> {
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

/// Temp file plus rename: the DLL re-reads the conf once a second and must never see a torn write.
pub(crate) fn write_conf_atomic(dir: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let data = crate::guard::ensure_data_dir(dir)?;
    crate::safe_write::replace_private(&data.join(CONF_FILE), bytes)
}

pub(crate) fn read_current(dir: &Path) -> std::io::Result<Option<Vec<u8>>> {
    not_found_ok(crate::safe_write::read(&data_file(dir, CONF_FILE)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{stub_game_dir, tmpdir};
    use contracts::files::data_dir;

    fn load_text(text: &[u8]) -> PatchConfig {
        PatchConfig::from_bytes(text)
    }

    fn saved_text(c: &PatchConfig) -> String {
        String::from_utf8(c.to_bytes(None)).unwrap()
    }

    fn no_temp_files(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .all(|e| !e.file_name().to_string_lossy().ends_with(".tmp"))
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
        assert!(no_temp_files(&data_dir(&dir)));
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
        let prev = b"playername=Unknown Soldier\nfoo=bar\nprotectionx=1\n";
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
            PatchConfig::load(&tmpdir("missing")).unwrap(),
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
        assert!(no_temp_files(&data_dir(&dir)));
    }

    #[test]
    fn save_creates_the_patch_folder_and_writes_only_inside_it() {
        let dir = stub_game_dir("folder");
        PatchConfig::default().save(&dir).unwrap();
        let mut top: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        top.sort();
        assert_eq!(top, ["BlackOps3.exe", contracts::files::DATA_DIR]);
        assert!(data_file(&dir, CONF_FILE).is_file());
        assert!(!dir.join(CONF_FILE).exists());
    }

    #[test]
    fn privacymode_round_trips_through_the_dll_format() {
        assert!(!PatchConfig::default().privacymode);
        let on = PatchConfig {
            privacymode: true,
            ..PatchConfig::default()
        };
        let text = saved_text(&on);
        assert!(
            text.ends_with(
                "\ndebuglog=0\nprivacymode=1\nallowdedicatedservers=1\nallowincomingvoice=0\n"
            ),
            "{text}"
        );
        assert!(load_text(text.as_bytes()).privacymode);
        let off = PatchConfig {
            privacymode: false,
            ..on.clone()
        };
        let text = String::from_utf8(off.to_bytes(Some(on.to_bytes(None).as_slice()))).unwrap();
        assert!(text.contains("\nprivacymode=0\n"), "{text}");
        assert_eq!(text.matches("privacymode").count(), 1, "{text}");
        assert!(!load_text(text.as_bytes()).privacymode);
        assert!(!load_text(b"privacymode=2\n").privacymode);
        assert!(!load_text(b"privacymode=yes\n").privacymode);
    }

    #[test]
    fn writes_allowdedicatedservers_default_1() {
        assert!(PatchConfig::default().allowdedicatedservers);
        let text = saved_text(&PatchConfig::default());
        assert!(text.contains("\nallowdedicatedservers=1\n"), "{text}");
        assert_eq!(text.matches("allowdedicatedservers").count(), 1, "{text}");
        assert!(load_text(text.as_bytes()).allowdedicatedservers);
    }

    #[test]
    fn missing_allowdedicatedservers_loads_on() {
        assert!(load_text(b"playername=A\nisfriendsonly=1\n").allowdedicatedservers);
        assert!(load_text(b"").allowdedicatedservers);
    }

    #[test]
    fn allowdedicatedservers_zero_survives_load_and_save() {
        let file = b"playername=A\nisfriendsonly=1\nautoinstallmods=0\nnetworkpassword=\nallowdedicatedservers=0\n";
        let c = load_text(file);
        assert!(!c.allowdedicatedservers);
        let text = String::from_utf8(c.to_bytes(Some(file))).unwrap();
        assert!(text.contains("\nallowdedicatedservers=0\n"), "{text}");
        assert_eq!(text.matches("allowdedicatedservers").count(), 1, "{text}");
        assert!(!load_text(text.as_bytes()).allowdedicatedservers);
        let on = PatchConfig {
            allowdedicatedservers: true,
            ..c.clone()
        };
        let text = String::from_utf8(on.to_bytes(Some(text.as_bytes()))).unwrap();
        assert!(text.contains("\nallowdedicatedservers=1\n"), "{text}");
        assert!(load_text(text.as_bytes()).allowdedicatedservers);
    }

    #[test]
    fn allowincomingvoice_is_off_when_absent_and_round_trips() {
        assert!(!PatchConfig::default().allowincomingvoice);
        assert!(!load_text(b"playername=A\nisfriendsonly=1\n").allowincomingvoice);
        assert!(!load_text(b"allowincomingvoice=yes\n").allowincomingvoice);
        let old = b"playername=A\nallowdedicatedservers=1\n";
        let text = String::from_utf8(load_text(old).to_bytes(Some(old))).unwrap();
        assert!(text.ends_with("\nallowincomingvoice=0\n"), "{text}");
        let on = PatchConfig {
            allowincomingvoice: true,
            ..PatchConfig::default()
        };
        let text = saved_text(&on);
        assert!(text.ends_with("\nallowincomingvoice=1\n"), "{text}");
        assert_eq!(text.matches("allowincomingvoice").count(), 1, "{text}");
        assert!(load_text(text.as_bytes()).allowincomingvoice);
        assert!(contracts::conf::early_allow_incoming_voice(text.as_bytes()));
        let off = PatchConfig {
            allowincomingvoice: false,
            ..on.clone()
        };
        let text = String::from_utf8(off.to_bytes(Some(text.as_bytes()))).unwrap();
        assert!(text.ends_with("\nallowincomingvoice=0\n"), "{text}");
        assert!(!contracts::conf::early_allow_incoming_voice(
            text.as_bytes()
        ));
    }

    #[test]
    fn a_save_drops_unknown_keys() {
        let prev = b"toolautolaunchgame=1\r\nplayername=Bob\r\nfoo=bar\r\n";
        let out = String::from_utf8(PatchConfig::from_bytes(prev).to_bytes(Some(prev))).unwrap();
        assert!(out.starts_with("playername=Bob\n"), "{out}");
        assert!(!out.contains("tool") && !out.contains("foo"), "{out}");
    }

    #[test]
    fn debuglog_matches_the_dlls_reader() {
        assert!(load_text(b"debuglog=1\n").debuglog);
        assert!(
            load_text(b"debuglog=2\n").debuglog,
            "any non-zero int is on"
        );
        assert!(
            load_text(b"debuglog= 1abc\r\n").debuglog,
            "leading space, trailing junk"
        );
        assert!(!load_text(b"debuglog=0\n").debuglog);
        assert!(!load_text(b"debuglog=true\n").debuglog, "not an int: off");
        assert!(!load_text(b"debuglog=\n").debuglog);
        assert!(
            !load_text(b"debuglog=99999999999\n").debuglog,
            "failbit: off"
        );
        assert!(load_text(b" debuglog\t=1\n").debuglog);
        assert!(load_text("\u{feff}debuglog=1\n".as_bytes()).debuglog);
        assert!(!load_text("playername=x\n\u{feff}debuglog=1\n".as_bytes()).debuglog);
        assert!(!load_text(b"DebugLog=1\n").debuglog);
        assert!(!load_text(b"debuglog=1\ndebuglog=0\n").debuglog);
        assert!(load_text(b"debuglog=0\ndebuglog=1\n").debuglog);
    }

    #[test]
    fn caps_are_the_dlls_byte_caps() {
        let c = PatchConfig {
            playername: "é".repeat(8),
            ..PatchConfig::default()
        };
        assert!(saved_text(&c).starts_with(&format!("playername={}\n", "é".repeat(7))));
        assert_eq!(
            load_text(b"playername=ABCDEFGHIJKLMNOPQRS\n").playername,
            "ABCDEFGHIJKLMNO"
        );
        let long = format!("networkpassword={}\n", "x".repeat(2000));
        assert_eq!(
            load_text(long.as_bytes()).networkpassword.len(),
            PASSWORD_MAX
        );
        let c = PatchConfig {
            networkpassword: "y".repeat(2000),
            ..PatchConfig::default()
        };
        assert!(
            saved_text(&c).contains(&format!("networkpassword={}\n", "y".repeat(PASSWORD_MAX)))
        );
    }

    #[test]
    fn bool_semantics_match_the_dll() {
        for bad in [
            &b"isfriendsonly=\n"[..],
            b"isfriendsonly=yes\n",
            b"isfriendsonly=0x0\n",
            b"isfriendsonly=0abc\n",
        ] {
            assert!(load_text(bad).isfriendsonly, "{bad:?}");
        }
        let saved = String::from_utf8(load_text(b"isfriendsonly=yes\n").to_bytes(None)).unwrap();
        assert!(saved.contains("isfriendsonly=1\n"), "{saved}");
        assert!(load_text(b"isfriendsonly=2\n").isfriendsonly);
        assert!(!load_text(b"isfriendsonly=0\n").isfriendsonly);
        assert!(!load_text(b"isfriendsonly= 0 \n").isfriendsonly);
        assert!(load_text(b"autoinstallmods=1\n").autoinstallmods);
        assert!(load_text(b"autoinstallmods= 1 \n").autoinstallmods);
        assert!(!load_text(b"autoinstallmods=2\n").autoinstallmods);
        assert!(!load_text(b"autoinstallmods=1abc\n").autoinstallmods);
        assert!(!load_text(b"autoinstallmods=\n").autoinstallmods);
    }

    #[test]
    fn keys_are_exact_and_values_trimmed_like_the_dll() {
        let c = load_text(b"PlayerName=Nope\nisfriendsonly =0\nplayername= Spaced \n");
        assert_eq!(c.playername, "Spaced");
        assert!(!c.isfriendsonly, "a padded key is the key");
        assert_eq!(load_text(b"playername=Win\r\n").playername, "Win");
        assert_eq!(
            load_text("\u{feff}playername=X\n".as_bytes()).playername,
            "X"
        );
    }

    #[test]
    fn empty_values_follow_the_dll() {
        let c = load_text(b"networkpassword=old\nplayername=\nnetworkpassword=\n");
        assert_eq!(
            c.playername, "Unknown Soldier",
            "an empty name keeps the current one"
        );
        assert_eq!(c.networkpassword, "", "an empty password clears it");
    }

    #[test]
    fn reads_with_the_dlls_line_model() {
        assert_eq!(
            load_text(b"playername=Bob\r").playername,
            "Bob",
            "bare CR at EOF"
        );
        assert_eq!(
            load_text(b"playername=Bob\n\x1aplayername=Eve\n").playername,
            "Bob",
            "a Ctrl-Z before the key makes it another key"
        );
        assert_eq!(
            load_text(b"networkpassword=ab\0cd\n").networkpassword,
            "ab",
            "cut at NUL"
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
    fn a_wholly_binary_file_still_yields_defaults_without_panicking() {
        assert_eq!(load_text(&[0xffu8; 512]).playername, "Unknown Soldier");
    }

    #[test]
    fn unchanged_non_utf8_values_are_written_back_byte_for_byte() {
        let original = b"playername=Caf\xE9\nnetworkpassword=p\xFF \xFEw\n".to_vec();
        let mut c = PatchConfig::from_bytes(&original);
        c.isfriendsonly = false;
        let out = c.to_bytes(Some(&original));
        assert!(out.windows(14).any(|w| w == b"playername=Caf"), "{out:?}");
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

    #[test]
    fn the_written_file_parses_back_through_the_dlls_parser() {
        let c = PatchConfig {
            playername: "Name".into(),
            networkpassword: " sec ret ".into(),
            debuglog: true,
            ..PatchConfig::default()
        };
        let mut dll = Conf::default();
        dll.load_into(&c.to_bytes(None));
        assert_eq!(dll.playername, b"Name");
        assert_eq!(dll.networkpassword.expose_bytes(), b"sec ret");
        assert!(dll.isfriendsonly);
        assert!(dll.debuglog);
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
        std::fs::set_permissions(&conf, std::fs::Permissions::from_mode(0o644)).unwrap();
        PatchConfig::default().save(&dir).unwrap();
        assert_eq!(mode(), 0o600);
        assert_eq!(std::fs::read_dir(data_dir(&dir)).unwrap().count(), 1);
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
