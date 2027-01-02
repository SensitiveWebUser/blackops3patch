// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::io;
use std::path::Path;

use contracts::protect::{self, Id, Lock, Mode, Overrides, Stage};
use serde::{Deserialize, Serialize};

macro_rules! beta_ids {
    ($($variant:ident = $id:literal,)*) => {
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        #[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
        pub enum BetaId {
            $(#[serde(rename = $id)] $variant,)*
        }

        impl BetaId {
            pub const ALL: [BetaId; [$($id),*].len()] = [$(BetaId::$variant),*];

            pub fn as_str(self) -> &'static str {
                match self {
                    $(BetaId::$variant => $id,)*
                }
            }
        }
    };
}

beta_ids! {
    Net042 = "NET-042",
    Steam027 = "STEAM-027",
    Net047 = "NET-047",
    Cfg017 = "CFG-017",
    Steam034 = "STEAM-034",
    Net048 = "NET-048",
    Net050 = "NET-050",
    Net051 = "NET-051",
    Net052 = "NET-052",
    Net054 = "NET-054",
    Net055 = "NET-055",
    Net056 = "NET-056",
    Steam035 = "STEAM-035",
    Steam036 = "STEAM-036",
    Steam037 = "STEAM-037",
    Steam040 = "STEAM-040",
    Net057 = "NET-057",
}

impl BetaId {
    fn id(self) -> Option<Id> {
        Id::parse(self.as_str().as_bytes())
    }

    fn default_mode(self) -> Mode {
        if protect::ENFORCED_BETAS.contains(&self.as_str()) {
            Mode::Enforce
        } else {
            Mode::Observe
        }
    }

    fn records_only(self) -> bool {
        protect::RECORD_ONLY_BETAS.contains(&self.as_str())
    }
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum BetaChoice {
    Observe,
    Enforce,
}

impl BetaChoice {
    fn as_str(self) -> &'static str {
        match self {
            BetaChoice::Observe => Mode::Observe.as_str(),
            BetaChoice::Enforce => Mode::Enforce.as_str(),
        }
    }
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Serialize, Clone, PartialEq, Eq, Debug)]
pub struct BetaState {
    pub id: BetaId,
    pub mode: &'static str,
    pub locked: bool,
    pub records_only: bool,
}

fn mode_at_start(o: &Overrides, id: BetaId) -> Mode {
    let default = id.default_mode();
    protect::effective(id.as_str(), Stage::Beta, default, Lock::Free, default, o).0
}

pub fn beta_states(file: &[u8]) -> Vec<BetaState> {
    let o = protect::parse_overrides(file);
    BetaId::ALL
        .into_iter()
        .map(|id| {
            let mode = mode_at_start(&o, id);
            BetaState {
                id,
                mode: mode.as_str(),
                locked: mode == Mode::Off,
                records_only: id.records_only(),
            }
        })
        .collect()
}

pub fn with_beta_choice(file: &[u8], id: BetaId, choice: BetaChoice) -> Option<Vec<u8>> {
    let o = protect::parse_overrides(file);
    if mode_at_start(&o, id) == Mode::Off {
        return None;
    }
    let want = id.id()?;
    let eol: &[u8] = match file.iter().position(|&c| c == b'\n') {
        Some(lf) if lf > 0 && file.get(lf - 1) == Some(&b'\r') => b"\r\n",
        _ => b"\n",
    };

    let mut out = Vec::with_capacity(file.len() + 32);
    let segments = file.split_inclusive(|&c| c == b'\n');
    for (line, segment) in contracts::conf::lines(file).zip(segments) {
        if protect::override_line_id(line) != Some(want) {
            out.extend_from_slice(segment);
        }
    }
    if !out.is_empty() && !out.ends_with(b"\n") {
        out.extend_from_slice(eol);
    }
    out.extend_from_slice(protect::KEY_PREFIX);
    out.extend_from_slice(id.as_str().as_bytes());
    out.push(b'=');
    out.extend_from_slice(choice.as_str().as_bytes());
    out.extend_from_slice(eol);
    Some(out)
}

pub fn read_beta_states(dir: &Path) -> io::Result<Vec<BetaState>> {
    crate::guard::require_game_dir(dir)?;
    Ok(beta_states(
        &crate::config::read_current(dir)?.unwrap_or_default(),
    ))
}

/// `Ok(false)`, file untouched, when the id is off: a hand-written `off` is never overridden.
pub fn set_beta_choice(dir: &Path, id: BetaId, choice: BetaChoice) -> io::Result<bool> {
    crate::guard::require_game_dir(dir)?;
    let current = crate::config::read_current(dir)?.unwrap_or_default();
    match with_beta_choice(&current, id, choice) {
        Some(bytes) => crate::config::write_conf_atomic(dir, &bytes).map(|()| true),
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PatchConfig;
    use crate::test_support::{data_path, stub_game_dir, tmpdir};
    use contracts::files::{CONF_FILE, data_file};
    use std::fs;

    fn lines(file: &[u8]) -> Vec<&[u8]> {
        contracts::conf::lines(file).collect()
    }

    /// The betas that are not in their default mode.
    fn changed(file: &[u8]) -> Vec<(&'static str, &'static str)> {
        beta_states(file)
            .iter()
            .filter(|s| s.mode != s.id.default_mode().as_str())
            .map(|s| (s.id.as_str(), s.mode))
            .collect()
    }

    #[test]
    fn ids_are_the_contracts_free_betas_in_order() {
        let ids: Vec<_> = BetaId::ALL.iter().map(|b| b.as_str()).collect();
        assert_eq!(ids, protect::FREE_BETAS);
        use serde::de::IntoDeserializer;
        use serde::de::value::{Error, StrDeserializer};
        let de = |s: &'static str| -> StrDeserializer<'static, Error> { s.into_deserializer() };
        for b in BetaId::ALL {
            assert_eq!(BetaId::deserialize(de(b.as_str())).unwrap(), b);
        }
        assert!(BetaId::deserialize(de("net-042")).is_err());
        assert_eq!(
            BetaChoice::deserialize(de("enforce")).unwrap(),
            BetaChoice::Enforce
        );
        assert_eq!(
            BetaChoice::deserialize(de("observe")).unwrap(),
            BetaChoice::Observe
        );
        assert!(BetaChoice::deserialize(de("off")).is_err());
    }

    #[test]
    fn the_ids_on_the_wire_are_the_generated_bindings_in_order() {
        let ts = include_str!("../../ui/src/gen/bindings.ts");
        let union = ts
            .split_once("export type BetaId = ")
            .and_then(|(_, r)| r.split_once(';'))
            .map(|(u, _)| u)
            .unwrap();
        let wire: Vec<String> = BetaId::ALL
            .iter()
            .map(|b| serde_json::to_string(b).unwrap())
            .collect();
        assert_eq!(wire.join(" | "), union);
    }

    #[test]
    fn a_choice_touches_only_that_ids_lines() {
        let f = b"playername=A\r\nprotection.NET-034=enforce\r\nprotection.net-042=observe\r\n# mine\r\nprotection.beta=observe\r\n";
        assert_eq!(
            with_beta_choice(f, BetaId::Net042, BetaChoice::Enforce).unwrap(),
            b"playername=A\r\nprotection.NET-034=enforce\r\n# mine\r\nprotection.beta=observe\r\nprotection.NET-042=enforce\r\n"
        );
        assert_eq!(
            with_beta_choice(b"a=1", BetaId::Steam034, BetaChoice::Observe).unwrap(),
            b"a=1\nprotection.STEAM-034=observe\n"
        );
        assert_eq!(
            with_beta_choice(b"", BetaId::Steam027, BetaChoice::Enforce).unwrap(),
            b"protection.STEAM-027=enforce\n"
        );
    }

    #[test]
    fn an_off_line_is_read_only() {
        let f = b"protection.STEAM-027=off\n";
        let s = beta_states(f);
        let st = s.iter().find(|s| s.id == BetaId::Steam027).unwrap();
        assert_eq!((st.mode, st.locked), ("off", true));
        assert_eq!(
            with_beta_choice(f, BetaId::Steam027, BetaChoice::Enforce),
            None
        );
    }

    #[test]
    fn beta_off_locks_every_beta_without_an_id_line() {
        assert!(
            beta_states(b"protection.beta=off\n")
                .iter()
                .all(|s| s.locked && s.mode == "off")
        );
        for s in beta_states(b"") {
            let mode = if s.id == BetaId::Net057 {
                "enforce"
            } else {
                "observe"
            };
            assert_eq!((s.mode, s.locked), (mode, false), "{:?}", s.id);
        }
    }

    #[test]
    fn a_beta_that_enforces_by_default_can_be_set_to_observe() {
        let shown = |f: &[u8]| {
            let s = beta_states(f)
                .into_iter()
                .find(|s| s.id == BetaId::Net057)
                .unwrap();
            s.mode
        };
        assert_eq!(shown(b""), "enforce");
        assert_eq!(shown(b"protection.beta=observe\n"), "observe");
        let f = with_beta_choice(b"", BetaId::Net057, BetaChoice::Observe).unwrap();
        assert_eq!(f, b"protection.NET-057=observe\n");
        assert_eq!(shown(&f), "observe");
    }

    #[test]
    fn only_the_betas_that_never_block_say_so() {
        let wire: Vec<_> = beta_states(b"")
            .iter()
            .map(|s| serde_json::to_value(s).unwrap())
            .filter(|s| s["records_only"] == true)
            .map(|s| s["id"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(wire, ["STEAM-035", "STEAM-037", "STEAM-040"]);
    }

    #[test]
    fn set_beta_choice_leaves_a_locked_file_byte_identical_and_save_keeps_the_new_line() {
        let d = stub_game_dir("labs");
        fs::write(data_path(&d, CONF_FILE), b"protection.NET-042=off\n").unwrap();
        assert!(!set_beta_choice(&d, BetaId::Net042, BetaChoice::Enforce).unwrap());
        assert_eq!(
            fs::read(data_path(&d, CONF_FILE)).unwrap(),
            b"protection.NET-042=off\n"
        );
        assert!(set_beta_choice(&d, BetaId::Steam034, BetaChoice::Enforce).unwrap());
        let mut c = PatchConfig::load(&d).unwrap();
        c.playername = "Q".into();
        c.save(&d).unwrap();
        let s = beta_states(&fs::read(data_path(&d, CONF_FILE)).unwrap());
        let mode = |id| s.iter().find(|b| b.id == id).unwrap().mode;
        assert_eq!(
            (mode(BetaId::Net042), mode(BetaId::Steam034)),
            ("off", "enforce")
        );
        assert_eq!(read_beta_states(&d).unwrap(), s);
    }

    #[test]
    fn labs_reads_what_the_dll_reads() {
        for (f, want) in [
            (
                &b"\xEF\xBB\xBFprotection.NET-042=off\r\n"[..],
                &[("NET-042", "off")][..],
            ),
            (
                b"protection.net-042=off\nprotection.NET-042=enforce\n",
                &[("NET-042", "enforce")],
            ),
            (b"PROTECTION.NET-042=off\n", &[]),
            (b"protection.NET-042=bogus\n", &[]),
            (
                b"protection.NET-042=enforce\n\x1Aprotection.NET-042=off\n",
                &[("NET-042", "enforce")],
            ),
            (b" protection.NET-042 =off\r\r\n", &[("NET-042", "off")]),
            (b"protection.beta=observe\nprotection.NET-057=bogus\n", &[]),
            (
                b"protection.NET-057=observe\nprotection.NET-057=bogus\n",
                &[("NET-057", "observe")],
            ),
        ] {
            assert_eq!(changed(f), want, "{f:?}");
        }
        for (f, kept) in [
            (
                &b"protection.beta=off\nprotection.STEAM-034=enforce\n"[..],
                BetaId::Steam034,
            ),
            (
                b"protection.beta=off\nprotection.NET-057=bogus\n",
                BetaId::Net057,
            ),
        ] {
            for s in beta_states(f) {
                let want = if s.id == kept { "enforce" } else { "off" };
                assert_eq!((s.mode, s.locked), (want, want == "off"), "{:?}", s.id);
            }
        }
    }

    #[test]
    fn a_bad_value_leaves_a_beta_that_enforces_by_default_enforcing_and_can_be_repaired() {
        for beta in ["off", "observe"] {
            let f = format!("protection.beta={beta}\nprotection.NET-057=bogus\n");
            let states = beta_states(f.as_bytes());
            let s = states.iter().find(|s| s.id == BetaId::Net057).unwrap();
            assert_eq!((s.mode, s.locked), ("enforce", false), "{beta}");
            assert_eq!(
                with_beta_choice(f.as_bytes(), BetaId::Net057, BetaChoice::Enforce).unwrap(),
                format!("protection.beta={beta}\nprotection.NET-057=enforce\n").as_bytes()
            );
        }
    }

    #[test]
    fn a_choice_drops_every_line_the_dll_would_read_for_that_id_and_nothing_else() {
        let f =
            b"protection.net-042=off\r\nPROTECTION.NET-042=off\r\nprotection.NET-042=observe\r\n";
        assert_eq!(
            with_beta_choice(f, BetaId::Net042, BetaChoice::Enforce).unwrap(),
            b"PROTECTION.NET-042=off\r\nprotection.NET-042=enforce\r\n"
        );
        assert_eq!(
            with_beta_choice(
                b"protection.NET-042=maybe\nb=2\n",
                BetaId::Net042,
                BetaChoice::Observe
            )
            .unwrap(),
            b"b=2\nprotection.NET-042=observe\n"
        );
    }

    #[test]
    fn a_bom_is_kept_byte_for_byte() {
        assert!(
            with_beta_choice(b"\xEF\xBB\xBFa=1\n", BetaId::Net042, BetaChoice::Enforce)
                .unwrap()
                .starts_with(b"\xEF\xBB\xBFa=1\n")
        );
        assert_eq!(
            with_beta_choice(
                b"\xEF\xBB\xBFprotection.NET-042=observe\nb=2\n",
                BetaId::Net042,
                BetaChoice::Enforce
            )
            .unwrap(),
            b"b=2\nprotection.NET-042=enforce\n"
        );
    }

    #[test]
    fn what_was_chosen_is_what_the_dll_reads_back() {
        for f in [
            &b""[..],
            b"a=1",
            b"protection.beta=enforce\r\n",
            b"protection.NET-042=enforce\nprotection.NET-042=bogus\n",
            b"x\n\x1Atail",
            b"\xEF\xBB\xBFprotection.NET-042=observe\r\r\n protection.STEAM-034 =enforce\r",
        ] {
            for id in BetaId::ALL {
                for choice in [BetaChoice::Observe, BetaChoice::Enforce] {
                    let out = with_beta_choice(f, id, choice).unwrap();
                    let mut want = beta_states(f);
                    for s in want.iter_mut().filter(|s| s.id == id) {
                        s.mode = choice.as_str();
                    }
                    assert_eq!(beta_states(&out), want, "{f:?}");
                    assert_eq!(lines(&out).len(), lines(f).len() + 1 - removed(f, id));
                }
            }
        }
    }

    fn removed(f: &[u8], id: BetaId) -> usize {
        let want = Id::parse(id.as_str().as_bytes()).unwrap();
        lines(f)
            .iter()
            .filter(|l| protect::override_line_id(l) == Some(want))
            .count()
    }

    #[test]
    fn labs_and_settings_saves_keep_each_other_in_both_orders() {
        let d = stub_game_dir("order");
        set_beta_choice(&d, BetaId::Net042, BetaChoice::Enforce).unwrap();
        let mut c = PatchConfig::load(&d).unwrap();
        c.playername = "Z".into();
        c.save(&d).unwrap();
        assert_eq!(
            beta_states(&fs::read(data_path(&d, CONF_FILE)).unwrap())[0].mode,
            "enforce",
            "save keeps the Labs line"
        );
        c.playername = "Y".into();
        c.save(&d).unwrap();
        set_beta_choice(&d, BetaId::Steam034, BetaChoice::Enforce).unwrap();
        assert_eq!(
            PatchConfig::load(&d).unwrap().playername,
            "Y",
            "Labs keeps the saved name"
        );
    }

    #[cfg(unix)]
    #[test]
    fn set_beta_choice_refuses_a_linked_conf_and_leaves_its_target_alone() {
        let d = stub_game_dir("labs-link");
        let victim = tmpdir("labs-victim");
        fs::write(victim.join("v"), b"x=1\n").unwrap();
        std::os::unix::fs::symlink(victim.join("v"), data_path(&d, CONF_FILE)).unwrap();
        let e = set_beta_choice(&d, BetaId::Net042, BetaChoice::Enforce).unwrap_err();
        assert_eq!(crate::ErrorCode::from_io(&e), crate::ErrorCode::LinkedFile);
        assert_eq!(fs::read(victim.join("v")).unwrap(), b"x=1\n");
    }

    #[test]
    fn set_beta_choice_refuses_a_folder_without_the_game() {
        let d = tmpdir("labs-plain");
        assert!(set_beta_choice(&d, BetaId::Net042, BetaChoice::Enforce).is_err());
        assert!(read_beta_states(&d).is_err());
        assert!(!data_file(&d, CONF_FILE).exists());
    }
}
