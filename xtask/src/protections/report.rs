// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};

use super::{Located, parse_anchor};

pub fn summary(entries: &[Located]) -> String {
    let mut areas: BTreeMap<&str, [usize; 3]> = BTreeMap::new();
    let mut total = [0usize; 3];
    for l in entries {
        let kind = match l.entry.stage.as_deref() {
            None => 0,
            Some("beta") => 2,
            Some(_) => 1,
        };
        for row in [areas.entry(l.area.as_str()).or_default(), &mut total] {
            if let Some(c) = row.get_mut(kind) {
                *c = c.saturating_add(1);
            }
        }
    }
    let mut s = format!(
        "{:<14} {:>6} {:>6} {:>4} {:>5}\n",
        "area", "fixed", "stable", "beta", "total"
    );
    for (area, row) in areas.iter().chain([(&"all", &total)]) {
        s.push_str(&format!(
            "{area:<14} {:>6} {:>6} {:>4} {:>5}\n",
            row[0],
            row[1],
            row[2],
            row.iter().sum::<usize>()
        ));
    }
    s.push_str("switches:\n");
    for e in entries
        .iter()
        .map(|l| &l.entry)
        .filter(|e| e.stage.is_some())
    {
        s.push_str(&format!(
            "  {:<12} {:<7} {:<8} {:<8} {}\n",
            e.id,
            e.stage.as_deref().unwrap_or("-"),
            e.default_mode.as_deref().unwrap_or("-"),
            e.lock.as_deref().unwrap_or("-"),
            e.title
        ));
    }
    s
}

pub fn listed_tests(entries: &[Located]) -> Vec<(String, String)> {
    let mut seen = BTreeSet::new();
    entries
        .iter()
        .flat_map(|l| l.entry.tests.iter())
        .filter_map(|t| parse_anchor(t))
        .filter(|t| seen.insert(*t))
        .map(|(p, n)| (p.to_owned(), n.to_owned()))
        .collect()
}

pub fn parse_test_output(stdout: &str) -> BTreeMap<String, Vec<bool>> {
    let mut out: BTreeMap<String, Vec<bool>> = BTreeMap::new();
    for l in stdout.lines() {
        let Some(rest) = l.strip_prefix("test ") else {
            continue;
        };
        let Some((path, status)) = rest.rsplit_once(" ... ") else {
            continue;
        };
        let pass = match status.trim() {
            "ok" => true,
            "FAILED" => false,
            _ => continue,
        };
        let path = path.trim().trim_end_matches(" - should panic");
        out.entry(path.to_owned()).or_default().push(pass);
    }
    out
}

pub fn test_module(file: &str) -> String {
    let file = file.trim_end_matches(".rs");
    let in_src = match file.rsplit_once("/src/") {
        Some((_, rest)) => rest,
        None => match file.strip_prefix("src/") {
            Some(rest) => rest,
            None if file.starts_with("tests/") || file.contains("/tests/") => return String::new(),
            None => file,
        },
    };
    let mut segs: Vec<&str> = in_src.split('/').collect();
    if segs
        .last()
        .is_some_and(|l| matches!(*l, "mod" | "lib" | "main"))
    {
        segs.pop();
    }
    segs.join("::")
}

pub(super) fn is_cited_test(ran: &str, file: &str, name: &str) -> bool {
    let module = test_module(file);
    let join = |parts: &[&str]| {
        parts
            .iter()
            .filter(|p| !p.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join("::")
    };
    let in_tests = join(&[&module, "tests", name]);
    let direct = join(&[&module, name]);
    let tests_prefix = join(&[&module, "tests"]);
    ran == in_tests
        || ran == direct
        || (!module.is_empty() && ran.ends_with(&format!("::{direct}")))
        || (ran.starts_with(&format!("{tests_prefix}::")) && ran.ends_with(&format!("::{name}")))
}

pub fn run_problems(
    listed: &[(String, String)],
    results: &BTreeMap<String, Vec<bool>>,
) -> Vec<String> {
    let mut p = Vec::new();
    for (path, name) in listed {
        let runs: Vec<bool> = results
            .iter()
            .filter(|(ran, _)| is_cited_test(ran, path, name))
            .flat_map(|(_, r)| r.iter().copied())
            .collect();
        if runs.is_empty() {
            p.push(format!(
                "{path}#{name}: did not run (not compiled for this host, filtered out, or \
                 ignored)"
            ));
        } else if runs.iter().any(|ok| !ok) {
            p.push(format!("{path}#{name}: FAILED"));
        }
    }
    p
}
