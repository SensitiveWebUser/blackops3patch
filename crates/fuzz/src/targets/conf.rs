// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::conf::{
    Conf, Eol, NETWORKPASSWORD_KEY, PASSWORD_MAX, PLAYERNAME_MAX, TRIM_BYTES, clean_value,
    early_allow_incoming_voice, early_debuglog, key_value, last_value, lines,
};
use contracts::protect::{Id, KEY_PREFIX, override_line_id, parse_overrides};
use installer_core::config::PatchConfig;
use installer_core::labs::{BetaChoice, BetaId, beta_states, with_beta_choice};

use crate::run::Target;

pub const CONF: Target = Target {
    name: "conf",
    seeds: || {
        vec![
            Conf::default().to_bytes(Eol::CrLf),
            b"playername=a\nnetworkpassword= b c \ndebuglog=1\nprotection.NET-042=enforce\n\
              protection.beta=observe\nprotection.STEAM-034=off\n"
                .to_vec(),
            b"\xEF\xBB\xBFprivacymode=1\r\nallowdedicatedservers=0\r\n\
              allowincomingvoice=1\r\nisfriendsonly=0\r\nautoinstallmods=1"
                .to_vec(),
        ]
    },
    dict: &[
        b"playername=",
        b"networkpassword=",
        b"isfriendsonly=",
        b"autoinstallmods=",
        b"debuglog=",
        b"privacymode=",
        b"allowdedicatedservers=",
        b"allowincomingvoice=",
        b"protection.beta=",
        b"protection.NET-042=",
        b"enforce",
        b"observe",
        b"off",
        b"\r\n",
        b"\n",
        b"\0",
        b"\xEF\xBB\xBF",
        b"2147483648",
        b"-1",
    ],
    max_len: 2048,
    gate_runs: 15_000,
    run: conf,
};

fn load(file: &[u8]) -> Conf {
    let mut c = Conf::default();
    c.load_into(file);
    c
}

fn conf(file: &[u8]) {
    let c = load(file);
    let name = &c.playername;
    assert!((1..=PLAYERNAME_MAX).contains(&name.len()));
    assert!(!name.iter().any(|b| matches!(b, 0 | b'\n')));
    assert!(!TRIM_BYTES.contains(&name[0]) && !TRIM_BYTES.contains(&name[name.len() - 1]));
    assert_eq!(early_debuglog(file).unwrap_or(false), c.debuglog);
    assert_eq!(early_allow_incoming_voice(file), c.allowincomingvoice);
    assert_eq!(c.protections, parse_overrides(file));

    let written = c.to_bytes(Eol::Lf);
    let password = last_value(&written, NETWORKPASSWORD_KEY).unwrap();
    assert!(password.len() <= PASSWORD_MAX);
    let typed = last_value(file, NETWORKPASSWORD_KEY).unwrap_or_default();
    assert!(password == clean_value(typed, PASSWORD_MAX));
    for eol in [Eol::Lf, Eol::CrLf] {
        assert!(load(&c.to_bytes(eol)).to_bytes(Eol::Lf) == written);
    }

    installer_save(file, &c);
    installer_choice(file, &written);
}

fn installer_save(file: &[u8], c: &Conf) {
    let shown = PatchConfig::from_bytes(file);
    let saved = shown.to_bytes(Some(file));
    let after = load(&saved);
    assert_eq!(PatchConfig::from_bytes(&saved), shown);
    assert!(after.playername == c.playername);
    let password =
        |c: &Conf| last_value(&c.to_bytes(Eol::Lf), NETWORKPASSWORD_KEY).map(<[u8]>::to_vec);
    assert!(password(&after) == password(c));
    assert_eq!(after.protections, c.protections);
    let bare = |b: Vec<u8>| -> Vec<u8> { b.into_iter().filter(|c| *c != b'\r').collect() };
    assert!(
        bare(shown.to_bytes(Some(&saved))) == bare(saved),
        "a second save changes a line"
    );
}

fn installer_choice(file: &[u8], written: &[u8]) {
    let before = beta_states(file);
    let id = BetaId::ALL[file.len() % BetaId::ALL.len()];
    let choice = [BetaChoice::Observe, BetaChoice::Enforce][file.len() / 7 % 2];
    let Some(out) = with_beta_choice(file, id, choice) else {
        assert!(before.iter().any(|s| s.id == id && s.locked));
        return;
    };
    for (old, new) in before.iter().zip(beta_states(&out)) {
        if old.id == id {
            let want = match choice {
                BetaChoice::Observe => "observe",
                BetaChoice::Enforce => "enforce",
            };
            assert_eq!(new.mode, want);
            let want_id = Id::parse(id.as_str().as_bytes());
            let own = parse_overrides(&out).by_id;
            assert!(
                own.iter()
                    .any(|(i, m)| Some(*i) == want_id && m.as_str() == want)
            );
        } else {
            assert_eq!(old, &new);
        }
    }
    assert!(load(&out).to_bytes(Eol::Lf) == written);
    let others = |f: &[u8]| -> Vec<Vec<u8>> {
        lines(f)
            .filter(|l| key_value(l).is_some_and(|(k, _)| k.starts_with(KEY_PREFIX)))
            .filter(|l| !override_line_id(l).is_some_and(|i| i.eq_str(id.as_str())))
            .map(|l| l.trim_ascii_end().to_vec())
            .collect()
    };
    assert_eq!(others(&out), others(file));
}
