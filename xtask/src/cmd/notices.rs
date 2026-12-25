// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::notices::{self, NOTICE_FILE, Package, Packages, UNKNOWN};
use crate::{Workspace, capture, plan, report, source_checks};

const SKIPPED_DIRS: [&str; 6] = [
    "src",
    "tests",
    "examples",
    "benches",
    "docs",
    "node_modules",
];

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
        Ok(notices::bun_runtime(&lock).into_iter().collect())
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
        let Accum {
            texts,
            missing,
            mut details,
            unknown,
        } = acc;
        let texts = notices::fold_standard(texts);
        let missing: BTreeMap<Package, String> = missing
            .into_iter()
            .map(|p| {
                let d = details.remove(&p).unwrap_or_default();
                (p, d)
            })
            .collect();
        let text = notices::render(&c, &b, &texts, &missing);
        let path = self.root.join(NOTICE_FILE);
        std::fs::write(&path, &text).with_context(|| format!("writing {}", path.display()))?;
        eprintln!(
            "wrote {} ({} bytes; {} crates, {} JS packages, {} distinct texts, {} without a file)",
            path.display(),
            text.len(),
            c.len(),
            b.len(),
            texts.len(),
            missing.len()
        );
        report("licence lookup", &unknown)?;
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
    missing: BTreeSet<Package>,
    details: BTreeMap<Package, String>,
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
        self.details.insert(
            pkg.clone(),
            format!("{}; copyright its authors{by}", licence.unwrap_or(UNKNOWN)),
        );
        collect(dir, pkg, &mut self.texts, &mut self.missing)?;
        if licence.is_none() {
            self.unknown.push(format!("{} {}: {why}", pkg.0, pkg.1));
        }
        Ok(())
    }
}

fn collect(
    dir: Option<&Path>,
    pkg: &Package,
    texts: &mut BTreeMap<String, BTreeSet<Package>>,
    missing: &mut BTreeSet<Package>,
) -> Result<()> {
    let Some(dir) = dir else {
        missing.insert(pkg.clone());
        return Ok(());
    };
    let mut found = false;
    let mut dirs = vec![(dir.to_path_buf(), 0)];
    while let Some((d, depth)) = dirs.pop() {
        let rd = std::fs::read_dir(&d).with_context(|| format!("reading {}", d.display()))?;
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();
        for p in entries {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if p.is_dir() {
                if depth == 0 && !name.starts_with('.') && !SKIPPED_DIRS.contains(&name.as_str()) {
                    dirs.push((p, 1));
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
    if !found {
        missing.insert(pkg.clone());
    }
    Ok(())
}

fn registry_dirs() -> Result<Vec<PathBuf>> {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| Path::new(&h).join(".cargo"))
        })
        .context("no CARGO_HOME or HOME")?;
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
    fn a_js_package_is_read_from_the_copy_with_its_version() {
        let root = std::env::temp_dir().join(format!("xtask-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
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
        std::fs::remove_dir_all(&root).unwrap();
    }
}
