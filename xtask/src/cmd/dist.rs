// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::cli::Profile;
use crate::verify::Artifact;
use crate::{Workspace, plan, prefixed, report, verify, verify_built_dll, zip};

impl Workspace {
    pub(crate) fn dist(&self, installer: bool, zip: bool) -> Result<()> {
        self.build(Profile::Release, false)?;
        let assets = self.root.join(plan::ASSETS_DIR);
        std::fs::create_dir_all(&assets)
            .with_context(|| format!("creating {}", assets.display()))?;
        let roots = self.build_roots()?;
        let mut problems = Vec::new();
        for a in [Artifact::Patch, Artifact::Proxy] {
            let from = plan::artifact_path(&self.target_dir, Profile::Release, a.file_name());
            let to = assets.join(a.file_name());
            let bytes =
                std::fs::read(&from).with_context(|| format!("reading {}", from.display()))?;
            write_if_changed(&to, &bytes)?;
            let len = std::fs::metadata(&to)
                .with_context(|| format!("reading {}", to.display()))?
                .len();
            if len == 0 {
                problems.push(format!("{}: staged copy is empty", to.display()));
            }
            problems.extend(verify_built_dll(a, &to, false, &roots)?);
        }
        report("staged payload verification", &problems)?;
        eprintln!("staged: {}", assets.display());
        if zip {
            self.write_dll_zip()?;
        }
        if !installer {
            return Ok(());
        }

        self.bun(&["install", "--frozen-lockfile"])?;
        self.build_ui()?;
        self.shipped_cargo(&plan::installer_build_args(None, self.locked))?;
        let exe = plan::installer_path(&self.target_dir, None, cfg!(windows));
        if cfg!(windows) {
            verify_installer(&exe, &roots)?;
        }
        eprintln!("installer: {}", exe.display());
        if !cfg!(windows) {
            let shipped = strip_linux_installer(&exe)?;
            let bytes = std::fs::read(&shipped)
                .with_context(|| format!("reading {}", shipped.display()))?;
            let mut problems = verify::verify_linux_installer(&bytes);
            problems.extend(verify::check_no_build_paths(&bytes, &roots));
            report("installer verification", &prefixed(&shipped, problems))?;
            let target = Some(plan::MSVC_TRIPLE);
            self.shipped_cargo(&plan::installer_build_args(target, self.locked))?;
            let win = plan::installer_path(&self.target_dir, target, false);
            verify_installer(&win, &roots)?;
            eprintln!("installer: {}", win.display());
        }
        Ok(())
    }

    /// Vite empties its output folder, so it builds beside `dist` and only changed files move over.
    fn build_ui(&self) -> Result<()> {
        let fresh = self.target_dir.join("ui-dist");
        let out = fresh.display().to_string();
        let done = self
            .bun(&["run", "build", "--outDir", &out])
            .and_then(|()| sync_dir(&fresh, &self.root.join(plan::UI_DIR).join("dist")));
        let _ = std::fs::remove_dir_all(&fresh);
        done
    }

    fn write_dll_zip(&self) -> Result<()> {
        let version = contracts::version::VERSION;
        plan::release_kind(version).map_err(anyhow::Error::msg)?;
        report("third-party notices", &self.notice_problems()?)?;
        let assets = self.root.join(plan::ASSETS_DIR);
        let blobs = plan::zip_entries(|name, is_dll| {
            let p = if is_dll {
                assets.join(name)
            } else {
                self.root.join(name)
            };
            std::fs::read(&p).map_err(|e| format!("reading {}: {e}", p.display()))
        })
        .map_err(anyhow::Error::msg)?;
        let files: Vec<(&str, &[u8])> = blobs
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let bytes = zip::deflated_zip(&files).map_err(anyhow::Error::msg)?;
        let dir = self.root.join(plan::DIST_DIR);
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        let path = dir.join(plan::dll_zip_name(version));
        std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
        eprintln!("zip: {}", path.display());
        Ok(())
    }
}

/// An unchanged file keeps its time, so nothing that embeds it is built again.
fn write_if_changed(to: &Path, bytes: &[u8]) -> Result<()> {
    if std::fs::read(to).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::write(to, bytes).with_context(|| format!("writing {}", to.display()))
}

/// Makes `to` hold exactly what `from` holds.
fn sync_dir(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    let list = |dir: &Path| -> Result<Vec<std::fs::DirEntry>> {
        std::fs::read_dir(dir)
            .and_then(Iterator::collect)
            .with_context(|| format!("listing {}", dir.display()))
    };
    for old in list(to)? {
        let source = from.join(old.file_name());
        let is_dir = old.file_type()?.is_dir();
        if source.exists() && source.is_dir() == is_dir {
            continue;
        }
        if is_dir {
            std::fs::remove_dir_all(old.path())
        } else {
            std::fs::remove_file(old.path())
        }
        .with_context(|| format!("removing {}", old.path().display()))?;
    }
    for new in list(from)? {
        let target = to.join(new.file_name());
        if new.file_type()?.is_dir() {
            sync_dir(&new.path(), &target)?;
        } else {
            let bytes = std::fs::read(new.path())
                .with_context(|| format!("reading {}", new.path().display()))?;
            write_if_changed(&target, &bytes)?;
        }
    }
    Ok(())
}

/// Strips a copy: cargo would link again if its own file changed.
fn strip_linux_installer(exe: &Path) -> Result<PathBuf> {
    let out = exe.with_extension("stripped");
    let status = Command::new("strip")
        .arg("--strip-all")
        .arg("-o")
        .arg(&out)
        .arg(exe)
        .status()
        .context("running strip, which the Linux installer needs")?;
    anyhow::ensure!(status.success(), "strip failed on {}", exe.display());
    Ok(out)
}

fn verify_installer(exe: &Path, roots: &[String]) -> Result<()> {
    let bytes = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let mut problems = verify::verify_installer_exe(&bytes);
    problems.extend(verify::check_no_build_paths(&bytes, roots));
    report("installer verification", &prefixed(exe, problems))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn files(dir: &Path) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().into_string().unwrap();
            if e.path().is_dir() {
                let inner = files(&e.path());
                out.extend(inner.into_iter().map(|(n, t)| (format!("{name}/{n}"), t)));
            } else {
                out.push((name, std::fs::read_to_string(e.path()).unwrap()));
            }
        }
        out.sort();
        out
    }

    #[test]
    fn a_synced_folder_matches_and_unchanged_files_keep_their_time() {
        let base = std::env::temp_dir().join(format!("xtask-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(from.join("assets")).unwrap();
        std::fs::create_dir_all(to.join("assets")).unwrap();
        std::fs::create_dir_all(to.join("gone")).unwrap();
        for (p, text) in [
            (from.join("index.html"), "new"),
            (from.join("assets/same.js"), "same"),
            (from.join("swap"), "a file now"),
            (to.join("index.html"), "old"),
            (to.join("assets/same.js"), "same"),
            (to.join("assets/stale.js"), "stale"),
            (to.join("gone/x"), "x"),
        ] {
            std::fs::write(p, text).unwrap();
        }
        std::fs::create_dir(to.join("swap")).unwrap();
        let kept = to.join("assets/same.js");
        let old = SystemTime::now() - Duration::from_secs(3600);
        let open = std::fs::File::options().write(true).open(&kept).unwrap();
        open.set_modified(old).unwrap();
        let before = std::fs::metadata(&kept).unwrap().modified().unwrap();

        sync_dir(&from, &to).unwrap();
        assert_eq!(files(&to), files(&from));
        assert!(!to.join("gone").exists());
        let after = std::fs::metadata(&kept).unwrap().modified().unwrap();
        assert_eq!(before, after);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_stripped_copy_passes_and_the_original_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("xtask-strip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("BlackOps3Patch");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        let before = std::fs::metadata(&exe).unwrap().len();
        let out = strip_linux_installer(&exe).unwrap();
        assert_eq!(out, dir.join("BlackOps3Patch.stripped"));
        let image = std::fs::read(&out).unwrap();
        assert!(verify::verify_linux_installer(&image).is_empty());
        assert_eq!(std::fs::metadata(&exe).unwrap().len(), before);
        assert!(strip_linux_installer(&dir.join("missing")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
