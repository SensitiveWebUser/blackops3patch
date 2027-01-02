// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use super::tok::{Tok, in_use_item, tokens};
use super::{cfg_test_items, is_mod_item, runtime_code, strip_test_items};

const REGISTRY_FILE: &str = crate::protections::REGISTRY_PATH;
const HOOK_TABLE_FILE: &str = "crates/blackops3patch/src/hooks/table.rs";

fn path_start(t: &[Tok<'_>], k: usize) -> usize {
    let mut start = k;
    while let Some(p) = start.checked_sub(2)
        && t.get(p.saturating_add(1)).is_some_and(|c| c.is("::"))
    {
        start = p;
    }
    start
}

const OWN_SWITCH_GATES: [&str; 4] = ["gate", "gate_each", "gate_record", "carried_xuid"];

/// The protections checked under their own switch: `gate::<P>(..)`, or `P::switch()` as an argument.
fn gated<'a>(t: &[Tok<'a>]) -> Vec<&'a str> {
    let follows = |k: usize, want: &[&str]| {
        t.get(k.saturating_add(1)..).is_some_and(|rest| {
            rest.len() >= want.len() && rest.iter().zip(want).all(|(x, w)| x.is(w))
        })
    };
    t.iter()
        .enumerate()
        .filter(|(k, x)| {
            let before = t.get(..path_start(t, *k)).unwrap_or(&[]);
            let by_gate = matches!(before, [.., gate, c, lt]
                if c.is("::") && lt.is("<") && OWN_SWITCH_GATES.contains(&gate.text));
            x.is_ident()
                && (by_gate && follows(*k, &[">", "("])
                    || follows(*k, &["::", "switch", "(", ")", ","]))
        })
        .map(|(_, x)| x.text)
        .collect()
}

/// Each `impl Protection for P` with the record its `switch()` names.
fn own_switches<'a>(t: &[Tok<'a>]) -> Vec<(&'a str, &'a str)> {
    t.windows(2)
        .enumerate()
        .filter(|(_, w)| matches!(w, [f, s] if f.is("fn") && s.is("switch")))
        .filter_map(|(k, _)| {
            let owner = t.get(..k)?.rsplit(|x| x.is("impl")).next()?;
            let [protection, on, name, ..] = owner else {
                return None;
            };
            let body = t.get(k..)?.split(|x| x.is("}")).next()?;
            (protection.is("Protection") && on.is("for")).then_some((name.text, body.last()?.text))
        })
        .collect()
}

fn counts_to(t: &[Tok<'_>], name: &str) -> bool {
    t.iter().enumerate().any(|(k, x)| {
        if !x.is(name) || in_use_item(t, k) {
            return false;
        }
        let start = path_start(t, k);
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
        .map(|(_, text)| runtime_code(text))
        .collect();
    let tokens: Vec<Vec<Tok<'_>>> = codes.iter().map(|c| tokens(c)).collect();
    let gated: Vec<&str> = tokens.iter().flat_map(|t| gated(t)).collect();
    let own: Vec<&str> = tokens
        .iter()
        .flat_map(|t| own_switches(t))
        .filter(|(protection, _)| gated.contains(protection))
        .map(|(_, record)| record)
        .collect();
    records
        .iter()
        .filter(|(name, _)| {
            !own.contains(&name.as_str()) && !tokens.iter().any(|t| counts_to(t, name))
        })
        .map(|(name, id)| {
            format!(
                "activity.rs: {id}: no runtime source counts to record `{name}` or runs a check \
                 with its switch; naming it in the registry, the hook table or a `switch()` is \
                 not enough"
            )
        })
        .collect()
}

const PINNED_TEST: &str = "class_codes_and_names_are_pinned";

/// Each `input_class!` enum the test in `activity.rs` does not list.
pub fn unpinned_input_classes(activity_rs: &str, sources: &[(String, String)]) -> Vec<String> {
    let code = super::lex::rust_code(activity_rs);
    let t = tokens(&code);
    let pinned: Vec<&str> = t
        .split(|x| x.is("fn"))
        .filter(|f| f.first().is_some_and(|n| n.is(PINNED_TEST)))
        .flat_map(|f| f.windows(3))
        .filter(|w| matches!(w, [c, _, open] if c.is("::") && open.is("{")))
        .filter_map(|w| Some(w.get(1)?.text))
        .collect();
    let mut out = Vec::new();
    for (file, text) in sources {
        let code = runtime_code(text);
        let t = tokens(&code);
        for k in 0..t.len() {
            let Some([mac, bang, open, rest @ ..]) = t.get(k..) else {
                continue;
            };
            if !(mac.is("input_class") && bang.is("!") && open.is("{")) {
                continue;
            }
            let class = rest.iter().skip_while(|x| !x.is("enum")).nth(1);
            if let Some(class) = class.filter(|c| !pinned.contains(&c.text)) {
                out.push(format!(
                    "{file}: `{}` is not listed in `{PINNED_TEST}` in activity.rs",
                    class.text
                ));
            }
        }
    }
    out
}

pub fn uncalled_sites(sites_rs: &str, sources: &[(String, String)]) -> Vec<String> {
    let codes: Vec<String> = sources.iter().map(|(_, text)| runtime_code(text)).collect();
    let others: Vec<Vec<Tok<'_>>> = codes.iter().map(|c| tokens(c)).collect();
    let called = |name: &str| {
        others.iter().any(|t| {
            t.iter().enumerate().any(|(k, x)| {
                x.is(name) && {
                    let path = t.get(..k).unwrap_or(&[]);
                    let mut item = path.iter().rev().take_while(|x| !x.is(";"));
                    matches!(path, [.., s, c] if s.is("sites") && c.is("::"))
                        || in_use_item(t, k) && item.any(|x| x.is("sites"))
                }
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

    fn records() -> Vec<(String, String)> {
        [("NET_003", "NET-003"), ("CFG_011", "CFG-011")]
            .map(|(name, id)| (name.to_owned(), id.to_owned()))
            .into()
    }

    #[test]
    fn a_record_no_runtime_site_names_is_a_problem() {
        let records = records();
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
        let records = records();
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
                "switches! {\n    NET_003 = \"NET-003\", Stage::Beta, Mode::Observe, Lock::Free, activity, \"x\";\n}\n",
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
            "gate::<Probe>(i, t)",
            "gate_each::<net::probe::Probe>(i, what, t)",
            "gate_with(Probe::switch(), Other::switch(), i, t)",
        ] {
            let sources = switchable(&format!("pub fn probe() -> Decision {{ {gate} }}\n"));
            let p = unbumped_activity_records(&records, &sources);
            assert!(p.is_empty(), "{gate}: {p:?}");
        }
        for gate in [
            "Decision::Continue",
            "gate::<Other>(i, t)",
            "check::<Probe>(&registry::NET_004, i, t)",
            "off(Probe::switch().mode())",
        ] {
            let sources = switchable(&format!("pub fn probe() -> Decision {{ {gate} }}\n"));
            let p = unbumped_activity_records(&records, &sources);
            assert_eq!(p.len(), 1, "{gate}: {p:?}");
        }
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

    #[test]
    fn an_input_class_left_out_of_the_pinned_test_is_reported() {
        let activity = "fn other() { a::Loose { X = 0 } }\n#[cfg(test)]\nmod tests {\n    #[test]\n    \
                        fn class_codes_and_names_are_pinned() {\n        pinned! {\n            \
                        crate::a::Kept { X = 0 \"x\" }\n            // crate::a::Noted {\n        }\n    }\n    \
                        fn later() { a::Loose { X = 0 } }\n}\n";
        let class = |name: &str| {
            format!("input_class! {{\n    #[x]\n    pub enum {name} {{ X => \"x\" }}\n}}\n")
        };
        let sources = [
            ("kept.rs".to_owned(), class("Kept")),
            ("loose.rs".to_owned(), class("Loose") + &class("Noted")),
            (
                "test.rs".to_owned(),
                format!("#[cfg(test)]\nmod tests {{\n{}}}\n", class("Fake")),
            ),
        ];
        let got = unpinned_input_classes(activity, &sources);
        assert_eq!(
            got,
            ["Loose", "Noted"].map(|c| format!(
                "loose.rs: `{c}` is not listed in `class_codes_and_names_are_pinned` in activity.rs"
            ))
        );
        assert_eq!(unpinned_input_classes("", &sources).len(), 3);
    }
}
