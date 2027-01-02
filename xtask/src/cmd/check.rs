// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;
use std::process::Command as Process;

use anyhow::{Result, bail};

use super::bindings::PAYLOAD_DIR_ENV;
use crate::{
    Workspace, all_files, capture, deps, on_path, owned, plan, read_file, report, run, rust_files,
    source_checks,
};

impl Workspace {
    pub(crate) fn check(&self, fast: bool) -> Result<()> {
        let mut failed: Vec<String> = Vec::new();
        let mut skipped: Vec<&str> = Vec::new();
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
            step(
                "clippy (fuzz coverage)",
                ran(self.cargo(&plan::fuzz_clippy_args(self.locked))),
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
        match self.runtime_sources(&LAYOUT_SCOPE) {
            Ok(files) => {
                let table = source_checks::ConstTable::from_files(&files);
                step("const values", Ok(table.clashes()));
                step("layout literals", self.layout_problems(&files, &table));
                step("decimal comparisons", self.compare_problems(&files, &table));
            }
            Err(e) => step("layout literals", Err(e)),
        }
        step("unsafe placement", self.unsafe_problems());
        step("risky calls", self.risky_call_problems());
        step("game versions in the docs", self.version_doc_problems());
        step("launch option in the docs", self.launch_option_problems());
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
        step("game files", self.game_file_problems());
        match self.tracked_files() {
            Ok(files) => step(
                "committed game files",
                Ok(source_checks::tracked_game_file_problems(&files)),
            ),
            Err(e) => {
                eprintln!("check: skipped the search for committed game files: {e:#}");
                skipped.push("the search for committed game files");
            }
        }
        step("third-party notices", self.notice_problems());
        if !fast {
            step(
                "ui typecheck",
                ran(self.bun_script(plan::UI_DIR, UI_TSC, "typecheck")),
            );
            for (name, result) in self.ui_formats() {
                step(&name, ran(result));
            }
        }
        step("protections", ran(self.protections(false)));
        step("dependency allowlist", self.dependency_problems());
        if !fast {
            match self.bindings_blocker() {
                None => step(
                    "installer shell tests and IPC bindings",
                    self.binding_problems(),
                ),
                Some(why) => {
                    eprintln!(
                        "check: skipped the installer shell's tests and the IPC bindings freshness \
                         gate: {why}. They need the shell to build (WebKitGTK dev packages off \
                         Windows); the container and CI have them."
                    );
                    skipped.push("the installer shell's tests and IPC bindings");
                }
            }
            let mut missing = plan::SHELL_LINT_TOOLS.to_vec();
            missing.retain(|t| !on_path(t));
            if missing.is_empty() {
                step(
                    "clippy (installer shell, windows-gnu)",
                    ran(self.shell_clippy()),
                );
            } else {
                eprintln!(
                    "check: skipped clippy (installer shell, windows-gnu): {} not on PATH. \
                     Install the unsuffixed mingw-w64 gcc and windres to run it.",
                    missing.join(" and ")
                );
                skipped.push("the installer shell's lints");
            }
        }
        if !failed.is_empty() {
            bail!("check failed: {}", failed.join(", "));
        }
        eprintln!("{}", ok_line(fast, &skipped));
        Ok(())
    }

    fn shell_clippy(&self) -> Result<()> {
        let payload = self.stub_payload()?;
        run(self
            .cargo_cmd(&plan::shell_clippy_args(self.locked))
            .env(PAYLOAD_DIR_ENV, payload))
    }

    /// Checks the format of every UI project, whatever the others gave.
    fn ui_formats(&self) -> [(String, Result<()>); plan::BUN_DIRS.len()] {
        plan::BUN_DIRS.map(|dir| {
            let result = self.bun_script(dir, UI_FMT, "fmt:check");
            (format!("format of {dir}"), result)
        })
    }

    /// Runs `script` in the UI project `dir`, after an install when `tool` is missing there.
    fn bun_script(&self, dir: &str, tool: &str, script: &str) -> Result<()> {
        let installed = self.root.join(dir).join(tool).is_file();
        bun_steps(installed, script)
            .iter()
            .try_for_each(|args| self.bun_in(dir, args))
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
        let allow = source_checks::parse_list(&self.read_text(source_checks::EXPOSE_ALLOWLIST)?);
        let files = self.rust_sources(&["crates", "installer/core"])?;
        Ok(source_checks::expose_problems(&files, &allow))
    }

    /// The name and text of every Rust file under `dirs`.
    pub(crate) fn rust_sources(&self, dirs: &[&str]) -> Result<Vec<(String, String)>> {
        let mut out = Vec::new();
        for dir in dirs {
            for file in rust_files(&self.root.join(dir))? {
                out.push((self.rel(&file), read_file(&file)?));
            }
        }
        Ok(out)
    }

    /// [`Self::rust_sources`] without the files of test-only `#[cfg(test)] mod x;` modules.
    pub(crate) fn runtime_sources(&self, dirs: &[&str]) -> Result<Vec<(String, String)>> {
        let mut files = self.rust_sources(dirs)?;
        let mut test_only = owned(&TEST_SUPPORT_FILES);
        for (rel, text) in &files {
            let names = source_checks::cfg_test_mod_files(text);
            test_only.extend(source_checks::mod_files(rel, names));
        }
        files.retain(|(rel, _)| !test_only.iter().any(|t| rel.starts_with(t)));
        Ok(files)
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
        for (rel, text) in self.runtime_sources(&ADDRESS_SCOPE)? {
            out.extend(source_checks::address_problems(
                &rel, &text, &image, &allow, &mut used,
            ));
        }
        for (file, name, value) in allow.difference(&used) {
            let value = value.map_or("table".to_owned(), |v| format!("{v:#X}"));
            out.push(format!(
                "{ALLOWLIST}: `{file} {name} {value}` matches no const initializer; remove `address`"
            ));
        }
        Ok(out)
    }

    fn layout_problems(
        &self,
        files: &[(String, String)],
        table: &source_checks::ConstTable,
    ) -> Result<Vec<String>> {
        Ok(source_checks::layout_problems(
            files,
            table,
            ALLOWLIST,
            &self.allowlist("layout")?,
        ))
    }

    fn compare_problems(
        &self,
        files: &[(String, String)],
        table: &source_checks::ConstTable,
    ) -> Result<Vec<String>> {
        Ok(source_checks::compare_problems(
            files,
            table,
            &["crates/netauth/"],
            ALLOWLIST,
            &self.allowlist("compare")?,
        ))
    }

    fn unsafe_problems(&self) -> Result<Vec<String>> {
        let allow = source_checks::parse_list(&self.read_text(UNSAFE_ALLOWLIST)?);
        let files = self.runtime_sources(&["crates/blackops3patch/src"])?;
        Ok(source_checks::unsafe_problems(
            &files,
            "crates/blackops3patch/src/",
            UNSAFE_ALLOWLIST,
            &allow,
        ))
    }

    fn risky_call_problems(&self) -> Result<Vec<String>> {
        let allow = source_checks::parse_list(&self.read_text(RISKY_CALLS)?);
        let files = self.runtime_sources(&RISKY_SCOPE)?;
        Ok(source_checks::risky_call_problems(
            &files,
            RISKY_CALLS,
            &allow,
        ))
    }

    fn launch_option_problems(&self) -> Result<Vec<String>> {
        let mut out = Vec::new();
        for name in source_checks::LAUNCH_OPTION_DOCS {
            let text = self.read_text(name)?;
            out.extend(source_checks::launch_option_problems(name, &text));
        }
        Ok(out)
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
        let activity = self.read_text(crate::protections::ACTIVITY_PATH)?;
        let records = crate::protections::activity_ids(&activity);
        let mut sources = self.runtime_sources(&["crates/blackops3patch/src"])?;
        sources.retain(|(rel, _)| rel != crate::protections::ACTIVITY_PATH);
        let mut out = source_checks::unbumped_activity_records(&records, &sources);
        out.extend(source_checks::unpinned_input_classes(&activity, &sources));
        out.extend(source_checks::uncalled_sites(
            &self.read_text(crate::protections::SITES_PATH)?,
            &sources,
        ));
        Ok(out)
    }

    fn game_file_problems(&self) -> Result<Vec<String>> {
        let mut out =
            source_checks::game_file_ignore_problems(".gitignore", &self.read_text(".gitignore")?);
        for f in source_checks::workflow_files(&self.root) {
            let text = read_file(&f)?;
            out.extend(source_checks::workflow_problems(&self.rel(&f), &text));
        }
        Ok(out)
    }

    fn tracked_files(&self) -> Result<String> {
        capture(
            Process::new("git")
                .args(["ls-files", "-z", "--full-name", "--", ":/"])
                .current_dir(&self.root),
        )
    }

    fn dependency_problems(&self) -> Result<Vec<String>> {
        let allowed = source_checks::parse_list(&self.read_text("xtask/allowed-deps.txt")?);
        let mut found = BTreeSet::new();
        for p in plan::ALLOWLISTED_PACKAGES {
            let out = capture(&mut self.cargo_cmd(&plan::tree_args(p, self.locked)))?;
            found.extend(deps::parse_tree(&out));
        }
        Ok(deps::allowlist_problems(&found, &allowed))
    }
}

fn ok_line(fast: bool, skipped: &[&str]) -> String {
    let mut line = "check: ok".to_owned();
    if fast {
        line.push_str(" (fast: no clippy, UI checks or IPC bindings)");
    }
    if !skipped.is_empty() {
        line.push_str(", but skipped ");
        line.push_str(&skipped.join(", "));
    }
    line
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

const TEST_SUPPORT_FILES: [&str; 3] = [
    "crates/contracts/src/test_dir.rs",
    "crates/pe/src/test_image.rs",
    "crates/netauth-engine/src/testkit/",
];

const UI_TSC: &str = "node_modules/typescript/package.json";

const UI_FMT: &str = "node_modules/oxfmt/package.json";

fn bun_steps(installed: bool, script: &str) -> Vec<Vec<&str>> {
    let install = (!installed).then(|| vec!["install", "--frozen-lockfile"]);
    install.into_iter().chain([vec!["run", script]]).collect()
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
    fn the_last_line_names_every_skipped_check() {
        assert_eq!(ok_line(false, &[]), "check: ok");
        assert_eq!(ok_line(false, &["a", "b"]), "check: ok, but skipped a, b");
        let fast = ok_line(true, &["a"]);
        assert!(fast.contains("(fast: ") && fast.ends_with(", but skipped a"));
    }

    #[test]
    fn a_ui_check_installs_only_when_its_tool_is_missing() {
        assert_eq!(bun_steps(true, "typecheck"), [["run", "typecheck"]]);
        assert_eq!(
            bun_steps(false, "typecheck"),
            [["install", "--frozen-lockfile"], ["run", "typecheck"]]
        );
    }

    #[test]
    fn a_format_failure_in_one_ui_project_does_not_hide_the_other() {
        let mut ws = Workspace::locate().unwrap();
        ws.root = crate::test_dir::TempDir::new("no-ui").to_path_buf();
        let failed = ws.ui_formats().map(|(name, r)| (name, r.is_err()));
        let want = plan::BUN_DIRS.map(|dir| (format!("format of {dir}"), true));
        assert_eq!(failed, want);
    }

    #[test]
    fn both_ui_projects_have_the_format_check_script() {
        let ws = Workspace::locate().unwrap();
        for dir in plan::BUN_DIRS {
            let pkg = ws.read_text(&format!("{dir}/package.json")).unwrap();
            assert!(pkg.contains(r#""fmt:check": "oxfmt --check""#), "{dir}");
        }
    }

    #[test]
    fn ui_typecheck_script_checks_the_app_and_the_tests() {
        let pkg = include_str!("../../../installer/ui/package.json");
        assert!(pkg.contains(r#""typecheck": "tsc -p . && tsc -p tsconfig.test.json""#));
        assert!(pkg.contains(r#""build": "tsc -p . && vite build""#));
    }
}
