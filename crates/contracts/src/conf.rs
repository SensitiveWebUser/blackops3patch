// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

pub const PLAYERNAME_MAX: usize = 15;
pub const PASSWORD_MAX: usize = 1023;
pub const DEFAULT_PLAYERNAME: &[u8] = b"Unknown Soldier";

pub const PLAYERNAME_KEY: &[u8] = b"playername";
pub const ISFRIENDSONLY_KEY: &[u8] = b"isfriendsonly";
pub const AUTOINSTALLMODS_KEY: &[u8] = b"autoinstallmods";
pub const NETWORKPASSWORD_KEY: &[u8] = b"networkpassword";
pub const DEBUGLOG_KEY: &[u8] = b"debuglog";

pub const DEVDUMP_KEY: &[u8] = b"devdump";

pub const PRIVACYMODE_KEY: &[u8] = b"privacymode";

pub const ALLOWDEDICATED_KEY: &[u8] = b"allowdedicatedservers";

pub const ALLOWINCOMINGVOICE_KEY: &[u8] = b"allowincomingvoice";

const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

#[derive(Clone, Default)]
pub struct SecretBytes(zeroize::Zeroizing<Vec<u8>>);

impl core::fmt::Debug for SecretBytes {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("<redacted>")
    }
}

impl SecretBytes {
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(zeroize::Zeroizing::new(bytes))
    }

    pub fn expose_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct Conf {
    pub playername: Vec<u8>,
    pub isfriendsonly: i32,
    pub autoinstallmods: i32,
    pub networkpassword: SecretBytes,
    pub debuglog: bool,
    pub protections: crate::protect::Overrides,
    pub privacymode: bool,
    pub allowdedicatedservers: bool,
    pub allowincomingvoice: bool,
}

impl Default for Conf {
    fn default() -> Self {
        Self {
            playername: DEFAULT_PLAYERNAME.to_vec(),
            isfriendsonly: 1,
            autoinstallmods: 0,
            networkpassword: SecretBytes::default(),
            debuglog: false,
            protections: crate::protect::Overrides::default(),
            privacymode: false,
            allowdedicatedservers: true,
            allowincomingvoice: false,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Eol {
    CrLf,
    Lf,
}

impl Eol {
    fn bytes(self) -> &'static [u8] {
        match self {
            Eol::CrLf => b"\r\n",
            Eol::Lf => b"\n",
        }
    }
}

pub const TRIM_BYTES: &[u8] = b" \t\n\x0B\x0C\r";

pub fn is_trim_byte(b: u8) -> bool {
    TRIM_BYTES.contains(&b)
}

pub fn trim_outer(v: &[u8]) -> &[u8] {
    let start = v.iter().position(|&b| !is_trim_byte(b)).unwrap_or(v.len());
    let end = v
        .iter()
        .rposition(|&b| !is_trim_byte(b))
        .map_or(start, |i| i.saturating_add(1));
    v.get(start..end).unwrap_or_default()
}

pub fn trim_outer_str(s: &str) -> &str {
    s.trim_matches(|c: char| u8::try_from(c).is_ok_and(is_trim_byte))
}

/// Trim, cap at `max`, cut at NUL, trim again (a cut can expose inner whitespace).
/// Keep the order in sync with the installer's `sanitize`.
pub fn clean_value(raw: &[u8], max: usize) -> &[u8] {
    trim_outer(until_nul(truncate(trim_outer(raw), max)))
}

pub(crate) fn until_nul(b: &[u8]) -> &[u8] {
    b.split(|&c| c == 0).next().unwrap_or(b)
}

fn split_assignment(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let sep = line.iter().position(|&c| c == b'=')?;
    let (token, rest) = line.split_at(sep);
    Some((token, rest.get(1..).unwrap_or_default()))
}

pub fn key_value(line: &[u8]) -> Option<(&[u8], &[u8])> {
    let (token, value) = split_assignment(line)?;
    Some((trim_outer(until_nul(token)), value))
}

impl Conf {
    // CFG-001: Over-long values in the settings file.
    // CFG-002: A typo turning friends-only mode off.
    /// Last line for a key wins. `debuglog`, `privacymode`, `allowdedicatedservers`,
    /// `allowincomingvoice` and `protection.*` reset to their defaults on every call; a missing
    /// file must not reach this.
    pub fn load_into(&mut self, file: &[u8]) {
        self.debuglog = false;
        self.allowincomingvoice = false;
        self.protections = crate::protect::parse_overrides(file);
        let privacy_now = core::mem::replace(&mut self.privacymode, false);
        let dedicated_now = core::mem::replace(&mut self.allowdedicatedservers, true);
        let friends_now = self.isfriendsonly;
        for line in lines(file) {
            let Some((key, val)) = key_value(line) else {
                continue;
            };
            match key {
                PLAYERNAME_KEY => {
                    let val = clean_value(val, PLAYERNAME_MAX);
                    if !val.is_empty() {
                        self.playername = val.to_vec();
                    }
                }
                ISFRIENDSONLY_KEY => {
                    self.isfriendsonly = parse_flag(val).unwrap_or(friends_now);
                }
                AUTOINSTALLMODS_KEY => {
                    self.autoinstallmods = i32::from(parse_flag(val) == Some(1));
                }
                NETWORKPASSWORD_KEY => {
                    self.networkpassword =
                        SecretBytes::new(clean_value(val, PASSWORD_MAX).to_vec());
                }
                DEBUGLOG_KEY => self.debuglog = debuglog_on(val),
                PRIVACYMODE_KEY => {
                    self.privacymode = match parse_flag(val) {
                        Some(0) => false,
                        Some(1) => true,
                        _ => privacy_now,
                    };
                }
                ALLOWDEDICATED_KEY => {
                    self.allowdedicatedservers = parse_flag(val).map_or(dedicated_now, |n| n != 0);
                }
                ALLOWINCOMINGVOICE_KEY => self.allowincomingvoice = incoming_voice_on(val),
                _ => {}
            }
        }
    }

    pub fn to_bytes(&self, eol: Eol) -> Vec<u8> {
        let eol = eol.bytes();
        let mut out = Vec::with_capacity(
            self.playername
                .len()
                .saturating_add(self.networkpassword.expose_bytes().len())
                .saturating_add(160),
        );
        let mut line = |key: &[u8], val: &[u8]| {
            out.extend_from_slice(key);
            out.push(b'=');
            out.extend_from_slice(val);
            out.extend_from_slice(eol);
        };
        let flag = |on: bool| -> &'static [u8] { if on { b"1" } else { b"0" } };
        line(PLAYERNAME_KEY, trim_outer(until_nul(&self.playername)));
        line(ISFRIENDSONLY_KEY, self.isfriendsonly.to_string().as_bytes());
        line(
            AUTOINSTALLMODS_KEY,
            self.autoinstallmods.to_string().as_bytes(),
        );
        line(
            NETWORKPASSWORD_KEY,
            trim_outer(until_nul(self.networkpassword.expose_bytes())),
        );
        line(DEBUGLOG_KEY, flag(self.debuglog));
        line(PRIVACYMODE_KEY, flag(self.privacymode));
        line(ALLOWDEDICATED_KEY, flag(self.allowdedicatedservers));
        line(ALLOWINCOMINGVOICE_KEY, flag(self.allowincomingvoice));
        out
    }
}

fn truncate(b: &[u8], max: usize) -> &[u8] {
    b.get(..max).unwrap_or(b)
}

#[derive(Clone, Debug)]
struct Lines<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Lines<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        if self.rest.is_empty() {
            return None;
        }
        let line = match self.rest.iter().position(|&c| c == b'\n') {
            Some(lf) => {
                let (line, tail) = self.rest.split_at(lf);
                self.rest = tail.get(1..).unwrap_or_default();
                line
            }
            None => core::mem::take(&mut self.rest),
        };
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }
}

pub fn lines(file: &[u8]) -> impl Iterator<Item = &[u8]> {
    Lines {
        rest: file.strip_prefix(UTF8_BOM).unwrap_or(file),
    }
}

fn debuglog_on(value: &[u8]) -> bool {
    istream_int(value).is_some_and(|n| n != 0)
}

/// Reads ONLY debuglog: anything else before the build check would write an unverified exe.
pub fn early_debuglog(file: &[u8]) -> Option<bool> {
    last_value(file, DEBUGLOG_KEY).map(debuglog_on)
}

fn incoming_voice_on(value: &[u8]) -> bool {
    parse_flag(value) == Some(1)
}

pub fn early_allow_incoming_voice(file: &[u8]) -> bool {
    last_value(file, ALLOWINCOMINGVOICE_KEY).is_some_and(incoming_voice_on)
}

pub fn last_value<'a>(file: &'a [u8], key: &[u8]) -> Option<&'a [u8]> {
    lines(file)
        .filter_map(key_value)
        .filter(|(k, _)| *k == key)
        .map(|(_, val)| val)
        .last()
}

fn int_prefix(s: &[u8]) -> Option<(i32, &[u8])> {
    let (negative, s) = match s {
        [b'-', rest @ ..] => (true, rest),
        [b'+', rest @ ..] => (false, rest),
        _ => (false, s),
    };
    let (digits, rest) = s.split_at(s.iter().take_while(|c| c.is_ascii_digit()).count());
    if digits.is_empty() {
        return None;
    }
    let magnitude = digits.iter().fold(0i64, |m, &c| {
        m.saturating_mul(10)
            .saturating_add(i64::from(c.wrapping_sub(b'0')))
    });
    let value = if negative {
        magnitude.saturating_neg()
    } else {
        magnitude
    };
    Some((i32::try_from(value).ok()?, rest))
}

pub fn parse_flag(field: &[u8]) -> Option<i32> {
    int_prefix(trim_outer(field)).and_then(|(n, rest)| rest.is_empty().then_some(n))
}

pub fn istream_int(s: &[u8]) -> Option<i32> {
    int_prefix(trim_outer(s)).map(|(n, _)| n)
}

mod change;
pub use change::{ChangeDetector, FileStamp, Stat};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowincomingvoice_is_on_only_for_exactly_1() {
        assert!(!Conf::default().allowincomingvoice);
        assert!(!loaded(b"playername=A\n").allowincomingvoice);
        for on in [
            &b"allowincomingvoice=1\n"[..],
            b"allowincomingvoice= 1\r\n",
            b" allowincomingvoice =+1\n",
            b"allowincomingvoice=0\nallowincomingvoice=1\n",
        ] {
            assert!(loaded(on).allowincomingvoice, "{on:?}");
            assert!(early_allow_incoming_voice(on), "{on:?}");
        }
        for off in [
            &b"allowincomingvoice=0\n"[..],
            b"allowincomingvoice=2\n",
            b"allowincomingvoice=-1\n",
            b"allowincomingvoice=yes\n",
            b"allowincomingvoice=\n",
            b"allowincomingvoice=1x\n",
            b"AllowIncomingVoice=1\n",
            b"allowincomingvoice=1\nallowincomingvoice=on\n",
            b"",
        ] {
            assert!(!loaded(off).allowincomingvoice, "{off:?}");
            assert!(!early_allow_incoming_voice(off), "{off:?}");
        }
    }

    #[test]
    fn allowincomingvoice_resets_on_every_load_and_round_trips() {
        let mut c = loaded(b"allowincomingvoice=1\n");
        c.load_into(b"playername=A\n");
        assert!(!c.allowincomingvoice);
        let on = Conf {
            allowincomingvoice: true,
            ..Conf::default()
        };
        let b = on.to_bytes(Eol::Lf);
        assert!(b.ends_with(b"\nallowincomingvoice=1\n"));
        assert!(loaded(&b).allowincomingvoice);
        assert!(early_allow_incoming_voice(&on.to_bytes(Eol::CrLf)));
        let off = Conf::default().to_bytes(Eol::Lf);
        assert!(off.ends_with(b"\nallowincomingvoice=0\n"));
    }

    #[test]
    fn allowdedicated_default_on_when_missing() {
        assert!(Conf::default().allowdedicatedservers);
        assert!(loaded(b"playername=A\n").allowdedicatedservers);
        let mut c = loaded(b"allowdedicatedservers=0\n");
        assert!(!c.allowdedicatedservers);
        c.load_into(b"playername=A\n");
        assert!(c.allowdedicatedservers);
    }

    #[test]
    fn allowdedicated_zero_is_off_nonzero_on() {
        assert!(!loaded(b"allowdedicatedservers=0\n").allowdedicatedservers);
        assert!(!loaded(b"allowdedicatedservers= 0\r\n").allowdedicatedservers);
        for on in [&b"1"[..], b"2", b"-1", b" 7"] {
            let f = [&b"allowdedicatedservers="[..], on, b"\n"].concat();
            assert!(loaded(&f).allowdedicatedservers, "{on:?}");
        }
        assert!(
            !loaded(b"allowdedicatedservers=1\nallowdedicatedservers=0\n").allowdedicatedservers
        );
        assert!(loaded(b"AllowDedicatedServers=0\n").allowdedicatedservers);
    }

    #[test]
    fn allowdedicated_unparsable_keeps_current() {
        let mut c = loaded(b"allowdedicatedservers=0\n");
        for bad in [
            &b"allowdedicatedservers=off\n"[..],
            b"allowdedicatedservers=\n",
        ] {
            c.load_into(bad);
            assert!(!c.allowdedicatedservers, "{bad:?}");
        }
        c.load_into(b"allowdedicatedservers=1\n");
        c.load_into(b"allowdedicatedservers=yes\n");
        assert!(c.allowdedicatedservers);
    }

    #[test]
    fn writer_round_trips_allowdedicated() {
        let off = Conf {
            allowdedicatedservers: false,
            ..Conf::default()
        };
        let b = off.to_bytes(Eol::Lf);
        assert!(b.ends_with(b"\nallowdedicatedservers=0\nallowincomingvoice=0\n"));
        assert!(!loaded(&b).allowdedicatedservers);
        assert!(!loaded(&off.to_bytes(Eol::CrLf)).allowdedicatedservers);
        let on = Conf::default().to_bytes(Eol::Lf);
        assert!(on.ends_with(b"\nallowdedicatedservers=1\nallowincomingvoice=0\n"));
        assert!(loaded(&on).allowdedicatedservers);
    }

    #[test]
    fn privacymode_defaults_off_and_parses_0_and_1() {
        assert!(!Conf::default().privacymode);
        assert!(loaded(b"privacymode=1\n").privacymode);
        assert!(loaded(b"privacymode= 1\r\n").privacymode);
        assert!(!loaded(b"privacymode=0\n").privacymode);
        assert!(
            !loaded(b"privacymode=1\nprivacymode=0\n").privacymode,
            "last wins"
        );
        assert!(!loaded(b"PrivacyMode=1\n").privacymode);
        assert!(loaded(b" privacymode =1\n").privacymode);
    }

    #[test]
    fn privacymode_bad_value_keeps_the_current_value_and_absent_is_off() {
        let mut c = Conf::default();
        c.load_into(b"privacymode=1\n");
        for bad in [
            &b"privacymode=yes\n"[..],
            b"privacymode=2\n",
            b"privacymode=\n",
            b"privacymode=-1\n",
            b"privacymode=1x\n",
        ] {
            c.load_into(bad);
            assert!(c.privacymode, "{:?}", String::from_utf8_lossy(bad));
        }
        c.load_into(b"privacymode=0\n");
        assert!(!c.privacymode);
        c.load_into(b"privacymode=on\n");
        assert!(!c.privacymode, "a bad value keeps off too");
        c.load_into(b"privacymode=1\n");
        c.load_into(b"playername=Ann\n");
        assert!(!c.privacymode, "absent is off");
    }

    #[test]
    fn privacymode_round_trips() {
        let on = Conf {
            privacymode: true,
            ..Conf::default()
        };
        for eol in [Eol::Lf, Eol::CrLf] {
            assert!(loaded(&on.to_bytes(eol)).privacymode);
            assert!(!loaded(&Conf::default().to_bytes(eol)).privacymode);
        }
        let a = loaded(b"playername=Ann\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pw\n");
        let b = loaded(
            b"privacymode=1\nplayername=Ann\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pw\n",
        );
        assert_eq!(
            (&a.playername, a.isfriendsonly, a.autoinstallmods),
            (&b.playername, b.isfriendsonly, b.autoinstallmods)
        );
        assert_eq!(pw(&a), pw(&b));
    }

    fn loaded(file: &[u8]) -> Conf {
        let mut c = Conf::default();
        c.load_into(file);
        c
    }

    fn pw(c: &Conf) -> &[u8] {
        c.networkpassword.expose_bytes()
    }

    fn split(file: &[u8]) -> Vec<&[u8]> {
        lines(file).collect()
    }

    fn unhex(s: &str) -> Vec<u8> {
        if s == "-" {
            return Vec::new();
        }
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn shared_trim_vectors() -> Vec<(Vec<u8>, Vec<u8>)> {
        include_str!("trim_vectors.txt")
            .lines()
            .map(|l| l.split('#').next().unwrap().trim())
            .filter(|l| !l.is_empty())
            .map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                assert_eq!(f.len(), 2, "malformed vector line {l:?}");
                (unhex(f[0]), unhex(f[1]))
            })
            .collect()
    }

    #[test]
    fn trim_outer_matches_the_shared_vectors() {
        let v = shared_trim_vectors();
        assert!(v.len() >= 25, "the vector file was not read: {}", v.len());
        for (input, want) in v {
            assert!(
                std::str::from_utf8(&input).is_ok(),
                "shared vectors must be UTF-8 (the UI reads them): {input:?}"
            );
            assert_eq!(trim_outer(&input), want.as_slice(), "{input:?}");
            let s = std::str::from_utf8(&input).unwrap();
            assert_eq!(trim_outer_str(s).as_bytes(), want.as_slice(), "{input:?}");
        }
    }

    #[test]
    fn trim_set_is_exactly_the_six_c_locale_isspace_bytes() {
        assert_eq!(TRIM_BYTES, b" \t\n\x0B\x0C\r");
        for b in 0..=255u8 {
            assert_eq!(
                is_trim_byte(b),
                matches!(b, b' ' | b'\t' | b'\n' | 0x0B | 0x0C | b'\r'),
                "{b:#04x}"
            );
            let lone = [b];
            let want: &[u8] = if is_trim_byte(b) { b"" } else { &lone };
            assert_eq!(trim_outer(&lone), want, "{b:#04x}");
        }
        for b in [0x85u8, 0xA0, 0x00, 0x1A] {
            assert_eq!(trim_outer(&[b' ', b, b' ']), [b]);
        }
    }

    #[test]
    fn trim_is_idempotent_and_never_touches_inner_bytes() {
        for (input, _) in shared_trim_vectors() {
            let once = trim_outer(&input);
            assert_eq!(trim_outer(once), once);
        }
        assert_eq!(trim_outer(b" a \r\n b "), b"a \r\n b");
    }

    #[test]
    fn clean_value_trims_then_caps_then_cuts_at_nul_then_trims_again() {
        assert_eq!(clean_value(b"  pw  ", 1023), b"pw");
        assert_eq!(
            clean_value(b"   ABCDEFGHIJKLMNOPQ", PLAYERNAME_MAX),
            b"ABCDEFGHIJKLMNO"
        );
        assert_eq!(
            clean_value(b"ABCDEFGHIJKLMN Z", PLAYERNAME_MAX),
            b"ABCDEFGHIJKLMN"
        );
        assert_eq!(clean_value(b"ab \0cd", 1023), b"ab");
        assert_eq!(clean_value(b" \0x", 1023), b"");
        assert_eq!(clean_value(b" \t\r\n ", 1023), b"");
        assert_eq!(clean_value(b"a b", 1023), b"a b");
    }

    #[test]
    fn load_trims_the_outer_whitespace_of_name_and_password() {
        for (raw, want) in [
            (&b" pw"[..], &b"pw"[..]),
            (b"pw ", b"pw"),
            (b"\tpw\t", b"pw"),
            (b" \x0B\x0Cpw\x0C\x0B ", b"pw"),
            (b"p w", b"p w"),
            (b"  p \t w  ", b"p \t w"),
        ] {
            let file = [
                b"playername=".as_slice(),
                raw,
                b"\nnetworkpassword=",
                raw,
                b"\n",
            ]
            .concat();
            let c = loaded(&file);
            assert_eq!(c.playername, want, "name {raw:?}");
            assert_eq!(pw(&c), want, "password {raw:?}");
        }
        let c = loaded(b"playername=\r Win \r\r\nnetworkpassword=\rpw\r\r\r\n");
        assert_eq!(c.playername, b"Win");
        assert_eq!(pw(&c), b"pw");
        assert_eq!(pw(&loaded(b"networkpassword= pw \r\n")), b"pw");
        assert_eq!(pw(&loaded(b"networkpassword=pw \r")), b"pw");
        assert_eq!(loaded(b"isfriendsonly= 0 \n").isfriendsonly, 0);
    }

    #[test]
    fn whitespace_only_values_follow_the_empty_value_rules() {
        let mut c = loaded(b"playername=Tester\nnetworkpassword=secret\n");
        c.load_into(b"playername= \t \r\nnetworkpassword=\t \x0B\r\n");
        assert_eq!(
            c.playername, b"Tester",
            "a blank name keeps the current one"
        );
        assert!(pw(&c).is_empty(), "a blank password clears it");
        assert_eq!(loaded(b"playername=   \n").playername, b"Unknown Soldier");
    }

    #[test]
    fn caps_apply_to_the_trimmed_value() {
        let name = [b"playername=    ".as_slice(), &[b'n'; 15], b"    \n"].concat();
        assert_eq!(loaded(&name).playername, [b'n'; 15].as_slice());
        let file = [
            b"networkpassword=".as_slice(),
            &[b' '; 40],
            &[b'z'; 1023],
            &[b' '; 40],
            b"\n",
        ]
        .concat();
        assert_eq!(pw(&loaded(&file)), [b'z'; 1023].as_slice());
        let file = [b"networkpassword=".as_slice(), &[b'z'; 1022], b" yy\n"].concat();
        assert_eq!(pw(&loaded(&file)), [b'z'; 1022].as_slice());
        assert_eq!(loaded(b"playername= \0x\n").playername, b"Unknown Soldier");
        assert_eq!(pw(&loaded(b"networkpassword= ab \0cd\n")), b"ab");
    }

    #[test]
    fn writer_never_emits_outer_whitespace() {
        let c = Conf {
            playername: b" Name\t".to_vec(),
            networkpassword: SecretBytes::new(b"\r p w \x0B".to_vec()),
            ..Conf::default()
        };
        assert_eq!(
            c.to_bytes(Eol::Lf),
            b"playername=Name\nisfriendsonly=1\nautoinstallmods=0\nnetworkpassword=p w\n\
              debuglog=0\nprivacymode=0\nallowdedicatedservers=1\nallowincomingvoice=0\n"
        );
    }

    const DEFAULT_LF: &[u8] = b"playername=Unknown Soldier\nisfriendsonly=1\nautoinstallmods=0\n\
        networkpassword=\ndebuglog=0\nprivacymode=0\nallowdedicatedservers=1\nallowincomingvoice=0\n";

    #[test]
    fn defaults() {
        let c = Conf::default();
        assert_eq!(c.playername, b"Unknown Soldier");
        assert_eq!(c.isfriendsonly, 1);
        assert_eq!(c.autoinstallmods, 0);
        assert!(pw(&c).is_empty());
        assert!(!c.debuglog);
        assert!(!c.privacymode);
        assert!(c.allowdedicatedservers);
        assert!(!c.allowincomingvoice);
        assert_eq!(c.protections, crate::protect::Overrides::default());
    }

    #[test]
    fn default_file_bytes_crlf() {
        let b = Conf::default().to_bytes(Eol::CrLf);
        assert_eq!(
            b,
            b"playername=Unknown Soldier\r\nisfriendsonly=1\r\nautoinstallmods=0\r\nnetworkpassword=\r\n\
              debuglog=0\r\nprivacymode=0\r\nallowdedicatedservers=1\r\nallowincomingvoice=0\r\n"
        );
        assert_eq!(Conf::default().to_bytes(Eol::Lf), DEFAULT_LF);
    }

    #[test]
    fn writer_writes_every_key_in_order() {
        let c = Conf {
            debuglog: true,
            isfriendsonly: -1,
            networkpassword: SecretBytes::new(b"p w".to_vec()),
            privacymode: true,
            allowdedicatedservers: false,
            allowincomingvoice: true,
            ..Conf::default()
        };
        assert_eq!(
            c.to_bytes(Eol::Lf),
            b"playername=Unknown Soldier\nisfriendsonly=-1\nautoinstallmods=0\nnetworkpassword=p w\n\
              debuglog=1\nprivacymode=1\nallowdedicatedservers=0\nallowincomingvoice=1\n"
        );
        assert_eq!(
            loaded(b"devdump=1\nfoo=bar\n").to_bytes(Eol::Lf),
            DEFAULT_LF
        );
    }

    #[test]
    fn secret_bytes_debug_is_redacted() {
        let c = loaded(b"networkpassword=hunter2\n");
        assert!(!format!("{c:?}").contains("hunter2"));
        assert_eq!(format!("{:?}", c.networkpassword), "<redacted>");
    }

    #[test]
    fn lines_vectors() {
        assert!(split(b"").is_empty());
        assert_eq!(split(b"a"), [b"a".as_slice()]);
        assert_eq!(split(b"a\n"), [b"a".as_slice()]);
        assert_eq!(split(b"a\n\n"), [b"a".as_slice(), b""]);
        assert_eq!(split(b"\n"), [b"".as_slice()]);
        assert_eq!(split(b"a\r\nb"), [b"a".as_slice(), b"b"]);
        assert_eq!(split(b"pw\r\r\n"), [b"pw\r".as_slice()]);
        assert_eq!(split(b"a\rb\r"), [b"a\rb".as_slice()]);
        assert_eq!(split(b"ab\x1Acd\nef\n"), [b"ab\x1Acd".as_slice(), b"ef"]);
        assert_eq!(split(b"\xEF\xBB\xBFa\nb"), [b"a".as_slice(), b"b"]);
        assert_eq!(
            split(b"\xEF\xBB\xBF\xEF\xBB\xBFa"),
            [b"\xEF\xBB\xBFa".as_slice()]
        );
        assert_eq!(
            split(b"a\n\xEF\xBB\xBFb"),
            [b"a".as_slice(), b"\xEF\xBB\xBFb"]
        );
        assert!(split(b"\xEF\xBB\xBF").is_empty());
        assert_eq!(pw(&loaded(b"networkpassword=p\rw\r\n")), b"p\rw");
        assert_eq!(pw(&loaded(b"networkpassword=ab\x1Acd\n")), b"ab\x1Acd");
    }

    #[test]
    fn parse_flag_vectors() {
        let cases: &[(&[u8], Option<i32>)] = &[
            (b"1", Some(1)),
            (b"0", Some(0)),
            (b" 1 ", Some(1)),
            (b"\t-1\r", Some(-1)),
            (b"+1", Some(1)),
            (b"-0", Some(0)),
            (b"007", Some(7)),
            (b"2147483647", Some(i32::MAX)),
            (b"-2147483648", Some(i32::MIN)),
            (b"2147483648", None),
            (b"-2147483649", None),
            (b"99999999999", None),
            (b"", None),
            (b"  ", None),
            (b"-", None),
            (b"+", None),
            (b"--1", None),
            (b"+-1", None),
            (b"- 1", None),
            (b"1 2", None),
            (b"1abc", None),
            (b"0x1", None),
            (b"1e5", None),
            (b"1.5", None),
            (b"yes", None),
            (b"true", None),
            (b"\xEF\xBB\xBF1", None),
            (b"1\0", None),
        ];
        for (input, want) in cases {
            assert_eq!(parse_flag(input), *want, "{input:?}");
        }
        let zeros_then_one = [b"0".repeat(60), b"1".to_vec()].concat();
        assert_eq!(parse_flag(&zeros_then_one), Some(1));
    }

    #[test]
    fn istream_int_vectors() {
        let zeros_then_one = [b"0".repeat(37), b"1".to_vec()].concat();
        let padded_min = [b"  -".as_slice(), &b"0".repeat(50), b"2147483648"].concat();
        let cases: &[(&[u8], Option<i32>)] = &[
            (b"1", Some(1)),
            (b" 1", Some(1)),
            (b"+1", Some(1)),
            (b"-1", Some(-1)),
            (b"1abc", Some(1)),
            (b"abc", None),
            (b"", None),
            (b"2", Some(2)),
            (b"2147483647", Some(i32::MAX)),
            (b"2147483648", None),
            (b"-2147483648", Some(i32::MIN)),
            (b"-2147483649", None),
            (b"0x10", Some(0)),
            (b"\t5", Some(5)),
            (b"\x0B7", Some(7)),
            (b"\x0C8", Some(8)),
            (b"\r\n9", Some(9)),
            (b"1 2", Some(1)),
            (b"-", None),
            (b"+", None),
            (b"- 1", None),
            (b"+-1", None),
            (b"--1", None),
            (&zeros_then_one, Some(1)),
            (b"99999999999", None),
            (b"-0", Some(0)),
            (b"\xEF\xBB\xBF1", None),
            (b"\xA01", None),
            (b"1e5", Some(1)),
            (b"1.5", Some(1)),
            (b".5", None),
            (b"4294967296", None),
            (b"-4294967297", None),
            (&padded_min, Some(i32::MIN)),
            (b"2147483644", Some(2_147_483_644)),
            (b"2147483650", None),
            (b"-2147483645", Some(-2_147_483_645)),
            (b"-2147483651", None),
        ];
        for (input, want) in cases {
            assert_eq!(istream_int(input), *want, "{input:?}");
        }
    }

    #[test]
    fn debuglog_line_vectors() {
        let cases: &[(&[u8], Option<bool>)] = &[
            (b"debuglog=1", Some(true)),
            (b"debuglog=0", Some(false)),
            (b"debuglog=2", Some(true)),
            (b"debuglog=-1", Some(true)),
            (b"debuglog= 1abc", Some(true)),
            (b"debuglog=true", Some(false)),
            (b"debuglog=", Some(false)),
            (b"debuglog=99999999999", Some(false)),
            (b" debuglog\t=1", Some(true)),
            (b"\xEF\xBB\xBFdebuglog=1", Some(true)),
            (b"DebugLog=1", None),
            (b"debuglog", None),
            (b"=1", None),
            (b"   =1", None),
            (b"debuglog\r=1", Some(true)),
            (b"debug log=1", None),
            (b"debuglog==1", Some(false)),
            (b"debuglog=1=2", Some(true)),
            (b"debuglog=\r", Some(false)),
            (b"debuglog=+1", Some(true)),
            (b"debuglog=0x1", Some(false)),
            (b"debuglog=\xEF\xBB\xBF1", Some(false)),
            (b"debuglog\0x=1", Some(true)),
            (b"\xEF\xBB", None),
            (b"\n\tdebuglog\n=7", None),
        ];
        for (line, want) in cases {
            assert_eq!(early_debuglog(line), *want, "{line:?}");
        }
    }

    #[test]
    fn early_reader_last_match_wins() {
        assert_eq!(early_debuglog(b"debuglog=1\ndebuglog=0"), Some(false));
        assert_eq!(early_debuglog(b"debuglog=0\ndebuglog=1"), Some(true));
        assert_eq!(
            early_debuglog(b"playername=x\n\xEF\xBB\xBFdebuglog=1"),
            None
        );
        assert_eq!(early_debuglog(b""), None);
        assert_eq!(early_debuglog(b"\xEF\xBB\xBFdebuglog=1\r\n"), Some(true));
        assert_eq!(early_debuglog(b"\x1A\ndebuglog=1\n"), Some(true));
        for f in [
            &b"\xEF\xBB\xBFdebuglog=1\r\n"[..],
            b"debuglog=1\r\r\ndebuglog=0x\n",
            b" debuglog =3\nplayername=a\n",
        ] {
            assert_eq!(
                early_debuglog(f).unwrap_or(false),
                loaded(f).debuglog,
                "{f:?}"
            );
        }
    }

    #[test]
    fn load_full_file() {
        let c = loaded(
            b"playername=Tester\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pa=ss word\n",
        );
        assert_eq!(c.playername, b"Tester");
        assert_eq!((c.isfriendsonly, c.autoinstallmods), (0, 1));
        assert_eq!(pw(&c), b"pa=ss word");
        assert!(!c.debuglog);
    }

    #[test]
    fn keys_are_case_sensitive_trimmed_and_last_wins() {
        let c = loaded(b"PlayerName=Nope\nisfriendsonly =0\n\tplayername= Spaced \n");
        assert_eq!(c.playername, b"Spaced");
        assert_eq!(c.isfriendsonly, 0);
        let c = loaded(b"networkpassword=x\nnetworkpassword=y\n");
        assert_eq!(pw(&c), b"y");
        assert_eq!(loaded(b"player name=X\n").playername, b"Unknown Soldier");
    }

    #[test]
    fn bom_is_stripped_before_the_first_key() {
        let c = loaded(b"\xEF\xBB\xBFplayername=X\nisfriendsonly=0\n");
        assert_eq!(c.playername, b"X");
        assert_eq!(c.isfriendsonly, 0);
        assert_eq!(
            loaded(b"\xEF\xBB\xBF\xEF\xBB\xBFplayername=X\n").playername,
            b"Unknown Soldier"
        );
        assert_eq!(
            loaded(b"isfriendsonly=0\n\xEF\xBB\xBFplayername=X\n").playername,
            b"Unknown Soldier"
        );
    }

    #[test]
    fn playername_is_cut_bytewise_at_15() {
        assert_eq!(
            loaded(b"playername=ABCDEFGHIJKLMNOPQRS\n").playername,
            b"ABCDEFGHIJKLMNO"
        );
        assert_eq!(
            loaded(b"playername=ABCDEFGHIJKLMN\xC3\xA9\n").playername,
            b"ABCDEFGHIJKLMN\xC3"
        );
        let exact = b"Caf\xC3\xA9Caf\xC3\xA9Caf\xC3\xA9";
        assert_eq!(exact.len(), 15);
        assert_eq!(
            loaded(&[b"playername=".as_slice(), exact, b"\n"].concat()).playername,
            exact
        );
        assert_eq!(loaded(b"playername=Last").playername, b"Last");
    }

    #[test]
    fn empty_playername_keeps_empty_password_clears() {
        let c = loaded(b"playername=\nnetworkpassword=\n");
        assert_eq!(c.playername, b"Unknown Soldier");
        assert!(pw(&c).is_empty());
    }

    #[test]
    fn friends_only_bad_value_keeps_the_current_value() {
        let cases: &[(&[u8], Option<i32>)] = &[
            (b"isfriendsonly=yes\nplayername=a\n", None),
            (b"isfriendsonly=true\n", None),
            (b"isfriendsonly=\n", None),
            (b"isfriendsonly=0x1\n", None),
            (b"isfriendsonly=1abc\n", None),
            (b"isfriendsonly=99999999999\n", None),
            (b"isfriendsonly=0\r\nisfriendsonly=\r\n", None),
            (b"isfriendsonly=1\nisfriendsonly=x\n", None),
            (b" isfriendsonly=x\n", None),
            (b"a\nisfriendsonly=x", None),
            (b"playername=b\n", None),
            (b"isfriendsonly=x\nisfriendsonly=0\n", Some(0)),
            (b"isfriendsonly= 2 \r\n", Some(2)),
            (b"isfriendsonly=-1\n", Some(-1)),
            (b"isfriendsonly=0\n", Some(0)),
        ];
        let befores: [(Option<&[u8]>, i32); 3] = [
            (None, 1),
            (Some(b"isfriendsonly=0\n"), 0),
            (Some(b"isfriendsonly=7\n"), 7),
        ];
        for &(file, sets) in cases {
            for (before, kept) in befores {
                let mut c = Conf::default();
                if let Some(b) = before {
                    c.load_into(b);
                }
                c.load_into(file);
                assert_eq!(
                    c.isfriendsonly,
                    sets.unwrap_or(kept),
                    "{} after {before:?}",
                    file.escape_ascii()
                );
            }
        }
    }

    #[test]
    fn autoinstallmods_is_on_only_for_exactly_one() {
        for (v, want) in [
            (&b"1"[..], 1),
            (b" +1 ", 1),
            (b"01", 1),
            (b"2", 0),
            (b"-1", 0),
            (b"0", 0),
            (b"1abc", 0),
            (b"yes", 0),
            (b"", 0),
            (b"99999999999", 0),
        ] {
            let mut c = loaded(b"autoinstallmods=1\n");
            c.load_into(&[b"autoinstallmods=".as_slice(), v, b"\n"].concat());
            assert_eq!(c.autoinstallmods, want, "{v:?}");
        }
    }

    #[test]
    fn crlf_is_removed_and_outer_spaces_are_trimmed() {
        let c = loaded(b"playername=Win\r\nnetworkpassword= pw \r\n");
        assert_eq!(c.playername, b"Win");
        assert_eq!(pw(&c), b"pw");
    }

    #[test]
    fn debuglog_line_is_seen_by_load() {
        let c = loaded(b"debuglog=1\n");
        assert!(c.debuglog);
        assert_eq!(c.playername, b"Unknown Soldier");
        assert!(!loaded(b"foo=bar\n").debuglog);
    }

    #[test]
    fn embedded_nul_cuts_values_and_keys() {
        assert_eq!(loaded(b"playername=a\0bcdefghijklmnopq\n").playername, b"a");
        assert_eq!(pw(&loaded(b"networkpassword=ab\0cd\n")), b"ab");
        assert_eq!(loaded(b"playername\0junk=Hashed\n").playername, b"Hashed");
        assert_eq!(loaded(b"playername=\0x\n").playername, b"Unknown Soldier");
    }

    #[test]
    fn password_is_cut_at_1023_bytes() {
        let file = [b"networkpassword=".as_slice(), &[b'z'; 2000], b"\n"].concat();
        assert_eq!(pw(&loaded(&file)), [b'z'; 1023].as_slice());
    }

    #[test]
    fn value_is_everything_after_the_first_equals() {
        assert_eq!(loaded(b"\n\n=\nplayername==eq\n").playername, b"=eq");
    }

    #[test]
    fn absent_keys_persist_and_debuglog_resets() {
        let mut c = Conf::default();
        c.load_into(
            b"playername=Tester\nisfriendsonly=0\nautoinstallmods=1\nnetworkpassword=pa=ss word\n",
        );
        c.load_into(b"foo=bar\ndevdump=1\n");
        assert_eq!(c.playername, b"Tester");
        assert_eq!((c.isfriendsonly, c.autoinstallmods), (0, 1));
        assert_eq!(pw(&c), b"pa=ss word");
        c.load_into(b"debuglog=1\n");
        assert!(c.debuglog);
        assert_eq!(pw(&c), b"pa=ss word");
        c.load_into(b"playername=\nnetworkpassword=\n");
        assert_eq!(c.playername, b"Tester");
        assert!(pw(&c).is_empty());
        assert!(!c.debuglog);
    }

    #[test]
    fn save_then_load_round_trips() {
        let mut c = Conf::default();
        c.load_into(b"playername=Tester\nisfriendsonly=-7\nautoinstallmods=1\nnetworkpassword= a=b \ndebuglog=1\n");
        for eol in [Eol::Lf, Eol::CrLf] {
            let back = loaded(&c.to_bytes(eol));
            assert_eq!(back.playername, c.playername);
            assert_eq!(back.isfriendsonly, c.isfriendsonly);
            assert_eq!(back.autoinstallmods, c.autoinstallmods);
            assert_eq!(pw(&back), pw(&c));
            assert!(back.debuglog);
        }
    }

    #[test]
    fn last_value_uses_the_same_line_and_key_model() {
        let f = b"toolx=1\r\ntoolx=two\r\nplayername\0z=n\nempty=\n spaced =v \n";
        assert_eq!(last_value(f, b"toolx"), Some(b"two".as_slice()));
        assert_eq!(last_value(f, b"playername"), Some(b"n".as_slice()));
        assert_eq!(last_value(f, b"empty"), Some(b"".as_slice()));
        assert_eq!(last_value(f, b"spaced"), Some(b"v ".as_slice()));
        assert_eq!(last_value(f, b"missing"), None);
        assert_eq!(
            last_value(b"\xEF\xBB\xBFk=v\n", b"k"),
            Some(b"v".as_slice())
        );
    }

    mod props {
        use super::super::*;
        use proptest::prelude::*;

        fn written(c: &Conf, eol: Eol) -> Vec<u8> {
            c.to_bytes(eol)
        }

        proptest! {
            #[test]
            fn parsers_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
                let mut c = Conf::default();
                c.load_into(&bytes);
                prop_assert!(!c.playername.is_empty());
                prop_assert!(c.playername.len() <= PLAYERNAME_MAX);
                prop_assert!(!c.playername.contains(&0));
                prop_assert!(c.networkpassword.expose_bytes().len() <= PASSWORD_MAX);
                prop_assert!(!c.networkpassword.expose_bytes().contains(&0));
                prop_assert!(matches!(c.autoinstallmods, 0 | 1));
                prop_assert_eq!(trim_outer(&c.playername), c.playername.as_slice());
                prop_assert_eq!(trim_outer(c.networkpassword.expose_bytes()), c.networkpassword.expose_bytes());
                let _ = istream_int(&bytes);
                let _ = parse_flag(&bytes);
                let _ = early_debuglog(&bytes);
                prop_assert_eq!(early_allow_incoming_voice(&bytes), c.allowincomingvoice);
                let _ = last_value(&bytes, b"k");
            }

            #[test]
            fn round_trip(
                name in proptest::collection::vec(any::<u8>().prop_filter("no line bytes", |b| !matches!(*b, 0 | b'\n' | b'\r')), 1..=15),
                fo in any::<i32>(),
                am in 0..=1i32,
                pass in proptest::collection::vec(any::<u8>().prop_filter("no line bytes", |b| !matches!(*b, 0 | b'\n' | b'\r')), 0..=1023),
                eol_crlf in any::<bool>(),
                dl in any::<bool>(),
                pm in any::<bool>(),
                ad in any::<bool>(),
                iv in any::<bool>(),
            ) {
                let c = Conf {
                    playername: name,
                    isfriendsonly: fo,
                    autoinstallmods: am,
                    networkpassword: SecretBytes::new(pass),
                    debuglog: dl,
                    protections: Default::default(),
                    privacymode: pm,
                    allowdedicatedservers: ad,
                    allowincomingvoice: iv,
                };
                let eol = if eol_crlf { Eol::CrLf } else { Eol::Lf };
                let mut back = Conf::default();
                back.load_into(&written(&c, eol));
                let name = match trim_outer(&c.playername) {
                    [] => DEFAULT_PLAYERNAME,
                    t => t,
                };
                prop_assert_eq!(back.playername.as_slice(), name);
                prop_assert_eq!(back.isfriendsonly, c.isfriendsonly);
                prop_assert_eq!(back.autoinstallmods, c.autoinstallmods);
                prop_assert_eq!(back.debuglog, c.debuglog);
                prop_assert_eq!(back.privacymode, c.privacymode);
                prop_assert_eq!(back.allowdedicatedservers, c.allowdedicatedservers);
                prop_assert_eq!(back.allowincomingvoice, c.allowincomingvoice);
                prop_assert_eq!(early_allow_incoming_voice(&written(&c, eol)), c.allowincomingvoice);
                prop_assert_eq!(back.networkpassword.expose_bytes(), trim_outer(c.networkpassword.expose_bytes()));
            }

            #[test]
            fn load_of_the_written_file_is_a_fixed_point(
                bytes in proptest::collection::vec(any::<u8>(), 0..512),
                eol_crlf in any::<bool>(),
            ) {
                let eol = if eol_crlf { Eol::CrLf } else { Eol::Lf };
                let mut once = Conf::default();
                once.load_into(&bytes);
                let first = written(&once, eol);
                let mut twice = Conf::default();
                twice.load_into(&first);
                prop_assert_eq!(written(&twice, eol), first);
            }

            #[test]
            fn istream_int_agrees_with_a_reference_on_plain_numbers(n in prop_oneof![any::<i64>(), any::<i32>().prop_map(i64::from)]) {
                let s = n.to_string();
                let want = i32::try_from(n).ok();
                prop_assert_eq!(istream_int(s.as_bytes()), want);
                prop_assert_eq!(parse_flag(s.as_bytes()), want);
            }
        }
    }
}
