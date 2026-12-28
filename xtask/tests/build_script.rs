// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![cfg(unix)]
#![allow(clippy::expect_used, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("build")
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
        "BLACKOPS3PATCH_BUILD_ID",
        "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER",
        "CC_x86_64_pc_windows_gnu",
        "AR_x86_64_pc_windows_gnu",
    ] {
        c.env_remove(v);
    }
    c
}

fn run(args: &[&str], ci: Option<&str>) -> Output {
    let mut c = clean_cmd(args);
    if let Some(ci) = ci {
        c.env("CI", ci);
    }
    c.output().expect("bash runs")
}

fn plan_with(args: &[&str], ci: Option<&str>) -> Vec<String> {
    let mut all = args.to_vec();
    all.push("--print-plan");
    let out = run(&all, ci);
    assert!(
        out.status.success(),
        "{all:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .expect("utf-8 plan")
        .lines()
        .map(str::to_owned)
        .collect()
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
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    std::fs::read_to_string(root.join(path)).expect("readable")
}

fn refused(args: &[&str]) -> String {
    let mut all = args.to_vec();
    all.push("--print-plan");
    let out = run(&all, None);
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

#[cfg(target_os = "linux")]
fn native_without_webkit(args: &[&str]) -> String {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!(
        "blackops3patch-build-stubs-{}-{}",
        std::process::id(),
        args.join("")
    ));
    std::fs::create_dir_all(&dir).expect("stub dir");
    for (tool, code) in [
        ("cargo", 0),
        ("bun", 0),
        ("cargo-xwin", 0),
        ("clang-cl", 0),
        ("lld-link", 0),
        ("llvm-lib", 0),
        ("llvm-rc", 0),
        ("pkg-config", 1),
    ] {
        let p = dir.join(tool);
        std::fs::write(&p, format!("#!/bin/sh\nexit {code}\n")).expect("stub");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let mut c = clean_cmd(&[&["--native"][..], args].concat());
    let path = format!("{}:/usr/bin:/bin", dir.display());
    let out = c.env("PATH", path).output().expect("bash runs");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !out.status.success(),
        "{args:?} should stop at the WebKitGTK check"
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[cfg(target_os = "linux")]
#[test]
fn missing_webkit_names_only_flags_the_user_typed() {
    let bare = native_without_webkit(&[]);
    assert!(bare.contains("WebKitGTK 4.1 development files"), "{bare}");
    assert!(
        bare.contains("a bare ./build implies --installer"),
        "{bare}"
    );
    assert!(!bare.contains("leave out --installer"), "{bare}");

    let all = native_without_webkit(&["--all"]);
    assert!(all.contains("--all includes --installer"), "{all}");

    let flag = native_without_webkit(&["--installer"]);
    assert!(flag.contains("leave out --installer"), "{flag}");
    assert!(!flag.contains("implies"), "{flag}");
    let both = native_without_webkit(&["--all", "--installer"]);
    assert!(both.contains("leave out --installer"), "{both}");
}

#[test]
fn preflight_asks_for_exactly_the_tools_the_selected_steps_use() {
    let needs = |args: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = value(&plan(args), "needs")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        v.dedup();
        v
    };
    let mingw = "x86_64-w64-mingw32-gcc-posix";
    let msvc = ["cargo-xwin", "clang-cl", "lld-link", "llvm-lib"];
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
    c.arg(dir.join("build")).args(["--dll", "--print-plan"]);
    c.env_remove("BLACKOPS3PATCH_BUILD_ID");
    if let Some(id) = given {
        c.env("BLACKOPS3PATCH_BUILD_ID", id);
    }
    let out = c.output().expect("bash runs");
    assert!(out.status.success());
    let plan: Vec<String> = String::from_utf8(out.stdout)
        .expect("utf-8 plan")
        .lines()
        .map(str::to_owned)
        .collect();
    value(&plan, "build_id")
        .expect("build_id in the plan")
        .to_owned()
}

/// False only in the build container, which has no git.
fn git_init(dir: &Path) -> bool {
    match git_in(dir, &["init", "-q"]) {
        Ok(out) => assert!(out.status.success(), "git init"),
        Err(e) => {
            let container = std::env::var_os("BLACKOPS3PATCH_IN_CONTAINER").is_some();
            assert!(container, "git: {e}");
            eprintln!("skipped: no git in the build container");
            let _ = std::fs::remove_dir_all(dir);
            return false;
        }
    }
    true
}

#[test]
fn the_build_id_is_the_commit_dirty_or_unknown() {
    let dir = std::env::temp_dir().join(format!("blackops3patch-build-id-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let nested = dir.join("unpacked");
    std::fs::create_dir_all(&nested).expect("scratch dir");
    assert_eq!(build_id_in(&dir, None), "unknown", "no repository");
    assert_eq!(build_id_in(&dir, Some("0123456789ab")), "0123456789ab");

    let git = |args: &[&str]| git_in(&dir, args);
    if !git_init(&dir) {
        return;
    }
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
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_build_id_test_ignores_the_callers_repository() {
    let dir = std::env::temp_dir().join(format!("blackops3patch-git-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let git = |args: &[&str]| git_in(&dir, args);
    if !git_init(&dir) {
        return;
    }
    let commit = git(&["commit", "-qm", "x", "--allow-empty"]).expect("git runs");
    assert!(commit.status.success());
    let out = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", "the_build_id_is_the_commit_dirty_or_unknown"])
        .env("GIT_DIR", dir.join(".git"))
        .output()
        .expect("the test runs");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn help_lists_every_option() {
    let help = run(&["--help"], None);
    assert!(help.status.success());
    assert_eq!(run(&["-h"], None).stdout, help.stdout);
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
fn the_plan_names_the_update_repo_only_when_set() {
    let forwarded = |repo: Option<&str>| {
        let mut c = clean_cmd(&["--installer", "--print-plan"]);
        if let Some(r) = repo {
            c.env("BLACKOPS3PATCH_UPDATE_REPO", r);
        }
        let out = c.output().expect("bash runs");
        assert!(out.status.success());
        let text = String::from_utf8(out.stdout).expect("utf-8 plan");
        text.lines()
            .find_map(|l| l.strip_prefix("update_repo="))
            .map(str::to_owned)
    };
    assert_eq!(forwarded(None), None);
    assert_eq!(forwarded(Some("")), None);
    assert_eq!(
        forwarded(Some("owner/name")).as_deref(),
        Some("-e BLACKOPS3PATCH_UPDATE_REPO=owner/name")
    );
}

fn container_calls(repo: Option<&str>, args: &[&str], ci: bool) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!(
        "blackops3patch-container-{}-{}-{}-{ci}",
        std::process::id(),
        repo.is_some(),
        args.concat()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("scratch dir");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..");
    let copied = Command::new("cp")
        .arg("-R")
        .args(["build", "docker", "rust-toolchain.toml"].map(|f| root.join(f)))
        .arg(&dir)
        .status()
        .expect("cp runs");
    assert!(copied.success());
    let docker = bin.join("docker");
    let stub = "#!/bin/sh\necho \"$*\" >> \"$0.log\"\n[ \"$1 $2\" = \"volume ls\" ] && echo old-volume\n\
        [ \"$1\" != image ] && [ \"$1 $2\" != \"volume inspect\" ]\n";
    std::fs::write(&docker, stub).expect("stub");
    std::fs::set_permissions(&docker, std::fs::Permissions::from_mode(0o755)).expect("chmod");

    let path = std::env::var("PATH").expect("PATH");
    let mut c = clean_cmd_of(&dir.join("build"), args);
    c.env("PATH", format!("{}:{path}", bin.display()))
        .env("BLACKOPS3PATCH_BUILD_ID", "0123456789ab");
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
    let _ = std::fs::remove_dir_all(&dir);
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
fn clean_removes_the_build_volumes() {
    let calls = container_calls(None, &["--clean"], false);
    assert!(
        calls.contains(&"volume rm old-volume".to_owned()),
        "{calls:#?}"
    );
}

#[test]
fn dlls_that_are_not_the_embedded_ones_never_stay_in_out() {
    let text = repo_file("build");
    let start = text.find("check_dlls() {").expect("the check");
    let body = &text[start..];
    let body = &body[..body.find("\n}\n").expect("its end") + 3];
    let dir = std::env::temp_dir().join(format!("blackops3patch-dlls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = dir.join("installer/core/assets");
    let out = dir.join("out");
    for d in [&assets, &out.join("symbols")] {
        std::fs::create_dir_all(d).expect("scratch dir");
    }
    let run = || {
        let head = format!(
            "die() {{ exit 1; }}; root='{0}'; dll_out='{0}/out'\n",
            dir.display()
        );
        let call = format!("{head}{body}check_dlls");
        let status = Command::new("bash").args(["-euc", &call]).status();
        status.expect("bash runs").success()
    };
    for d in [&assets, &out] {
        std::fs::write(d.join("blackops3patch.dll"), "one").expect("written");
        std::fs::write(d.join("dsound.dll"), "two").expect("written");
    }
    assert!(run());
    assert!(out.join("blackops3patch.dll").exists());
    std::fs::write(out.join("dsound.dll"), "other").expect("written");
    assert!(!run());
    for gone in ["blackops3patch.dll", "dsound.dll", "symbols"] {
        assert!(!out.join(gone).exists(), "{gone}");
    }
    std::fs::remove_dir_all(&dir).expect("removed");
}
