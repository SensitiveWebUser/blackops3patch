// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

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
            std::fs::copy(&from, &to)
                .with_context(|| format!("staging {} -> {}", from.display(), to.display()))?;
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
        self.bun(&["run", "build"])?;
        self.shipped_cargo(&plan::installer_build_args(None, self.locked))?;
        let exe = plan::installer_path(&self.target_dir, None, cfg!(windows));
        if cfg!(windows) {
            verify_installer(&exe, &roots)?;
        }
        eprintln!("installer: {}", exe.display());
        if !cfg!(windows) {
            let target = Some(plan::MSVC_TRIPLE);
            self.shipped_cargo(&plan::installer_build_args(target, self.locked))?;
            let win = plan::installer_path(&self.target_dir, target, false);
            verify_installer(&win, &roots)?;
            eprintln!("installer: {}", win.display());
        }
        Ok(())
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

fn verify_installer(exe: &std::path::Path, roots: &[String]) -> Result<()> {
    let bytes = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let mut problems = verify::verify_installer_exe(&bytes);
    problems.extend(verify::check_no_build_paths(&bytes, roots));
    report("installer verification", &prefixed(exe, problems))
}
