// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::notices::{self, NOTICE_FILE, Package, Packages, UNKNOWN};
use crate::{Workspace, capture, plan, report, source_checks};

const SKIPPED_DIRS: [&str; 5] = ["tests", "examples", "benches", "docs", "node_modules"];

impl Workspace {
    fn shipped_crates(&self) -> Result<BTreeSet<Package>> {
        let mut out = BTreeSet::new();
        for (package, target) in plan::SHIPPED {
            let args = plan::shipped_tree_args(package, target, self.locked);
            out.extend(notices::tree_packages(&capture(
                &mut self.cargo_cmd(&args),
            )?));
        }
        Ok(out)
    }

    fn ui_runtime(&self) -> Result<BTreeSet<Package>> {
        let lock = self.read_text(&format!("{}/bun.lock", plan::UI_DIR))?;
        notices::bun_runtime(&lock).map_err(anyhow::Error::msg)
    }

    pub(crate) fn notice_problems(&self) -> Result<Vec<String>> {
        Ok(notices::problems(
            &self.read_text(NOTICE_FILE)?,
            &self.shipped_crates()?,
            &self.ui_runtime()?,
        ))
    }

    pub(crate) fn notices(&self) -> Result<()> {
        self.cargo(&crate::owned(&["fetch", "--locked"]))?;
        let mut acc = Accum::default();
        let c = self.crate_entries(&registry_dirs()?, &mut acc)?;
        let b = self.js_entries(&mut acc)?;
        let texts = notices::fold_standard(acc.texts);
        let text = notices::render(&c, &b, &texts, &acc.missing);
        let path = self.root.join(NOTICE_FILE);
        std::fs::write(&path, &text).with_context(|| format!("writing {}", path.display()))?;
        eprintln!(
            "wrote {} ({} bytes; {} crates, {} JS packages, {} distinct texts, {} without a file)",
            path.display(),
            text.len(),
            c.len(),
            b.len(),
            texts.len(),
            acc.missing.len()
        );
        report("licence lookup", &acc.unknown)?;
        let stale = self.notice_problems()?;
        if !stale.is_empty() {
            bail!("{}", stale.join("\n"));
        }
        Ok(())
    }

    fn crate_entries(&self, registry: &[PathBuf], acc: &mut Accum) -> Result<Packages> {
        let mut out = Packages::new();
        for pkg in self.shipped_crates()? {
            let dir = registry
                .iter()
                .map(|d| d.join(format!("{}-{}", pkg.0, pkg.1)))
                .find(|d| d.join("Cargo.toml").is_file());
            let manifest = dir
                .as_ref()
                .and_then(|d| std::fs::read_to_string(d.join("Cargo.toml")).ok())
                .unwrap_or_default();
            let licence = notices::manifest_licence(&manifest);
            let authors = notices::manifest_authors(&manifest);
            let by = if authors.is_empty() {
                String::new()
            } else {
                format!(" ({})", authors.join(", "))
            };
            let why = if dir.is_none() {
                "not in the cargo registry (a git or path source?)"
            } else {
                "no licence in its Cargo.toml"
            };
            acc.add(&pkg, dir.as_deref(), licence.as_deref(), &by, why)?;
            out.insert(pkg, licence.unwrap_or_else(|| UNKNOWN.to_owned()));
        }
        Ok(out)
    }

    fn js_entries(&self, acc: &mut Accum) -> Result<Packages> {
        let node_modules = self.root.join(plan::UI_DIR).join("node_modules");
        let mut out = Packages::new();
        for pkg in self.ui_runtime()? {
            let dir = installed(&node_modules, &pkg);
            let json = dir
                .as_ref()
                .and_then(|d| std::fs::read_to_string(d.join("package.json")).ok());
            let licence = json.as_deref().and_then(notices::package_json_licence);
            let why = if json.is_none() {
                "this version is not installed (`bun install` in installer/ui first?)"
            } else {
                "no license in its package.json"
            };
            acc.add(&pkg, dir.as_deref(), licence.as_deref(), "", why)?;
            out.insert(pkg, licence.unwrap_or_else(|| UNKNOWN.to_owned()));
        }
        Ok(out)
    }
}

/// Finds the copy of `pkg` with its exact version, at the top level or nested in another package.
fn installed(node_modules: &Path, pkg: &Package) -> Option<PathBuf> {
    let dir = node_modules.join(&pkg.0);
    let json = std::fs::read_to_string(dir.join("package.json")).unwrap_or_default();
    if source_checks::json_version(&json).as_ref() == Some(&pkg.1) {
        return Some(dir);
    }
    subdirs(node_modules)
        .into_iter()
        .flat_map(|d| {
            let scope = d
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('@'));
            if scope { subdirs(&d) } else { vec![d] }
        })
        .find_map(|d| installed(&d.join("node_modules"), pkg))
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

#[derive(Default)]
struct Accum {
    texts: BTreeMap<String, BTreeSet<Package>>,
    missing: BTreeMap<Package, String>,
    unknown: Vec<String>,
}

impl Accum {
    fn add(
        &mut self,
        pkg: &Package,
        dir: Option<&Path>,
        licence: Option<&str>,
        by: &str,
        why: &str,
    ) -> Result<()> {
        let found = match dir {
            Some(dir) => collect(dir, pkg, &mut self.texts)?,
            None => false,
        };
        if !found {
            let licence = licence.unwrap_or(UNKNOWN);
            let detail = format!("{licence}; copyright its authors{by}");
            self.missing.insert(pkg.clone(), detail);
        }
        if licence.is_none() {
            self.unknown.push(format!("{} {}: {why}", pkg.0, pkg.1));
        }
        Ok(())
    }
}

/// Adds the licence files in the package folder `dir` to `texts`: at the top, one folder down, and
/// anywhere under `src`. Returns whether it has one.
fn collect(
    dir: &Path,
    pkg: &Package,
    texts: &mut BTreeMap<String, BTreeSet<Package>>,
) -> Result<bool> {
    let mut found = false;
    let mut dirs = vec![(dir.to_path_buf(), true)];
    while let Some((d, descend)) = dirs.pop() {
        let rd = std::fs::read_dir(&d).with_context(|| format!("reading {}", d.display()))?;
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if p.is_dir() {
                if descend && !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                    dirs.push((p, d != dir || name == "src"));
                }
            } else if notices::is_licence_file(&name)
                && let Ok(t) = std::fs::read_to_string(&p)
            {
                let t = notices::normalise_text(&t);
                if !t.is_empty() {
                    texts.entry(t).or_default().insert(pkg.clone());
                    found = true;
                }
            }
        }
    }
    Ok(found)
}

fn registry_dirs() -> Result<Vec<PathBuf>> {
    let home = crate::cargo_home(crate::ENV).context("no CARGO_HOME or HOME")?;
    let src = home.join("registry").join("src");
    let rd = std::fs::read_dir(&src).with_context(|| format!("reading {}", src.display()))?;
    Ok(rd
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_licence_of_code_under_src_is_collected_at_any_depth() {
        let root = crate::test_dir::TempDir::new("licences");
        for file in [
            "LICENSE",
            "vendor/LICENSE",
            "vendor/c/LICENSE",
            "src/tables/LICENSE-UNICODE",
            "src/a/b/LICENSE",
            "tests/LICENSE",
            ".git/LICENSE",
        ] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, file).unwrap();
        }
        let mut texts = BTreeMap::new();
        assert!(collect(&root, &("a".to_owned(), "1".to_owned()), &mut texts).unwrap());
        let found: Vec<&str> = texts.keys().map(String::as_str).collect();
        assert_eq!(
            found,
            [
                "LICENSE",
                "src/a/b/LICENSE",
                "src/tables/LICENSE-UNICODE",
                "vendor/LICENSE"
            ]
        );
    }

    #[test]
    fn a_js_package_is_read_from_the_copy_with_its_version() {
        let root = crate::test_dir::TempDir::new("notices");
        for (dir, version) in [
            ("is", "17.0.2"),
            ("types/node_modules/is", "16.13.1"),
            ("@s/types/node_modules/is", "15.0.0"),
        ] {
            let dir = root.join(dir);
            std::fs::create_dir_all(&dir).unwrap();
            let json = format!("{{\"name\": \"is\", \"version\": \"{version}\"}}");
            std::fs::write(dir.join("package.json"), json).unwrap();
        }
        let find = |version: &str| installed(&root, &("is".to_owned(), version.to_owned()));
        assert_eq!(find("17.0.2"), Some(root.join("is")));
        assert_eq!(find("16.13.1"), Some(root.join("types/node_modules/is")));
        assert_eq!(find("15.0.0"), Some(root.join("@s/types/node_modules/is")));
        assert_eq!(find("1.0.0"), None);
    }
}
