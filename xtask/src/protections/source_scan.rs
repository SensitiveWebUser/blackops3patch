// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{Entry, Located, is_entry_id};

pub(super) struct RegLine {
    pub(super) id: String,
    pub(super) stage: &'static str,
    pub(super) mode: &'static str,
    pub(super) lock: &'static str,
}

pub(super) fn strip_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("//") {
            rest = r.find('\n').and_then(|i| r.get(i..)).unwrap_or("");
        } else if let Some(r) = rest.strip_prefix("/*") {
            rest = r
                .find("*/")
                .and_then(|i| r.get(i.saturating_add(2)..))
                .unwrap_or("");
            out.push(' ');
        } else {
            let n = rest.chars().next().map_or(1, char::len_utf8);
            out.push_str(rest.get(..n).unwrap_or(""));
            rest = rest.get(n..).unwrap_or("");
        }
    }
    out
}

pub(super) fn parse_registry(text: &str) -> (Vec<RegLine>, Vec<String>) {
    let text = strip_comments(text);
    let (mut lines, mut problems) = (Vec::new(), Vec::new());
    for (_, args) in text
        .match_indices("Switch::new(")
        .filter_map(|(at, m)| text.split_at_checked(at.saturating_add(m.len())))
    {
        if !args.trim_start().starts_with('$') {
            problems.push("registry.rs: a `Switch::new(` outside `switches!`".to_owned());
        }
    }
    let Some((_, body)) = text.split_once("\nswitches! {") else {
        return (lines, problems);
    };
    let Some((body, _)) = body.split_once('}') else {
        problems.push("registry.rs: `switches!` is never closed".to_owned());
        return (lines, problems);
    };
    for row in body.split(';').map(str::trim).filter(|r| !r.is_empty()) {
        match registry_row(row) {
            Some(l) => lines.push(l),
            None => problems.push(format!(
                "registry.rs: `{row}` is not `NAME = \"ID\", Stage::_, Mode::_, Lock::_[, activity]` \
                 with known variants"
            )),
        }
    }
    (lines, problems)
}

fn registry_row(row: &str) -> Option<RegLine> {
    let (_, args) = row.split_once('=')?;
    let mut parts: Vec<&str> = args.split(',').map(str::trim).collect();
    if parts.last() == Some(&"activity") {
        parts.pop();
    }
    let &[id, stage, mode, lock] = parts.as_slice() else {
        return None;
    };
    Some(RegLine {
        id: id.strip_prefix('"')?.strip_suffix('"')?.to_owned(),
        stage: match stage {
            "Stage::Stable" => "stable",
            "Stage::Beta" => "beta",
            _ => return None,
        },
        mode: match mode {
            "Mode::Off" => "off",
            "Mode::Observe" => "observe",
            "Mode::Enforce" => "enforce",
            _ => return None,
        },
        lock: match lock {
            "Lock::Enforce" => "enforce",
            "Lock::Free" => "free",
            _ => return None,
        },
    })
}

pub(super) fn listed_statics(text: &str, marker: &str) -> BTreeSet<String> {
    text.split_once(marker)
        .and_then(|(_, r)| r.split_once('='))
        .and_then(|(_, r)| r.trim_start().strip_prefix("&["))
        .and_then(|r| r.split_once(']'))
        .map(|(body, _)| {
            body.split(',')
                .map(|t| t.trim().trim_start_matches('&').trim())
                .filter(|t| !t.is_empty())
                .map(|t| t.rsplit("::").next().unwrap_or(t).to_owned())
                .collect()
        })
        .unwrap_or_default()
}

pub(super) fn static_name_before(text: &str, at: usize) -> &str {
    text.get(..at)
        .and_then(|b| b.rfind("static "))
        .and_then(|i| text.get(i.saturating_add("static ".len())..at))
        .and_then(|r| r.split_once(':'))
        .map_or("", |(n, _)| n.trim())
}

pub(super) fn find_entry<'a>(entries: &'a [Located], id: &str) -> Option<&'a Entry> {
    entries.iter().map(|l| &l.entry).find(|e| e.id == id)
}

pub(super) fn registry_problems(entries: &[Located], registry: &str) -> Vec<String> {
    let (lines, mut p) = parse_registry(registry);
    for l in &lines {
        let at = format!("registry.rs: {}", l.id);
        match find_entry(entries, &l.id) {
            None => p.push(format!("{at}: registry line has no manifest entry")),
            Some(e) if e.stage.is_none() => p.push(format!(
                "{at}: the manifest entry has no stage; only an entry with one is switchable"
            )),
            Some(_) => {}
        }
    }
    for m in entries.iter().filter(|m| m.entry.stage.is_some()) {
        let at = format!("registry.rs: {}", m.entry.id);
        let mine: Vec<&RegLine> = lines.iter().filter(|l| l.id == m.entry.id).collect();
        match mine.as_slice() {
            [] => p.push(format!(
                "{at}: no `switches!` row for this switchable entry"
            )),
            [l] => {
                for (what, manifest, reg) in [
                    ("stage", &m.entry.stage, l.stage),
                    ("default_mode", &m.entry.default_mode, l.mode),
                    ("lock", &m.entry.lock, l.lock),
                ] {
                    if let Some(v) = manifest
                        && v != reg
                    {
                        p.push(format!(
                            "{at}: registry {what} is {reg} but the manifest says {v}"
                        ));
                    }
                }
            }
            _ => p.push(format!("{at}: more than one `switches!` row")),
        }
    }
    p
}

pub(super) struct ActRecord {
    pub(super) id: String,
    pub(super) name: String,
}

pub(super) fn parse_activity(text: &str) -> (Vec<ActRecord>, BTreeSet<String>, Vec<String>) {
    let text = strip_comments(text);
    let code = without_test_module(&text);
    let (mut records, mut problems) = (Vec::new(), Vec::new());
    for (at, m) in code.match_indices("Activity::new(") {
        let id = code
            .get(at.saturating_add(m.len())..)
            .and_then(|r| r.trim_start().strip_prefix('"'))
            .and_then(|r| r.split_once('"'))
            .map(|(id, _)| id);
        match id {
            Some(id) => records.push(ActRecord {
                id: id.to_owned(),
                name: static_name_before(code, at).to_owned(),
            }),
            None => problems.push(
                "activity.rs: an `Activity::new(` call whose first argument is not the ID as a \
                 string literal"
                    .to_owned(),
            ),
        }
    }
    (records, listed_statics(code, "static TABLE"), problems)
}

pub(super) fn without_test_module(text: &str) -> &str {
    text.match_indices("#[cfg(test)]")
        .find(|(i, m)| {
            text.get(i.saturating_add(m.len())..)
                .is_some_and(|r| r.trim_start().starts_with("mod "))
        })
        .and_then(|(i, _)| text.get(..i))
        .unwrap_or(text)
}

pub(super) fn parse_needs(text: &str) -> Vec<String> {
    let text = strip_comments(text);
    let code = without_test_module(&text);
    code.match_indices('(')
        .filter_map(|(at, _)| {
            let rest = code.get(at.saturating_add(1)..)?.trim_start();
            let (id, rest) = rest.strip_prefix('"')?.split_once('"')?;
            (is_entry_id(id) && rest.starts_with(',')).then(|| id.to_owned())
        })
        .collect()
}

pub(super) fn needs_problems(entries: &[Located], text: &str) -> Vec<String> {
    let rows = parse_needs(text);
    let mut p = Vec::new();
    let mut seen = BTreeSet::new();
    for id in &rows {
        let at = format!("checklist.rs: {id}");
        if !seen.insert(id.as_str()) {
            p.push(format!("{at}: more than one row"));
            continue;
        }
        if find_entry(entries, id).is_none() {
            p.push(format!("{at}: row has no manifest entry"));
        }
    }
    for e in entries.iter().map(|l| &l.entry) {
        if !seen.contains(e.id.as_str()) {
            p.push(format!("checklist.rs: {}: no row in NEEDS", e.id));
        }
    }
    p
}

pub(super) fn activity_problems(entries: &[Located], text: &str) -> Vec<String> {
    let (records, listed, mut p) = parse_activity(text);
    let counted = |c: Option<&str>| matches!(c, Some("summary" | "each"));
    for r in &records {
        let at = format!("activity.rs: {}", r.id);
        match find_entry(entries, &r.id) {
            None => p.push(format!("{at}: record has no manifest entry")),
            Some(e) if counted(e.activity.as_deref()) => {}
            Some(e) => p.push(format!(
                "{at}: record for an entry whose activity is {}",
                e.activity.as_deref().unwrap_or("missing")
            )),
        }
        if !listed.contains(&r.name) {
            p.push(format!("{at}: not listed in TABLE"));
        }
    }
    for e in entries.iter().map(|l| &l.entry) {
        let Some(class) = e.activity.as_deref().filter(|c| counted(Some(c))) else {
            continue;
        };
        let at = format!("activity.rs: {}", e.id);
        match records.iter().filter(|r| r.id == e.id).count() {
            0 => p.push(format!(
                "{at}: activity {class} but no `Activity::new` record"
            )),
            1 => {}
            _ => p.push(format!("{at}: more than one `Activity::new` record")),
        }
    }
    p
}
