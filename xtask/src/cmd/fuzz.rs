// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::process::Command as Process;

use anyhow::{Context, Result};

use crate::{Workspace, plan};

pub(crate) const RUSTC_ENV: &str = "BO3P_FUZZ_RUSTC";

impl Workspace {
    pub(crate) fn fuzz(&self, args: &[String]) -> Result<()> {
        let dir = self.target_dir.join("fuzz");
        let dir_arg = dir.to_str().context("the target directory is not UTF-8")?;
        crate::run(
            self.cargo_cmd(&plan::fuzz_args(self.locked, dir_arg, args))
                .env("RUSTC_WORKSPACE_WRAPPER", std::env::current_exe()?)
                .env(RUSTC_ENV, "1")
                .env("LLVM_PROFILE_FILE", dir.join("unused.profraw"))
                .env("BO3P_FUZZ_OUT", dir.join("failures")),
        )
    }
}

pub(crate) fn rustc(args: &[String]) -> ! {
    let ok = args.split_first().is_some_and(|(rustc, args)| {
        let mut c = Process::new(rustc);
        c.args(args).args(["-C", "instrument-coverage"]);
        c.status().is_ok_and(|s| s.success())
    });
    std::process::exit(i32::from(!ok))
}
