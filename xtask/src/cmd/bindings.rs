// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};
use std::process::Command as Process;

use anyhow::{Context, Result, bail};

use super::dist::write_if_changed;
use crate::verify::Artifact;
use crate::{Workspace, plan, run};

pub(super) const PAYLOAD_DIR_ENV: &str = "BLACKOPS3PATCH_PAYLOAD_DIR";
const STUB_DLL: &[u8] = b"stub for lints and tests, never shipped\n";

impl Workspace {
    pub(crate) fn bindings_blocker(&self) -> Option<String> {
        if cfg!(windows) {
            return None;
        }
        let found = Process::new("pkg-config")
            .args(["--exists", plan::SHELL_WEBKIT_PKG])
            .status()
            .is_ok_and(|s| s.success());
        (!found).then(|| format!("pkg-config finds no {}", plan::SHELL_WEBKIT_PKG))
    }

    /// Fills a folder with stand-ins for the DLLs and returns its path.
    pub(super) fn stub_payload(&self) -> Result<PathBuf> {
        let dir = self.target_dir.join("stub-payload");
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        for name in Artifact::ALL.map(Artifact::file_name) {
            write_if_changed(&dir.join(name), STUB_DLL)?;
        }
        Ok(dir)
    }

    fn export_bindings(&self) -> Result<Vec<u8>> {
        let payload = self.stub_payload()?;
        let out = self.target_dir.join("bindings.ts");
        fresh_export(&out, || {
            let mut c = self.cargo_cmd(&plan::bindings_export_args(self.locked));
            c.env(PAYLOAD_DIR_ENV, &payload)
                .env("BO3P_BINDINGS_OUT", &out);
            run(&mut c)
        })
    }

    pub(crate) fn bindings(&self) -> Result<()> {
        if let Some(why) = self.bindings_blocker() {
            bail!("cannot build the installer shell here: {why}");
        }
        let fresh = self.export_bindings()?;
        let dest = self.root.join(plan::BINDINGS_FILE);
        std::fs::write(&dest, fresh).with_context(|| format!("writing {}", dest.display()))
    }

    pub(crate) fn binding_problems(&self) -> Result<Vec<String>> {
        let fresh = self.export_bindings()?;
        let committed = match std::fs::read(self.root.join(plan::BINDINGS_FILE)) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).context(plan::BINDINGS_FILE),
        };
        Ok(plan::bindings_problem(committed.as_deref(), &fresh)
            .into_iter()
            .collect())
    }
}

/// Removes `out`, runs `export` and returns the file it wrote. An error when it wrote none.
fn fresh_export(out: &Path, export: impl FnOnce() -> Result<()>) -> Result<Vec<u8>> {
    match std::fs::remove_file(out) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("removing {}", out.display())),
    }
    export()?;
    match std::fs::read(out) {
        Ok(b) => Ok(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "the export wrote no {}; did `cargo {}` run?",
            out.display(),
            plan::bindings_export_args(false).join(" ")
        ),
        Err(e) => Err(e).with_context(|| format!("reading {}", out.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn a_stale_export_never_counts_as_fresh() {
        let dir = TempDir::new("bindings");
        let out = dir.join("bindings.ts");
        std::fs::write(&out, b"old\n").unwrap();
        let err = fresh_export(&out, || Ok(())).unwrap_err();
        assert!(err.to_string().contains("wrote no"), "{err}");
        assert!(err.to_string().contains("did `cargo test "), "{err}");
        assert!(!out.exists());
    }

    #[test]
    fn the_export_output_is_returned() {
        let dir = TempDir::new("bindings");
        let out = dir.join("bindings.ts");
        std::fs::write(&out, b"old\n").unwrap();
        let got = fresh_export(&out, || Ok(std::fs::write(&out, b"new\n")?)).unwrap();
        assert_eq!(got, b"new\n");
    }

    #[test]
    fn a_failed_export_is_an_error() {
        let dir = TempDir::new("bindings");
        let out = dir.join("bindings.ts");
        let err = fresh_export(&out, || {
            std::fs::write(&out, b"new\n")?;
            bail!("cargo test failed")
        })
        .unwrap_err();
        assert!(err.to_string().contains("cargo test failed"), "{err}");
    }
}
