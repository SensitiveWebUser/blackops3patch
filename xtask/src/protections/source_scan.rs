// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{Entry, Located, is_entry_id};
use crate::source_checks::lex::without_comments;
use crate::source_checks::strip_test_items;

pub(super) struct RegLine {
    pub(super) id: String,
    pub(super) stage: &'static str,
    pub(super) mode: &'static str,
    pub(super) lock: &'static str,
    pub(super) activity: bool,
}

/// The problem of a table row whose static is not named after its ID.
fn misnamed(file: &str, name: &str, id: &str) -> Option<String> {
    (name != id.replace('-', "_")).then(|| format!("{file}: `{name}` holds {id}"))
}

/// The rows of a table macro in `file`. Also reports a table that never ends and each `ctor` call
/// outside the macro.
fn macro_rows<'a>(
    text: &'a str,
    file: &str,
    name: &str,
    ctor: &str,
) -> (Vec<&'a str>, Vec<String>) {
    let mut problems: Vec<String> = text
        .match_indices(ctor)
        .filter_map(|(at, m)| text.get(at.saturating_add(m.len())..))
        .filter(|args| !args.trim_start().starts_with('$'))
        .map(|_| format!("{file}: a `{ctor}` outside `{name}!`"))
        .collect();
    let Some((_, body)) = text.split_once(&format!("\n{name}! {{")) else {
        return (Vec::new(), problems);
    };
    let Some((body, _)) = body.split_once('}') else {
        problems.push(format!("{file}: `{name}!` is never closed"));
        return (Vec::new(), problems);
    };
    let rows = body.split(';').map(str::trim).filter(|r| !r.is_empty());
    (rows.collect(), problems)
}

pub(super) fn parse_registry(text: &str) -> (Vec<RegLine>, Vec<String>) {
    let text = without_comments(text);
    let (rows, mut problems) = macro_rows(&text, "registry.rs", "switches", "Switch::new(");
    let mut lines = Vec::new();
    for row in rows {
        match registry_row(row) {
            Some((name, l)) => {
                problems.extend(misnamed("registry.rs", name, &l.id));
                lines.push(l);
            }
            None => problems.push(format!(
                "registry.rs: `{row}` is not `NAME = \"ID\", Stage::_, Mode::_, Lock::_,[ activity,] \
                 \"what it protects against\"` with known variants"
            )),
        }
    }
    (lines, problems)
}

/// What comes before the string literal that ends `row`. The literal may hold commas and `\"`.
fn before_last_string(row: &str) -> Option<&str> {
    let inside = row.strip_suffix('"')?;
    let open = inside
        .match_indices('"')
        .rfind(|(at, _)| !inside.get(..*at).is_some_and(|b| b.ends_with('\\')))?;
    inside.get(..open.0)
}

fn registry_row(row: &str) -> Option<(&str, RegLine)> {
    let (name, args) = before_last_string(row)?.split_once('=')?;
    let args = args.trim_end().strip_suffix(',')?;
    let mut parts: Vec<&str> = args.split(',').map(str::trim).collect();
    let activity = parts.pop_if(|p| *p == "activity").is_some();
    let &[id, stage, mode, lock] = parts.as_slice() else {
        return None;
    };
    let line = RegLine {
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
        activity,
    };
    Some((name.trim(), line))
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
                if l.activity != is_counted(&m.entry) {
                    p.push(format!(
                        "{at}: the `activity` flag belongs in a `switches!` row only when the \
                         manifest's activity is summary or each, and then always"
                    ));
                }
            }
            _ => p.push(format!("{at}: more than one `switches!` row")),
        }
    }
    p
}

/// The static name and protection ID of each `records!` row in `activity.rs`.
pub fn activity_ids(text: &str) -> Vec<(String, String)> {
    let (records, _) = parse_activity(text);
    records.into_iter().map(|r| (r.name, r.id)).collect()
}

pub(super) struct ActRecord {
    pub(super) id: String,
    pub(super) name: String,
}

pub(super) fn parse_activity(text: &str) -> (Vec<ActRecord>, Vec<String>) {
    let code = strip_test_items(&without_comments(text));
    let (rows, mut problems) = macro_rows(&code, "activity.rs", "records", "Activity::new(");
    let mut records = Vec::new();
    for row in rows {
        match activity_row(row) {
            Some(r) => {
                problems.extend(misnamed("activity.rs", &r.name, &r.id));
                records.push(r);
            }
            None => problems.push(format!(
                "activity.rs: `{row}` is not `NAME = \"ID\", kind, class names[, blocks codes]`"
            )),
        }
    }
    (records, problems)
}

fn activity_row(row: &str) -> Option<ActRecord> {
    let (name, args) = row.split_once('=')?;
    let (id, _) = args.trim_start().strip_prefix('"')?.split_once("\",")?;
    Some(ActRecord {
        id: id.to_owned(),
        name: name.trim().to_owned(),
    })
}

/// The IDs in the rows of the `NEEDS` table, or `None` when there is no such table.
pub(super) fn parse_needs(text: &str) -> Option<Vec<String>> {
    let code = strip_test_items(&without_comments(text));
    let (table, _) = code.split_once("static NEEDS:")?.1.split_once("];")?;
    let ids = table.split('(').skip(1).filter_map(|row| {
        let (id, rest) = row.trim_start().strip_prefix('"')?.split_once('"')?;
        (is_entry_id(id) && rest.starts_with(',')).then(|| id.to_owned())
    });
    Some(ids.collect())
}

pub(super) fn needs_problems(entries: &[Located], text: &str) -> Vec<String> {
    let mut p = Vec::new();
    let rows = parse_needs(text).unwrap_or_else(|| {
        p.push("checklist.rs: no `static NEEDS: ... = &[...];` table".to_owned());
        Vec::new()
    });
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

/// Whether the passes and blocks of `e` are counted in an activity record.
fn is_counted(e: &Entry) -> bool {
    matches!(e.activity.as_deref(), Some("summary" | "each"))
}

pub(super) fn activity_problems(entries: &[Located], text: &str) -> Vec<String> {
    let (records, mut p) = parse_activity(text);
    for r in &records {
        let at = format!("activity.rs: {}", r.id);
        match find_entry(entries, &r.id) {
            None => p.push(format!("{at}: record has no manifest entry")),
            Some(e) if is_counted(e) => {}
            Some(e) => p.push(format!(
                "{at}: record for an entry whose activity is {}",
                e.activity.as_deref().unwrap_or("missing")
            )),
        }
    }
    for e in entries.iter().map(|l| &l.entry).filter(|e| is_counted(e)) {
        let class = e.activity.as_deref().unwrap_or_default();
        let at = format!("activity.rs: {}", e.id);
        match records.iter().filter(|r| r.id == e.id).count() {
            0 => p.push(format!("{at}: activity {class} but no `records!` row")),
            1 => {}
            _ => p.push(format!("{at}: more than one `records!` row")),
        }
    }
    p
}
