// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::source_checks::{comment_violations, windows_only_file, windows_only_fn};

const STAGES: [&str; 2] = ["stable", "beta"];
const MODES: [&str; 3] = ["off", "observe", "enforce"];
const LOCKS: [&str; 2] = ["enforce", "free"];

pub const REGISTRY_PATH: &str = "crates/blackops3patch/src/protections/registry.rs";

pub const ACTIVITY_PATH: &str = "crates/blackops3patch/src/protections/activity.rs";
pub const SITES_PATH: &str = "crates/blackops3patch/src/protections/sites.rs";
pub const CHECKLIST_PATH: &str = "crates/blackops3patch/src/lifecycle/checklist.rs";

pub const ACTIVITY_CLASSES: [&str; 4] = ["startup", "summary", "each", "none"];

#[derive(Deserialize, Debug, Default)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default)]
    pub protection: Vec<Entry>,
}

#[derive(Deserialize, Debug, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub guards: String,
    pub like: Option<String>,
    #[serde(default)]
    pub rust: Vec<String>,
    #[serde(default)]
    pub tests: Vec<String>,
    pub attack: Option<String>,
    pub no_attack: Option<String>,
    pub stage: Option<String>,
    pub default_mode: Option<String>,
    pub lock: Option<String>,
    pub activity: Option<String>,
    pub activity_reason: Option<String>,
}

impl Entry {
    /// The listed tests and the attack test.
    pub fn all_tests(&self) -> impl Iterator<Item = &String> {
        self.tests.iter().chain(&self.attack)
    }

    fn take_from(&mut self, model: &Entry) {
        self.rust.extend_from_slice(&model.rust);
        self.tests.extend_from_slice(&model.tests);
        if self.attack.is_none() && self.no_attack.is_none() {
            self.attack.clone_from(&model.attack);
            self.no_attack.clone_from(&model.no_attack);
        }
    }
}

pub type ReadFile<'a> = dyn Fn(&str) -> Option<String> + 'a;

#[derive(Debug, Clone)]
pub struct Located {
    pub area: String,
    pub entry: Entry,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub problems: Vec<String>,
    pub entries: Vec<Located>,
}

fn source<'a, 'p>(
    read: &'a mut BTreeMap<&'p str, Option<Source>>,
    workspace: &ReadFile,
    path: &'p str,
) -> Option<&'a Source> {
    read.entry(path)
        .or_insert_with(|| workspace(path).map(Source::new))
        .as_ref()
}

/// What is wrong with the listed test `anchor`, if anything.
fn test_problem<'p>(
    anchor: &'p str,
    sources: &mut BTreeMap<&'p str, Option<Source>>,
    windows_files: &mut BTreeMap<&'p str, bool>,
    workspace: &ReadFile,
) -> Option<String> {
    let Some((path, name)) = parse_anchor(anchor) else {
        return Some(format!("test `{anchor}` is not `<path>.rs#<test_fn>`"));
    };
    let Some(src) = source(sources, workspace, path) else {
        return Some(format!("test `{anchor}`: {path} does not exist"));
    };
    if let Err(m) = test_fn(src, name) {
        return Some(format!("test `{anchor}`: {m}"));
    }
    let windows_only = windows_only_fn(&src.code, name)
        || *windows_files
            .entry(path)
            .or_insert_with(|| windows_only_file(path, workspace));
    windows_only.then(|| {
        format!("test `{anchor}` only compiles on Windows; list one that also runs on Linux")
    })
}

/// Gives each entry with `like` the code and tests of the entry it names.
fn resolve_models(entries: &mut [Located]) -> Vec<String> {
    let models: BTreeMap<String, Entry> = entries
        .iter()
        .map(|l| (l.entry.id.clone(), l.entry.clone()))
        .collect();
    let mut problems = Vec::new();
    for Located { area, entry } in entries {
        let Some(like) = entry.like.clone() else {
            continue;
        };
        let wrong = match models.get(&like) {
            None => "is not an entry",
            Some(_) if like == entry.id => "is the entry itself",
            Some(model) if model.like.is_some() => "has `like` itself",
            Some(model) => {
                entry.take_from(model);
                continue;
            }
        };
        let id = display_id(&entry.id);
        problems.push(format!(
            "protections/{area}.toml: {id}: like `{like}` {wrong}"
        ));
    }
    problems
}

pub fn check(manifests: &[(String, String)], workspace: &ReadFile) -> Outcome {
    let mut out = Outcome::default();
    if manifests.is_empty() {
        out.problems.push(
            "protections/: no *.toml manifests; every protection must be listed (README.md)"
                .to_owned(),
        );
    }
    for (file, text) in manifests {
        let area = file.trim_end_matches(".toml").to_owned();
        let rel = format!("protections/{file}");
        out.problems.extend(comment_violations(&rel, text));
        match toml::from_str::<Manifest>(text) {
            Ok(m) => {
                out.entries
                    .extend(m.protection.into_iter().map(|entry| Located {
                        area: area.clone(),
                        entry,
                    }));
            }
            Err(e) => out
                .problems
                .push(format!("protections/{file}: {}", e.to_string().trim_end())),
        }
    }

    let wrong_models = resolve_models(&mut out.entries);
    out.problems.extend(wrong_models);

    let mut sources: BTreeMap<&str, Option<Source>> = BTreeMap::new();
    let mut windows_files: BTreeMap<&str, bool> = BTreeMap::new();
    let mut tests: BTreeMap<&str, Option<String>> = BTreeMap::new();
    let mut seen_ids: BTreeMap<String, String> = BTreeMap::new();
    for Located { area, entry: e } in &out.entries {
        let at = format!("protections/{area}.toml: {}", display_id(&e.id));
        let p = &mut out.problems;
        if let Some(prev) = seen_ids.insert(e.id.clone(), area.clone()) {
            p.push(format!(
                "{at}: duplicate id (also in protections/{prev}.toml); ids are never reused"
            ));
        }
        p.extend(entry_schema(e).into_iter().map(|m| format!("{at}: {m}")));
        p.extend(prose_problems(e).into_iter().map(|m| format!("{at}: {m}")));

        for r in &e.rust {
            match parse_anchor(r) {
                None => p.push(format!("{at}: rust `{r}` is not `<path>.rs#<fn>`")),
                Some((path, name)) => match source(&mut sources, workspace, path) {
                    None => p.push(format!("{at}: rust `{r}`: {path} does not exist")),
                    Some(src) if !has_item(&src.runtime, name) => {
                        p.push(format!(
                            "{at}: rust `{r}`: no `fn`, `const` or `static` {name} in {path} outside its tests"
                        ));
                    }
                    Some(_) => {}
                },
            }
        }
        for t in e.all_tests() {
            let problem = tests
                .entry(t)
                .or_insert_with(|| test_problem(t, &mut sources, &mut windows_files, workspace));
            p.extend(problem.iter().map(|m| format!("{at}: {m}")));
        }
    }

    let registry = workspace(REGISTRY_PATH).unwrap_or_default();
    out.problems
        .extend(registry_problems(&out.entries, &registry));
    let activity = workspace(ACTIVITY_PATH).unwrap_or_default();
    out.problems
        .extend(activity_problems(&out.entries, &activity));
    let needs = workspace(CHECKLIST_PATH).unwrap_or_default();
    out.problems.extend(needs_problems(&out.entries, &needs));
    out
}

mod anchors;
mod labels;
mod report;
mod schema;
mod source_scan;

pub use anchors::*;
pub use labels::label_problems;
pub use report::*;
pub use schema::*;
pub use source_scan::activity_ids;
use source_scan::*;

#[cfg(test)]
mod tests;
