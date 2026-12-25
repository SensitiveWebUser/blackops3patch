// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::game_build::Fingerprint;

pub fn workspace_version(cargo_toml: &str) -> Option<String> {
    let mut in_table = false;
    for line in cargo_toml.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_table = t.split('#').next().unwrap_or("").trim() == "[workspace.package]";
        } else if in_table && let Some(v) = crate::plan::toml_string_value(t, "version") {
            return Some(v);
        }
    }
    None
}

pub fn json_version(json: &str) -> Option<String> {
    let after_key = json.split_once("\"version\"")?.1.trim_start();
    let value = after_key
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let end = value.find('"')?;
    value.get(..end).map(str::to_owned)
}

const README_FORBIDDEN: [&str; 6] = [
    "://",
    "www.",
    "black ops",
    "call of duty",
    "treyarch",
    "activision",
];

pub fn readme_problems(readme: &str) -> Vec<String> {
    let lower = readme.to_ascii_lowercase();
    let mut problems: Vec<String> = README_FORBIDDEN
        .iter()
        .filter(|w| lower.contains(**w))
        .map(|w| format!("README.md contains `{w}` (brief: no game names, no links)"))
        .collect();
    let bytes = lower.as_bytes();
    let word = |k: usize| bytes.get(k).is_some_and(|b| b.is_ascii_alphanumeric());
    let bo3 = lower
        .match_indices("bo3")
        .any(|(k, _)| !(k > 0 && word(k.saturating_sub(1))) && !word(k.saturating_add(3)));
    if bo3 {
        problems.push(String::from(
            "README.md contains `bo3` (brief: no game names, no links)",
        ));
    }
    problems
}

pub const VERSION_DOCS: [&str; 5] = [
    "README.md",
    "SECURITY.md",
    "docs/README.md",
    "docs/PROTECTIONS.md",
    "website/src/links.ts",
];

/// Every supported game version must be named in `text`, by month and by Steam build.
pub fn version_doc_problems(name: &str, text: &str, versions: &[Fingerprint]) -> Vec<String> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    versions
        .iter()
        .flat_map(|f| [f.label.to_owned(), f.steam_build.to_string()])
        .filter(|w| !words.contains(w.as_str()))
        .map(|w| format!("{name} does not name the supported game version `{w}`"))
        .collect()
}

pub const DEVDUMP_IGNORES: [&str; 3] = [
    "/BlackOps3.devdump.bin",
    "*.devdump.bin",
    "*.devdump.bin.partial",
];

pub fn devdump_ignore_problems(name: &str, gitignore: &str) -> Vec<String> {
    DEVDUMP_IGNORES
        .iter()
        .filter(|want| !gitignore.lines().any(|l| l.trim() == **want))
        .map(|want| format!("{name} lacks `{want}`: a devdump must never be committed"))
        .collect()
}

pub fn tracked_devdump_problems(ls_files: &str) -> Vec<String> {
    ls_files
        .lines()
        .filter(|l| l.ends_with(".devdump.bin") || l.ends_with(".devdump.bin.partial"))
        .map(|l| format!("{l} is tracked: a devdump must never be committed"))
        .collect()
}

pub fn workflow_problems(name: &str, workflow: &str) -> Vec<String> {
    workflow
        .lines()
        .enumerate()
        .filter(|(_, l)| {
            let code = l.trim_start();
            !code.starts_with('#') && code.split(" #").next().unwrap_or("").contains("devdump")
        })
        .map(|(i, _)| {
            format!(
                "{name}:{}: names devdump; a devdump DLL is never built in CI",
                i + 1
            )
        })
        .collect()
}

pub fn workflow_files(workspace: &std::path::Path) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(workspace.join(".github/workflows")) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "yml" || x == "yaml"))
        .collect();
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::game_build::FINGERPRINTS;

    #[test]
    fn devdump_must_be_ignored_in_the_gitignore() {
        assert!(
            devdump_ignore_problems(
                "x",
                "/target/\n/BlackOps3.devdump.bin\n*.devdump.bin\n*.devdump.bin.partial\n"
            )
            .is_empty()
        );
        let p =
            devdump_ignore_problems(".gitignore", "/target/\n# *.devdump.bin\n!*.devdump.bin\n");
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p[0].contains(".gitignore") && p[0].contains("/BlackOps3.devdump.bin"));
    }

    #[test]
    fn the_checked_in_gitignore_ignores_the_devdump() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let text = std::fs::read_to_string(root.join(".gitignore")).unwrap();
        assert!(devdump_ignore_problems("g", &text).is_empty());
    }

    #[test]
    fn a_tracked_devdump_is_a_problem() {
        assert!(tracked_devdump_problems("a.rs\nBlackOps3.exe.md\n").is_empty());
        assert_eq!(
            tracked_devdump_problems("BlackOps3.devdump.bin\nsub/x.devdump.bin\nok.bin\n").len(),
            2
        );
    }

    #[test]
    fn no_workflow_names_devdump() {
        assert!(
            workflow_problems(
                "r.yml",
                "# devdump is refused by dist\nrun: cargo xtask dist\n"
            )
            .is_empty()
        );
        let p = workflow_problems(
            "ci.yml",
            "x: 1\nrun: cargo build --features blackops3patch/devdump\n",
        );
        assert_eq!(p.len(), 1);
        assert!(p[0].starts_with("ci.yml:2:"), "{p:?}");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let files = workflow_files(&root);
        assert!(files.iter().any(|f| f.ends_with("release.yml")));
        assert!(files.iter().any(|f| f.ends_with("ci.yml")));
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            assert!(workflow_problems("w", &text).is_empty(), "{}", f.display());
        }
    }

    #[test]
    fn the_partial_dump_is_ignored_and_caught_too() {
        assert!(DEVDUMP_IGNORES.contains(&"*.devdump.bin.partial"));
        assert_eq!(
            tracked_devdump_problems("BlackOps3.devdump.bin.partial\n").len(),
            1
        );
    }

    #[test]
    fn workspace_version_reads_the_package_table() {
        let t = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.0.1\"          # c\nedition = \"2024\"\n\n[workspace.dependencies]\nversion = \"9\"\n";
        assert_eq!(workspace_version(t).as_deref(), Some("0.0.1"));
        assert_eq!(workspace_version("[workspace]\n"), None);
    }

    #[test]
    fn the_real_workspace_version_matches_contracts() {
        assert_eq!(
            workspace_version(include_str!("../../../Cargo.toml")).as_deref(),
            Some(contracts::version::VERSION)
        );
    }

    #[test]
    fn json_version_finds_top_level_member() {
        let j = "{\n  \"name\": \"blackops3patch-ui\",\n  \"version\" : \"0.0.1\",\n  \"dependencies\": {}\n}";
        assert_eq!(json_version(j).as_deref(), Some("0.0.1"));
        assert_eq!(json_version("{\"name\": \"x\"}"), None);
        assert_eq!(json_version("{\"version\": 3}"), None);
    }

    #[test]
    fn readme_rule_rejects_links_and_game_names() {
        assert!(
            readme_problems(
                "A patch.\n\n```bash\ncargo xtask build\n```\nInstalls blackops3patch.dll.\n"
            )
            .is_empty()
        );
        assert_eq!(readme_problems("see https://example.org").len(), 1);
        assert_eq!(readme_problems("see www.example.org").len(), 1);
        assert_eq!(readme_problems("for Black Ops III").len(), 1);
        assert_eq!(readme_problems("call of duty").len(), 1);
        assert_eq!(readme_problems("BO3 players").len(), 1);
    }

    #[test]
    fn a_document_must_name_every_supported_version() {
        let first = Fingerprint {
            label: "May 2030",
            steam_build: 1_000,
            ..FINGERPRINTS[0]
        };
        let second = Fingerprint {
            label: "June 2030",
            steam_build: 2_000,
            ..first
        };
        let problems = |text| version_doc_problems("a.md", text, &[first, second]);
        let ok = "May\n  2030 (Steam build 1000) and June 2030 (Steam build 2000)";
        assert_eq!(problems(ok), Vec::<String>::new());
        assert_eq!(problems("May 2030 (1000), June 2030").len(), 1);
        assert_eq!(problems("").len(), 4);
    }

    #[test]
    fn the_checked_in_readme_passes() {
        assert_eq!(
            readme_problems(include_str!("../../../README.md")),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_commented_table_header_still_opens_the_table() {
        let toml = "[workspace.package] # shared\nversion = \"1.2.3\"\n";
        assert_eq!(workspace_version(toml).as_deref(), Some("1.2.3"));
    }
}
