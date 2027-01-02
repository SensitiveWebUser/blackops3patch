// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{runtime_code, whole_ident_at};

const RISKY: [&str; 16] = [
    "current_exe",
    "fs::copy",
    "process::abort",
    "process::exit",
    "process::Command",
    "ExitProcess",
    "TerminateProcess",
    "TerminateThread",
    "CreateProcessA",
    "CreateProcessW",
    "SuspendThread",
    "NtSuspendProcess",
    "ShellExecuteExW",
    "ShellExecuteExWFn",
    "ShellExecuteW",
    "ShellExecuteWFn",
];

fn names(code: &str, call: &str) -> bool {
    let has = |text: &str, word: &str| whole_ident_at(text, word).next().is_some();
    has(code, call)
        || call.split_once("::").is_some_and(|(module, item)| {
            whole_ident_at(code, "use")
                .filter_map(|at| code.get(at..)?.split(';').next())
                .any(|import| {
                    has(import, module)
                        && (has(import, item)
                            || import.contains(&format!("{module}::*"))
                            || import.contains(&format!("{module} as "))
                            || import.contains("self as "))
                })
        })
}

/// A problem for each risky call missing from `allow`, and for each row of `allow` without a call.
pub fn risky_call_problems(
    files: &[(String, String)],
    allow_path: &str,
    allow: &BTreeSet<String>,
) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (rel, text) in files {
        let code = runtime_code(text);
        for call in RISKY {
            if names(&code, call) {
                found.insert(format!("{rel} {call}"));
            }
        }
    }
    let new = found.difference(allow).map(|f| {
        format!(
            "{f}: may behave differently inside the protected game. Avoid it, or run it in the \
             game and add `{f}` to {allow_path}"
        )
    });
    let stale = allow
        .difference(&found)
        .map(|f| format!("{allow_path}: `{f}` is not in the code any more; remove it"));
    new.chain(stale).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_risky_call_needs_an_entry_and_an_entry_needs_its_call() {
        let files = [(
            "a.rs".to_owned(),
            "fn f() { std::fs::copy(a, b); }\n// process::exit\n#[cfg(test)]\nmod t { fn g() { std::process::exit(0) } }\n"
                .to_owned(),
        )];
        let run = |allow: &[&str]| {
            let allow = allow.iter().map(|s| (*s).to_owned()).collect();
            risky_call_problems(&files, "list", &allow)
        };
        assert_eq!(run(&[]).len(), 1);
        assert!(run(&[]).concat().starts_with("a.rs fs::copy"));
        assert_eq!(run(&["a.rs fs::copy"]), Vec::<String>::new());
        assert_eq!(run(&["a.rs fs::copy", "a.rs process::exit"]).len(), 1);
    }

    #[test]
    fn a_grouped_import_does_not_hide_a_risky_call() {
        let found = |text: &str| {
            risky_call_problems(
                &[("a.rs".to_owned(), text.to_owned())],
                "l",
                &BTreeSet::new(),
            )
            .len()
        };
        assert_eq!(
            found("use std::process::{self, exit};\nfn f() { exit(0) }"),
            1
        );
        assert_eq!(found("use std::{fs::{File, copy}, process::Command};"), 2);
        assert_eq!(found("use std::fs as disk;"), 1);
        assert_eq!(found("use std::fs::*;"), 1);
        assert_eq!(found("use std::fs::{self as disk, File};"), 1);
        assert_eq!(
            found("use std::process::{self as p};\nfn f() { p::exit(0) }"),
            3
        );
        assert_eq!(found("use crate::arxan::{self as data};"), 0);
        assert_eq!(found("use std::fs::File;\nfn f() { v.copy() }"), 0);
    }
}
