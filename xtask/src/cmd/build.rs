// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use anyhow::Result;

use crate::cli::Profile;
use crate::verify::Artifact;
use crate::{Workspace, plan, report, verify_built_dll};

impl Workspace {
    pub(crate) fn build(&self, profile: Profile, devdump: bool) -> Result<()> {
        for args in plan::dll_build_args(profile, devdump, self.locked) {
            self.shipped_cargo(&args)?;
        }
        let roots = self.build_roots()?;
        let mut problems = Vec::new();
        for a in [Artifact::Patch, Artifact::Proxy] {
            let path = plan::artifact_path(&self.target_dir, profile, a.file_name());
            problems.extend(verify_built_dll(a, &path, devdump, &roots)?);
        }
        report("artifact verification", &problems)?;
        eprintln!(
            "verified: {} and {} ({}, {})",
            contracts::files::PATCH_DLL,
            contracts::files::PROXY_DLL,
            plan::MSVC_TRIPLE,
            profile.cargo_name()
        );
        if devdump {
            eprintln!(
                "warning: DEVDUMP BUILD. This blackops3patch.dll can dump the game's \
                 decrypted image: keep it on this machine, never distribute it. Any later \
                 `cargo xtask build` or `dist` rebuilds without the feature and checks for it."
            );
        }
        Ok(())
    }
}
