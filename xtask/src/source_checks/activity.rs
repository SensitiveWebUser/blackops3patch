// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::tok::{Tok, tokens};
use super::{cfg_test_items, is_ident, is_mod_item, lex, strip_test_items};

pub fn activity_records(activity: &str) -> Vec<(String, String)> {
    let code = strip_test_items(activity);
    let code = code.as_str();
    let mut out = Vec::new();
    for (at, m) in code.match_indices("static ") {
        let rest = code.get(at.saturating_add(m.len())..).unwrap_or("");
        let Some((name, after)) = rest.split_once(':') else {
            continue;
        };
        let name = name.trim();
        if !after.trim_start().starts_with("Activity") || !name.chars().all(is_ident) {
            continue;
        }
        let id = after
            .split_once('"')
            .and_then(|(_, r)| r.split_once('"'))
            .map(|(id, _)| id);
        if let Some(id) = id {
            out.push((name.to_owned(), id.to_owned()));
        }
    }
    out
}

const REGISTRY_FILE: &str = crate::protections::REGISTRY_PATH;
const HOOK_TABLE_FILE: &str = "crates/blackops3patch/src/hooks/table.rs";

fn in_use_item(t: &[Tok<'_>], k: usize) -> bool {
    t.get(..k)
        .unwrap_or(&[])
        .iter()
        .rev()
        .take_while(|x| !x.is(";"))
        .any(|x| x.is("use"))
}

fn counts_to(t: &[Tok<'_>], name: &str) -> bool {
    t.iter().enumerate().any(|(k, x)| {
        if !x.is(name) || in_use_item(t, k) {
            return false;
        }
        let mut start = k;
        while let Some(p) = start.checked_sub(2)
            && t.get(p.saturating_add(1)).is_some_and(|c| c.is("::"))
        {
            start = p;
        }
        let back = |n: usize| start.checked_sub(n).and_then(|p| t.get(p));
        let fwd = |n: usize| t.get(k.saturating_add(n));
        let is = |x: Option<&Tok<'_>>, s: &str| x.is_some_and(|x| x.is(s));
        let handed_out = is(back(1), "&")
            && (is(back(2), "{") && is(fwd(1), "}")
                || is(back(2), "(") && is(back(3), "Some") && is(fwd(1), ")"));
        let read = is(fwd(1), ".") && (is(fwd(2), "id") || is(fwd(2), "mode"));
        !handed_out && !read
    })
}

pub fn unbumped_activity_records(
    records: &[(String, String)],
    sources: &[(String, String)],
) -> Vec<String> {
    let codes: Vec<String> = sources
        .iter()
        .filter(|(file, _)| file != REGISTRY_FILE && file != HOOK_TABLE_FILE)
        .map(|(_, text)| lex::rust_code(&strip_test_items(text)))
        .collect();
    let tokens: Vec<Vec<Tok<'_>>> = codes.iter().map(|c| tokens(c)).collect();
    records
        .iter()
        .filter(|(name, _)| !tokens.iter().any(|t| counts_to(t, name)))
        .map(|(name, id)| {
            format!(
                "activity.rs: {id}: no runtime source counts to record `{name}` or runs a check \
                 with its switch; naming it in the registry, the hook table or a `switch()` is \
                 not enough"
            )
        })
        .collect()
}

pub fn uncalled_sites(sites_rs: &str, sources: &[(String, String)]) -> Vec<String> {
    let codes: Vec<String> = sources
        .iter()
        .map(|(_, text)| lex::rust_code(&strip_test_items(text)))
        .collect();
    let others: Vec<Vec<Tok<'_>>> = codes.iter().map(|c| tokens(c)).collect();
    let called = |name: &str| {
        others.iter().any(|t| {
            t.iter().enumerate().any(|(k, x)| {
                let path = t.get(..k).unwrap_or(&[]);
                let item = path.rsplit(|x| x.is(";")).next().unwrap_or(&[]);
                x.is(name)
                    && (matches!(path, [.., s, c] if s.is("sites") && c.is("::"))
                        || in_use_item(t, k) && item.iter().any(|x| x.is("sites")))
            })
        })
    };
    strip_test_items(sites_rs)
        .lines()
        .filter_map(|l| l.strip_prefix("pub fn ")?.split(['(', '<']).next())
        .filter(|name| !called(name))
        .map(|name| format!("sites.rs: no runtime source calls the gate `{name}`"))
        .collect()
}

pub fn cfg_test_mod_files(contents: &str) -> Vec<String> {
    cfg_test_items(contents)
        .into_iter()
        .filter(|(_, item)| is_mod_item(item))
        .filter_map(|(_, item)| {
            let decl = item.split("//").next().unwrap_or("").trim_end();
            let name = decl.split("mod ").nth(1)?.strip_suffix(';')?;
            Some(name.trim().to_owned())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVITY: &str = "\
pub static NET_003: Activity = Activity::new(\"NET-003\", ActKind::Drop, no_class);
pub static CFG_011: Activity =
    Activity::new(\"CFG-011\", ActKind::Gate, no_class);
#[cfg(test)]
mod tests {
    pub static TST_001: Activity = Activity::new(\"TST-001\", ActKind::Gate, no_class);
}
";

    #[test]
    fn activity_records_reads_each_static_before_the_test_module() {
        assert_eq!(
            activity_records(ACTIVITY),
            [
                ("NET_003".to_owned(), "NET-003".to_owned()),
                ("CFG_011".to_owned(), "CFG-011".to_owned()),
            ]
        );
    }

    #[test]
    fn a_record_no_runtime_site_names_is_a_problem() {
        let records = activity_records(ACTIVITY);
        let site = "fn f(t: &T) { activity::NET_003.passed(t); }\n";
        let only_tests = "// CFG_011 is counted elsewhere\n#[cfg(test)]\nmod tests {\n    \
                          fn t() { CFG_011.take(); }\n}\n";
        let p = unbumped_activity_records(
            &records,
            &[
                ("a.rs".into(), site.into()),
                ("b.rs".into(), only_tests.into()),
            ],
        );
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("CFG-011"), "{}", p[0]);
        let p = unbumped_activity_records(
            &records,
            &[
                ("a.rs".into(), site.into()),
                (
                    "c.rs".into(),
                    "use x::CFG_011;\nfn g() { CFG_011.acted(0, t) }".into(),
                ),
            ],
        );
        assert!(p.is_empty(), "{p:?}");
        let p = unbumped_activity_records(
            &records,
            &[
                ("a.rs".into(), site.into()),
                ("c.rs".into(), "fn g() { CFG_0110.acted(0, t) }".into()),
            ],
        );
        assert_eq!(p.len(), 1);
    }

    #[test]
    fn a_bump_after_a_test_module_counts_and_one_in_a_test_fn_does_not() {
        let records = activity_records(ACTIVITY);
        let after =
            "#[cfg(test)]\nmod tests;\nfn f() { NET_003.passed(t); CFG_011.acted(0, t); }\n";
        let test_fn =
            "#[cfg(test)]\nfn helper() { CFG_011.acted(0, t); }\nfn f() { NET_003.passed(t); }\n";
        let p = unbumped_activity_records(&records, &[("a.rs".into(), after.into())]);
        assert!(p.is_empty(), "{p:?}");
        let p = unbumped_activity_records(&records, &[("a.rs".into(), test_fn.into())]);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    fn switchable(site: &str) -> Vec<(String, String)> {
        [
            (
                REGISTRY_FILE,
                "switches! {\n    NET_003 = \"NET-003\", Stage::Beta, Mode::Observe, Lock::Free, activity;\n}\n",
            ),
            (
                HOOK_TABLE_FILE,
                "fn all() { row!(m, HOOK, hk, &crate::protections::registry::NET_003) }\n",
            ),
            (
                "crates/blackops3patch/src/protections/net/probe.rs",
                "impl Protection for Probe {\n    fn switch() -> &'static Switch {\n        \
                 &registry::NET_003\n    }\n}\n",
            ),
            (
                "crates/blackops3patch/src/net/x.rs",
                "use crate::protections::registry::NET_003;\n\
                 fn id(t: u8) -> Option<&'static Switch> { match t { 1 => Some(&registry::NET_003), _ => None } }\n\
                 fn on() -> bool { registry::NET_003.mode() != Mode::Off }\n\
                 fn log() { IDS.log(registry::NET_003.id(), ids, t); }\n",
            ),
            ("crates/blackops3patch/src/protections/sites.rs", site),
        ]
        .map(|(f, s)| (f.to_owned(), s.to_owned()))
        .into()
    }

    #[test]
    fn a_switch_whose_gate_call_is_gone_is_not_bumped() {
        let records = [("NET_003".to_owned(), "NET-003".to_owned())];
        for gate in [
            "check::<Probe>(&registry::NET_003, i, t)",
            "gate_with(&registry::NET_003, &registry::NET_004, i, t)",
            "sanitized(&NET_003, ev, t)",
        ] {
            let sources = switchable(&format!("pub fn probe() -> Decision {{ {gate} }}\n"));
            let p = unbumped_activity_records(&records, &sources);
            assert!(p.is_empty(), "{gate}: {p:?}");
        }
        let dropped = switchable("pub fn probe() -> Decision { Decision::Continue }\n");
        let p = unbumped_activity_records(&records, &dropped);
        assert_eq!(p.len(), 1, "{p:?}");
    }

    #[test]
    fn a_site_no_detour_calls_is_a_problem() {
        let sites = "pub fn probe(i: &I) -> Decision { Decision::Continue }\n\
                     pub fn other() {}\nfn private() {}\n#[cfg(test)]\nmod tests { pub fn t() {} }\n";
        let src = |s: &str| {
            [(
                "crates/blackops3patch/src/net/x.rs".to_owned(),
                s.to_owned(),
            )]
        };
        let both = "use crate::protections::sites::{self, I, other};\n\
                    fn hk() { sites::probe(&i); other(); }\n";
        assert!(uncalled_sites(sites, &src(both)).is_empty());
        let one = "use crate::protections::sites;\nfn probe() { sites::other(); }\n\
                   #[cfg(test)]\nmod tests { fn t() { sites::probe(); } }\n";
        let p = uncalled_sites(sites, &src(one));
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(p[0].contains("`probe`"), "{}", p[0]);
    }

    #[test]
    fn cfg_test_mod_files_names_only_out_of_line_test_modules() {
        let src = "mod live;\n#[cfg(windows)]\nmod sys;\n#[cfg(test)]\nmod tests;\n\
                   #[cfg(test)]\n#[allow(clippy::x)]\npub(crate) mod fakes;\n\
                   #[cfg(test)]\nmod inline {\n}\n#[cfg(test)]\nconst T: u32 = 1;\n";
        assert_eq!(cfg_test_mod_files(src), vec!["tests", "fakes"]);
        assert!(cfg_test_mod_files("mod tests;\n").is_empty());
    }

    #[test]
    fn a_trailing_comment_does_not_hide_a_test_module_file() {
        let src =
            "#[cfg(test)]\nmod tests; // the fixtures\n#[cfg(test)]\nmod inline { // note\n}\n";
        assert_eq!(cfg_test_mod_files(src), ["tests"]);
    }

    #[test]
    fn a_record_named_only_in_a_string_or_comment_is_not_bumped() {
        let records = [("NET_003".to_owned(), "NET-003".to_owned())];
        for text in ["let s = \"NET_003\";\n", "// NET_003.passed(t)\n"] {
            let sources = [("a.rs".to_owned(), text.to_owned())];
            assert_eq!(
                unbumped_activity_records(&records, &sources).len(),
                1,
                "{text}"
            );
        }
    }
}
