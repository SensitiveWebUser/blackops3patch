// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use anyhow::{Result, ensure};

use crate::{Workspace, locate, plan, protections, run_echoed};

impl Workspace {
    pub(crate) fn test(&self) -> Result<()> {
        let manifests = self.check_manifests()?;
        let (listed, _) = self.listed_packages(&protections::listed_tests(&manifests.entries));
        crate::run(&mut self.cargo_test_cmd(&plan::other_test_args(&listed, self.locked)))?;
        self.report_protections(manifests, true)?;
        self.run_benches()?;
        for dir in plan::BUN_DIRS {
            self.bun_in(dir, &["install", "--frozen-lockfile"])?;
            self.bun_in(dir, &["test"])?;
        }
        match self.test_image() {
            Some(exe) => eprintln!("test: ok (real-image tests against {})", exe.display()),
            None => eprintln!("test: ok, but {}", locate::image_tests_unchecked()),
        }
        Ok(())
    }

    fn run_benches(&self) -> Result<()> {
        let args = plan::netauth_bench_args(self.locked);
        let (status, output) = run_echoed(&mut self.cargo_cmd(&args))?;
        ensure!(status.success(), "the netauth benches failed with {status}");
        ensure!(
            a_bench_passed(&output),
            "no netauth bench ran: is its module still `bench`?"
        );
        Ok(())
    }
}

fn a_bench_passed(output: &str) -> bool {
    protections::parse_test_output(output)
        .iter()
        .any(|(name, runs)| name.starts_with("bench::") && runs.contains(&true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_without_a_bench_does_not_pass() {
        assert!(a_bench_passed("running 1 test\ntest bench::seal ... ok\n"));
        for none in ["running 0 tests\n", "test benches::seal ... ok\n"] {
            assert!(!a_bench_passed(none), "{none}");
        }
    }
}
