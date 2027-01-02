// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeMap;

use super::*;

const RUST: &str = "pub fn guard(a: i32) -> bool {\n    a <= 4\n}\n\n\
#[cfg(test)]\nmod tests {\n    use super::*;\n\n\
    #[test]\n    fn rejects_oversized() {\n        assert!(!guard(5));\n    }\n\n\
    #[test]\n    #[ignore]\n    fn slow_one() {}\n\n\
    fn helper() {}\n\n\
    proptest::proptest! {\n        #[allow(unused)]\n        fn never_panics(a in 0i32..9) { let _ = guard(a); }\n    }\n}\n";

fn good_net() -> String {
    "[[protection]]\n\
     id = \"NET-001\"\n\
     title = \"Oversized value dropped\"\n\
     guards = \"an oversized value in a remote message\"\n\
     rust = [\"crates/x/src/guard.rs#guard\"]\n\
     tests = [\"crates/x/src/guard.rs#never_panics\"]\n\
     attack = \"crates/x/src/guard.rs#rejects_oversized\"\n\
     activity = \"startup\"\n"
        .to_owned()
}

struct Fixture {
    manifests: Vec<(String, String)>,
    ws: BTreeMap<String, String>,
}

impl Fixture {
    fn good() -> Self {
        let mut ws = BTreeMap::new();
        ws.insert("crates/x/src/guard.rs".to_owned(), RUST.to_owned());
        ws.insert(CHECKLIST_PATH.to_owned(), NEEDS_RS.to_owned());
        Self {
            manifests: vec![("net.toml".to_owned(), good_net())],
            ws,
        }
    }

    fn with_net(mut self, f: impl Fn(String) -> String) -> Self {
        let t = f(self.manifests[0].1.clone());
        self.manifests[0].1 = t;
        self
    }

    fn edited(self, from: &str, to: &str) -> Self {
        assert!(
            self.manifests[0].1.contains(from),
            "fixture drifted: {from}"
        );
        self.with_net(|t| t.replace(from, to))
    }

    fn run(&self) -> Outcome {
        let ws = |p: &str| self.ws.get(p).cloned();
        check(&self.manifests, &ws)
    }

    fn problems(&self) -> Vec<String> {
        self.run().problems
    }
}

fn has(problems: &[String], needle: &str) -> bool {
    problems.iter().any(|p| p.contains(needle))
}

#[test]
fn all_good_fixture_passes() {
    let o = Fixture::good().run();
    assert_eq!(o.problems, Vec::<String>::new());
    assert_eq!(o.entries.len(), 1);
}

#[test]
fn missing_rust_fn_and_missing_test_fn() {
    let f = Fixture::good().edited("guard.rs#guard\"", "guard.rs#helper\"");
    assert!(has(
        &f.problems(),
        "no `fn`, `const` or `static` helper in crates/x/src/guard.rs outside its tests"
    ));
    let f = Fixture::good().edited("guard.rs#guard\"", "guard.rs#gaurd\"");
    assert!(has(
        &f.problems(),
        "no `fn`, `const` or `static` gaurd in crates/x/src/guard.rs"
    ));
    let mut f = Fixture::good().edited("guard.rs#guard\"", "guard.rs#PATCHES\"");
    f.ws.get_mut("crates/x/src/guard.rs")
        .unwrap()
        .push_str("\npub static PATCHES: [u8; 1] = [0];\n");
    assert_eq!(f.problems(), Vec::<String>::new());
    let f = f.edited("#rejects_oversized", "#PATCHES");
    assert!(has(
        &f.problems(),
        "test `crates/x/src/guard.rs#PATCHES`: no `fn PATCHES`"
    ));
    let f = Fixture::good().edited("#rejects_oversized", "#rejects_oversize");
    assert!(has(
        &f.problems(),
        "test `crates/x/src/guard.rs#rejects_oversize`: no `fn rejects_oversize`"
    ));
    let f = Fixture::good().edited(
        "crates/x/src/guard.rs#rejects",
        "crates/y/src/guard.rs#rejects",
    );
    assert!(has(&f.problems(), "crates/y/src/guard.rs does not exist"));
}

#[test]
fn test_anchor_must_be_a_running_test() {
    let f = Fixture::good().edited("#rejects_oversized", "#helper");
    assert!(has(&f.problems(), "`fn helper` has no #[test] attribute"));
    let f = Fixture::good().edited("#rejects_oversized", "#slow_one");
    assert!(has(&f.problems(), "`fn slow_one` is #[ignore]d"));
    let f = Fixture::good().edited("#rejects_oversized", "#guard");
    assert!(has(&f.problems(), "`fn guard` has no #[test] attribute"));
    let mut f = Fixture::good();
    let lib = "#[cfg(windows)]\nmod guard;\n".to_owned();
    f.ws.insert("crates/x/src/lib.rs".to_owned(), lib);
    for t in ["rejects_oversized", "never_panics"] {
        let want = format!("guard.rs#{t}` only compiles on Windows");
        assert!(has(&f.problems(), &want), "{t}");
    }
}

#[test]
fn a_bad_test_is_reported_by_each_entry_and_its_parents_are_read_once() {
    let mut f = Fixture::good().with_net(|t| format!("{t}{}", t.replace("NET-001", "NET-002")));
    let lib = "#[cfg(windows)]\nmod guard;\n".to_owned();
    f.ws.insert("crates/x/src/lib.rs".to_owned(), lib);
    let reads = std::cell::Cell::new(0);
    let problems = check(&f.manifests, &|p: &str| {
        reads.set(reads.get() + usize::from(p == "crates/x/src/lib.rs"));
        f.ws.get(p).cloned()
    })
    .problems;
    for id in ["NET-001", "NET-002"] {
        for t in ["rejects_oversized", "never_panics"] {
            let want = format!("{id}: test `crates/x/src/guard.rs#{t}` only compiles on Windows");
            assert!(has(&problems, &want), "{want}: {problems:?}");
        }
    }
    assert_eq!(reads.get(), 1);
}

#[test]
fn duplicate_id_across_files() {
    let mut f = Fixture::good();
    f.manifests
        .push(("steam-hooks.toml".to_owned(), good_net()));
    let p = f.problems();
    assert!(
        has(
            &p,
            "protections/steam-hooks.toml: NET-001: duplicate id (also in protections/net.toml)"
        ),
        "{p:?}"
    );
}

#[test]
fn bad_ids() {
    for id in ["net-001", "NET-01", "NET001", "-001", "NET-00a", ""] {
        let f = Fixture::good().edited("\"NET-001\"", &format!("\"{id}\""));
        assert!(has(&f.problems(), "is not <AREA>-NNN"), "{id}");
    }
    assert!(is_entry_id("STEAM-HOOKS-012"));
    assert!(is_entry_id("EXC-1000"));
}

#[test]
fn an_entry_needs_a_test() {
    let f = Fixture::good().edited("tests = [\"crates/x/src/guard.rs#never_panics\"]\n", "");
    assert!(has(&f.problems(), "needs at least one test"));
}

#[test]
fn an_entry_names_its_attack_test_or_says_why_it_has_none() {
    const ATTACK: &str = "attack = \"crates/x/src/guard.rs#rejects_oversized\"\n";
    let with = |line: &str| {
        let problems = Fixture::good().edited(ATTACK, line).problems();
        assert!(problems.len() < 2, "{problems:?}");
        problems.concat()
    };
    assert_eq!(with(ATTACK), "");
    assert_eq!(with("no_attack = \"It takes no input\"\n"), "");
    assert!(with("").contains("needs attack"));
    assert!(with("no_attack = \" \"\n").contains("one non-empty line"));
    assert!(with("attack = \"crates/x/src/guard.rs#helper\"\n").contains("has no #[test]"));
    let twice = with("attack = \"crates/x/src/guard.rs#never_panics\"\n");
    assert!(twice.contains("is also in tests"), "{twice}");
    assert!(with(&format!("{ATTACK}no_attack = \"x\"\n")).contains("not both"));
}

#[test]
fn an_entry_like_another_takes_its_code_and_tests() {
    let entry = |id: &str, rest: &str| {
        format!(
            "\n[[protection]]\nid = \"{id}\"\ntitle = \"t\"\nguards = \"g\"\n{rest}\
             activity = \"startup\"\n"
        )
    };
    let run = |rest: &str| {
        let mut f = Fixture::good().with_net(|t| t + &entry("NET-002", rest));
        let needs = f.ws[CHECKLIST_PATH].replace(
            "    (\"NET-001\", &[Part::Conf]),\n",
            "    (\"NET-001\", &[Part::Conf]),\n    (\"NET-002\", &[Part::Conf]),\n",
        );
        f.ws.insert(CHECKLIST_PATH.to_owned(), needs);
        f.run()
    };
    let o = run("like = \"NET-001\"\n");
    assert_eq!(o.problems, Vec::<String>::new());
    let (model, same) = (&o.entries[0].entry, &o.entries[1].entry);
    assert_eq!((&same.rust, &same.tests), (&model.rust, &model.tests));
    assert_eq!(same.attack, model.attack);

    let o = run("like = \"NET-001\"\nno_attack = \"It takes no input\"\n");
    assert_eq!(o.problems, Vec::<String>::new());
    assert_eq!(o.entries[1].entry.attack, None, "its own answer wins");

    for (like, wrong) in [
        ("NET-009", "is not an entry"),
        ("NET-002", "is the entry itself"),
    ] {
        let o = run(&format!("like = \"{like}\"\n"));
        assert!(has(&o.problems, &format!("NET-002: like `{like}` {wrong}")));
    }
    let chained = Fixture::good().with_net(|t| {
        t + &entry("NET-002", "like = \"NET-001\"\n") + &entry("NET-003", "like = \"NET-002\"\n")
    });
    assert!(has(&chained.problems(), "like `NET-002` has `like` itself"));
}

#[test]
fn empty_text_and_missing_or_malformed_anchors_are_refused() {
    const RUST_ANCHOR: &str = "rust = [\"crates/x/src/guard.rs#guard\"]";
    let refused = |from: &str, to: &str, message: &str| {
        let f = Fixture::good().edited(from, to);
        assert!(has(&f.problems(), message), "{to}: {:?}", f.problems());
    };
    refused(RUST_ANCHOR, "rust = []", "needs at least one rust anchor");
    refused("\"Oversized value dropped\"", "\" \"", "title is empty");
    refused(
        "\"an oversized value in a remote message\"",
        "\" \"",
        "guards is empty",
    );
    for bad in [
        "x.rs",
        "../x.rs#f",
        "/x.rs#f",
        "x.txt#f",
        "x.rs#1f",
        "x.rs#",
    ] {
        refused(
            RUST_ANCHOR,
            &format!("rust = [\"{bad}\"]"),
            &format!("rust `{bad}` is not `<path>.rs#<fn>`"),
        );
        refused(
            "crates/x/src/guard.rs#rejects_oversized",
            bad,
            &format!("test `{bad}` is not `<path>.rs#<test_fn>`"),
        );
    }
}

#[test]
fn missing_required_field_and_unknown_field() {
    let f = Fixture::good().edited("guards = \"an oversized value in a remote message\"\n", "");
    assert!(
        has(&f.problems(), "missing field `guards`"),
        "{:?}",
        f.problems()
    );
    let f = Fixture::good().with_net(|t| t + "statsu = 1\n");
    assert!(
        has(&f.problems(), "unknown field `statsu`"),
        "{:?}",
        f.problems()
    );
    let f = Fixture::good()
        .with_net(|t| format!("{t}\n[[exempt]]\nold_symbol = \"hkUnlock\"\nreason = \"x\"\n"));
    assert!(
        has(&f.problems(), "unknown field `exempt`"),
        "{:?}",
        f.problems()
    );
}

#[test]
fn no_manifests_fails() {
    let mut f = Fixture::good();
    f.manifests.clear();
    assert!(has(&f.problems(), "no *.toml manifests"));
}

#[test]
fn run_mode_matches_exact_names_and_failures() {
    let out = "running 3 tests\n\
               test net::guard::tests::rejects_oversized ... ok\n\
               test net::guard::tests::rejects_oversized_more ... ok\n\
               test steam::tests::drops_bad ... FAILED\n\
               test other::slow ... ignored\n\
               test result: FAILED. 2 passed; 1 failed\n";
    let r = parse_test_output(out);
    let listed = |f: &str, n: &str| vec![(f.to_owned(), n.to_owned())];
    let guard = "crates/x/src/net/guard.rs";
    assert_eq!(
        run_problems(&listed(guard, "rejects_oversized"), &r),
        Vec::<String>::new()
    );
    assert!(run_problems(&listed(guard, "rejects_over"), &r)[0].contains("did not run"));
    assert!(
        run_problems(&listed("crates/x/src/steam/mod.rs", "drops_bad"), &r)[0].contains("FAILED")
    );
    assert!(run_problems(&listed("crates/x/src/other.rs", "slow"), &r)[0].contains("did not run"));
}

#[test]
fn run_mode_keys_results_by_the_cited_module() {
    let out = "test net::a::tests::check ... ok\n\
               test net::b::tests::check ... FAILED\n\
               test tests::top ... ok\n\
               test e2e_runs ... ok\n\
               test net::a::tests::props::nested ... ok\n";
    let r = parse_test_output(out);
    let listed = |f: &str, n: &str| vec![(f.to_owned(), n.to_owned())];
    assert!(run_problems(&listed("crates/x/src/net/a.rs", "check"), &r).is_empty());
    assert!(run_problems(&listed("crates/x/src/net/b.rs", "check"), &r)[0].contains("FAILED"));
    let third = run_problems(&listed("crates/x/src/net/c.rs", "check"), &r);
    assert!(third[0].contains("did not run"), "{third:?}");
    assert!(run_problems(&listed("crates/x/src/lib.rs", "top"), &r).is_empty());
    assert!(run_problems(&listed("crates/x/tests/e2e.rs", "e2e_runs"), &r).is_empty());
    assert!(run_problems(&listed("crates/x/src/net/a.rs", "nested"), &r).is_empty());
    let elsewhere = run_problems(&listed("crates/x/tests/other.rs", "check"), &r);
    assert!(elsewhere[0].contains("did not run"), "{elsewhere:?}");
    let root = run_problems(&listed("crates/x/src/lib.rs", "check"), &r);
    assert!(root[0].contains("did not run"), "{root:?}");

    assert_eq!(test_module("crates/x/src/a/b.rs"), "a::b");
    assert_eq!(test_module("crates/x/src/a/mod.rs"), "a");
    assert_eq!(test_module("crates/x/src/lib.rs"), "");
    assert_eq!(
        test_module("xtask/src/protections/tests.rs"),
        "protections::tests"
    );
    assert_eq!(test_module("crates/x/tests/e2e.rs"), "");
}

const NEW_ENTRY: &str = "\n[[protection]]\n\
     id = \"NET-034\"\n\
     title = \"Oversized value refused earlier\"\n\
     guards = \"an oversized value in a remote message\"\n\
     rust = [\"crates/x/src/guard.rs#guard\"]\n\
     tests = [\"crates/x/src/guard.rs#never_panics\"]\n\
     attack = \"crates/x/src/guard.rs#rejects_oversized\"\n\
     stage = \"stable\"\n\
     default_mode = \"enforce\"\n\
     lock = \"enforce\"\n\
     activity = \"startup\"\n";

const REG: &str = "\nswitches! {\n    \
     NET_034 = \"NET-034\", Stage::Stable, Mode::Enforce, Lock::Enforce, \"Large, or \\\"odd\\\" values\";\n}\n";

fn with_new() -> Fixture {
    let mut f = Fixture::good().with_net(|t| t + NEW_ENTRY);
    f.ws.insert(REGISTRY_PATH.to_owned(), REG.to_owned());
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        NEEDS_RS.replace(
            "    (\"NET-001\", &[Part::Conf]),\n",
            "    (\"NET-001\", &[Part::Conf]),\n    (\"NET-034\", &[Part::Conf]),\n",
        ),
    );
    f
}

fn edit_reg(mut f: Fixture, from: &str, to: &str) -> Fixture {
    let r = f.ws[REGISTRY_PATH].replace(from, to);
    f.ws.insert(REGISTRY_PATH.to_owned(), r);
    f
}

#[test]
fn new_entry_fixture_passes() {
    let o = with_new().run();
    assert_eq!(o.problems, Vec::<String>::new());
    assert_eq!(o.entries.len(), 2);
}

#[test]
fn beta_new_entry_passes_and_off_is_for_betas_only() {
    let beta = |mode: &str| {
        let f = with_new()
            .edited("stage = \"stable\"", "stage = \"beta\"")
            .edited(
                "default_mode = \"enforce\"",
                &format!("default_mode = \"{mode}\""),
            )
            .edited("lock = \"enforce\"", "lock = \"free\"");
        edit_reg(
            f,
            "Stage::Stable, Mode::Enforce, Lock::Enforce",
            &format!(
                "Stage::Beta, Mode::{}, Lock::Free",
                if mode == "off" { "Off" } else { "Observe" }
            ),
        )
    };
    assert_eq!(beta("observe").problems(), Vec::<String>::new());
    assert_eq!(beta("off").problems(), Vec::<String>::new());
    let stable_off = with_new().edited("default_mode = \"enforce\"", "default_mode = \"off\"");
    assert!(has(
        &stable_off.problems(),
        "default_mode off is only for a beta"
    ));
}

#[test]
fn a_switchable_entry_needs_every_switch_field() {
    let f = with_new().edited("stage = \"stable\"\n", "");
    assert!(has(&f.problems(), "a switchable entry needs stage"));
    let f = Fixture::good().with_net(|t| t + "lock = \"free\"\n");
    assert!(has(&f.problems(), "a switchable entry needs default_mode"));
    let f = with_new().edited("lock = \"enforce\"", "lock = \"sometimes\"");
    assert!(has(&f.problems(), "lock `sometimes` is not one of"));
}

#[test]
fn a_registry_row_needs_a_switchable_entry() {
    let mut f = Fixture::good();
    f.ws.insert(REGISTRY_PATH.to_owned(), REG.replace("NET-034", "NET-001"));
    assert!(has(
        &f.problems(),
        "NET-001: the manifest entry has no stage"
    ));
}

#[test]
fn summary_counts_each_area() {
    let e = |area: &str, id: &str, stage: Option<&str>| Located {
        area: area.to_owned(),
        entry: Entry {
            id: id.to_owned(),
            stage: stage.map(str::to_owned),
            ..Entry::default()
        },
    };
    let s = summary(&[
        e("net", "NET-001", None),
        e("net", "NET-002", Some("beta")),
        e("config", "CFG-001", Some("stable")),
    ]);
    let rows: Vec<Vec<&str>> = s
        .lines()
        .skip(1)
        .take(3)
        .map(|l| l.split_whitespace().collect())
        .collect();
    assert_eq!(rows[0], ["config", "0", "1", "0", "1"]);
    assert_eq!(rows[1], ["net", "1", "0", "1", "2"]);
    assert_eq!(rows[2], ["all", "1", "1", "1", "3"]);
}

#[test]
fn registry_must_match_stage_default_and_lock() {
    for (from, to, what) in [
        ("Stage::Stable", "Stage::Beta", "stage"),
        ("Mode::Enforce", "Mode::Observe", "default_mode"),
        ("Lock::Enforce", "Lock::Free", "lock"),
    ] {
        let p = edit_reg(with_new(), from, to).problems();
        assert!(has(&p, &format!("registry {what}")), "{what}: {p:?}");
    }
}

#[test]
fn registry_and_manifest_must_pair_up() {
    let p = edit_reg(with_new(), "NET-034\", Stage", "NET-099\", Stage").problems();
    assert!(
        has(&p, "NET-099: registry line has no manifest entry"),
        "{p:?}"
    );
    assert!(has(&p, "NET-034: no `switches!` row"), "{p:?}");
    let row = REG.lines().nth(2).unwrap_or("");
    let p = edit_reg(with_new(), row, &format!("{row}\n{row}")).problems();
    assert!(has(&p, "NET-034: more than one `switches!` row"), "{p:?}");
}

#[test]
fn todo_in_title_or_guards_is_an_error() {
    let f = with_new().edited("Oversized value refused earlier", "Oversized TODO");
    assert!(has(&f.problems(), "title contains TODO"));
    let f = with_new().edited("an oversized value in a remote", "TODO in a remote");
    assert!(has(&f.problems(), "guards contains TODO"));
}

#[test]
fn summary_lists_the_switches() {
    let o = with_new().run();
    let s = summary(&o.entries);
    let row = s
        .lines()
        .find(|l| l.contains("NET-034"))
        .map(|l| l.split_whitespace().take(4).collect::<Vec<_>>());
    assert_eq!(row, Some(vec!["NET-034", "stable", "enforce", "enforce"]));
}

/// A switch on a wrapped row whose passes and blocks are counted.
fn counted_switch() -> Fixture {
    let wrapped = "\nswitches! {\n    NET_034 = \"NET-034\", Stage::Stable,\n        \
        Mode::Enforce, Lock::Enforce, activity,\n        \"Odd values\";\n}\n";
    let mut f = edit_reg(with_new(), REG, wrapped)
        .with_net(|t| t.replace("activity = \"startup\"", "activity = \"summary\""));
    f.ws.insert(ACTIVITY_PATH.to_owned(), act_plus("NET_034", "NET-034"));
    f
}

#[test]
fn a_row_is_named_after_its_id() {
    let p = edit_reg(counted_switch(), "NET_034 =", "NET_035 =").problems();
    assert_eq!(p, ["registry.rs: `NET_035` holds NET-034"]);
    let mut f = counted_switch();
    let swapped = ACT
        .replace("NET_001 =", "NET_034 =")
        .replace(";\n}", ";\n    NET_001 = \"NET-034\", Gate, no_class;\n}");
    f.ws.insert(ACTIVITY_PATH.to_owned(), swapped);
    assert_eq!(
        f.problems(),
        [
            "activity.rs: `NET_034` holds NET-001",
            "activity.rs: `NET_001` holds NET-034"
        ]
    );
}

#[test]
fn registry_rows_parse_and_malformed_or_stray_switches_are_reported() {
    let f = counted_switch();
    assert_eq!(f.problems(), Vec::<String>::new());
    let p = edit_reg(f, " activity,", "").problems();
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(
        has(&p, "registry.rs: NET-034: the `activity` flag"),
        "{p:?}"
    );
    let p = edit_reg(with_new(), "Lock::Enforce,", "Lock::Enforce, activity,").problems();
    assert_eq!(p.len(), 1, "{p:?}");
    assert!(
        has(&p, "registry.rs: NET-034: the `activity` flag"),
        "{p:?}"
    );
    for bad in [
        "A = \"NET-001\", Stage::Beta, \"x\";",
        "A = \"NET-001\", Stage::Betta, Mode::Off, Lock::Free, \"x\";",
        "A = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free, active, \"x\";",
        "A \"NET-001\", Stage::Beta, Mode::Off, Lock::Free, \"x\";",
        "A = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free, activity;",
        "A = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free;",
        "A = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free \"x\";",
    ] {
        let (lines, p) = parse_registry(&format!("\nswitches! {{\n{bad}\n}}\n"));
        assert!(lines.is_empty());
        assert!(p.iter().any(|m| m.contains("known variants")), "{p:?}");
    }
    let (_, p) = parse_registry("\nswitches! {\n");
    assert!(p.iter().any(|m| m.contains("never closed")), "{p:?}");
    let (_, p) =
        parse_registry("pub static A: Switch =\n    Switch::new(\n        \"NET-001\");\n");
    assert!(p.iter().any(|m| m.contains("outside `switches!`")), "{p:?}");
}

#[test]
fn registry_comments_neither_count_nor_end_the_list() {
    let text = "// switches! { is below }\nswitches! {\n    \
        // OLD = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free;\n    \
        /* OLD2 = \"NET-002\", Stage::Beta, Mode::Off, Lock::Free; } */\n    \
        NET_034 = \"NET-034\", Stage::Stable, Mode::Enforce, Lock::Enforce, \"a, b\"; // }\n    \
        NET_035 = \"NET-035\", Stage::Beta, Mode::Off, Lock::Free, \"the \\\"c\\\"\";\n}\n";
    let (lines, p) = parse_registry(text);
    assert_eq!(p, Vec::<String>::new());
    assert_eq!(
        lines.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        ["NET-034", "NET-035"]
    );
}

#[test]
fn a_comment_marker_inside_a_string_hides_nothing() {
    let (lines, p) = parse_registry(
        "const A: &str = \"/* //\";\nswitches! {\n    \
         NET_034 = \"NET-034\", Stage::Stable, Mode::Enforce, Lock::Enforce, \"x\";\n}\n",
    );
    assert_eq!((lines.len(), p), (1, Vec::new()));
    let marked = format!("const A: &str = \"/* //\";\n{ACT}");
    assert_eq!(
        activity_ids(&marked),
        [("NET_001".to_owned(), "NET-001".to_owned())]
    );
    let marked = format!("const A: &str = \"/* //\";\n{NEEDS_RS}");
    assert_eq!(parse_needs(&marked), Some(vec!["NET-001".to_owned()]));
}

#[test]
fn every_switch_of_the_real_registry_is_read() {
    let real = include_str!("../../../crates/blackops3patch/src/protections/registry.rs");
    let (lines, p) = parse_registry(real);
    assert_eq!(p, Vec::<String>::new());
    assert_eq!(lines.len(), real.matches(", Lock::").count());
}

#[test]
fn stage_and_mode_typos_are_rejected_in_manifest_and_registry() {
    let f = with_new().edited("stage = \"stable\"", "stage = \"stabel\"");
    assert!(has(&f.problems(), "stage `stabel` is not one of"));
    let f = with_new().edited("default_mode = \"enforce\"", "default_mode = \"enforse\"");
    assert!(has(&f.problems(), "default_mode `enforse` is not one of"));
    let p = edit_reg(with_new(), "Stage::Stable", "Stage::Betaa").problems();
    assert!(has(&p, "known variants"), "{p:?}");
}

const ACT: &str = "\nrecords! {\n    NET_001 = \"NET-001\", Gate,\n        no_class;\n}\n\n\
     #[cfg(test)]\nmod tests {\n    fn rec() {\n        \
     let _ = Activity::new(\"TST-001\", ActKind::Gate, names);\n    }\n}\n";

fn with_activity(class: &str, act: Option<&str>) -> Fixture {
    let mut f =
        Fixture::good().edited("activity = \"startup\"", &format!("activity = \"{class}\""));
    if let Some(a) = act {
        f.ws.insert(ACTIVITY_PATH.to_owned(), a.to_owned());
    }
    f
}

fn act_plus(name: &str, id: &str) -> String {
    ACT.replace(
        ";\n}",
        &format!(";\n    {name} = \"{id}\", Gate, a::<b::C>, blocks D;\n}}"),
    )
}

#[test]
fn activity_ids_reads_every_live_record() {
    let text = "\nrecords! {\n    NET_003 = \"NET-003\", Drop, no_class;\n    \
                // OLD = \"NET-002\", Drop, no_class;\n    \
                CFG_011 = \"CFG-011\", Gate,\n        no_class;\n}\n\
                #[cfg(test)]\nmod tests {\n    records! {\n    TST_001 = \"TST-001\", Gate, no_class;\n}\n}\n";
    assert_eq!(
        activity_ids(text),
        [("NET_003", "NET-003"), ("CFG_011", "CFG-011")]
            .map(|(n, id)| (n.to_owned(), id.to_owned()))
    );
}

#[test]
fn every_record_of_the_real_table_is_read() {
    let real = include_str!("../../../crates/blackops3patch/src/protections/activity.rs");
    let (records, p) = parse_activity(real);
    assert_eq!(p, Vec::<String>::new());
    let (_, table) = real.split_once("\nrecords! {").unwrap();
    let (table, _) = table.split_once("\n}").unwrap();
    assert_eq!(records.len(), table.matches(" = \"").count());
    assert!(records.len() > 100, "{}", records.len());
}

#[test]
fn a_malformed_or_stray_activity_record_is_reported() {
    for bad in [
        "NET_001 \"NET-001\", Gate, no_class;",
        "NET_001 = NET_001, Gate, no_class;",
        "NET_001 = \"NET-001\";",
    ] {
        let (records, p) = parse_activity(&format!("\nrecords! {{\n{bad}\n}}\n"));
        assert!(records.is_empty(), "{bad}");
        assert!(p.iter().any(|m| m.contains("is not `NAME")), "{p:?}");
    }
    let (_, p) = parse_activity("\nrecords! {\n");
    assert!(p.iter().any(|m| m.contains("never closed")), "{p:?}");
    let stray = "pub static NET_002: Activity =\n    Activity::new(\n        \"NET-002\", k, c);\n";
    let p = with_activity("summary", Some(&format!("{stray}{ACT}"))).problems();
    assert_eq!(p, ["activity.rs: a `Activity::new(` outside `records!`"]);
}

#[test]
fn summary_or_each_with_a_listed_record_passes() {
    for class in ["summary", "each"] {
        assert_eq!(
            with_activity(class, Some(ACT)).problems(),
            Vec::<String>::new(),
            "{class}"
        );
    }
}

#[test]
fn active_entry_without_activity_is_a_problem() {
    let f = Fixture::good().edited("activity = \"startup\"\n", "");
    let p = f.problems();
    assert!(has(&p, "NET-001: activity is missing"), "{p:?}");
    let p = with_activity("sometimes", None).problems();
    assert!(
        has(&p, "NET-001: activity `sometimes` is not one of"),
        "{p:?}"
    );
}

#[test]
fn none_without_reason_is_a_problem() {
    let p = with_activity("none", None).problems();
    assert!(
        has(
            &p,
            "NET-001: activity none needs a non-empty activity_reason"
        ),
        "{p:?}"
    );
    let f = with_activity("none", None)
        .with_net(|t| t + "activity_reason = \"a type-level guarantee\"\n");
    assert_eq!(f.problems(), Vec::<String>::new());
    for bad in ["a\\nb", "a\\rb", "a\\r\\nb"] {
        let f =
            with_activity("none", None).with_net(|t| t + &format!("activity_reason = \"{bad}\"\n"));
        assert!(
            has(&f.problems(), "NET-001: activity_reason is one line"),
            "{bad}: {:?}",
            f.problems()
        );
    }
    let f = Fixture::good().with_net(|t| t + "activity_reason = \"x\"\n");
    assert!(
        has(
            &f.problems(),
            "NET-001: activity_reason is only for activity none"
        ),
        "{:?}",
        f.problems()
    );
}

#[test]
fn summary_or_each_without_record_is_a_problem() {
    for act in [None, Some(ACT.replace("\"NET-001\"", "\"NET-002\""))] {
        let p = with_activity("summary", act.as_deref()).problems();
        assert!(
            has(
                &p,
                "activity.rs: NET-001: activity summary but no `records!` row"
            ),
            "{p:?}"
        );
    }
}

#[test]
fn record_for_unknown_or_startup_id_is_a_problem() {
    let p = with_activity("startup", Some(ACT)).problems();
    assert!(
        has(
            &p,
            "activity.rs: NET-001: record for an entry whose activity is startup"
        ),
        "{p:?}"
    );
    let p = with_activity("summary", Some(&act_plus("NET_099", "NET-099"))).problems();
    assert!(
        has(&p, "activity.rs: NET-099: record has no manifest entry"),
        "{p:?}"
    );
    let p = with_activity("summary", Some(&act_plus("NET_001", "NET-001"))).problems();
    assert!(
        has(&p, "activity.rs: NET-001: more than one `records!` row"),
        "{p:?}"
    );
}

const NEEDS_RS: &str = "pub static NEEDS: &[(&str, &[Part])] = &[\n    \
     (\"NET-001\", &[Part::Conf]),\n];\n\n\
     #[cfg(test)]\nmod tests {\n    const ROWS: &[(&str, &[Part])] = &[(\"TST-001\", &[Part::Conf])];\n}\n";

#[test]
fn active_id_without_checklist_row_is_a_problem() {
    let mut f = Fixture::good();
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        NEEDS_RS.replace("\"NET-001\"", "\"NET-002\""),
    );
    let p = f.problems();
    assert!(has(&p, "checklist.rs: NET-001: no row in NEEDS"), "{p:?}");
    assert!(
        has(&p, "checklist.rs: NET-002: row has no manifest entry"),
        "{p:?}"
    );
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        NEEDS_RS.replace(
            "(\"NET-001\", &[Part::Conf])",
            "(\n        \"NET-001\",\n        &[Part::Conf],\n    )",
        ),
    );
    assert_eq!(f.problems(), Vec::<String>::new());
    f.ws.remove(CHECKLIST_PATH);
    assert!(has(&f.problems(), "checklist.rs: NET-001: no row in NEEDS"));
}

#[test]
fn a_tuple_outside_the_needs_table_is_not_a_row() {
    let elsewhere = "fn f() { note(\"NET-001\", 1); }\n\
                     static OTHER: &[(&str, u8)] = &[(\"NET-001\", 1)];\n";
    let mut f = Fixture::good();
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        format!("{elsewhere}{NEEDS_RS}{elsewhere}"),
    );
    assert_eq!(f.problems(), Vec::<String>::new());
    let without_row = NEEDS_RS.replace("    (\"NET-001\", &[Part::Conf]),\n", "");
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        format!("{elsewhere}{without_row}{elsewhere}"),
    );
    assert_eq!(f.problems(), ["checklist.rs: NET-001: no row in NEEDS"]);
    f.ws.insert(CHECKLIST_PATH.to_owned(), elsewhere.to_owned());
    assert!(has(&f.problems(), "checklist.rs: no `static NEEDS"));
}

#[test]
fn a_repeated_checklist_row_is_a_problem() {
    let mut f = Fixture::good();
    f.ws.insert(
        CHECKLIST_PATH.to_owned(),
        NEEDS_RS.replace(
            "    (\"NET-001\", &[Part::Conf]),\n",
            "    (\"NET-001\", &[Part::Conf]),\n    (\"NET-001\", &[Part::Conf]),\n",
        ),
    );
    let p = f.problems();
    assert!(has(&p, "checklist.rs: NET-001: more than one row"), "{p:?}");
}

#[test]
fn manifest_prose_follows_the_comment_rule() {
    let f = Fixture::good().edited(
        "title = \"Oversized value dropped\"",
        "title = \"Oversized value dropped at 0x1D1C594\"",
    );
    let p = f.problems();
    assert!(has(&p, "NET-001: title contains a game address"), "{p:?}");

    let f = Fixture::good().edited(
        "guards = \"an oversized value in a remote message\"",
        "guards = \"the C++ read it directly in September\"",
    );
    let p = f.problems();
    assert!(
        has(
            &p,
            "guards contains a note about the old code, a build-history word"
        ),
        "{p:?}"
    );

    let f = Fixture::good().with_net(|t| format!("# kept from ../patch/Hooks\n{t}"));
    assert!(has(
        &f.problems(),
        "protections/net.toml:1: comment contains"
    ));
    let f = Fixture::good().edited(
        "activity = \"startup\"",
        "activity = \"startup\" # see docs/x",
    );
    assert!(has(
        &f.problems(),
        "protections/net.toml:8: comment contains"
    ));
}

#[test]
fn test_lookup_ignores_strings_and_comments() {
    let src = "const S: &str = \"fn probe\";\n// fn probe\n#[test]\nfn probe() {}\n";
    let test = |text: &str, name: &str| test_fn(&Source::new(text.to_owned()), name);
    assert_eq!(find_fn(&Source::new(src.to_owned()).code, "probe"), Some(3));
    assert!(test(src, "probe").is_ok());
    let braces =
        "proptest! {\n    fn a(x in 0u8..) { let _ = \"}\"; }\n    fn b(x in 0u8..) {}\n}\n";
    assert!(
        test(braces, "b").is_ok(),
        "a string brace must not close the block"
    );
    let outside = "fn helper() { let _ = \"{\"; }\nproptest! {}\nfn c() {}\n";
    assert!(test(outside, "c").is_err());
}

#[test]
fn a_label_repeats_its_manifest_entry_in_a_listed_file() {
    let two = |t: String| format!("{t}{}", t.replace("NET-001", "NET-003"));
    let entries = Fixture::good().with_net(two).run().entries;
    let found = |rel: &str, label: &str| {
        let src = format!("fn f() {{\n    {label}\n    g();\n}}\n");
        label_problems(&entries, &[(rel.to_owned(), src)])
    };
    let listed = "crates/x/src/guard.rs";
    for ok in [
        "// NET-001: Oversized value dropped.",
        "// NET-001: an oversized value in a remote message",
        "// NET-001 to NET-001: Any text.",
        "h(\"// NET-999: a label in a string\");",
        "// A note about NET-999.",
    ] {
        assert_eq!(found(listed, ok), Vec::<String>::new(), "{ok}");
    }
    for (rel, bad, want) in [
        (
            listed,
            "// NET-001: Oversized value kept.",
            "neither the title nor the guards",
        ),
        (
            listed,
            "// NET-002: Oversized value dropped.",
            "no manifest entry has this id",
        ),
        (
            listed,
            "// NET-001 to NET-002: Any text.",
            "no manifest entry has this id",
        ),
        (
            listed,
            "// NET-001 to NET-003: Any text.",
            "no manifest entry has this id",
        ),
        (
            listed,
            "// NET-003 to NET-001: Any text.",
            "not a range within one area",
        ),
        (
            listed,
            "// NET-001 to EXC-001: Any text.",
            "not a range within one area",
        ),
        (
            "crates/x/src/other.rs",
            "// NET-001 to NET-001: Any text.",
            "does not list this file",
        ),
        (
            "crates/x/src/other.rs",
            "// NET-001: Oversized value dropped.",
            "does not list this file",
        ),
    ] {
        let p = found(rel, bad);
        assert_eq!(p.len(), 1, "{bad}: {p:?}");
        assert!(p[0].starts_with(&format!("{rel}:2: label NET-00")), "{p:?}");
        assert!(has(&p, want), "{p:?}");
    }
}

#[test]
fn every_label_in_the_sources_matches_its_manifest_entry() {
    let ws = crate::Workspace::locate().unwrap();
    let problems = ws.check_manifests().unwrap().problems;
    let labels: Vec<_> = problems.iter().filter(|p| p.contains(": label ")).collect();
    assert!(labels.is_empty(), "{labels:#?}");
}

#[test]
fn a_manifest_holds_no_comment_but_the_header() {
    let header = "# SPDX-License-Identifier: AGPL-3.0-or-later\n# Copyright (C) 2026 The BlackOps3Patch Authors\n\n";
    let f = Fixture::good().with_net(|t| format!("{header}{t}"));
    assert_eq!(f.problems(), Vec::<String>::new());
    let f = Fixture::good().with_net(|t| format!("{header}# The network entries.\n{t}"));
    let p = f.problems();
    assert!(
        has(
            &p,
            "protections/net.toml:4: comment is not the licence header"
        ),
        "{p:?}"
    );
}
