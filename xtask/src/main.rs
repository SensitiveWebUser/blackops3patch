// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::ffi::{OsStr, OsString};
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as Process, ExitStatus, Stdio};

use anyhow::{Context, Result, bail};

mod cli;
mod cmd;
mod deps;
mod locate;
mod notices;
mod plan;
mod protections;
mod source_checks;
#[cfg(test)]
use contracts::test_dir;
mod verify;
mod zip;

use cli::Command;
use locate::{EXE_ENV, default_dump};
use verify::Artifact;

const USAGE: &str = "\
usage: cargo xtask <command> [options]

commands:
  build [--release|--debug] [--devdump]
                     build blackops3patch.dll + dsound.dll for x86_64-pc-windows-msvc (default:
                     release), then verify them. Off Windows this needs cargo-xwin's environment
                     (./build sets it up). --devdump: the dev-only image dump, for address
                     discovery on a developer's machine. NEVER distribute that DLL; dist refuses
                     the flag and every build without it checks the DLL does not contain the
                     dump code
  check [--fast]     fmt --check, clippy (host + windows-gnu, each also with the DLL's
                     devdump feature; no DLL is built), clippy of the fuzzer's coverage code
                     and of the installer shell (windows-gnu; skipped, and said so, without
                     mingw-w64's gcc and windres),
                     version sync, source rules, third-party notices, dependency allowlist,
                     protection manifests, the UI's typecheck, the UI's and website's format,
                     the installer shell's tests and IPC bindings freshness (both skipped, and
                     said so, without WebKitGTK).
                     --fast: only the steps that compile nothing and need no bun (no clippy,
                     UI checks or IPC bindings)
  test               every package's cargo tests but the installer shell's (see `check`), the DLL's
                     also with --features devdump, `protections --run`'s checks on them, the
                     netauth benches in release, and the bun tests of the installer UI and the
                     website
  fuzz [target] [--seconds N] [--seed N] [--repro FILE]
                     run crates/fuzz with coverage feedback, 60 s a target (default: all); a
                     failing input is shrunk and saved in target/fuzz/failures
  dist  [--no-installer] [--zip]
                     release build, verify, stage into installer/core/assets/ and re-verify,
                     then build the installer with the payload embedded (off Windows also the
                     win-x64 one, cross-built). --zip also writes
                     dist/BlackOps3Patch-<version>-dlls.zip, the two
                     DLLs plus LICENSE, NOTICE and THIRD-PARTY-NOTICES.txt, for a release;
                     the version must be X.Y.Z or X.Y.Z-beta.N
  protections [--run]
                     protection manifests: schema, Rust and test anchors, the switch registry;
                     --run also runs the tests of every package that has a listed one, and
                     fails when a listed one did not run
  locate <addr-name | --string <text> | --pattern <hex, ?? wildcards>>
                     address discovery on the local exe ($BO3P_EXE, default
                     game/dump-<stamp>/BlackOps3.exe, the supported version):
                     an addr.rs name's live RVA and .pdata function, a string's RIP-relative
                     xrefs, or a byte pattern's matches in code. Prints only; writes nothing
  disasm <rva | addr-name> [len]
                     disassemble the exe there with x86_64-w64-mingw32-objdump (stdout only)
  verify-redirects   for every exception-redirect row on the exe's build, are fault and resume
                     in the same .pdata function? Unplaceable or undecodable sites
                     are reported unverifiable, never guessed
  notices            regenerate THIRD-PARTY-NOTICES.txt: shipped crates and UI packages, their licence texts
                     (run `bun install` in installer/ui first; `check` fails while it is stale)
  bindings           regenerate installer/ui/src/gen/bindings.ts from the shell's commands (needs
                     WebKitGTK off Windows; `check` fails while it is stale, and skips where the
                     shell cannot build)

Release builds come from `./build`'s container; CI and the release workflow run `./build`.
";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if std::env::var_os(cmd::FUZZ_RUSTC_ENV).is_some() {
        cmd::fuzz_rustc(&args);
    }
    let cmd = match cli::parse(&args) {
        Ok(c) => c,
        Err(e) => bail!("{e}\n\n{USAGE}"),
    };
    let ws = Workspace::locate()?;
    match cmd {
        Command::Help => {
            print!("{USAGE}");
            Ok(())
        }
        Command::Build { profile, devdump } => ws.build(profile, devdump),
        Command::Check { fast } => ws.check(fast),
        Command::Test => ws.test(),
        Command::Fuzz(args) => ws.fuzz(&args),
        Command::Dist { installer, zip } => ws.dist(installer, zip),
        Command::Protections { run } => ws.protections(run),
        Command::Locate(q) => ws.locate_address(q),
        Command::Disasm { at, len } => ws.disasm(&at, len),
        Command::VerifyRedirects => ws.verify_redirects(),
        Command::Notices => ws.notices(),
        Command::Bindings => ws.bindings(),
    }
}

struct Workspace {
    root: PathBuf,
    target_dir: PathBuf,
    cargo: String,
    locked: bool,
}

impl Workspace {
    fn locate() -> Result<Self> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .context("xtask has no parent directory")?
            .to_path_buf();
        let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
            Some(d) => root.join(d),
            None => root.join("target"),
        };
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let locked = std::env::var("CI").is_ok_and(|v| !v.is_empty() && v != "false");
        Ok(Self {
            root,
            target_dir,
            cargo,
            locked,
        })
    }

    fn cargo_cmd(&self, args: &[String]) -> Process {
        let mut c = Process::new(&self.cargo);
        c.args(args).current_dir(&self.root);
        c
    }

    fn test_image(&self) -> Option<PathBuf> {
        test_image(&self.root, std::env::var_os(EXE_ENV))
    }

    fn cargo_test_cmd(&self, args: &[String]) -> Process {
        let mut c = self.cargo_cmd(args);
        if let Some(exe) = self.test_image() {
            c.env(EXE_ENV, exe);
        }
        c
    }

    fn cargo(&self, args: &[String]) -> Result<()> {
        run(&mut self.cargo_cmd(args))
    }

    fn build_paths(&self) -> Result<Vec<(String, &'static str)>> {
        let candidates = [
            (home(ENV), "~"),
            (Some(self.root.clone()), "."),
            (cargo_home(ENV), "cargo"),
            (Some(self.target_dir.clone()), "target"),
        ];
        let mut out = Vec::new();
        for (path, to) in candidates {
            let Some(path) = path else { continue };
            let text = path
                .to_str()
                .with_context(|| format!("build path {} is not UTF-8", path.display()))?;
            out.push((text.to_owned(), to));
        }
        Ok(out)
    }

    fn shipped_cargo(&self, args: &[String]) -> Result<()> {
        let paths = self.build_paths()?;
        let remaps: Vec<(&str, &str)> = paths.iter().map(|(p, to)| (p.as_str(), *to)).collect();
        let mut all = args.to_vec();
        all.extend(plan::path_free_config(&remaps));
        self.cargo(&all)
    }

    fn build_roots(&self) -> Result<Vec<String>> {
        Ok(self.build_paths()?.into_iter().map(|(p, _)| p).collect())
    }

    fn bun(&self, args: &[&str]) -> Result<()> {
        self.bun_in(plan::UI_DIR, args)
    }

    fn bun_in(&self, dir: &str, args: &[&str]) -> Result<()> {
        run(Process::new("bun")
            .args(args)
            .current_dir(self.root.join(dir)))
    }

    fn read_text(&self, rel: &str) -> Result<String> {
        read_file(&self.root.join(rel))
    }

    fn rel(&self, p: &Path) -> String {
        let r = p.strip_prefix(&self.root).unwrap_or(p);
        r.components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }
}

/// The path in an environment variable's value. An empty value counts as unset.
fn given(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|v| !v.is_empty()).map(PathBuf::from)
}

type Env = fn(&str) -> Option<OsString>;

const ENV: Env = |name| std::env::var_os(name);

fn home(env: Env) -> Option<PathBuf> {
    given(env("HOME")).or_else(|| given(env("USERPROFILE")))
}

fn cargo_home(env: Env) -> Option<PathBuf> {
    given(env("CARGO_HOME")).or_else(|| home(env).map(|h| h.join(".cargo")))
}

/// The image for the tests as a full path: `env`, else the default dump if it exists. A relative
/// `env` starts at the current folder.
fn test_image(root: &Path, env: Option<OsString>) -> Option<PathBuf> {
    given(env)
        .map(|p| std::path::absolute(&p).unwrap_or(p))
        .or_else(|| Some(root.join(default_dump())).filter(|p| p.is_file()))
}

pub(crate) fn owned(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn describe(c: &Process) -> String {
    std::iter::once(c.get_program())
        .chain(c.get_args())
        .map(OsStr::to_string_lossy)
        .collect::<Vec<_>>()
        .join(" ")
}

fn run(c: &mut Process) -> Result<()> {
    eprintln!("$ {}", describe(c));
    let status = c
        .status()
        .with_context(|| format!("starting `{}`", describe(c)))?;
    if !status.success() {
        bail!("`{}` failed with {status}", describe(c));
    }
    Ok(())
}

/// Prints the program's stdout as it comes, and returns it too.
fn run_echoed(c: &mut Process) -> Result<(ExitStatus, String)> {
    eprintln!("$ {}", describe(c));
    let mut child = c
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting `{}`", describe(c)))?;
    let mut out = BufReader::new(child.stdout.take().context("no stdout")?);
    let mut text = String::new();
    let mut line = Vec::new();
    while out.read_until(b'\n', &mut line)? > 0 {
        let shown = String::from_utf8_lossy(&line);
        print!("{shown}");
        text.push_str(&shown);
        line.clear();
    }
    Ok((child.wait()?, text))
}

fn capture(c: &mut Process) -> Result<String> {
    eprintln!("$ {}", describe(c));
    let out = c
        .output()
        .with_context(|| format!("starting `{}`", describe(c)))?;
    if !out.status.success() {
        bail!(
            "`{}` failed with {}:\n{}",
            describe(c),
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn on_path(program: &str) -> bool {
    let name = format!("{program}{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(&name).is_file()))
}

fn prefixed(path: &Path, problems: Vec<String>) -> Vec<String> {
    problems
        .into_iter()
        .map(|p| format!("{}: {p}", path.display()))
        .collect()
}

fn report(what: &str, problems: &[String]) -> Result<()> {
    if problems.is_empty() {
        return Ok(());
    }
    for p in problems {
        eprintln!("error: {p}");
    }
    bail!("{what} failed with {} problem(s)", problems.len())
}

fn verify_file_name(path: &Path) -> Result<Vec<String>> {
    let (Some(dir), Some(expected)) = (path.parent(), path.file_name()) else {
        bail!("{} has no file name", path.display());
    };
    let mut names = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries {
            names.push(e?.file_name().to_string_lossy().into_owned());
        }
    }
    Ok(verify::check_file_name(&names, &expected.to_string_lossy()))
}

fn verify_built_dll(
    a: Artifact,
    path: &Path,
    devdump: bool,
    roots: &[String],
) -> Result<Vec<String>> {
    let mut problems = prefixed(path, verify_file_name(path)?);
    match std::fs::read(path) {
        Ok(bytes) => {
            problems.extend(prefixed(path, verify::verify_dll(a, &bytes, devdump)));
            problems.extend(prefixed(path, verify::check_no_build_paths(&bytes, roots)));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    }
    Ok(problems)
}

fn read_file(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

fn all_files(dir: &Path) -> Result<Vec<PathBuf>> {
    walk_files(dir, &["target", "node_modules", ".git"], |_| true)
}

fn rust_files(dir: &Path) -> Result<Vec<PathBuf>> {
    walk_files(dir, &["target", "node_modules", "assets"], |p| {
        p.extension() == Some(OsStr::new("rs"))
    })
}

const LOCAL_DIRS: [&str; 2] = ["tools/local", ".claude"];

fn walk_files(dir: &Path, skip: &[&str], keep: impl Fn(&Path) -> bool) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let entries = match std::fs::read_dir(&d) {
            Ok(entries) => entries,
            Err(e) if d == dir && e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("reading {}", d.display())),
        };
        for e in entries {
            let p = e?.path();
            if p.is_dir() {
                let skipped = LOCAL_DIRS.iter().any(|d| p.ends_with(d))
                    || p.file_name()
                        .is_some_and(|n| skip.iter().any(|s| n == OsStr::new(s)));
                if !skipped {
                    stack.push(p);
                }
            } else if keep(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use test_dir::TempDir;

    #[test]
    fn the_test_image_is_the_given_one_as_a_full_path_or_the_default_dump() {
        let root = TempDir::new("image");
        let env = |v: &str| Some(OsString::from(v));
        for unset in [None, env("")] {
            assert_eq!(test_image(&root, unset), None);
        }
        let dump = root.join(default_dump());
        std::fs::create_dir_all(dump.parent().unwrap()).unwrap();
        std::fs::write(&dump, "").unwrap();
        for unset in [None, env("")] {
            assert_eq!(test_image(&root, unset), Some(dump.clone()));
        }
        let given = std::env::current_dir().unwrap().join("game/x.bin");
        assert_eq!(test_image(&root, env("game/x.bin")), Some(given.clone()));
        assert_eq!(test_image(&root, Some(given.clone().into())), Some(given));
    }

    #[test]
    fn an_empty_home_variable_counts_as_unset() {
        let given: Env = |name| match name {
            "CARGO_HOME" => Some("/c".into()),
            "HOME" => Some("/h".into()),
            _ => Some("/u".into()),
        };
        assert_eq!(home(given), Some("/h".into()));
        assert_eq!(cargo_home(given), Some("/c".into()));
        let empty: Env = |name| Some(if name == "USERPROFILE" { "/u" } else { "" }.into());
        assert_eq!(home(empty), Some("/u".into()));
        assert_eq!(cargo_home(empty), Some("/u/.cargo".into()));
        assert_eq!(home(|_| Some(OsString::new())), None);
        assert_eq!(cargo_home(|_| None), None);
    }

    #[test]
    fn walk_files_treats_only_a_missing_start_as_empty() {
        let dir = TempDir::new("walk");
        let base = dir.join("start");
        assert!(walk_files(&base, &[], |_| true).unwrap().is_empty());
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("sub/a.rs"), "").unwrap();
        let file = base.join("sub/a.rs");
        assert_eq!(
            walk_files(&base, &[], |_| true).unwrap(),
            vec![file.clone()]
        );
        assert!(walk_files(&file, &[], |_| true).is_err());
    }

    #[test]
    fn walks_skip_local_tools_but_not_other_tools() {
        let base = TempDir::new("local");
        std::fs::create_dir_all(base.join("tools/local/sub")).unwrap();
        std::fs::create_dir_all(base.join("tools/localish")).unwrap();
        std::fs::write(base.join("tools/local/sub/bad.rs"), "").unwrap();
        std::fs::write(base.join("tools/localish/a.rs"), "").unwrap();
        std::fs::write(base.join("tools/b.rs"), "").unwrap();
        let worktree = base.join(".claude/worktrees/x/crates");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(worktree.join("c.rs"), "").unwrap();
        let want = vec![base.join("tools/b.rs"), base.join("tools/localish/a.rs")];
        assert_eq!(all_files(&base).unwrap(), want);
        assert_eq!(rust_files(&base).unwrap(), want);
    }
}
