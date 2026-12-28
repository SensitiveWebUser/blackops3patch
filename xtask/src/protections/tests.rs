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
     tests = [\"crates/x/src/guard.rs#rejects_oversized\", \"crates/x/src/guard.rs#never_panics\"]\n\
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
    let f = Fixture::good().with_net(|t| t.replace("guard.rs#guard\"", "guard.rs#gaurd\""));
    assert!(has(
        &f.problems(),
        "no `fn`, `const` or `static` gaurd in crates/x/src/guard.rs"
    ));
    let mut f = Fixture::good().with_net(|t| t.replace("guard.rs#guard\"", "guard.rs#PATCHES\""));
    f.ws.get_mut("crates/x/src/guard.rs")
        .unwrap()
        .push_str("\npub static PATCHES: [u8; 1] = [0];\n");
    assert_eq!(f.problems(), Vec::<String>::new());
    let f = f.with_net(|t| t.replace("#rejects_oversized", "#PATCHES"));
    assert!(has(
        &f.problems(),
        "test `crates/x/src/guard.rs#PATCHES`: no `fn PATCHES`"
    ));
    let f = Fixture::good().with_net(|t| t.replace("#rejects_oversized", "#rejects_oversize"));
    assert!(has(
        &f.problems(),
        "test `crates/x/src/guard.rs#rejects_oversize`: no `fn rejects_oversize`"
    ));
    let f = Fixture::good().with_net(|t| {
        t.replace(
            "crates/x/src/guard.rs#rejects",
            "crates/y/src/guard.rs#rejects",
        )
    });
    assert!(has(&f.problems(), "crates/y/src/guard.rs does not exist"));
}

#[test]
fn test_anchor_must_be_a_running_test() {
    let f = Fixture::good().with_net(|t| t.replace("#rejects_oversized", "#helper"));
    assert!(has(&f.problems(), "`fn helper` has no #[test] attribute"));
    let f = Fixture::good().with_net(|t| t.replace("#rejects_oversized", "#slow_one"));
    assert!(has(&f.problems(), "`fn slow_one` is #[ignore]d"));
    let f = Fixture::good().with_net(|t| t.replace("#rejects_oversized", "#guard"));
    assert!(has(&f.problems(), "`fn guard` has no #[test] attribute"));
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
        let f = Fixture::good().with_net(|t| t.replace("\"NET-001\"", &format!("\"{id}\"")));
        assert!(has(&f.problems(), "is not <AREA>-NNN"), "{id}");
    }
    assert!(is_entry_id("STEAM-HOOKS-012"));
    assert!(is_entry_id("EXC-1000"));
}

#[test]
fn an_entry_needs_a_test() {
    let f = Fixture::good().with_net(|t| {
        t.replace("tests = [\"crates/x/src/guard.rs#rejects_oversized\", \"crates/x/src/guard.rs#never_panics\"]\n", "")
    });
    assert!(has(&f.problems(), "needs at least one test"));
}

#[test]
fn an_entry_names_its_attack_test_or_says_why_it_has_none() {
    const ATTACK: &str = "attack = \"crates/x/src/guard.rs#rejects_oversized\"\n";
    let with = |line: &str| {
        let problems = Fixture::good()
            .with_net(|t| {
                assert!(t.contains(ATTACK), "fixture drifted");
                t.replace(ATTACK, line)
            })
            .problems();
        assert!(problems.len() < 2, "{problems:?}");
        problems.concat()
    };
    assert_eq!(with(ATTACK), "");
    assert_eq!(with("no_attack = \"It takes no input\"\n"), "");
    assert!(with("").contains("needs attack"));
    assert!(with("no_attack = \" \"\n").contains("one non-empty line"));
    assert!(with("attack = \"crates/x/src/guard.rs#helper\"\n").contains("is not in tests"));
    assert!(with(&format!("{ATTACK}no_attack = \"x\"\n")).contains("not both"));
}

#[test]
fn empty_text_and_missing_or_malformed_anchors_are_refused() {
    const RUST_ANCHOR: &str = "rust = [\"crates/x/src/guard.rs#guard\"]";
    let refused = |from: &str, to: &str, message: &str| {
        let f = Fixture::good().with_net(|t| t.replace(from, to));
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
    let f = Fixture::good()
        .with_net(|t| t.replace("guards = \"an oversized value in a remote message\"\n", ""));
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
     tests = [\"crates/x/src/guard.rs#rejects_oversized\"]\n\
     attack = \"crates/x/src/guard.rs#rejects_oversized\"\n\
     stage = \"stable\"\n\
     default_mode = \"enforce\"\n\
     lock = \"enforce\"\n\
     activity = \"startup\"\n";

const REG: &str = "\nswitches! {\n    \
     NET_034 = \"NET-034\", Stage::Stable, Mode::Enforce, Lock::Enforce;\n}\n";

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

fn edit_new(f: Fixture, from: &str, to: &str) -> Fixture {
    assert!(NEW_ENTRY.contains(from), "fixture drifted: {from}");
    f.with_net(|t| t.replace(from, to))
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
        let f = edit_new(with_new(), "stage = \"stable\"", "stage = \"beta\"");
        let f = edit_new(
            f,
            "default_mode = \"enforce\"",
            &format!("default_mode = \"{mode}\""),
        );
        let f = edit_new(f, "lock = \"enforce\"", "lock = \"free\"");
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
    let stable_off = edit_new(
        with_new(),
        "default_mode = \"enforce\"",
        "default_mode = \"off\"",
    );
    assert!(has(
        &stable_off.problems(),
        "default_mode off is only for a beta"
    ));
}

#[test]
fn a_switchable_entry_needs_a_test_and_every_switch_field() {
    let f = edit_new(
        with_new(),
        "tests = [\"crates/x/src/guard.rs#rejects_oversized\"]\n",
        "",
    );
    assert!(has(&f.problems(), "needs at least one test"));
    let f = edit_new(with_new(), "stage = \"stable\"\n", "");
    assert!(has(&f.problems(), "a switchable entry needs stage"));
    let f = Fixture::good().with_net(|t| t + "lock = \"free\"\n");
    assert!(has(&f.problems(), "a switchable entry needs default_mode"));
    let f = edit_new(with_new(), "lock = \"enforce\"", "lock = \"sometimes\"");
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
    let f = edit_new(
        with_new(),
        "Oversized value refused earlier",
        "Oversized TODO",
    );
    assert!(has(&f.problems(), "title contains TODO"));
    let f = edit_new(
        with_new(),
        "an oversized value in a remote",
        "TODO in a remote",
    );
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

#[test]
fn registry_rows_parse_and_malformed_or_stray_switches_are_reported() {
    let wrapped = "\nswitches! {\n    STEAM_001 = \"NET-034\", Stage::Stable,\n        \
        Mode::Enforce, Lock::Enforce, activity;\n}\n";
    let f = edit_reg(with_new(), REG, wrapped);
    assert_eq!(f.problems(), Vec::<String>::new());
    for bad in [
        "A = \"NET-001\", Stage::Beta;",
        "A = \"NET-001\", Stage::Betta, Mode::Off, Lock::Free;",
        "A = \"NET-001\", Stage::Beta, Mode::Off, Lock::Free, active;",
        "A \"NET-001\", Stage::Beta, Mode::Off, Lock::Free;",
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
        NET_034 = \"NET-034\", Stage::Stable, Mode::Enforce, Lock::Enforce; // }\n    \
        NET_035 = \"NET-035\", Stage::Beta, Mode::Off, Lock::Free;\n}\n";
    let (lines, p) = parse_registry(text);
    assert_eq!(p, Vec::<String>::new());
    assert_eq!(
        lines.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(),
        ["NET-034", "NET-035"]
    );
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
    let f = edit_new(with_new(), "stage = \"stable\"", "stage = \"stabel\"");
    assert!(has(&f.problems(), "stage `stabel` is not one of"));
    let f = edit_new(
        with_new(),
        "default_mode = \"enforce\"",
        "default_mode = \"enforse\"",
    );
    assert!(has(&f.problems(), "default_mode `enforse` is not one of"));
    let p = edit_reg(with_new(), "Stage::Stable", "Stage::Betaa").problems();
    assert!(has(&p, "known variants"), "{p:?}");
}

const ACT: &str = "pub static NET_001: Activity = Activity::new(\n    \"NET-001\",\n    \
     ActKind::Gate,\n    no_class,\n);\n\
     pub static TABLE: &[&Activity] = &[&NET_001];\n\n\
     #[cfg(test)]\nmod tests {\n    fn rec() {\n        \
     let _ = Activity::new(\"TST-001\", ActKind::Gate, names);\n    }\n}\n";

fn with_activity(class: &str, act: Option<&str>) -> Fixture {
    let mut f = Fixture::good()
        .with_net(|t| t.replace("activity = \"startup\"", &format!("activity = \"{class}\"")));
    if let Some(a) = act {
        f.ws.insert(ACTIVITY_PATH.to_owned(), a.to_owned());
    }
    f
}

fn act_plus(name: &str, id: &str) -> String {
    ACT.replace(
        "&[&NET_001]",
        &format!("&[&NET_001, &{name}]"),
    )
    .replace(
        "\n#[cfg(test)]",
        &format!(
            "pub static {name}: Activity = Activity::new(\"{id}\", ActKind::Gate, no_class);\n\n\
             #[cfg(test)]"
        ),
    )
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
    let f = Fixture::good().with_net(|t| t.replace("activity = \"startup\"\n", ""));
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
                "activity.rs: NET-001: activity summary but no `Activity::new` record"
            ),
            "{p:?}"
        );
    }
    let p = with_activity("each", Some(&ACT.replace("&[&NET_001]", "&[]"))).problems();
    assert!(
        has(&p, "activity.rs: NET-001: not listed in TABLE"),
        "{p:?}"
    );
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
    let p = with_activity("summary", Some(&act_plus("NET_001B", "NET-001"))).problems();
    assert!(
        has(
            &p,
            "activity.rs: NET-001: more than one `Activity::new` record"
        ),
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
    let f = Fixture::good().with_net(|t| {
        t.replace(
            "title = \"Oversized value dropped\"",
            "title = \"Oversized value dropped at 0x1D1C594\"",
        )
    });
    let p = f.problems();
    assert!(has(&p, "NET-001: title contains a game address"), "{p:?}");

    let f = Fixture::good().with_net(|t| {
        t.replace(
            "guards = \"an oversized value in a remote message\"",
            "guards = \"the C++ read it directly in September\"",
        )
    });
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
}

#[test]
fn test_lookup_ignores_strings_and_comments() {
    let src = "const S: &str = \"fn probe\";\n// fn probe\n#[test]\nfn probe() {}\n";
    assert_eq!(find_fn(src, "probe"), Some(3));
    assert!(test_fn(src, "probe").is_ok());
    let braces =
        "proptest! {\n    fn a(x in 0u8..) { let _ = \"}\"; }\n    fn b(x in 0u8..) {}\n}\n";
    assert!(
        test_fn(braces, "b").is_ok(),
        "a string brace must not close the block"
    );
    let outside = "fn helper() { let _ = \"{\"; }\nproptest! {}\nfn c() {}\n";
    assert!(test_fn(outside, "c").is_err());
}
