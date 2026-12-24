// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use anyhow::Result;

use crate::{Workspace, locate, plan};

impl Workspace {
    pub(crate) fn test(&self) -> Result<()> {
        let mut args = vec!["test".to_owned()];
        if self.locked {
            args.push("--locked".to_owned());
        }
        crate::run(&mut self.cargo_test_cmd(&args))?;
        crate::run(&mut self.cargo_test_cmd(&plan::devdump_test_args(self.locked)))?;
        self.cargo(&plan::netauth_bench_args(self.locked))?;
        self.protections(true)?;
        self.bun(&["install", "--frozen-lockfile"])?;
        self.bun(&["test"])?;
        match self.test_image() {
            Some(exe) => eprintln!("test: ok (real-image tests against {})", exe.display()),
            None => eprintln!("test: ok, but {}", locate::image_tests_unchecked()),
        }
        Ok(())
    }
}
