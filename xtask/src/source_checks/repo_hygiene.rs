// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use contracts::game_build::Fingerprint;

pub fn workspace_version(cargo_toml: &str) -> Option<String> {
    let doc: toml::Table = cargo_toml.parse().ok()?;
    let version = doc
        .get("workspace")?
        .get("package")?
        .get("version")?
        .as_str()?;
    Some(version.to_owned())
}

/// The text after the first `"key":` in `json`.
pub fn json_after<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = json.split_once(&format!("\"{key}\""))?;
    Some(rest.trim_start().strip_prefix(':')?.trim_start())
}

pub fn json_version(json: &str) -> Option<String> {
    let (version, _) = json_after(json, "version")?
        .strip_prefix('"')?
        .split_once('"')?;
    Some(version.to_owned())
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
    let mut found = README_FORBIDDEN.to_vec();
    found.retain(|w| lower.contains(w));
    let bytes = lower.as_bytes();
    let word = |k: usize| bytes.get(k).is_some_and(|b| b.is_ascii_alphanumeric());
    let bo3 = lower
        .match_indices("bo3")
        .any(|(k, _)| !(k > 0 && word(k.saturating_sub(1))) && !word(k.saturating_add(3)));
    if bo3 {
        found.push("bo3");
    }
    found
        .iter()
        .map(|w| format!("README.md contains `{w}`: the README names no game and has no web links"))
        .collect()
}

pub const VERSION_DOCS: [&str; 5] = [
    "README.md",
    "SECURITY.md",
    "docs/README.md",
    "docs/PROTECTIONS.md",
    "website/src/links.ts",
];

/// A problem for each month and Steam build of a supported version that `text` does not name.
pub fn version_doc_problems(name: &str, text: &str, versions: &[Fingerprint]) -> Vec<String> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    versions
        .iter()
        .flat_map(|f| [f.label.to_owned(), f.steam_build.to_string()])
        .filter(|w| !words.contains(w.as_str()))
        .map(|w| format!("{name} does not name the supported game version `{w}`"))
        .collect()
}

pub const LAUNCH_OPTION_DOCS: [&str; 2] = ["README.md", "website/src/GroupSteps.tsx"];

pub fn launch_option_problems(name: &str, text: &str) -> Vec<String> {
    let option = contracts::files::LINUX_LAUNCH_OPTION;
    if text.contains(option) {
        return Vec::new();
    }
    vec![format!("{name} does not give the launch option `{option}`")]
}

pub const GAME_FILE_IGNORES: [&str; 3] =
    ["BlackOps3.exe", "*.devdump.bin", "*.devdump.bin.partial"];

pub fn game_file_ignore_problems(name: &str, gitignore: &str) -> Vec<String> {
    GAME_FILE_IGNORES
        .iter()
        .filter(|want| !gitignore.lines().any(|l| l.trim() == **want))
        .map(|want| format!("{name} lacks `{want}`: a game file must never be committed"))
        .collect()
}

/// `ls_files` is what `git ls-files -z` prints.
pub fn tracked_game_file_problems(ls_files: &str) -> Vec<String> {
    let game_file = |path: &str| {
        let path = path.to_ascii_lowercase();
        path.ends_with(".devdump.bin")
            || path.ends_with(".devdump.bin.partial")
            || path.rsplit('/').next() == Some("blackops3.exe")
    };
    ls_files
        .split('\0')
        .filter(|l| game_file(l))
        .map(|l| format!("{l} is tracked: a game file must never be committed"))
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

/// The workflows, and the actions of this repository that they use.
pub fn workflow_files(workspace: &std::path::Path) -> Vec<std::path::PathBuf> {
    let list = |dir: &std::path::Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect()
    };
    let github = workspace.join(".github");
    let mut out = list(&github.join("workflows"));
    out.extend(list(&github.join("actions")).iter().flat_map(|d| list(d)));
    out.retain(|p| p.extension().is_some_and(|x| x == "yml" || x == "yaml"));
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use contracts::game_build::FINGERPRINTS;

    #[test]
    fn game_files_must_be_ignored_in_the_gitignore() {
        assert!(
            game_file_ignore_problems(
                "x",
                "/target/\nBlackOps3.exe\n*.devdump.bin\n*.devdump.bin.partial\n"
            )
            .is_empty()
        );
        let p =
            game_file_ignore_problems(".gitignore", "/target/\n# *.devdump.bin\n!*.devdump.bin\n");
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p[1].contains(".gitignore") && p[1].contains("*.devdump.bin"));
    }

    #[test]
    fn the_checked_in_gitignore_ignores_game_files() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let text = std::fs::read_to_string(root.join(".gitignore")).unwrap();
        assert!(game_file_ignore_problems("g", &text).is_empty());
    }

    #[test]
    fn a_tracked_game_file_is_a_problem() {
        assert!(tracked_game_file_problems("a.rs\0BlackOps3.exe.md\0").is_empty());
        assert_eq!(
            tracked_game_file_problems(
                "BlackOps3.devdump.bin\0BlackOps3.devdump.bin.partial\0\
                 d\u{e9}mo/X.DevDump.bin\0ok.bin\0"
            )
            .len(),
            3
        );
        assert_eq!(
            tracked_game_file_problems("BlackOps3.exe\0sub/blackops3.EXE\0notblackops3.exe\0")
                .len(),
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
        assert!(files.iter().any(|f| f.ends_with("cargo-deny/action.yml")));
        for f in files {
            let text = std::fs::read_to_string(&f).unwrap();
            assert!(workflow_problems("w", &text).is_empty(), "{}", f.display());
        }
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
    fn a_document_must_give_the_installers_launch_option() {
        let option = contracts::files::LINUX_LAUNCH_OPTION;
        let ok = launch_option_problems("a.md", &format!("Paste `{option}`."));
        assert_eq!(ok, Vec::<String>::new());
        let other = option.replace("n,b", "b,n");
        assert_eq!(launch_option_problems("a.md", &other).len(), 1);
    }

    #[test]
    fn the_checked_in_readme_passes() {
        assert_eq!(
            readme_problems(include_str!("../../../README.md")),
            Vec::<String>::new()
        );
    }
}
