// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;
use std::process::Command as Process;

use anyhow::{Result, bail};

use crate::{
    Workspace, all_files, capture, deps, on_path, owned, plan, read_file, report, rust_files,
    source_checks,
};

impl Workspace {
    pub(crate) fn check(&self, fast: bool) -> Result<()> {
        let mut failed: Vec<String> = Vec::new();
        let mut step = |name: &str, r: Result<Vec<String>>| {
            if let Err(e) = r.and_then(|p| report(name, &p)) {
                eprintln!("error: {name}: {e:#}");
                failed.push(name.to_owned());
            }
        };
        let ran = |r: Result<()>| r.map(|()| Vec::new());
        step("fmt", ran(self.cargo(&owned(&["fmt", "--all", "--check"]))));
        if !fast {
            step(
                "clippy (host)",
                ran(self.cargo(&plan::clippy_args(false, self.locked))),
            );
            step(
                "clippy (windows-gnu)",
                ran(self.cargo(&plan::clippy_args(true, self.locked))),
            );
            step(
                "clippy (devdump, host)",
                ran(self.cargo(&plan::devdump_clippy_args(false, self.locked))),
            );
            step(
                "clippy (devdump, windows-gnu)",
                ran(self.cargo(&plan::devdump_clippy_args(true, self.locked))),
            );
        }
        step("version sync", self.version_problems());
        step("expose rule", self.expose_problems());
        step(
            "licence headers",
            self.scan_files(
                source_checks::license_header_applicable,
                source_checks::license_header_violation,
            ),
        );
        step("address literals", self.hex_problems());
        step("layout literals", self.layout_problems());
        step("decimal comparisons", self.compare_problems());
        step("unsafe placement", self.unsafe_problems());
        step("risky calls", self.risky_call_problems());
        step("game versions in the docs", self.version_doc_problems());
        step("activity records", self.activity_record_problems());
        step(
            "comment rule",
            self.scan_files(
                source_checks::comment_rule_applicable,
                source_checks::comment_violations,
            ),
        );
        step(
            "README rule",
            self.read_text("README.md")
                .map(|t| source_checks::readme_problems(&t)),
        );
        step("devdump hygiene", self.devdump_problems());
        step("third-party notices", self.notice_problems());
        if !fast {
            step("ui typecheck", ran(self.ui_typecheck()));
            step("ui format", ran(self.ui_format()));
        }
        step("protections", ran(self.protections(false)));
        step("dependency allowlist", self.dependency_problems());
        if fast {
            if !failed.is_empty() {
                bail!("check failed: {}", failed.join(", "));
            }
            eprintln!("check: ok (fast: no clippy, UI checks or IPC bindings)");
            return Ok(());
        }
        let bindings_blocker = self.bindings_blocker();
        match &bindings_blocker {
            None => step("IPC bindings", self.binding_problems()),
            Some(why) => eprintln!(
                "check: skipped the IPC bindings freshness gate: {why}. It needs the installer \
                 shell to build (WebKitGTK dev packages off Windows); the container and CI have them."
            ),
        }
        let missing = plan::shell_lint_missing(
            |rel| std::fs::metadata(self.root.join(rel)).is_ok_and(|m| m.is_file() && m.len() > 0),
            on_path,
        );
        if missing.is_empty() {
            step(
                "clippy (installer shell, windows-gnu)",
                ran(self.cargo(&plan::shell_clippy_args(self.locked))),
            );
        } else {
            eprintln!(
                "check: skipped clippy (installer shell, windows-gnu): missing {}. \
                 `cargo xtask dist` stages the payload and builds the UI; install the \
                 unsuffixed mingw-w64 gcc and windres to run it.",
                missing.join(", ")
            );
        }
        if !failed.is_empty() {
            bail!("check failed: {}", failed.join(", "));
        }
        match (missing.is_empty(), bindings_blocker.is_none()) {
            (true, true) => eprintln!("check: ok"),
            (false, true) => {
                eprintln!("check: ok, except the installer shell, which was not linted")
            }
            (true, false) => {
                eprintln!("check: ok, except the IPC bindings, which were not exported")
            }
            (false, false) => eprintln!(
                "check: ok, except the installer shell (not linted) and the IPC bindings (not exported)"
            ),
        }
        Ok(())
    }

    fn ui_typecheck(&self) -> Result<()> {
        let installed = self.root.join(plan::UI_DIR).join(UI_TSC).is_file();
        for args in ui_typecheck_steps(installed) {
            self.bun(args)?;
        }
        Ok(())
    }

    fn ui_format(&self) -> Result<()> {
        for dir in FORMATTED_DIRS {
            let installed = self.root.join(dir).join(UI_FMT).is_file();
            for args in ui_format_steps(installed) {
                self.bun_in(dir, args)?;
            }
        }
        Ok(())
    }

    fn scan_files<V: IntoIterator<Item = String>>(
        &self,
        applicable: fn(&str) -> bool,
        violations: impl Fn(&str, &str) -> V,
    ) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for file in all_files(&self.root)? {
            let rel = self.rel(&file);
            if applicable(&rel) {
                out.extend(violations(&rel, &read_file(&file)?));
            }
        }
        Ok(out)
    }

    fn version_problems(&self) -> Result<Vec<String>> {
        let want = contracts::version::VERSION;
        let mut out = Vec::new();
        let cargo = source_checks::workspace_version(&self.read_text("Cargo.toml")?);
        if cargo.as_deref() != Some(want) {
            out.push(format!(
                "Cargo.toml [workspace.package]: version {} != contracts::version::VERSION {want}",
                cargo.as_deref().unwrap_or("<missing>")
            ));
        }
        for file in [
            "installer/ui/package.json",
            "installer/src-tauri/tauri.conf.json",
        ] {
            if let Some(v) = source_checks::json_version(&self.read_text(file)?) {
                out.push(format!(
                    "{file}: declares version {v}; set the version only in Cargo.toml [workspace.package]"
                ));
            }
        }
        Ok(out)
    }

    fn expose_problems(&self) -> Result<Vec<String>> {
        let allow = source_checks::parse_path_list(&self.read_text("xtask/expose-allowlist.txt")?);
        let mut out = Vec::new();
        for dir in ["crates", "installer/core"] {
            for file in rust_files(&self.root.join(dir))? {
                let rel = self.rel(&file);
                let text = read_file(&file)?;
                out.extend(source_checks::expose_violation(&rel, &text, &allow));
                out.extend(source_checks::expose_in_protections_violation(&rel, &text));
            }
        }
        Ok(out)
    }

    /// The DLL crate's sources, without the files of test-only `#[cfg(test)] mod x;` modules.
    fn dll_runtime_sources(&self) -> Result<Vec<(std::path::PathBuf, String)>> {
        self.runtime_sources("crates/blackops3patch/src")
    }

    fn named_sources(&self, dirs: &[&str]) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        for dir in dirs {
            let files = self.runtime_sources(dir)?.into_iter();
            out.extend(files.map(|(file, text)| (self.rel(&file), text)));
        }
        Ok(out)
    }

    fn runtime_sources(&self, dir: &str) -> Result<Vec<(std::path::PathBuf, String)>> {
        let files = rust_files(&self.root.join(dir))?;
        let mut texts = Vec::with_capacity(files.len());
        for file in files {
            let text = read_file(&file)?;
            texts.push((file, text));
        }
        let mut test_only = BTreeSet::new();
        for (file, text) in &texts {
            let names = source_checks::cfg_test_mod_files(text);
            let (Some(parent), Some(stem)) = (file.parent(), file.file_stem()) else {
                continue;
            };
            let dir = if matches!(stem.to_str(), Some("mod" | "lib" | "main")) {
                parent.to_path_buf()
            } else {
                parent.join(stem)
            };
            for name in names {
                test_only.insert(dir.join(format!("{name}.rs")));
                test_only.insert(dir.join(&name));
            }
        }
        for t in TEST_SUPPORT_FILES {
            test_only.insert(self.root.join(t));
        }
        texts.retain(|(file, _)| !test_only.iter().any(|t| file == t || file.starts_with(t)));
        Ok(texts)
    }

    fn allowlist(&self, check: &str) -> Result<source_checks::AddressAllowlist> {
        source_checks::parse_allowlist(&self.read_text(ALLOWLIST)?, check)
            .map_err(anyhow::Error::msg)
    }

    fn hex_problems(&self) -> Result<Vec<String>> {
        let allow = self.allowlist("address")?;
        let image = source_checks::address_image();
        let mut used = BTreeSet::new();
        let mut out = Vec::new();
        for dir in ADDRESS_SCOPE {
            for (file, text) in &self.runtime_sources(dir)? {
                let rel = self.rel(file);
                out.extend(source_checks::address_problems(
                    &rel, text, &image, &allow, &mut used,
                ));
            }
        }
        for (file, name, value) in allow.difference(&used) {
            let value = value.map_or("table".to_owned(), |v| format!("{v:#X}"));
            out.push(format!(
                "{ALLOWLIST}: `{file} {name} {value}` matches no const initializer; remove `address`"
            ));
        }
        Ok(out)
    }

    fn layout_problems(&self) -> Result<Vec<String>> {
        let files = self.named_sources(&LAYOUT_SCOPE)?;
        Ok(source_checks::layout_problems(
            &files,
            ALLOWLIST,
            &self.allowlist("layout")?,
        ))
    }

    fn compare_problems(&self) -> Result<Vec<String>> {
        let files = self.named_sources(&LAYOUT_SCOPE)?;
        Ok(source_checks::compare_problems(
            &files,
            &["crates/netauth/"],
            ALLOWLIST,
            &self.allowlist("compare")?,
        ))
    }

    fn unsafe_problems(&self) -> Result<Vec<String>> {
        let allow = source_checks::parse_path_list(&self.read_text(UNSAFE_ALLOWLIST)?);
        let files = self.named_sources(&["crates/blackops3patch/src"])?;
        Ok(source_checks::unsafe_problems(
            &files,
            "crates/blackops3patch/src/",
            UNSAFE_ALLOWLIST,
            &allow,
        ))
    }

    fn risky_call_problems(&self) -> Result<Vec<String>> {
        let allow = source_checks::parse_path_list(&self.read_text(RISKY_CALLS)?);
        let files = self.named_sources(&RISKY_SCOPE)?;
        Ok(source_checks::risky_call_problems(
            &files,
            RISKY_CALLS,
            &allow,
        ))
    }

    fn version_doc_problems(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for name in source_checks::VERSION_DOCS {
            out.extend(source_checks::version_doc_problems(
                name,
                &self.read_text(name)?,
                &contracts::game_build::FINGERPRINTS,
            ));
        }
        Ok(out)
    }

    fn activity_record_problems(&self) -> Result<Vec<String>> {
        let activity_path = self.root.join(crate::protections::ACTIVITY_PATH);
        let records =
            source_checks::activity_records(&self.read_text(crate::protections::ACTIVITY_PATH)?);
        let sources: Vec<(String, String)> = self
            .dll_runtime_sources()?
            .into_iter()
            .filter(|(file, _)| *file != activity_path)
            .map(|(file, text)| (self.rel(&file), text))
            .collect();
        let mut out = source_checks::unbumped_activity_records(&records, &sources);
        out.extend(source_checks::uncalled_sites(
            &self.read_text(crate::protections::SITES_PATH)?,
            &sources,
        ));
        Ok(out)
    }

    fn devdump_problems(&self) -> Result<Vec<String>> {
        let mut out =
            source_checks::devdump_ignore_problems(".gitignore", &self.read_text(".gitignore")?);
        for f in source_checks::workflow_files(&self.root) {
            let text = read_file(&f)?;
            out.extend(source_checks::workflow_problems(&self.rel(&f), &text));
        }
        let ls = Process::new("git")
            .args(["ls-files", "--full-name", "--", ":/"])
            .current_dir(&self.root)
            .output();
        match ls {
            Ok(o) if o.status.success() => out.extend(source_checks::tracked_devdump_problems(
                &String::from_utf8_lossy(&o.stdout),
            )),
            _ => eprintln!("check: git ls-files unavailable; tracked devdumps not checked"),
        }
        Ok(out)
    }

    fn dependency_problems(&self) -> Result<Vec<String>> {
        let allowed = deps::parse_allowlist(&self.read_text("xtask/allowed-deps.txt")?);
        let mut found = BTreeSet::new();
        for p in plan::ALLOWLISTED_PACKAGES {
            let out = capture(&mut self.cargo_cmd(&plan::tree_args(p, self.locked)))?;
            found.extend(deps::parse_tree(&out));
        }
        Ok(deps::unexpected(&found, &allowed))
    }
}

const ALLOWLIST: &str = "xtask/literal-allowlist.txt";
const RISKY_CALLS: &str = "xtask/risky-calls.txt";
const UNSAFE_ALLOWLIST: &str = "xtask/unsafe-allowlist.txt";

const LAYOUT_SCOPE: [&str; 4] = [
    "crates/blackops3patch/src",
    "crates/dsound-proxy/src",
    "crates/netauth/src",
    "crates/netauth-engine/src",
];

const ADDRESS_SCOPE: [&str; 8] = [
    "crates/blackops3patch/src",
    "crates/dsound-proxy/src",
    "crates/netauth/src",
    "crates/netauth-engine/src",
    "crates/contracts/src",
    "crates/logging/src",
    "crates/pe/src",
    "installer/core/src",
];

const RISKY_SCOPE: [&str; 8] = [
    "crates/blackops3patch/src",
    "crates/contracts/src",
    "crates/dsound-proxy/src",
    "crates/game-data/src",
    "crates/logging/src",
    "crates/netauth/src",
    "crates/netauth-engine/src",
    "crates/pe/src",
];

const TEST_SUPPORT_FILES: [&str; 2] = [
    "crates/pe/src/test_image.rs",
    "crates/netauth-engine/src/testkit",
];

const UI_TSC: &str = "node_modules/typescript/package.json";

const UI_FMT: &str = "node_modules/oxfmt/package.json";

const FORMATTED_DIRS: [&str; 2] = [plan::UI_DIR, plan::WEBSITE_DIR];

fn ui_typecheck_steps(installed: bool) -> Vec<&'static [&'static str]> {
    bun_steps(installed, &["run", "typecheck"])
}

fn ui_format_steps(installed: bool) -> Vec<&'static [&'static str]> {
    bun_steps(installed, &["run", "fmt:check"])
}

fn bun_steps(installed: bool, script: &'static [&'static str]) -> Vec<&'static [&'static str]> {
    const INSTALL: &[&str] = &["install", "--frozen-lockfile"];
    if installed {
        vec![script]
    } else {
        vec![INSTALL, script]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_checked_in_records_and_sites_are_all_used() {
        let p = Workspace::locate()
            .and_then(|ws| ws.activity_record_problems())
            .unwrap();
        assert!(p.is_empty(), "{p:#?}");
    }

    #[test]
    fn ui_typecheck_installs_only_when_node_modules_is_missing() {
        assert_eq!(
            ui_typecheck_steps(false),
            [&["install", "--frozen-lockfile"][..], &["run", "typecheck"]]
        );
        assert_eq!(ui_typecheck_steps(true), [&["run", "typecheck"][..]]);
    }

    #[test]
    fn ui_format_installs_only_when_the_formatter_is_missing() {
        assert_eq!(
            ui_format_steps(false),
            [&["install", "--frozen-lockfile"][..], &["run", "fmt:check"]]
        );
        assert_eq!(ui_format_steps(true), [&["run", "fmt:check"][..]]);
    }

    #[test]
    fn both_ui_projects_have_the_format_check_script() {
        for pkg in [
            include_str!("../../../installer/ui/package.json"),
            include_str!("../../../website/package.json"),
        ] {
            assert!(pkg.contains(r#""fmt:check": "oxfmt --check""#));
        }
    }

    #[test]
    fn ui_typecheck_script_checks_the_app_and_the_tests() {
        let pkg = include_str!("../../../installer/ui/package.json");
        assert!(pkg.contains(r#""typecheck": "tsc -p . && tsc -p tsconfig.test.json""#));
        assert!(pkg.contains(r#""build": "tsc -p . && vite build""#));
    }
}
