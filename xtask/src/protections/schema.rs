// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::{ACTIVITY_CLASSES, Entry, LOCKS, MODES, STAGES};

pub(super) fn prose_problems(e: &Entry) -> Vec<String> {
    let fields = [
        ("title", Some(e.title.as_str())),
        ("guards", Some(e.guards.as_str())),
        ("activity_reason", e.activity_reason.as_deref()),
        ("no_attack", e.no_attack.as_deref()),
    ];
    fields
        .into_iter()
        .filter_map(|(name, text)| {
            let found = crate::source_checks::manifest_prose_problems(text?);
            (!found.is_empty()).then(|| format!("{name} contains {}", found.join(", ")))
        })
        .collect()
}

pub(super) fn toml_comment_prose_problems(file: &str, text: &str) -> Vec<String> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.trim_start().starts_with('#'))
        .filter_map(|(i, l)| {
            let found = crate::source_checks::manifest_prose_problems(l);
            (!found.is_empty()).then(|| {
                format!(
                    "protections/{file}:{}: comment contains {}",
                    i + 1,
                    found.join(", ")
                )
            })
        })
        .collect()
}

pub(super) fn display_id(id: &str) -> &str {
    if id.trim().is_empty() { "<no id>" } else { id }
}

pub(super) fn entry_schema(e: &Entry) -> Vec<String> {
    let mut p = Vec::new();
    let blank = |s: &str| s.trim().is_empty();
    if !is_entry_id(&e.id) {
        p.push(format!(
            "id `{}` is not <AREA>-NNN (uppercase area, at least three digits)",
            e.id
        ));
    }
    if blank(&e.guards) {
        p.push("guards is empty".to_owned());
    }
    if blank(&e.title) {
        p.push("title is empty".to_owned());
    }
    if e.title.contains("TODO") {
        p.push("title contains TODO".to_owned());
    }
    if e.guards.contains("TODO") {
        p.push("guards contains TODO".to_owned());
    }
    if e.rust.is_empty() {
        p.push("needs at least one rust anchor".to_owned());
    }
    if e.tests.is_empty() {
        p.push("needs at least one test that exercises the protection".to_owned());
    }
    p.extend(attack_schema(e));
    let switch = [
        ("stage", &e.stage),
        ("default_mode", &e.default_mode),
        ("lock", &e.lock),
    ];
    if switch.iter().any(|(_, v)| v.is_some()) {
        for (name, _) in switch.iter().filter(|(_, v)| v.is_none()) {
            p.push(format!(
                "a switchable entry needs {name} (stage, default_mode and lock go together)"
            ));
        }
    }
    for (name, v, allowed) in [
        ("stage", &e.stage, &STAGES[..]),
        ("default_mode", &e.default_mode, &MODES[..]),
        ("lock", &e.lock, &LOCKS[..]),
    ] {
        if let Some(v) = v
            && !allowed.contains(&v.as_str())
        {
            p.push(format!("{name} `{v}` is not one of {}", allowed.join(", ")));
        }
    }
    if e.default_mode.as_deref() == Some("off") && e.stage.as_deref().unwrap_or("stable") != "beta"
    {
        p.push("default_mode off is only for a beta".to_owned());
    }
    p.extend(activity_schema(e));
    p
}

/// One listed test sends the hostile input itself, or one line says why none can.
fn attack_schema(e: &Entry) -> Option<String> {
    match (e.attack.as_deref(), e.no_attack.as_deref()) {
        (None, None) => Some(
            "needs attack (the listed test that sends the hostile input) or no_attack (why none \
             can)"
                .to_owned(),
        ),
        (Some(_), Some(_)) => Some("give attack or no_attack, not both".to_owned()),
        (Some(a), None) if !e.tests.iter().any(|t| t == a) => {
            Some(format!("attack `{a}` is not in tests"))
        }
        (None, Some(r)) if r.trim().is_empty() || r.contains(['\n', '\r']) => {
            Some("no_attack is one non-empty line".to_owned())
        }
        _ => None,
    }
}

pub(super) fn activity_schema(e: &Entry) -> Vec<String> {
    let mut p = Vec::new();
    let reason = e.activity_reason.as_deref();
    let classes = ACTIVITY_CLASSES.join(", ");
    match e.activity.as_deref() {
        None => p.push(format!("activity is missing; give one of {classes}")),
        Some(a) if !ACTIVITY_CLASSES.contains(&a) => {
            p.push(format!("activity `{a}` is not one of {classes}"));
        }
        Some("none") => match reason {
            Some(r) if r.contains(['\n', '\r']) => {
                p.push("activity_reason is one line".to_owned());
            }
            Some(r) if !r.trim().is_empty() => {}
            _ => p.push("activity none needs a non-empty activity_reason".to_owned()),
        },
        Some(_) => {
            if reason.is_some() {
                p.push("activity_reason is only for activity none".to_owned());
            }
        }
    }
    p
}

pub fn is_entry_id(id: &str) -> bool {
    let Some((area, num)) = id.rsplit_once('-') else {
        return false;
    };
    num.len() >= 3
        && num.bytes().all(|c| c.is_ascii_digit())
        && area.split('-').all(|seg| {
            seg.bytes().next().is_some_and(|c| c.is_ascii_uppercase())
                && seg
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        })
}
