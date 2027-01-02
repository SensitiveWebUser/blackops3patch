// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::conf::{key_value, lines, trim_outer};

pub const KEY_PREFIX: &[u8] = b"protection.";
pub const BETA_KEY: &[u8] = b"protection.beta";
pub const ID_MAX: usize = 15;
pub const FREE_BETAS: &[&str] = &[
    "NET-042",
    "STEAM-027",
    "NET-047",
    "CFG-017",
    "STEAM-034",
    "NET-048",
    "NET-050",
    "NET-051",
    "NET-052",
    "NET-054",
    "NET-055",
    "NET-056",
    "STEAM-035",
    "STEAM-036",
    "STEAM-037",
    "STEAM-040",
    "NET-057",
];
pub const ENFORCED_BETAS: &[&str] = &["NET-057"];
pub const RECORD_ONLY_BETAS: &[&str] = &["STEAM-035", "STEAM-037", "STEAM-040"];
pub const UNCOUNTED_BETAS: &[&str] = &["CFG-017"];
pub const SUMMARY_MODULE: &str = "protections";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Mode {
    Off = 0,
    Observe = 1,
    Enforce = 2,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Observe => "observe",
            Mode::Enforce => "enforce",
        }
    }

    pub fn parse(value: &[u8]) -> Option<Mode> {
        let v = trim_outer(value);
        [Mode::Off, Mode::Observe, Mode::Enforce]
            .into_iter()
            .find(|m| v.eq_ignore_ascii_case(m.as_str().as_bytes()))
    }

    /// Anything but 0 and 1 must read as Enforce.
    pub fn from_u8(v: u8) -> Mode {
        match v {
            0 => Mode::Off,
            1 => Mode::Observe,
            _ => Mode::Enforce,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Id {
    buf: [u8; ID_MAX],
    len: u8,
}

impl Id {
    pub fn parse(s: &[u8]) -> Option<Id> {
        if s.len() > ID_MAX {
            return None;
        }
        let dash = s.iter().position(|&c| c == b'-')?;
        let (area, digits) = s.split_at(dash);
        let digits = digits.get(1..)?;
        if area.len() < 2 || !area.iter().all(u8::is_ascii_alphabetic) {
            return None;
        }
        if digits.len() < 3 || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let mut buf = [0u8; ID_MAX];
        for (dst, src) in buf.iter_mut().zip(s) {
            *dst = src.to_ascii_uppercase();
        }
        Some(Id {
            buf,
            len: u8::try_from(s.len()).ok()?,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.buf.get(..usize::from(self.len)).unwrap_or_default()
    }

    pub fn eq_str(&self, s: &str) -> bool {
        self.as_bytes().eq_ignore_ascii_case(s.as_bytes())
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Overrides {
    pub beta: Option<Mode>,
    pub by_id: Vec<(Id, Mode)>,
    pub bad_values: Vec<Id>,
    pub bad_keys: u32,
    pub beta_bad: bool,
}

impl Overrides {
    pub fn mode_of(&self, id: &str) -> Option<Mode> {
        let own = self.by_id.iter().find(|(i, _)| i.eq_str(id));
        own.map(|&(_, mode)| mode)
    }

    pub fn has_bad_value(&self, id: &str) -> bool {
        self.bad_values.iter().any(|i| i.eq_str(id))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    Stable,
    Beta,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lock {
    Enforce,
    Free,
}

impl Lock {
    pub const fn allows(self, m: Mode) -> bool {
        match self {
            Lock::Enforce => matches!(m, Mode::Enforce),
            Lock::Free => true,
        }
    }
}

/// Default, then `protection.beta` (beta only), then the per-id line. Also returns the refused step,
/// unless a later one was allowed. A bad value, with no good line for the id, never ends the
/// enforcement that is `running`.
pub fn effective(
    id: &str,
    stage: Stage,
    default: Mode,
    lock: Lock,
    running: Mode,
    o: &Overrides,
) -> (Mode, Option<Mode>) {
    let own = o.mode_of(id);
    let beta = match stage {
        Stage::Beta => o.beta,
        Stage::Stable => None,
    };
    let mut mode = default;
    let mut refused = None;
    for step in [beta, own].into_iter().flatten() {
        if lock.allows(step) {
            mode = step;
            refused = None;
        } else {
            refused = Some(step);
        }
    }
    let bad_beta = o.beta_bad && o.beta.is_none() && stage == Stage::Beta;
    if own.is_none() && (bad_beta || o.has_bad_value(id)) && running == Mode::Enforce {
        mode = Mode::Enforce;
    }
    (mode, refused)
}

pub fn parse_overrides(file: &[u8]) -> Overrides {
    let mut o = Overrides::default();
    for line in lines(file) {
        let Some((token, value)) = key_value(line) else {
            continue;
        };
        let Some(suffix) = token.strip_prefix(KEY_PREFIX) else {
            continue;
        };
        if token == BETA_KEY {
            match Mode::parse(value) {
                Some(m) => {
                    o.beta = Some(m);
                    o.beta_bad = false;
                }
                None => o.beta_bad = true,
            }
            continue;
        }
        let Some(id) = Id::parse(suffix) else {
            o.bad_keys = o.bad_keys.saturating_add(1);
            continue;
        };
        match Mode::parse(value) {
            Some(m) => {
                o.bad_values.retain(|b| *b != id);
                match o.by_id.iter_mut().find(|(i, _)| *i == id) {
                    Some(slot) => slot.1 = m,
                    None => o.by_id.push((id, m)),
                }
            }
            None => {
                if !o.bad_values.contains(&id) {
                    o.bad_values.push(id);
                }
            }
        }
    }
    o
}

pub fn override_line_id(line: &[u8]) -> Option<Id> {
    let (token, _) = key_value(line)?;
    Id::parse(token.strip_prefix(KEY_PREFIX)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn id(s: &str) -> Id {
        Id::parse(s.as_bytes()).unwrap()
    }

    #[test]
    fn mode_parse_accepts_three_words_case_insensitive_trimmed() {
        assert_eq!(Mode::parse(b" Enforce\t"), Some(Mode::Enforce));
        assert_eq!(Mode::parse(b"OBSERVE"), Some(Mode::Observe));
        assert_eq!(Mode::parse(b"off"), Some(Mode::Off));
        assert_eq!(Mode::parse(b"on"), None);
        assert_eq!(Mode::parse(b""), None);
        assert_eq!(Mode::parse(b"en force"), None);
    }

    #[test]
    fn mode_from_u8_fails_closed() {
        assert_eq!(Mode::from_u8(0), Mode::Off);
        assert_eq!(Mode::from_u8(1), Mode::Observe);
        assert_eq!(Mode::from_u8(2), Mode::Enforce);
        assert_eq!(Mode::from_u8(7), Mode::Enforce);
        assert_eq!(Mode::from_u8(255), Mode::Enforce);
    }

    #[test]
    fn id_parse_validates_shape() {
        assert_eq!(id("NET-034").as_bytes(), b"NET-034");
        assert_eq!(id("net-034").as_bytes(), b"NET-034");
        assert!(id("net-034").eq_str("NeT-034"));
        assert!(Id::parse(b"NET-34").is_none());
        assert!(Id::parse(b"NET034").is_none());
        assert!(Id::parse(b"XX-001-").is_none());
        assert!(Id::parse(b"N-001").is_none());
        assert!(Id::parse(b"NE1-001").is_none());
        assert!(Id::parse(b"-001").is_none());
        assert!(Id::parse(b"").is_none());
        assert!(Id::parse(b"ABCDEFGHIJK-123").is_some());
        assert!(Id::parse(b"ABCDEFGHIJKL-123").is_none());
        assert!(Id::parse(b"NET-0123456789012345").is_none());
        assert!(Id::parse(b"LOBBY-001").is_some());
    }

    #[test]
    fn effective_table() {
        use Lock::{Enforce as LE, Free};
        use Mode::{Enforce, Observe, Off};
        use Stage::{Beta, Stable};
        const ID: &str = "NET-001";
        let modes = [None, Some(Off), Some(Observe), Some(Enforce)];
        let all = |beta, own: Option<Mode>, bad_id, beta_bad| Overrides {
            beta,
            by_id: own.map(|m| (id(ID), m)).into_iter().collect(),
            bad_values: if bad_id { vec![id(ID)] } else { vec![] },
            beta_bad,
            ..Overrides::default()
        };
        let bools = [false, true];
        for stage in [Stable, Beta] {
            for default in [Off, Observe, Enforce] {
                for lock in [LE, Free] {
                    if !lock.allows(default) {
                        continue;
                    }
                    for (beta, own) in modes.iter().flat_map(|b| modes.map(|m| (*b, m))) {
                        let allows = |m: Mode| lock == Free || m == Enforce;
                        let mut want = (default, None);
                        let seen = if stage == Beta { beta } else { None };
                        for step in [seen, own].into_iter().flatten() {
                            want = if allows(step) {
                                (step, None)
                            } else {
                                (want.0, Some(step))
                            };
                        }
                        for (bad_id, beta_bad) in bools.iter().flat_map(|b| bools.map(|c| (*b, c)))
                        {
                            let bad = bad_id || (beta_bad && beta.is_none() && stage == Beta);
                            for running in [Off, Observe, Enforce] {
                                let kept = own.is_none() && bad && running == Enforce;
                                let want = if kept { (Enforce, want.1) } else { want };
                                let o = all(beta, own, bad_id, beta_bad);
                                assert_eq!(
                                    effective(ID, stage, default, lock, running, &o),
                                    want,
                                    "{stage:?} {default:?} {lock:?} {running:?} {o:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
        for (stage, default, lock, beta, own, want) in [
            (Beta, Observe, Free, Some(Enforce), None, (Enforce, None)),
            (Stable, Enforce, LE, None, Some(Off), (Enforce, Some(Off))),
            (Stable, Enforce, Free, Some(Off), None, (Enforce, None)),
            (Beta, Observe, Free, Some(Enforce), Some(Off), (Off, None)),
        ] {
            let o = all(beta, own, false, false);
            assert_eq!(effective(ID, stage, default, lock, default, &o), want);
        }
        let o = parse_overrides(b"protection.beta=off\nprotection.NET-001=bogus\n");
        let read = |running| effective(ID, Beta, Enforce, Free, running, &o).0;
        assert_eq!((read(Enforce), read(Observe)), (Enforce, Off));
        assert_eq!(
            effective("NET-002", Beta, Enforce, Free, Enforce, &o).0,
            Off
        );
    }

    #[test]
    fn overrides_last_line_wins_and_keeps_first_order() {
        let o = parse_overrides(
            b"protection.NET-002=off\nprotection.NET-001=observe\nprotection.net-002=enforce\n\
              protection.beta=off\nprotection.beta=Enforce\n",
        );
        assert_eq!(o.beta, Some(Mode::Enforce));
        assert_eq!(
            o.by_id,
            vec![
                (id("NET-002"), Mode::Enforce),
                (id("NET-001"), Mode::Observe)
            ]
        );
        assert!(o.bad_values.is_empty());
        assert_eq!(o.bad_keys, 0);
    }

    #[test]
    fn overrides_bad_value_is_recorded_not_applied() {
        let o = parse_overrides(
            b"protection.NET-001=observe\nprotection.NET-001=on\n\
              protection.NET-002=maybe\nprotection.NET-003=off\nprotection.NET-003=bogus\n\
              protection.NET-003=enforce\n",
        );
        assert_eq!(
            o.by_id,
            vec![
                (id("NET-001"), Mode::Observe),
                (id("NET-003"), Mode::Enforce)
            ]
        );
        assert_eq!(o.bad_values, vec![id("NET-001"), id("NET-002")]);
        assert_eq!(o.bad_keys, 0);
        let b = parse_overrides(b"protection.beta=nope\n");
        assert_eq!(b.beta, None);
        assert!(b.by_id.is_empty() && b.bad_values.is_empty());
    }

    #[test]
    fn beta_bad_keeps_the_earlier_value_and_clears_on_a_later_good_line() {
        let o = parse_overrides(b"protection.beta=off\nprotection.beta=nope\n");
        assert_eq!(o.beta, Some(Mode::Off));
        assert!(o.beta_bad);
        let o = parse_overrides(b"protection.beta=nope\nprotection.beta=observe\n");
        assert_eq!(o.beta, Some(Mode::Observe));
        assert!(!o.beta_bad);
        let o = parse_overrides(b"protection.beta=\n");
        assert_eq!((o.beta, o.beta_bad), (None, true));
        assert!(!parse_overrides(b"playername=x\n").beta_bad);
    }

    #[test]
    fn overrides_bad_key_is_counted() {
        let o = parse_overrides(
            b"protection.NET-34=off\nprotection.=off\nprotection.beta2=off\nprotection.NET-034\n\
              Protection.NET-034=off\nprotection. NET-034=off\nprotection.NET-035 =off\n",
        );
        assert_eq!(o.bad_keys, 4);
        assert_eq!(o.by_id, vec![(id("NET-035"), Mode::Off)]);
    }

    #[test]
    fn overrides_follow_the_last_value_line_model() {
        let o = parse_overrides(
            b"\xEF\xBB\xBFprotection.NET-001=off\r\nprotection.beta= observe \r\n\x1Aprotection.NET-002=off\n",
        );
        assert_eq!(o.by_id, vec![(id("NET-001"), Mode::Off)]);
        assert_eq!(o.bad_keys, 0);
        assert_eq!(o.beta, Some(Mode::Observe));
        let f = b"protection.NET-001=off\r\nprotection.NET-001=enforce\r\n";
        assert_eq!(
            crate::conf::last_value(f, b"protection.NET-001"),
            Some(b"enforce".as_slice())
        );
        assert_eq!(
            parse_overrides(f).by_id,
            vec![(id("NET-001"), Mode::Enforce)]
        );
        assert_eq!(
            parse_overrides(b"protection.beta=off").beta,
            Some(Mode::Off)
        );
    }

    #[test]
    fn protection_lines_do_not_disturb_other_keys() {
        let plain = b"playername=Ann\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pw\n";
        let mixed = b"protection.beta=observe\nplayername=Ann\nprotection.NET-001=off\n\
                      isfriendsonly=0\nprotection.bogus=1\nautoinstallmods=1\n\
                      networkpassword=pw\nprotection.NET-002=enforce\n";
        let (mut a, mut b) = (crate::conf::Conf::default(), crate::conf::Conf::default());
        a.load_into(plain);
        b.load_into(mixed);
        assert_eq!(a.playername, b.playername);
        assert_eq!(a.isfriendsonly, b.isfriendsonly);
        assert_eq!(a.autoinstallmods, b.autoinstallmods);
        assert_eq!(
            a.networkpassword.expose_bytes(),
            b.networkpassword.expose_bytes()
        );
        assert!(a.protections.by_id.is_empty());
        assert_eq!(b.protections.beta, Some(Mode::Observe));
        assert_eq!(b.protections.by_id.len(), 2);
        assert_eq!(b.protections.bad_keys, 1);
    }

    #[test]
    fn default_file_bytes_unchanged() {
        let mut c = crate::conf::Conf::default();
        c.load_into(b"protection.beta=off\nprotection.NET-001=off\n");
        assert_eq!(
            c.to_bytes(crate::conf::Eol::CrLf),
            crate::conf::Conf::default().to_bytes(crate::conf::Eol::CrLf)
        );
    }

    #[test]
    fn overrides_reset_on_each_load_into() {
        let mut c = crate::conf::Conf::default();
        c.load_into(b"protection.beta=off\nprotection.NET-001=off\nprotection.junk=1\n");
        assert_eq!(c.protections.beta, Some(Mode::Off));
        c.load_into(b"playername=Ann\n");
        assert_eq!(c.protections, Overrides::default());
    }

    #[test]
    fn override_line_id_reads_a_line_as_parse_overrides_does() {
        assert_eq!(
            override_line_id(b"protection.net-042=off"),
            Some(id("NET-042"))
        );
        assert_eq!(
            override_line_id(b"protection.NET-042=bogus\r"),
            Some(id("NET-042"))
        );
        assert_eq!(override_line_id(b"protection.NET-042"), None);
        assert_eq!(override_line_id(b"PROTECTION.NET-042=off"), None);
        assert_eq!(
            override_line_id(b"\xEF\xBB\xBFprotection.NET-042=off"),
            None
        );
        assert_eq!(override_line_id(b"protection.beta=off"), None);
        assert_eq!(override_line_id(b"protection.NET-42=off"), None);
        assert_eq!(override_line_id(b"playername=protection.NET-042"), None);
    }

    fn override_line() -> impl Strategy<Value = (Vec<u8>, Option<Id>)> {
        let id = prop_oneof![
            4 => "[A-Za-z]{2,8}-[0-9]{3,6}",
            1 => "beta",
            2 => "[A-Za-z]{0,3}-?[0-9]{0,4}",
        ];
        let value = prop_oneof!["(off|Observe|ENFORCE)", "[ -~]{0,9}"];
        let prefix = prop_oneof![6 => Just("protection."), 1 => Just("Protection."), 1 => Just("")];
        let blank = "[ \t\r\x0b\x0c]{0,2}";
        let line = (blank, prefix, id, blank, "(\0[ -<>-~]{0,3})?", value).prop_map(
            |(before, prefix, id, after, cut, value)| {
                let line = format!("{before}{prefix}{id}{after}{cut}={value}");
                let named = (prefix == "protection.").then(|| Id::parse(id.as_bytes()));
                (line.into_bytes(), named.flatten())
            },
        );
        let raw = proptest::collection::vec(any::<u8>(), 0..40)
            .prop_filter("one line", |l| {
                !l.contains(&b'\n') && !l.starts_with(b"\xEF\xBB\xBF")
            })
            .prop_map(|l| (l, None));
        prop_oneof![7 => line, 1 => raw]
    }

    proptest! {
        #[test]
        fn override_line_id_agrees_with_parse_overrides((line, named) in override_line()) {
            let o = parse_overrides(&line);
            let seen = o.by_id.first().map(|(i, _)| *i).or(o.bad_values.first().copied());
            prop_assert_eq!(seen, named);
            prop_assert_eq!(override_line_id(&line), seen);
        }

        #[test]
        fn parse_overrides_never_panics(
            lines in proptest::collection::vec(override_line(), 0..100),
            raw in proptest::collection::vec(any::<u8>(), 0..4096),
        ) {
            let lines: Vec<_> = lines.into_iter().map(|(l, _)| l).chain([raw]).collect();
            let _ = parse_overrides(&lines.join(&b'\n'));
        }
    }
}
