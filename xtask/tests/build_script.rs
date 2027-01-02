// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use contracts::test_dir::TempDir;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn script() -> PathBuf {
    root().join("build")
}

fn clean_cmd(args: &[&str]) -> Command {
    clean_cmd_of(&script(), args)
}

fn clean_cmd_of(script: &std::path::Path, args: &[&str]) -> Command {
    let mut c = Command::new("bash");
    c.arg(script).args(args);
    for v in [
        "CI",
        "BLACKOPS3PATCH_IN_CONTAINER",
        "BLACKOPS3PATCH_UPDATE_REPO",
        "CC_x86_64_pc_windows_gnu",
        "AR_x86_64_pc_windows_gnu",
    ] {
        c.env_remove(v);
    }
    c.env("BLACKOPS3PATCH_BUILD_ID", "0123456789ab");
    c
}

fn run(args: &[&str]) -> Output {
    clean_cmd(args).output().expect("bash runs")
}

/// The lines `c` prints with `--print-plan`.
fn plan_lines(c: &mut Command) -> Vec<String> {
    let out = c.arg("--print-plan").output().expect("bash runs");
    assert!(
        out.status.success(),
        "{c:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("utf-8 plan")
        .lines()
        .map(str::to_owned)
        .collect()
}

fn write_stub(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::write(path, text).expect("stub");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn plan_with(args: &[&str], ci: Option<&str>) -> Vec<String> {
    let mut c = clean_cmd(args);
    if let Some(ci) = ci {
        c.env("CI", ci);
    }
    plan_lines(&mut c)
}

fn plan(args: &[&str]) -> Vec<String> {
    plan_with(args, None)
}

fn value<'a>(plan: &'a [String], key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    plan.iter().find_map(|l| l.strip_prefix(prefix.as_str()))
}

fn steps(plan: &[String]) -> Vec<&str> {
    plan.iter()
        .filter_map(|l| l.strip_prefix("step="))
        .collect()
}

fn repo_file(path: &str) -> String {
    std::fs::read_to_string(root().join(path)).expect("readable")
}

fn refused(args: &[&str]) -> String {
    let mut all = args.to_vec();
    all.push("--print-plan");
    let out = run(&all);
    assert!(!out.status.success(), "{args:?} should have been refused");
    assert!(
        out.stdout.is_empty(),
        "{args:?} printed a plan before refusing"
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn no_selector_means_all() {
    let bare = plan(&[]);
    assert_eq!(bare, plan(&["--all"]));
    assert_eq!(bare, plan(&["--dll", "--installer"]));
    assert_eq!(value(&bare, "dll"), Some("1"));
    assert_eq!(value(&bare, "installer"), Some("1"));
    assert_eq!(value(&bare, "check"), Some("0"));
    assert_eq!(value(&bare, "test"), Some("0"));
    assert_eq!(steps(&bare), ["cargo xtask dist"], "dist builds the DLLs");
}

#[test]
fn check_and_test_alone_build_nothing_and_run_before_builds() {
    let p = plan(&["--check", "--test"]);
    assert_eq!(value(&p, "dll"), Some("0"));
    assert_eq!(value(&p, "installer"), Some("0"));
    assert_eq!(steps(&p), ["cargo xtask check", "cargo xtask test"]);

    let p = plan(&["--dll", "--test", "--check"]);
    assert_eq!(
        steps(&p),
        ["cargo xtask check", "cargo xtask test", "cargo xtask build"]
    );
}

#[test]
fn clean_acts_alone() {
    assert_eq!(plan(&["--clean"]), ["clean=1"]);
    for other in [
        "--dll",
        "--installer",
        "--all",
        "--check",
        "--test",
        "--debug",
        "--release",
        "--native",
        "--shell",
    ] {
        for args in [["--clean", other], [other, "--clean"]] {
            let err = refused(&args);
            assert!(
                err.contains("--clean takes no other option"),
                "{args:?}: {err}"
            );
        }
    }
}

#[test]
fn the_last_of_debug_and_release_wins() {
    assert_eq!(value(&plan(&["--debug"]), "profile"), Some("ingame-debug"));
    assert_eq!(value(&plan(&["--release"]), "profile"), Some("release"));
    assert_eq!(
        value(&plan(&["--debug", "--release"]), "profile"),
        Some("release")
    );
    assert_eq!(
        value(&plan(&["--release", "--debug"]), "profile"),
        Some("ingame-debug")
    );
}

#[test]
fn debug_reaches_the_loose_dlls_only() {
    let p = plan(&["--debug"]);
    assert_eq!(steps(&p), ["cargo xtask build --debug", "cargo xtask dist"]);
}

#[test]
fn shell_does_not_imply_all_and_needs_a_container() {
    let p = plan(&["--shell"]);
    assert_eq!(value(&p, "shell"), Some("1"));
    assert_eq!(value(&p, "dll"), Some("0"));
    assert_eq!(value(&p, "installer"), Some("0"));
    assert_eq!(value(&p, "stage"), Some("base"));
    assert!(steps(&p).is_empty());

    assert_eq!(
        value(&plan(&["--shell", "--installer"]), "stage"),
        Some("installer")
    );

    let err = refused(&["--shell", "--native"]);
    assert!(err.contains("--shell needs a container"), "{err}");
    for other in ["--all", "--dll", "--check", "--test", "--debug"] {
        for args in [["--shell", other], [other, "--shell"]] {
            let err = refused(&args);
            assert!(err.contains("--shell runs no build"), "{args:?}: {err}");
        }
    }
}

#[test]
fn only_the_installer_needs_the_installer_image() {
    for (args, stage) in [
        (&["--dll"][..], "base"),
        (&["--check", "--test"][..], "base"),
        (&["--installer"][..], "installer"),
        (&[][..], "installer"),
    ] {
        assert_eq!(value(&plan(args), "stage"), Some(stage), "{args:?}");
    }
    let native = plan(&["--native", "--dll"]);
    assert_eq!(value(&native, "mode"), Some("native"));
    assert_eq!(value(&native, "stage"), None);
}

#[test]
fn the_container_is_pinned_to_x86_64() {
    for args in [
        &["--dll"][..],
        &["--installer"][..],
        &["--shell"][..],
        &[][..],
    ] {
        assert_eq!(
            value(&plan(args), "platform"),
            Some("linux/amd64"),
            "{args:?}"
        );
    }
    assert_eq!(value(&plan(&["--native", "--dll"]), "platform"), None);
}

#[test]
fn the_build_image_and_the_release_gate_can_list_the_tracked_files() {
    let dockerfile = repo_file("docker/Dockerfile");
    let base = dockerfile.split(" AS installer").next().expect("a stage");
    let (packages, _) = base
        .split_once("RUN git config --system --add safe.directory /work\n")
        .expect("git trusts the mounted checkout");
    assert!(packages.split_whitespace().any(|w| w == "git"));

    let release = repo_file(".github/workflows/release.yml");
    let (before, _) = release
        .split_once("run: cargo xtask check\n")
        .expect("the gate");
    let trusts = "run: git config --global --add safe.directory \"$GITHUB_WORKSPACE\"\n";
    assert!(before.contains(trusts), "git trusts the release checkout");
}

#[cfg(target_os = "linux")]
fn native_without_webkit(args: &[&str], machine: &str) -> String {
    let dir = TempDir::new("build-stubs");
    for (tool, code) in [
        ("cargo", 0),
        ("bun", 0),
        ("cargo-xwin", 0),
        ("clang-cl", 0),
        ("lld-link", 0),
        ("llvm-ar", 0),
        ("llvm-rc", 0),
        ("strip", 0),
        ("pkg-config", 1),
    ] {
        write_stub(&dir.join(tool), &format!("#!/bin/sh\nexit {code}\n"));
    }
    write_stub(
        &dir.join("uname"),
        &format!("#!/bin/sh\n[ \"$1\" = -m ] && echo {machine} || echo Linux\n"),
    );
    let copy = dir.join("build");
    std::fs::copy(script(), &copy).expect("copy ./build");
    let mut c = clean_cmd_of(&copy, &[&["--native"][..], args].concat());
    let path = format!("{}:/usr/bin:/bin", dir.display());
    let out = c.env("PATH", path).output().expect("bash runs");
    assert!(
        !out.status.success(),
        "{args:?} should stop before it builds"
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn missing_webkit_names_only_flags_the_user_typed() {
    let bare = native_without_webkit(&[], "x86_64");
    assert!(bare.contains("WebKitGTK 4.1 development files"), "{bare}");
    assert!(
        bare.contains("a bare ./build implies --installer"),
        "{bare}"
    );
    assert!(!bare.contains("leave out --installer"), "{bare}");

    let all = native_without_webkit(&["--all"], "x86_64");
    assert!(all.contains("--all includes --installer"), "{all}");

    let flag = native_without_webkit(&["--installer"], "x86_64");
    assert!(flag.contains("leave out --installer"), "{flag}");
    assert!(!flag.contains("implies"), "{flag}");
    let both = native_without_webkit(&["--all", "--installer"], "x86_64");
    assert!(both.contains("leave out --installer"), "{both}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_native_installer_needs_an_x86_64_host() {
    let arm = native_without_webkit(&["--installer"], "aarch64");
    assert!(arm.contains("is for x86-64"), "{arm}");
    assert!(arm.contains("for aarch64"), "{arm}");
}

#[test]
fn preflight_asks_for_exactly_the_tools_the_selected_steps_use() {
    let needs = |args: &[&str]| -> Vec<String> {
        value(&plan(args), "needs")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    };
    let mingw = "x86_64-w64-mingw32-gcc-posix";
    let msvc = ["cargo-xwin", "clang-cl", "lld-link", "llvm-ar"];
    let with = |head: &[&str], tail: &[&str]| -> Vec<String> {
        head.iter().chain(tail).map(|s| (*s).to_owned()).collect()
    };
    let dll = with(&["cargo"], &msvc);
    assert_eq!(needs(&["--dll"]), dll);
    assert_eq!(needs(&["--dll", "--debug"]), dll);
    assert_eq!(needs(&["--devdump"]), dll);
    assert_eq!(needs(&["--check"]), ["cargo", mingw, "bun"]);
    assert_eq!(needs(&["--test"]), ["cargo", "bun"]);
    assert_eq!(
        needs(&["--installer"]),
        with(
            &["cargo"],
            &[&msvc[..], &["bun", "llvm-rc", "pkg-config", "strip"]].concat()
        )
    );
    assert_eq!(needs(&["--shell"]), ["cargo"]);
}

#[test]
fn ci_and_local_runs_plan_the_same_build() {
    let but_the_cache = |mut p: Vec<String>| {
        p.retain(|l| !l.starts_with("target="));
        p
    };
    for ci in [Some("1"), Some("true"), Some("false"), Some("")] {
        let got = but_the_cache(plan_with(&[], ci));
        assert_eq!(got, but_the_cache(plan(&[])), "CI={ci:?}");
    }
}

fn without_git_env(mut c: Command) -> Command {
    for v in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
        "GIT_PREFIX",
    ] {
        c.env_remove(v);
    }
    c.env("GIT_CONFIG_GLOBAL", "/dev/null");
    c
}

fn git_in(dir: &std::path::Path, args: &[&str]) -> std::io::Result<Output> {
    without_git_env(Command::new("git"))
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
}

fn build_id_in(dir: &std::path::Path, given: Option<&str>) -> String {
    std::fs::copy(script(), dir.join("build")).expect("copy ./build");
    let mut c = without_git_env(Command::new("bash"));
    c.arg(dir.join("build")).arg("--dll");
    c.env_remove("BLACKOPS3PATCH_BUILD_ID");
    if let Some(id) = given {
        c.env("BLACKOPS3PATCH_BUILD_ID", id);
    }
    value(&plan_lines(&mut c), "build_id")
        .expect("build_id in the plan")
        .to_owned()
}

fn git_init(dir: &Path) {
    let out = git_in(dir, &["init", "-q"]).expect("git runs");
    assert!(out.status.success(), "git init");
}

#[test]
fn the_build_id_is_the_commit_dirty_or_unknown() {
    let dir = TempDir::new("build-id");
    let nested = dir.join("unpacked");
    std::fs::create_dir_all(&nested).expect("scratch dir");
    assert_eq!(build_id_in(&dir, None), "unknown", "no repository");
    assert_eq!(build_id_in(&dir, Some("0123456789ab")), "0123456789ab");

    let git = |args: &[&str]| git_in(&dir, args);
    git_init(&dir);
    assert_eq!(build_id_in(&dir, None), "unknown", "no commit yet");
    build_id_in(&nested, None);
    for args in [&["add", "."][..], &["commit", "-qm", "x"]] {
        assert!(git(args).expect("git runs").status.success(), "{args:?}");
    }
    let head = git(&["rev-parse", "HEAD"]).expect("git runs").stdout;
    let head = String::from_utf8(head).expect("hex");
    assert_eq!(build_id_in(&dir, None), head[..12]);
    assert_eq!(build_id_in(&nested, None), "unknown", "another repository");
    std::fs::write(dir.join("new.rs"), "x").expect("write");
    assert_eq!(build_id_in(&dir, None), format!("{}-dirty", &head[..12]));
}

#[test]
fn the_build_id_test_ignores_the_callers_repository() {
    let dir = TempDir::new("git-dir");
    let git = |args: &[&str]| git_in(&dir, args);
    git_init(&dir);
    let commit = git(&["commit", "-qm", "x", "--allow-empty"]).expect("git runs");
    assert!(commit.status.success());
    let out = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", "the_build_id_is_the_commit_dirty_or_unknown"])
        .env("GIT_DIR", dir.join(".git"))
        .output()
        .expect("the test runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

#[test]
fn help_lists_every_option() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    assert_eq!(run(&["-h"]).stdout, help.stdout);
    let help = String::from_utf8(help.stdout).expect("utf-8 help");
    let listed: Vec<&str> = help
        .lines()
        .filter(|l| l.starts_with("  -"))
        .flat_map(|l| l.split_whitespace().take_while(|w| w.starts_with('-')))
        .map(|w| w.trim_end_matches(','))
        .collect();
    let source = std::fs::read_to_string(script()).expect("readable");
    let accepted: Vec<&str> = source
        .lines()
        .filter_map(|l| l.trim_start().split_once(')'))
        .map(|(options, _)| options)
        .filter(|o| o.starts_with('-') && !o.contains(char::is_whitespace))
        .flat_map(|o| o.split('|'))
        .collect();
    assert!(accepted.contains(&"--print-plan"), "{accepted:?}");
    for option in accepted {
        assert!(listed.contains(&option), "{option} is not in:\n{help}");
    }
}

#[test]
fn unknown_options_are_refused() {
    let err = refused(&["--dlls"]);
    assert!(err.contains("unknown option: --dlls"), "{err}");
}

#[test]
fn devdump_builds_only_the_dlls_into_their_own_directory() {
    for args in [
        &["--devdump"][..],
        &["--devdump", "--dll"],
        &["--dll", "--devdump"],
    ] {
        let p = plan(args);
        assert_eq!(value(&p, "devdump"), Some("1"), "{args:?}");
        assert_eq!(value(&p, "installer"), Some("0"), "{args:?}");
        assert_eq!(value(&p, "dll_out"), Some("out/devdump"), "{args:?}");
        assert_eq!(steps(&p), ["cargo xtask build --devdump"], "{args:?}");
    }
    let p = plan(&["--devdump", "--debug", "--check"]);
    assert_eq!(
        steps(&p),
        ["cargo xtask check", "cargo xtask build --debug --devdump"]
    );
    let bare = plan(&[]);
    assert_eq!(value(&bare, "devdump"), Some("0"));
    assert_eq!(value(&bare, "dll_out"), Some("out"));
    assert!(steps(&bare).iter().all(|s| !s.contains("devdump")));
}

#[test]
fn devdump_refuses_the_installer() {
    for args in [
        &["--devdump", "--installer"][..],
        &["--devdump", "--all"],
        &["--all", "--devdump"],
        &["--devdump", "--shell"],
    ] {
        let err = refused(args);
        assert!(err.contains("--devdump"), "{args:?}: {err}");
    }
}

#[test]
fn zip_packs_the_release_dlls_only() {
    assert_eq!(steps(&plan(&["--zip"])), ["cargo xtask dist --zip"]);
    let dll = plan(&["--dll", "--zip"]);
    assert_eq!(value(&dll, "installer"), Some("0"));
    assert_eq!(steps(&dll), ["cargo xtask dist --no-installer --zip"]);
    assert_eq!(value(&plan(&["--check", "--zip"]), "dll"), Some("1"));
    assert_eq!(value(&plan(&["--dll"]), "zip"), Some("0"));
    for args in [
        &["--zip", "--debug"][..],
        &["--zip", "--devdump"],
        &["--shell", "--zip"],
    ] {
        let err = refused(args);
        assert!(err.contains("--zip"), "{args:?}: {err}");
    }
}

#[test]
fn no_pdb_replaces_another_where_case_does_not_matter() {
    let p = plan(&["--all"]);
    let dir = value(&p, "installer_symbols").expect("installer_symbols");
    assert_ne!(dir, "out/symbols", "the DLLs' PDBs are there");
    assert!(dir.starts_with("out/symbols/"), "{dir}");
}

#[test]
fn a_release_holds_only_what_players_need() {
    let release = repo_file(".github/workflows/release.yml");
    let (_, command) = release.split_once("gh release create").expect("the draft");
    let mut words = Vec::new();
    for line in command.lines() {
        let more = line.strip_suffix('\\');
        words.extend(more.unwrap_or(line).split_whitespace());
        if more.is_none() {
            break;
        }
    }
    assert_eq!(
        words,
        [
            "\"$TAG\"",
            "--verify-tag",
            "\"${flags[@]}\"",
            "--title",
            "\"$title\"",
            "--notes-file",
            "notes.md",
            "dist/BlackOps3Patch.exe",
            "dist/BlackOps3Patch",
            "dist/BlackOps3Patch-*-dlls.zip",
            "dist/SHA256SUMS"
        ]
    );
    assert!(release.contains("path: out/symbols/"), "the PDBs are kept");
}

/// Runs the draft step for `tag` on the commit `built` with a stubbed `gh`, and returns whether it
/// passed and, when it made a release, the arguments and the notes. `now` answers what the tag
/// points at now.
fn draft_job(tag: &str, now: &str) -> (bool, Option<(String, String)>) {
    let workflow = repo_file(".github/workflows/release.yml");
    let (_, script) = workflow.rsplit_once("run: |\n").expect("the script");
    let gh = r#"gh() {
        case "$*" in
            "run download"*) mkdir dist; : > dist/a
                printf 'before\n@CHANGES@\nafter\n' > dist/RELEASE-NOTES.md
                (cd dist && sha256sum a > SHA256SUMS) ;;
            *commits/v1.2.3*) $TAG_NOW ;;
            *generate-notes*) echo '* a change' ;;
            "release create"*) echo "$*" > created ;;
        esac
    }"#;
    let dir = TempDir::new("draft");
    let out = Command::new("bash")
        .args(["-eo", "pipefail", "-c", &format!("{gh}\n{script}")])
        .current_dir(&dir)
        .envs([("GH_REPO", "o/r"), ("TAG", tag), ("SHA", "built")])
        .envs([("RUN_ID", "1"), ("TAG_NOW", now)])
        .output()
        .expect("bash runs");
    let text = |file| std::fs::read_to_string(dir.join(file)).ok();
    let created = text("created").zip(text("notes.md"));
    (out.status.success(), created)
}

#[test]
fn a_draft_is_made_only_while_the_tag_names_the_built_commit() {
    let (passed, created) = draft_job("v1.2.3", "echo built");
    assert!(passed && created.is_some());
    for moved_or_gone in ["echo other", "false"] {
        let job = draft_job("v1.2.3", moved_or_gone);
        assert_eq!(job, (false, None), "{moved_or_gone}");
    }
}

#[test]
fn a_beta_is_drafted_as_a_beta_and_only_a_beta() {
    for (tag, beta) in [("v1.2.3", false), ("v1.2.3-beta.1", true)] {
        let (_, created) = draft_job(tag, "echo built");
        let (command, notes) = created.expect("a draft");
        let (flags, title) = if beta {
            ("--draft --prerelease", "1.2.3-beta.1 (beta)")
        } else {
            ("--draft", "1.2.3")
        };
        let start = format!(
            "release create {tag} --verify-tag {flags} --title BlackOps3Patch {title} --notes-file "
        );
        assert!(command.starts_with(&start), "{command}");
        assert_eq!(notes.starts_with("**This is a beta.**"), beta, "{notes}");
        assert!(notes.ends_with("before\n* a change\nafter\n"), "{notes}");
    }
}

/// Every value written after `key` in `text`.
fn pinned<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix(key).map(str::trim))
        .collect()
}

#[test]
fn bun_and_rustup_have_one_version_everywhere() {
    let docker = repo_file("docker/Dockerfile");
    let bun = pinned(&docker, "ARG BUN_VERSION=");
    assert_eq!(bun.len(), 1);
    let workflows = root().join(".github/workflows");
    let mut used = 0;
    for file in std::fs::read_dir(workflows).expect("the workflows") {
        let path = file.expect("a workflow").path();
        let text = std::fs::read_to_string(&path).expect("readable");
        for version in pinned(&text, "bun-version:") {
            assert_eq!(version, bun[0], "{}", path.display());
            used += 1;
        }
    }
    assert!(used > 0, "no workflow sets a bun version");

    let release = repo_file(".github/workflows/release.yml");
    for key in ["RUSTUP_VERSION", "RUSTUP_SHA256"] {
        let image = pinned(&docker, &format!("ARG {key}="));
        assert_eq!(image.len(), 1, "{key}");
        assert_eq!(pinned(&release, &format!("{key}:")), image, "{key}");
    }
}

/// Runs the deps job against a stubbed `gh`, and returns whether it passed and what it changed.
fn deps_job(ahead: &str, deps_tree: &str, broken: &str) -> (bool, Vec<String>) {
    let workflow = repo_file(".github/workflows/deps.yml");
    let (_, script) = workflow.split_once("run: |\n").expect("the script");
    let gh = r#"gh() {
        case "$*" in "api -X "* | "api graphql "*) echo "$*" | tr -s ' \n' ' ' >&2; echo >&2 ;; esac
        case "$*" in
            *"$BROKEN"*) return 1 ;;
            *compare/*) echo "$AHEAD" ;;
            *commits/deps-sha*) echo "$DEPS_TREE" ;;
            *commits/main-sha*) echo main-tree ;;
            *commits/deps*) echo deps-sha ;;
            *commits/main*) echo main-sha ;;
            *.node_id) echo repo-id ;;
        esac
    }"#;
    let out = Command::new("bash")
        .args(["-c", &format!("{gh}\n{script}")])
        .envs([("REPO", "o/r"), ("AHEAD", ahead), ("DEPS_TREE", deps_tree)])
        .env("BROKEN", broken)
        .output()
        .expect("bash runs");
    let calls = String::from_utf8(out.stderr).expect("utf-8");
    let changes = calls
        .lines()
        .filter_map(|call| call.strip_prefix("api ").map(|c| c.trim().to_owned()));
    (out.status.success(), changes.collect())
}

#[test]
fn deps_is_forced_only_when_it_holds_nothing_main_lacks() {
    let forward = "-X PATCH repos/o/r/git/refs/heads/deps -f sha=main-sha -F force=false --silent";
    let merge = "-X POST repos/o/r/merges -f base=deps -f head=main-sha --silent";
    let job = |ahead, tree| deps_job(ahead, tree, "nothing");
    assert_eq!(job("0", "main-tree"), (true, vec![forward.to_owned()]));
    assert_eq!(job("0", "old-tree"), (true, vec![forward.to_owned()]));
    assert_eq!(job("2", "own-tree"), (true, vec![merge.to_owned()]));

    let (passed, changes) = job("2", "main-tree");
    assert!(passed && changes.len() == 2 && changes[0] == merge);
    for part in [
        "graphql ",
        " -f before=deps-sha -f after=main-sha ",
        "beforeOid: $before, afterOid: $after, force: true",
    ] {
        assert!(changes[1].contains(part), "{part}: {}", changes[1]);
    }

    for broken in ["commits/deps-sha", "commits/main-sha", ".commit.tree.sha"] {
        let (passed, changes) = deps_job("2", "own-tree", broken);
        assert_eq!((passed, changes), (false, vec![merge.to_owned()]));
    }
}

/// Runs the commit hook on `path` with every tool stubbed. `MISSING` names the tools it cannot find.
fn hook(path: &str, env: &[(&str, &str)]) -> (bool, String) {
    use std::io::Write as _;
    let stubs = r#"
        git() { case "$1" in rev-parse) pwd ;; config) echo "${STRICT:-false}" ;; esac; }
        cargo() { :; }
        bun() { :; }
        shellcheck() { :; }
        actionlint() { [ "$1" = -ignore ] && printf '%s\n' "$REPORT" | grep -qE -- "$2"; }
        command() { case " ${MISSING:-} " in *" $2 "*) return 1 ;; esac; }
        . .githooks/run-checks"#;
    let mut hook = Command::new("sh")
        .args(["-c", stubs, "sh", "pre-commit"])
        .current_dir(root())
        .env("REPORT", unexpected_key("cache-mode"))
        .env_remove("STRICT")
        .envs(env.iter().copied())
        .stdin(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("sh runs");
    let mut paths = hook.stdin.take().expect("stdin");
    writeln!(paths, "{path}").expect("written");
    drop(paths);
    let out = hook.wait_with_output().expect("the hook ends");
    let said = String::from_utf8(out.stderr).expect("utf-8");
    (out.status.success(), said)
}

fn unexpected_key(key: &str) -> String {
    format!("unexpected key \"{key}\" for \"workflow\" section. expected one of \"env\"")
}

#[test]
fn the_hook_lets_only_the_cache_mode_key_past_actionlint() {
    let passes = |key| {
        let report = unexpected_key(key);
        hook(".github/workflows/ci.yml", &[("REPORT", &report)]).0
    };
    assert!(passes("cache-mode"));
    assert!(!passes("jobz"));
}

#[test]
fn the_hook_reports_every_tool_that_is_missing() {
    for (path, tool) in [
        ("docs/BUILD.md", "cargo"),
        (".github/workflows/ci.yml", "actionlint"),
        (".github/actions/cargo-deny/action.yml", "actionlint"),
        ("build", "shellcheck"),
    ] {
        let (passed, said) = hook(path, &[("MISSING", tool)]);
        assert!(passed && said.contains("pre-commit: skipped "), "{said}");
        assert!(said.contains(tool), "{said}");
        let (passed, said) = hook(path, &[("MISSING", tool), ("STRICT", "true")]);
        assert!(!passed, "{tool} is missing in strict mode: {said}");
        assert!(hook(path, &[("STRICT", "true")]).0, "{path}");
    }
}

#[test]
fn the_hook_runs_these_tests_for_the_files_they_read() {
    let step = "running the tests of ./build";
    for path in [
        "build",
        "docker/Dockerfile",
        ".githooks/run-checks",
        ".github/workflows/release.yml",
        "docs/templates/RELEASE-NOTES.md",
        "README.md",
        "website/src/links.ts",
        "website/src/releases.ts",
    ] {
        let (_, said) = hook(path, &[]);
        assert!(said.contains(step), "{path}: {said}");
    }
    for path in ["docs/BUILD.md", "xtask/tests/build_script.rs"] {
        let (_, said) = hook(path, &[]);
        assert!(!said.contains(step), "{path}: {said}");
    }
    for path in [
        "README.md",
        "docs/PEER-AUTH.md",
        "installer/ui/src/i18n/en.ts",
        "protections/net.toml",
    ] {
        let (_, said) = hook(path, &[]);
        assert!(
            said.contains("running the tests of the DLL's texts"),
            "{path}: {said}"
        );
    }
    for path in [
        "Cargo.toml",
        "crates/contracts/src/checklist.rs",
        "crates/contracts/src/crashlog.rs",
        "crates/contracts/src/files.rs",
        "crates/contracts/src/trim_vectors.txt",
        "installer/src-tauri/capabilities/default.json",
        "installer/src-tauri/src/main.rs",
        "installer/src-tauri/tauri.conf.json",
    ] {
        let (_, said) = hook(path, &[]);
        assert!(said.contains("installer/ui: "), "{path}: {said}");
    }
}

struct HookRepo(TempDir);

impl HookRepo {
    fn new(name: &str) -> Self {
        let repo = Self(TempDir::new(name));
        git_init(&repo.0);
        std::fs::create_dir(repo.0.join(".git/bin")).expect("scratch dir");
        write_stub(&repo.0.join(".git/bin/cargo"), "#!/bin/sh\n");
        repo.git(&["commit", "-qm", "x", "--allow-empty"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = git_in(&self.0, args).expect("git runs");
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).expect("utf-8").trim().into()
    }

    fn add(&self, path: &str) {
        let file = self.0.join(path);
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("scratch dir");
        std::fs::write(file, "x").expect("written");
        self.git(&["add", "."]);
    }

    /// Runs the real hook `name`, with `refs` as the line git gives a push.
    fn run(&self, name: &str, args: &[&str], refs: &str) -> (bool, String) {
        let path = std::env::var("PATH").expect("PATH");
        let hooks = root().join(".githooks");
        let script = r#"hook=$1; shift; printf '%s' "$REFS" | "$hook" "$@""#;
        let out = without_git_env(Command::new("sh"))
            .args(["-c", script, "sh"])
            .arg(hooks.join(name))
            .args(args)
            .current_dir(&self.0)
            .env("REFS", refs)
            .env("PATH", format!("{}/.git/bin:{path}", self.0.display()))
            .output()
            .expect("sh runs");
        let said = String::from_utf8(out.stderr).expect("utf-8");
        (out.status.success(), said)
    }
}

#[test]
fn a_push_without_a_main_to_compare_with_says_so() {
    let none = "0".repeat(40);
    let repo = HookRepo::new("push");
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.add("website/a.ts");
    repo.git(&["commit", "-qm", "y"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let new = format!("refs/heads/topic {head} refs/heads/topic {none}\n");
    let skipped = "pre-push: skipped the checks of refs/heads/topic: ";
    let push = |remote: &str, refs: &str| repo.run("pre-push", &[remote, "url"], refs);

    let (passed, said) = push("upstream", &new);
    assert!(passed && said.contains(skipped), "{said}");
    let gone = format!("(delete) {none} refs/heads/topic {head}\n");
    assert_eq!(push("upstream", &gone), (true, String::new()));
    repo.git(&["config", "hooks.strict", "true"]);
    assert!(!push("upstream", &new).0);
    repo.git(&["config", "hooks.strict", "false"]);

    for remote in ["upstream", "origin"] {
        let main = format!("refs/remotes/{remote}/main");
        repo.git(&["update-ref", &main, &base]);
        let (passed, said) = push("upstream", &new);
        assert!(passed && said.contains("website: "), "{said}");
        assert!(!said.contains(skipped), "{said}");
        repo.git(&["update-ref", "-d", &main]);
    }
}

#[test]
fn the_hooks_read_a_name_that_is_not_ascii() {
    let repo = HookRepo::new("names");
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.add("website/\u{e9}.ts");
    let (_, said) = repo.run("pre-commit", &[], "");
    assert!(said.contains("website: "), "{said}");
    repo.git(&["commit", "-qm", "y"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let refs = format!("refs/heads/topic {head} refs/heads/topic {base}\n");
    let (_, said) = repo.run("pre-push", &["origin", "url"], &refs);
    assert!(said.contains("website: "), "{said}");
}

#[test]
fn the_hooks_check_the_folder_a_file_was_moved_out_of() {
    let repo = HookRepo::new("moved");
    repo.add("website/a.ts");
    repo.git(&["commit", "-qm", "y"]);
    let base = repo.git(&["rev-parse", "HEAD"]);
    std::fs::create_dir_all(repo.0.join("installer/ui")).expect("scratch dir");
    repo.git(&["mv", "website/a.ts", "installer/ui/a.ts"]);
    let both = |said: &str| said.contains("website: ") && said.contains("installer/ui: ");
    let (_, said) = repo.run("pre-commit", &[], "");
    assert!(both(&said), "{said}");
    repo.git(&["commit", "-qm", "z"]);
    let head = repo.git(&["rev-parse", "HEAD"]);
    let refs = format!("refs/heads/topic {head} refs/heads/topic {base}\n");
    let (_, said) = repo.run("pre-push", &["origin", "url"], &refs);
    assert!(both(&said), "{said}");
}

/// The attributes of each test that the `cargo test -p <package> --lib <tests>` line in `file` names.
fn named_tests(file: &str) -> Vec<String> {
    let text = repo_file(file);
    let line = text.lines().find_map(|l| l.split_once(" --lib "));
    let (before, names) = line.expect("the line");
    let (_, package) = before.split_once("-p ").expect("the package");
    let names = names.split_whitespace();
    names
        .filter(|w| !w.starts_with(['-', ';']))
        .map(|name| {
            let out = Command::new("grep")
                .args(["-rhB2", &format!("^ *fn {name}()")])
                .arg(format!("crates/{package}/src"))
                .current_dir(root())
                .output()
                .expect("grep runs");
            String::from_utf8(out.stdout).expect("utf-8")
        })
        .collect()
}

#[test]
fn a_test_run_by_name_exists() {
    for (file, count, ignored) in [
        (".github/workflows/fuzz.yml", 1, true),
        (".githooks/run-checks", 2, false),
    ] {
        let tests = named_tests(file);
        assert_eq!(tests.len(), count, "{file}");
        for attrs in tests {
            assert!(attrs.contains("#[test]\n"), "{file}: {attrs}");
            assert_eq!(attrs.contains("#[ignore"), ignored, "{file}: {attrs}");
        }
    }
}

#[test]
fn the_release_fills_every_placeholder_in_the_notes() {
    let release = repo_file(".github/workflows/release.yml");
    assert!(release.contains("s/@VERSION@/${VERSION}/g"));
    assert!(release.contains("${notes/@CHANGES@/"));
    let notes = repo_file("docs/templates/RELEASE-NOTES.md");
    assert_eq!(notes.matches("@CHANGES@").count(), 1);
    let rest = notes.replace("@VERSION@", "").replace("@CHANGES@", "");
    assert!(!rest.contains('@'), "{rest}");
}

#[test]
fn the_release_notes_link_to_files_and_headings_that_exist() {
    let notes = repo_file("docs/templates/RELEASE-NOTES.md");
    let release = repo_file(".github/workflows/release.yml");
    for file in ["BlackOps3Patch.exe", "BlackOps3Patch"] {
        assert!(
            notes.contains(&format!("/download/v@VERSION@/{file})")),
            "{file}"
        );
        assert!(release.contains(&format!("dist/{file} ")), "{file}");
    }
    assert!(notes.contains("/download/v@VERSION@/BlackOps3Patch-@VERSION@-dlls.zip)"));
    let readme = repo_file("README.md");
    for heading in ["Install on Windows", "Install on Linux and Steam Deck"] {
        let anchor = heading.to_lowercase().replace(' ', "-");
        assert!(notes.contains(&format!("README.md#{anchor})")), "{anchor}");
        assert!(readme.contains(&format!("\n## {heading}\n")), "{heading}");
    }
}

#[test]
fn the_website_offers_the_files_a_release_publishes() {
    let release = repo_file(".github/workflows/release.yml");
    let links = repo_file("website/src/links.ts");
    for file in ["BlackOps3Patch.exe", "BlackOps3Patch", "SHA256SUMS"] {
        assert!(links.contains(&format!("latest('{file}')")), "{file}");
        let published = format!("dist/{file}");
        assert!(release.split_whitespace().any(|w| w == published), "{file}");
    }
    let releases = repo_file("website/src/releases.ts");
    assert!(releases.contains("find(`BlackOps3Patch-${version}-dlls.zip`)"));
}

#[test]
fn the_plan_names_the_update_repo_only_when_set() {
    let forwarded = |repo: Option<&str>| {
        let mut c = clean_cmd(&["--installer"]);
        if let Some(r) = repo {
            c.env("BLACKOPS3PATCH_UPDATE_REPO", r);
        }
        value(&plan_lines(&mut c), "update_repo").map(str::to_owned)
    };
    assert_eq!(forwarded(None), None);
    assert_eq!(forwarded(Some("")), None);
    assert_eq!(
        forwarded(Some("owner/name")).as_deref(),
        Some("-e BLACKOPS3PATCH_UPDATE_REPO=owner/name")
    );
}

fn container_calls(repo: Option<&str>, args: &[&str], ci: bool) -> Vec<String> {
    let dir = TempDir::new("container");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("scratch dir");
    let copied = Command::new("cp")
        .arg("-R")
        .args(["build", "docker", "rust-toolchain.toml"].map(|f| root().join(f)))
        .arg(dir.as_os_str())
        .status()
        .expect("cp runs");
    assert!(copied.success());
    let stub = r#"#!/bin/sh
        echo "$*" >> "$0.log"
        case "$1 $2" in
            "volume ls") echo old-volume ;;
            "image ls") echo blackops3patch-build:base-old ;;
            "image "* | "volume inspect") exit 1 ;;
        esac
    "#;
    write_stub(&bin.join("docker"), stub);

    let path = std::env::var("PATH").expect("PATH");
    let mut c = clean_cmd_of(&dir.join("build"), args);
    c.env("PATH", format!("{}:{path}", bin.display()));
    if ci {
        c.env("CI", "true");
    }
    if let Some(repo) = repo {
        c.env("BLACKOPS3PATCH_UPDATE_REPO", repo);
    }
    let out = c.output().expect("bash runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let log = std::fs::read_to_string(bin.join("docker.log")).unwrap_or_default();
    log.lines().map(str::to_owned).collect()
}

#[test]
fn the_container_gets_the_platform_build_id_and_update_repo() {
    for repo in [None, Some("owner/name")] {
        let calls = container_calls(repo, &["--installer"], false);
        for start in ["build ", "run "] {
            let call = calls.iter().find(|c| c.starts_with(start)).expect(start);
            assert!(call.contains(" --platform linux/amd64 "), "{call}");
        }
        let run = calls.last().expect("the run");
        assert!(run.starts_with("run ") && run.ends_with(" ./build --installer"));
        assert!(run.contains(" -e BLACKOPS3PATCH_BUILD_ID=0123456789ab "));
        assert_eq!(
            run.contains(" -e BLACKOPS3PATCH_UPDATE_REPO=owner/name "),
            repo.is_some(),
            "{run}"
        );
    }
}

#[test]
fn a_local_build_keeps_its_cache_in_a_volume_of_its_own() {
    let calls = container_calls(None, &["--dll"], false);
    let at = |start: &str| {
        let i = calls.iter().position(|c| c.starts_with(start));
        i.unwrap_or_else(|| panic!("no `{start}` in {calls:#?}"))
    };
    let create = at("volume create --label blackops3patch.checkout=");
    let name = calls[create].rsplit(' ').next().expect("a name");
    assert!(name.starts_with("blackops3patch-"), "{name}");
    assert!(at("volume rm old-volume") < create, "outdated caches go");
    let own = at("run --rm --platform linux/amd64 --user 0:0 ");
    assert!(create < own && calls[own].contains(" chown "));
    let run = calls.last().expect("the run");
    assert!(run.ends_with(" ./build --dll"));
    let build = &calls[at("build ")];
    assert!(
        build.contains(" --label blackops3patch.checkout="),
        "{build}"
    );
    let old = &calls[at("image ls ")];
    assert!(
        old.contains(" --filter label=blackops3patch.checkout="),
        "{old}"
    );
    assert!(at("build ") < at("image rm blackops3patch-build:base-old"));
    let mount = format!(" -v {name}:/work/target/container/target ");
    assert!(run.contains(&mount), "{run}");
}

#[test]
fn ci_keeps_its_cache_in_the_checkout() {
    assert_eq!(value(&plan(&[]), "target"), Some("volume"));
    assert_eq!(
        value(&plan_with(&[], Some("true")), "target"),
        Some("folder")
    );
    let calls = container_calls(None, &["--dll"], true);
    assert!(!calls.iter().any(|c| c.starts_with("volume")), "{calls:#?}");
}

#[test]
fn clean_removes_the_build_volumes_and_images() {
    let calls = container_calls(None, &["--clean"], false);
    for gone in [
        "volume rm old-volume",
        "image rm blackops3patch-build:base-old",
    ] {
        assert!(calls.contains(&gone.to_owned()), "{gone}: {calls:#?}");
    }
}

#[test]
fn dlls_that_are_not_the_embedded_ones_never_stay_in_out() {
    let text = repo_file("build");
    let functions = ["remove_dlls", "check_dlls"].map(|name| {
        let (_, body) = text.split_once(&format!("\n{name}() {{\n")).expect(name);
        let (body, _) = body.split_once("\n}\n").expect("its end");
        format!("{name}() {{\n{body}\n}}\n")
    });
    let dir = TempDir::new("dlls");
    let assets = dir.join("installer/core/assets");
    let out = dir.join("out");
    for d in [&assets, &out.join("symbols/installer")] {
        std::fs::create_dir_all(d).expect("scratch dir");
    }
    let run = || {
        let head = format!(
            "die() {{ exit 1; }}; root='{0}'; dll_out='{0}/out'\n",
            dir.display()
        );
        let call = format!("{head}{}check_dlls", functions.concat());
        let status = Command::new("bash").args(["-euc", &call]).status();
        status.expect("bash runs").success()
    };
    for d in [&assets, &out] {
        std::fs::write(d.join("blackops3patch.dll"), "one").expect("written");
        std::fs::write(d.join("dsound.dll"), "two").expect("written");
    }
    let installer_pdb = "symbols/installer/BlackOps3Patch.pdb";
    let pdbs = ["symbols/blackops3patch.pdb", "symbols/dsound.pdb"];
    for pdb in pdbs.iter().chain([&installer_pdb]) {
        std::fs::write(out.join(pdb), "pdb").expect("written");
    }
    assert!(run());
    assert!(out.join("blackops3patch.dll").exists());
    std::fs::write(out.join("dsound.dll"), "other").expect("written");
    assert!(!run());
    for gone in ["blackops3patch.dll", "dsound.dll"].iter().chain(&pdbs) {
        assert!(!out.join(gone).exists(), "{gone}");
    }
    assert!(
        out.join(installer_pdb).exists(),
        "the installer is still there"
    );
    assert!(!text.contains("rm -rf \"$dll_out"), "only remove_dlls may");
}
