// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;
use std::ffi::OsStr;

use anyhow::{Context, Result};

use crate::{Workspace, describe, locate, plan, protections, read_file, report};

impl Workspace {
    pub(crate) fn protections(&self, run: bool) -> Result<()> {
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
        let outcome = protections::check(&manifests, &ws);
        let mut problems = outcome.problems;
        if run {
            problems.extend(self.run_protection_tests(&outcome.entries)?);
        }
        eprint!("{}", protections::summary(&outcome.entries));
        let advisory = std::env::var("BO3P_PROTECTIONS_ADVISORY").is_ok_and(|v| v == "1");
        if advisory && run {
            eprintln!("note: BO3P_PROTECTIONS_ADVISORY=1 is ignored with --run");
        } else if advisory {
            for p in &problems {
                eprintln!("warning: {p}");
            }
            if !problems.is_empty() {
                eprintln!(
                    "warning: protections: {} problem(s) downgraded by \
                     BO3P_PROTECTIONS_ADVISORY=1",
                    problems.len()
                );
            }
            return Ok(());
        }
        report("protections", &problems)?;
        eprintln!("protections: ok");
        Ok(())
    }

    fn run_protection_tests(&self, entries: &[protections::Located]) -> Result<Vec<String>> {
        let listed = protections::listed_tests(entries);
        if listed.is_empty() {
            return Ok(Vec::new());
        }
        let mut packages = BTreeSet::new();
        let mut problems = Vec::new();
        for (path, name) in &listed {
            match self.package_of(path) {
                Some(p) => {
                    packages.insert(p);
                }
                None => problems.push(format!("{path}#{name}: no Cargo package owns {path}")),
            }
        }
        let names: Vec<String> = listed
            .iter()
            .map(|(_, n)| n.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let packages: Vec<String> = packages.into_iter().collect();
        let mut runs = vec![plan::protection_test_args(&packages, &names, self.locked)];
        if let Some(dll) = plan::devdump_protection_test_args(&packages, &names, self.locked) {
            runs.push(dll);
        }
        let mut stdout = String::new();
        for args in runs {
            let mut c = self.cargo_test_cmd(&args);
            eprintln!("$ {}", describe(&c));
            let out = c
                .output()
                .with_context(|| format!("starting `{}`", describe(&c)))?;
            if !out.status.success() {
                eprintln!("{}", String::from_utf8_lossy(&out.stderr));
            }
            stdout.push_str(&String::from_utf8_lossy(&out.stdout));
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::locate::default_dump;

    #[test]
    fn listed_tests_run_with_the_default_dump() {
        let root = std::env::temp_dir().join(format!("xtask-listed-{}", std::process::id()));
        std::fs::create_dir_all(root.join("a/src")).unwrap();
        std::fs::write(root.join("a/Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
        let dump = root.join(default_dump());
        std::fs::create_dir_all(dump.parent().unwrap()).unwrap();
        std::fs::write(dump, b"").unwrap();
        std::fs::write(
            root.join("test"),
            "[ -n \"$BO3P_EXE\" ] && echo 'test reads_image ... ok'\n",
        )
        .unwrap();
        let ws = Workspace {
            root: root.clone(),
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
        let problems = ws.run_protection_tests(&[listed]).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
    }
}
