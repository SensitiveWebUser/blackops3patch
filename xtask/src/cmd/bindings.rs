// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::Path;
use std::process::Command as Process;

use anyhow::{Context, Result, bail};

use crate::{Workspace, plan, run};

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

    fn export_bindings(&self) -> Result<Vec<u8>> {
        let work = self.target_dir.join("bindings-export");
        let payload = work.join("payload");
        std::fs::create_dir_all(&payload)
            .with_context(|| format!("creating {}", payload.display()))?;
        for name in [contracts::files::PATCH_DLL, contracts::files::PROXY_DLL] {
            std::fs::write(payload.join(name), b"bindings export stub, never shipped\n")?;
        }
        let out = work.join("bindings.ts");
        fresh_export(&out, || {
            let mut c = self.cargo_cmd(&plan::bindings_export_args(self.locked));
            c.env("BLACKOPS3PATCH_PAYLOAD_DIR", &payload)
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

/// Removes `out` before `export` so a run that matches no test cannot pass on an old file.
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
            "the export wrote no {}; did `{}` run?",
            out.display(),
            plan::bindings_export_args(false).join(" ")
        ),
        Err(e) => Err(e).with_context(|| format!("reading {}", out.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("xtask-bindings-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("bindings.ts")
    }

    #[test]
    fn a_stale_export_never_counts_as_fresh() {
        let out = scratch("stale");
        std::fs::write(&out, b"old\n").unwrap();
        let err = fresh_export(&out, || Ok(())).unwrap_err();
        assert!(err.to_string().contains("wrote no"), "{err}");
        assert!(!out.exists());
    }

    #[test]
    fn the_export_output_is_returned() {
        let out = scratch("new");
        std::fs::write(&out, b"old\n").unwrap();
        let got = fresh_export(&out, || Ok(std::fs::write(&out, b"new\n")?)).unwrap();
        assert_eq!(got, b"new\n");
        std::fs::remove_file(&out).unwrap();
    }

    #[test]
    fn a_failed_export_is_an_error() {
        let out = scratch("fail");
        let err = fresh_export(&out, || {
            std::fs::write(&out, b"new\n")?;
            bail!("cargo test failed")
        })
        .unwrap_err();
        assert!(err.to_string().contains("cargo test failed"), "{err}");
        std::fs::remove_file(&out).unwrap();
    }
}
