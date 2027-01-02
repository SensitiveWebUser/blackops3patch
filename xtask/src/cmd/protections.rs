// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;
use std::ffi::OsStr;

use anyhow::{Context, Result};

use crate::{Workspace, locate, plan, protections, read_file, report, run_echoed};

impl Workspace {
    pub(crate) fn protections(&self, run: bool) -> Result<()> {
        self.report_protections(self.check_manifests()?, run)
    }

    pub(crate) fn check_manifests(&self) -> Result<protections::Outcome> {
        let mut manifests = Vec::new();
        let dir = self.root.join("protections");
        let entries =
            std::fs::read_dir(&dir).with_context(|| format!("reading {}", dir.display()))?;
        for e in entries {
            let p = e?.path();
            if p.extension() == Some(OsStr::new("toml")) {
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                manifests.push((name, read_file(&p)?));
            }
        }
        manifests.sort();
        let ws = |rel: &str| std::fs::read_to_string(self.root.join(rel)).ok();
        let mut outcome = protections::check(&manifests, &ws);
        let files = self.rust_sources(&["crates", "installer", "xtask"])?;
        let labels = protections::label_problems(&outcome.entries, &files);
        outcome.problems.extend(labels);
        Ok(outcome)
    }

    pub(crate) fn report_protections(
        &self,
        outcome: protections::Outcome,
        run: bool,
    ) -> Result<()> {
        let mut problems = outcome.problems;
        if run {
            problems.extend(self.run_protection_tests(&outcome.entries)?);
        }
        eprint!("{}", protections::summary(&outcome.entries));
        report("protections", &problems)?;
        eprintln!("protections: ok");
        Ok(())
    }

    fn run_protection_tests(&self, entries: &[protections::Located]) -> Result<Vec<String>> {
        let listed = protections::listed_tests(entries);
        let (packages, mut problems) = self.listed_packages(&listed);
        if packages.is_empty() {
            return Ok(problems);
        }
        let mut runs = vec![plan::package_test_args(&packages, self.locked)];
        if packages.contains(plan::DLL_PACKAGES[0]) {
            runs.push(plan::devdump_test_args(self.locked));
        }
        let mut stdout = String::new();
        for args in runs {
            let (status, text) = run_echoed(&mut self.cargo_test_cmd(&args))?;
            if !status.success() {
                problems.push(format!("`cargo {}` failed with {status}", args.join(" ")));
            }
            stdout.push_str(&text);
        }
        let results = protections::parse_test_output(&stdout);
        problems.extend(protections::run_problems(&listed, &results));
        eprintln!(
            "protections --run: {} listed test(s), {} problem(s)",
            listed.len(),
            problems.len()
        );
        let required = std::env::var_os(locate::EXE_REQUIRED_ENV);
        if self.test_image().is_none() && locate::image_tests_may_skip(required.as_deref()) {
            eprintln!("note: {}", locate::image_tests_unchecked());
        }
        Ok(problems)
    }

    /// The packages that own a listed test, and a problem for each test without one.
    pub(crate) fn listed_packages(
        &self,
        listed: &[(String, String)],
    ) -> (BTreeSet<String>, Vec<String>) {
        let mut packages = BTreeSet::new();
        let mut problems = Vec::new();
        for (path, name) in listed {
            match self.package_of(path) {
                Some(p) => {
                    packages.insert(p);
                }
                None => problems.push(format!("{path}#{name}: no Cargo package owns {path}")),
            }
        }
        (packages, problems)
    }

    fn package_of(&self, rel: &str) -> Option<String> {
        let mut d = self.root.join(rel);
        while d.pop() && d.starts_with(&self.root) {
            if let Ok(t) = std::fs::read_to_string(d.join("Cargo.toml"))
                && let Some(n) = plan::package_name(&t)
            {
                return Some(n);
            }
        }
        None
    }
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use crate::locate::default_dump;
    use crate::test_dir::TempDir;

    fn problems_of(cargo_test: &str) -> Vec<String> {
        let root = TempDir::new("protections");
        std::fs::create_dir_all(root.join("a/src")).unwrap();
        std::fs::write(root.join("a/Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
        let dump = root.join(default_dump());
        std::fs::create_dir_all(dump.parent().unwrap()).unwrap();
        std::fs::write(dump, b"").unwrap();
        std::fs::write(root.join("test"), cargo_test).unwrap();
        let ws = Workspace {
            root: root.to_path_buf(),
            target_dir: root.join("target"),
            cargo: "sh".to_owned(),
            locked: false,
        };
        let listed = protections::Located {
            area: "net".to_owned(),
            entry: protections::Entry {
                tests: vec!["a/src/lib.rs#reads_image".to_owned()],
                ..Default::default()
            },
        };
        ws.run_protection_tests(&[listed]).unwrap()
    }

    #[test]
    fn listed_tests_run_with_the_default_dump() {
        let script = "[ -n \"$BO3P_EXE\" ] && echo 'test reads_image ... ok'\n";
        let problems = problems_of(script);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn a_failed_run_is_a_problem_even_when_every_listed_test_passed() {
        let problems = problems_of("echo 'test reads_image ... ok'\nexit 1\n");
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("failed with"), "{problems:?}");
    }

    #[test]
    fn no_test_is_named_on_the_command_line() {
        let script = "case \"$*\" in *reads_image*) ;; *) echo 'test reads_image ... ok' ;; esac\n";
        let problems = problems_of(script);
        assert!(problems.is_empty(), "{problems:?}");
    }
}
