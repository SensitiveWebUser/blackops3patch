// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeMap;

use serde::Deserialize;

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
        out.problems.extend(toml_comment_prose_problems(file, text));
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
                Some((path, name)) => match workspace(path) {
                    None => p.push(format!("{at}: rust `{r}`: {path} does not exist")),
                    Some(text) if find_item(&text, name).is_none() => {
                        p.push(format!(
                            "{at}: rust `{r}`: no `fn`, `const` or `static` {name} in {path}"
                        ));
                    }
                    Some(_) => {}
                },
            }
        }
        for t in &e.tests {
            match parse_anchor(t) {
                None => p.push(format!("{at}: test `{t}` is not `<path>.rs#<test_fn>`")),
                Some((path, name)) => match workspace(path) {
                    None => p.push(format!("{at}: test `{t}`: {path} does not exist")),
                    Some(text) => {
                        if let Err(m) = test_fn(&text, name) {
                            p.push(format!("{at}: test `{t}`: {m}"));
                        }
                    }
                },
            }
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
mod report;
mod schema;
mod source_scan;

pub use anchors::*;
pub use report::*;
pub use schema::*;
use source_scan::*;

#[cfg(test)]
mod tests;
