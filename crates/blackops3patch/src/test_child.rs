// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub const LIMIT: Duration = Duration::from_secs(60);

pub struct TestChild {
    child: Child,
    folder: Option<PathBuf>,
    begun: Instant,
    case: String,
}

impl TestChild {
    /// Runs only `test` in a process of its own, with `var` set to `case`.
    pub fn start(test: &str, var: &str, case: &str) -> Self {
        Self::spawn(&std::env::current_exe().unwrap(), None, test, var, case)
    }

    /// As `start`, from a copy of the exe in a folder of its own, where the patch then keeps its files.
    pub fn start_in_own_folder(test: &str, var: &str, case: &str) -> Self {
        let exe = std::env::current_exe().unwrap();
        let folder = exe.with_file_name(format!("child-{}-{case}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let own = folder.join("child.exe");
        std::fs::copy(&exe, &own).unwrap();
        Self::spawn(&own, Some(folder), test, var, case)
    }

    fn spawn(exe: &Path, folder: Option<PathBuf>, test: &str, var: &str, case: &str) -> Self {
        let child = Command::new(exe)
            .args(["--exact", test, "--nocapture"])
            .env(var, case)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Self {
            child,
            folder,
            begun: Instant::now(),
            case: case.to_string(),
        }
    }

    pub fn data_file(&self, name: &str) -> PathBuf {
        contracts::files::data_file(self.folder.as_ref().unwrap(), name)
    }

    pub fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.data_file(name)).unwrap_or_default()
    }

    pub fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().unwrap()
    }

    /// Asks `done` until it answers, and fails the test after `LIMIT`.
    pub fn until<T>(&mut self, mut done: impl FnMut(&mut Self) -> Option<T>) -> T {
        loop {
            if let Some(answer) = done(self) {
                return answer;
            }
            assert!(self.begun.elapsed() < LIMIT, "{}: timed out", self.case);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for TestChild {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(folder) = &self.folder {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
