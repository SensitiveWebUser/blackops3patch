// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::path::{Path, PathBuf};

use crate::cli::Profile;
use crate::owned;

pub const DLL_PACKAGES: [&str; 2] = ["blackops3patch", "blackops3patch-dsound"];
pub const INSTALLER_PACKAGE: &str = "blackops3patch-installer";
pub const INSTALLER_BIN: &str = "BlackOps3Patch";
pub const ALLOWLISTED_PACKAGES: [&str; 3] = [
    "blackops3patch",
    "blackops3patch-dsound",
    "blackops3patch-installer-core",
];
pub const SHIPPED: [(&str, &str); 4] = [
    ("blackops3patch", MSVC_TRIPLE),
    ("blackops3patch-dsound", MSVC_TRIPLE),
    (INSTALLER_PACKAGE, MSVC_TRIPLE),
    (INSTALLER_PACKAGE, "x86_64-unknown-linux-gnu"),
];
pub const DIST_DIR: &str = "dist";
pub const ASSETS_DIR: &str = "installer/core/assets";
pub const UI_DIR: &str = "installer/ui";
pub const WEBSITE_DIR: &str = "website";

pub const MSVC_TRIPLE: &str = "x86_64-pc-windows-msvc";
pub const GNU_LINT_TRIPLE: &str = "x86_64-pc-windows-gnu";

impl Profile {
    pub fn cargo_name(self) -> &'static str {
        match self {
            Profile::Release => "release",
            Profile::InGameDebug => "ingame-debug",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReleaseKind {
    Stable,
    Beta(u32),
}

/// Only `X.Y.Z` or `X.Y.Z-beta.N`: another pre-release word would ship without the beta flag.
pub fn release_kind(version: &str) -> Result<ReleaseKind, String> {
    fn number(s: &str) -> Option<u32> {
        s.parse::<u32>().ok().filter(|n| n.to_string() == s)
    }
    let bad = || format!("`{version}` is not X.Y.Z or X.Y.Z-beta.N");
    let (core, pre) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let mut parts = core.split('.');
    let (Some(a), Some(b), Some(c), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(bad());
    };
    if [a, b, c].iter().any(|p| number(p).is_none()) {
        return Err(bad());
    }
    match pre {
        None => Ok(ReleaseKind::Stable),
        Some(pre) => pre
            .strip_prefix("beta.")
            .and_then(number)
            .map(ReleaseKind::Beta)
            .ok_or_else(bad),
    }
}

pub fn dll_zip_name(version: &str) -> String {
    format!("BlackOps3Patch-{version}-dlls.zip")
}

pub fn dll_zip_members() -> [&'static str; 2] {
    [contracts::files::PATCH_DLL, contracts::files::PROXY_DLL]
}

pub const LICENCE_FILES: [&str; 3] = ["LICENSE", "NOTICE", crate::notices::NOTICE_FILE];

pub fn zip_entries(
    read: impl Fn(&str, bool) -> Result<Vec<u8>, String>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for (name, is_dll) in dll_zip_members()
        .into_iter()
        .map(|n| (n, true))
        .chain(LICENCE_FILES.into_iter().map(|n| (n, false)))
    {
        let bytes = read(name, is_dll)?;
        if bytes.is_empty() {
            return Err(format!("{name} is empty"));
        }
        out.push((name.to_owned(), bytes));
    }
    Ok(out)
}

fn cargo(sub: &str, locked: bool) -> Vec<String> {
    let mut v = vec![sub.to_owned()];
    if locked {
        v.push("--locked".to_owned());
    }
    v
}

pub const DEVDUMP_FEATURE: &str = "blackops3patch/devdump";

/// One `cargo rustc` call per DLL. `--crate-type cdylib` is load-bearing: cargo skips the
/// profile's LTO for a crate that also emits the rlib the manifest keeps for `cargo test`.
pub fn dll_build_args(profile: Profile, devdump: bool, locked: bool) -> Vec<Vec<String>> {
    DLL_PACKAGES
        .iter()
        .map(|p| {
            let mut v = cargo("rustc", locked);
            v.extend(owned(&[
                "--profile",
                profile.cargo_name(),
                "--target",
                MSVC_TRIPLE,
                "-p",
                p,
                "--lib",
                "--crate-type",
                "cdylib",
            ]));
            if devdump
                && DEVDUMP_FEATURE
                    .strip_prefix(*p)
                    .is_some_and(|f| f.starts_with('/'))
            {
                v.extend(owned(&["--features", DEVDUMP_FEATURE]));
            }
            v
        })
        .collect()
}

/// `--config` pairs for the shipped builds: each `(build path, stand-in)` is remapped in panic
/// locations and debug info (a later pair wins where both match), and an MSVC binary names its
/// PDB without the directory. `target.'cfg(..)'` flags join cargo-xwin's and `.cargo/config.toml`'s.
pub fn path_free_config(remaps: &[(&str, &str)]) -> Vec<String> {
    let flags: Vec<String> = remaps
        .iter()
        .map(|(from, to)| toml_string(&format!("--remap-path-prefix={from}={to}")))
        .collect();
    owned(&[
        "--config",
        &format!("target.'cfg(all())'.rustflags=[{}]", flags.join(", ")),
        "--config",
        "target.'cfg(target_env = \"msvc\")'.rustflags=[\"-C\", \"link-arg=/PDBALTPATH:%_PDB%\"]",
    ])
}

fn toml_string(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' | '"' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn artifact_path(target_dir: &Path, profile: Profile, file: &str) -> PathBuf {
    target_dir
        .join(MSVC_TRIPLE)
        .join(profile.cargo_name())
        .join(file)
}

fn lint_tail(v: &mut Vec<String>, target: Option<&str>) {
    if let Some(t) = target {
        v.extend(owned(&["--target", t]));
    }
    v.extend(owned(&["--", "-D", "warnings"]));
}

pub fn clippy_args(windows_gnu: bool, locked: bool) -> Vec<String> {
    let mut v = cargo("clippy", locked);
    v.push("--all-targets".to_owned());
    lint_tail(&mut v, windows_gnu.then_some(GNU_LINT_TRIPLE));
    v
}

pub fn devdump_clippy_args(windows_gnu: bool, locked: bool) -> Vec<String> {
    let mut v = cargo("clippy", locked);
    v.extend(owned(&[
        "-p",
        "blackops3patch",
        "--all-targets",
        "--features",
        "devdump",
    ]));
    lint_tail(&mut v, windows_gnu.then_some(GNU_LINT_TRIPLE));
    v
}

pub fn devdump_test_args(locked: bool) -> Vec<String> {
    let mut v = cargo("test", locked);
    v.extend(owned(&["-p", "blackops3patch", "--features", "devdump"]));
    v
}

pub fn netauth_bench_args(locked: bool) -> Vec<String> {
    let mut v = cargo("test", locked);
    v.extend(owned(&[
        "-p",
        "blackops3patch-netauth",
        "--release",
        "--lib",
        "--",
        "--include-ignored",
        "--test-threads=1",
        "bench::",
    ]));
    v
}

pub fn fuzz_args(locked: bool, target_dir: &str, args: &[String]) -> Vec<String> {
    let mut v = cargo("run", locked);
    v.extend(owned(&[
        "-p",
        "blackops3patch-fuzz",
        "--profile",
        "fuzz",
        "--features",
        "coverage",
        "--target-dir",
        target_dir,
        "--",
    ]));
    v.extend_from_slice(args);
    v
}

pub fn shell_clippy_args(locked: bool) -> Vec<String> {
    let mut v = cargo("clippy", locked);
    v.extend(owned(&["-p", INSTALLER_PACKAGE, "--all-targets"]));
    lint_tail(&mut v, Some(GNU_LINT_TRIPLE));
    v
}

pub fn shell_lint_missing(
    file_ok: impl Fn(&str) -> bool,
    tool_ok: impl Fn(&str) -> bool,
) -> Vec<String> {
    let files = [
        format!("{ASSETS_DIR}/{}", contracts::files::PATCH_DLL),
        format!("{ASSETS_DIR}/{}", contracts::files::PROXY_DLL),
        format!("{UI_DIR}/dist/index.html"),
    ];
    let tools = ["x86_64-w64-mingw32-gcc", "x86_64-w64-mingw32-windres"];
    files
        .into_iter()
        .filter(|f| !file_ok(f))
        .chain(
            tools
                .into_iter()
                .filter(|t| !tool_ok(t))
                .map(|t| format!("{t} on PATH")),
        )
        .collect()
}

pub const BINDINGS_FILE: &str = "installer/ui/src/gen/bindings.ts";
pub const SHELL_WEBKIT_PKG: &str = "webkit2gtk-4.1";

pub fn bindings_export_args(locked: bool) -> Vec<String> {
    let mut v = cargo("test", locked);
    v.extend(owned(&[
        "-p",
        INSTALLER_PACKAGE,
        "--no-default-features",
        "--bin",
        INSTALLER_BIN,
        "--",
        "--exact",
        "tests::export_bindings",
    ]));
    v
}

pub fn bindings_problem(committed: Option<&[u8]>, fresh: &[u8]) -> Option<String> {
    match committed {
        Some(c) if c == fresh => None,
        Some(_) => Some(format!(
            "{BINDINGS_FILE} is stale; run `cargo xtask bindings` and commit the result"
        )),
        None => Some(format!(
            "{BINDINGS_FILE} is missing; run `cargo xtask bindings` and commit the result"
        )),
    }
}

fn tree(package: &str, edges: &str, target: &str, locked: bool) -> Vec<String> {
    let mut v = cargo("tree", locked);
    v.extend(owned(&[
        "-e", edges, "--target", target, "-p", package, "--prefix", "none", "--format", "{p}",
    ]));
    v
}

pub fn shipped_tree_args(package: &str, target: &str, locked: bool) -> Vec<String> {
    tree(package, "normal,no-proc-macro", target, locked)
}

pub fn tree_args(package: &str, locked: bool) -> Vec<String> {
    tree(package, "normal,build", MSVC_TRIPLE, locked)
}

/// The installer is a window with a few buttons: size matters, speed does not. Set here and not in
/// the profile, which the DLLs share.
const FOR_SIZE: [&str; 2] = ["--config", "profile.release.opt-level=\"z\""];

pub fn installer_build_args(target: Option<&str>, locked: bool) -> Vec<String> {
    let mut v = cargo("build", locked);
    v.push("--release".to_owned());
    if let Some(t) = target {
        v.extend(owned(&["--target", t]));
    }
    v.extend(owned(&["-p", INSTALLER_PACKAGE]));
    v.extend(owned(&FOR_SIZE));
    v
}

pub fn installer_path(target_dir: &Path, target: Option<&str>, windows_host: bool) -> PathBuf {
    let windows = target.map_or(windows_host, |t| t.contains("windows"));
    let name = if windows {
        format!("{INSTALLER_BIN}.exe")
    } else {
        INSTALLER_BIN.to_owned()
    };
    match target {
        Some(t) => target_dir.join(t),
        None => target_dir.to_path_buf(),
    }
    .join("release")
    .join(name)
}

pub fn protection_test_args(packages: &[String], names: &[String], locked: bool) -> Vec<String> {
    let mut v = cargo("test", locked);
    for p in packages {
        v.extend(["-p".to_owned(), p.clone()]);
    }
    v.extend(owned(&["--no-fail-fast", "--"]));
    v.extend(names.iter().cloned());
    v
}

pub fn devdump_protection_test_args(
    packages: &[String],
    names: &[String],
    locked: bool,
) -> Option<Vec<String>> {
    let dll = DLL_PACKAGES[0];
    packages.iter().any(|p| p == dll).then(|| {
        let mut v = cargo("test", locked);
        v.extend(owned(&["-p", dll, "--features", DEVDUMP_FEATURE]));
        v.extend(owned(&["--no-fail-fast", "--"]));
        v.extend(names.iter().cloned());
        v
    })
}

pub fn package_name(cargo_toml: &str) -> Option<String> {
    cargo_toml
        .lines()
        .map(str::trim)
        .skip_while(|l| *l != "[package]")
        .skip(1)
        .take_while(|l| !l.starts_with('['))
        .find_map(|l| toml_string_value(l, "name"))
}

pub fn toml_string_value(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    rest.get(..end).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn plan_accepts_prerelease_version() {
        assert_eq!(release_kind("0.0.1"), Ok(ReleaseKind::Stable));
        assert_eq!(release_kind("1.12.0"), Ok(ReleaseKind::Stable));
        assert_eq!(release_kind("0.0.2-beta.1"), Ok(ReleaseKind::Beta(1)));
        assert_eq!(release_kind("3.10.7-beta.12"), Ok(ReleaseKind::Beta(12)));
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3-",
            "1.2.3-beta",
            "1.2.3-beta.",
            "1.2.3-beta.01",
            "1.2.3-rc.1",
            "1.2.3-beta.1.2",
            "1.2.3+build",
            "v1.2.3",
            "1.2.x",
            "+1.2.3",
            "1.+2.3",
            "1.2.3-beta.+1",
        ] {
            assert!(release_kind(bad).is_err(), "{bad}");
        }
        assert_eq!(
            dll_zip_name("0.0.2-beta.1"),
            "BlackOps3Patch-0.0.2-beta.1-dlls.zip"
        );
    }

    #[test]
    fn profiles_name_their_output_directory() {
        assert_eq!(Profile::Release.cargo_name(), "release");
        assert_eq!(Profile::InGameDebug.cargo_name(), "ingame-debug");
    }

    fn has(a: &[String], pair: [&str; 2]) -> bool {
        a.windows(2).any(|w| w == pair)
    }

    fn locked_ok(a: &[String], locked: bool) -> bool {
        (a.get(1).map(String::as_str) == Some("--locked")) == locked
            && a.iter().filter(|x| *x == "--locked").count() == usize::from(locked)
    }

    #[test]
    fn dll_build_is_one_msvc_cdylib_rustc_call_per_package() {
        for (profile, locked) in [(Profile::Release, false), (Profile::InGameDebug, true)] {
            let calls = dll_build_args(profile, false, locked);
            assert_eq!(calls.len(), DLL_PACKAGES.len());
            for (a, p) in calls.iter().zip(DLL_PACKAGES) {
                assert!(!a.iter().any(|x| x.contains("devdump")));
                assert_eq!(a.first().map(String::as_str), Some("rustc"));
                assert!(locked_ok(a, locked));
                assert!(has(a, ["--profile", profile.cargo_name()]));
                assert!(has(a, ["--target", "x86_64-pc-windows-msvc"]));
                assert!(has(a, ["-p", p]));
                assert_eq!(a.iter().filter(|x| *x == "-p").count(), 1);
                assert!(has(a, ["--lib", "--crate-type"]));
                assert!(has(a, ["--crate-type", "cdylib"]));
                assert!(!a.contains(&"--".to_owned()));
            }
        }
    }

    #[test]
    fn devdump_build_adds_only_the_feature_and_only_to_the_patch() {
        let plain = dll_build_args(Profile::Release, false, false);
        let dev = dll_build_args(Profile::Release, true, false);
        assert_eq!(plain.len(), dev.len());
        let (Some(plain_patch), Some(dev_patch)) = (plain.first(), dev.first()) else {
            panic!("no DLL build call");
        };
        assert!(has(dev_patch, ["-p", "blackops3patch"]));
        assert_eq!(dev_patch[..plain_patch.len()], plain_patch[..]);
        assert_eq!(
            dev_patch[plain_patch.len()..],
            s(&["--features", "blackops3patch/devdump"])[..]
        );
        assert_eq!(dev.get(1..), plain.get(1..));
    }

    #[test]
    fn lint_passes_end_in_deny_warnings_and_target_only_when_asked() {
        let tail = s(&["--", "-D", "warnings"]);
        for locked in [false, true] {
            for windows in [false, true] {
                for a in [
                    clippy_args(windows, locked),
                    devdump_clippy_args(windows, locked),
                ] {
                    assert_eq!(a.first().map(String::as_str), Some("clippy"));
                    assert!(locked_ok(&a, locked), "{a:?}");
                    assert!(a.ends_with(&tail), "{a:?}");
                    assert!(a.contains(&"--all-targets".to_owned()));
                    assert_eq!(
                        has(&a, ["--target", "x86_64-pc-windows-gnu"]),
                        windows,
                        "{a:?}"
                    );
                    assert_eq!(a.contains(&"--target".to_owned()), windows, "{a:?}");
                }
            }
            let shell = shell_clippy_args(locked);
            assert!(locked_ok(&shell, locked));
            assert!(has(&shell, ["-p", "blackops3patch-installer"]));
            assert!(has(&shell, ["--target", "x86_64-pc-windows-gnu"]));
            assert!(shell.ends_with(&tail));
        }
        assert!(has(
            &devdump_clippy_args(false, false),
            ["--features", "devdump"]
        ));
        assert!(!clippy_args(false, false).contains(&"--features".to_owned()));
    }

    #[test]
    fn devdump_lint_and_test_passes_never_build_a_dll() {
        let t = devdump_test_args(false);
        assert_eq!(
            t,
            s(&["test", "-p", "blackops3patch", "--features", "devdump"])
        );
        for a in [devdump_clippy_args(false, false), t] {
            assert!(
                !a.iter()
                    .any(|x| x == "build" || x == "--profile" || x == "--release")
            );
        }
    }

    #[test]
    fn netauth_bench_runs_every_bench_in_release() {
        let a = netauth_bench_args(true);
        assert_eq!(&a[..2], s(&["test", "--locked"]).as_slice());
        assert!(has(&a, ["-p", "blackops3patch-netauth"]));
        let sep = a.iter().position(|x| x == "--").unwrap();
        assert!(a[..sep].contains(&"--release".to_owned()));
        assert_eq!(
            &a[sep + 1..],
            s(&["--include-ignored", "--test-threads=1", "bench::"]).as_slice()
        );
    }

    #[test]
    fn fuzz_runs_the_harness_with_coverage_in_its_own_target_dir() {
        let a = fuzz_args(true, "/w/target/fuzz", &s(&["pe", "--seconds", "5"]));
        assert_eq!(&a[..2], s(&["run", "--locked"]).as_slice());
        assert!(has(&a, ["--profile", "fuzz"]) && has(&a, ["--features", "coverage"]));
        assert!(has(&a, ["--target-dir", "/w/target/fuzz"]));
        let sep = a.iter().position(|x| x == "--").unwrap();
        assert_eq!(&a[sep + 1..], s(&["pe", "--seconds", "5"]).as_slice());
    }

    #[test]
    fn artifact_path_follows_cargo_layout() {
        assert_eq!(
            artifact_path(Path::new("/w/target"), Profile::InGameDebug, "dsound.dll"),
            PathBuf::from("/w/target/x86_64-pc-windows-msvc/ingame-debug/dsound.dll")
        );
    }

    #[test]
    fn shell_lint_lists_every_missing_input() {
        assert!(shell_lint_missing(|_| true, |_| true).is_empty());
        let all = shell_lint_missing(|_| false, |_| false);
        assert_eq!(
            all,
            s(&[
                "installer/core/assets/blackops3patch.dll",
                "installer/core/assets/dsound.dll",
                "installer/ui/dist/index.html",
                "x86_64-w64-mingw32-gcc on PATH",
                "x86_64-w64-mingw32-windres on PATH",
            ])
        );
        let only_tools = shell_lint_missing(|_| true, |t| t.ends_with("windres"));
        assert_eq!(only_tools, s(&["x86_64-w64-mingw32-gcc on PATH"]));
    }

    #[test]
    fn tree_args_measure_the_windows_dll_tree() {
        let a = tree_args("blackops3patch", false);
        assert_eq!(a.first().map(String::as_str), Some("tree"));
        assert!(has(&a, ["-e", "normal,build"]));
        assert!(has(&a, ["--target", "x86_64-pc-windows-msvc"]));
        assert!(has(&a, ["-p", "blackops3patch"]));
        assert!(a.ends_with(&s(&["--prefix", "none", "--format", "{p}"])));
        let shipped = shipped_tree_args("x", "t", true);
        assert!(locked_ok(&shipped, true));
        assert!(has(&shipped, ["-e", "normal,no-proc-macro"]));
        assert!(has(&shipped, ["--target", "t"]));
    }

    #[test]
    fn bindings_export_runs_only_the_shell_export_test_without_a_ui() {
        let a = bindings_export_args(true);
        assert!(locked_ok(&a, true));
        assert_eq!(a.first().map(String::as_str), Some("test"));
        assert!(has(&a, ["-p", "blackops3patch-installer"]));
        assert!(a.contains(&"--no-default-features".to_owned()));
        assert!(a.ends_with(&s(&["--", "--exact", "tests::export_bindings"])));
    }

    #[test]
    fn bindings_must_match_byte_for_byte() {
        assert_eq!(bindings_problem(Some(b"a\n"), b"a\n"), None);
        assert!(bindings_problem(Some(b"a\n"), b"a\r\n").is_some_and(|p| p.contains("stale")));
        assert!(bindings_problem(None, b"a").is_some_and(|p| p.contains("missing")));
    }

    #[test]
    fn shipped_builds_remap_every_build_path_and_drop_the_pdb_directory() {
        let a = path_free_config(&[("/home/me", "~"), ("/work", "."), ("C:\\b \"q\"", "cargo")]);
        assert_eq!(
            a,
            s(&[
                "--config",
                "target.'cfg(all())'.rustflags=[\"--remap-path-prefix=/home/me=~\", \
                 \"--remap-path-prefix=/work=.\", \
                 \"--remap-path-prefix=C:\\\\b \\\"q\\\"=cargo\"]",
                "--config",
                "target.'cfg(target_env = \"msvc\")'.rustflags=[\"-C\", \"link-arg=/PDBALTPATH:%_PDB%\"]",
            ])
        );
    }

    #[test]
    fn installer_builds_for_the_host_or_cross_builds_msvc() {
        assert_eq!(
            installer_build_args(None, false),
            s(&[
                "build",
                "--release",
                "-p",
                "blackops3patch-installer",
                "--config",
                "profile.release.opt-level=\"z\"",
            ])
        );
        let cross = installer_build_args(Some(MSVC_TRIPLE), true);
        assert!(locked_ok(&cross, true));
        assert!(has(&cross, ["--target", "x86_64-pc-windows-msvc"]));
        assert!(has(&cross, ["-p", "blackops3patch-installer"]));
        assert!(has(&cross, FOR_SIZE));
        for dll in dll_build_args(Profile::Release, false, true) {
            assert!(
                !dll.contains(&"--config".to_owned()),
                "a DLL built for size"
            );
        }
        let t = Path::new("t");
        assert_eq!(
            installer_path(t, None, true),
            PathBuf::from("t/release/BlackOps3Patch.exe")
        );
        assert_eq!(
            installer_path(t, None, false),
            PathBuf::from("t/release/BlackOps3Patch")
        );
        for host in [false, true] {
            assert_eq!(
                installer_path(t, Some(MSVC_TRIPLE), host),
                PathBuf::from("t/x86_64-pc-windows-msvc/release/BlackOps3Patch.exe")
            );
        }
    }

    #[test]
    fn protection_test_args_name_packages_then_filters() {
        let a = protection_test_args(&s(&["a", "b"]), &s(&["t1", "t2"]), true);
        assert!(locked_ok(&a, true));
        assert!(has(&a, ["-p", "a"]) && has(&a, ["-p", "b"]));
        assert!(a.ends_with(&s(&["--no-fail-fast", "--", "t1", "t2"])));
    }

    #[test]
    fn devdump_protection_test_args_only_for_the_dll() {
        assert_eq!(
            devdump_protection_test_args(&s(&["pe"]), &s(&["t"]), false),
            None
        );
        let a =
            devdump_protection_test_args(&s(&["pe", "blackops3patch"]), &s(&["t"]), false).unwrap();
        assert!(has(&a, ["--features", DEVDUMP_FEATURE]) && has(&a, ["-p", "blackops3patch"]));
        assert!(a.ends_with(&s(&["--no-fail-fast", "--", "t"])));
    }

    #[test]
    fn package_name_reads_the_package_table_only() {
        let toml = "[package]\nname = \"blackops3patch-contracts\"\nversion.workspace = true\n\n[lib]\nname = \"contracts\"\n";
        assert_eq!(
            package_name(toml).as_deref(),
            Some("blackops3patch-contracts")
        );
        let lib_first = "[lib]\nname = \"x\"\n[package]\nname=\"y\"\n";
        assert_eq!(package_name(lib_first).as_deref(), Some("y"));
        assert_eq!(package_name("[lib]\nname = \"x\"\n"), None);
    }
}
