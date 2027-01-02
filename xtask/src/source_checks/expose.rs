// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{lex, whole_ident_at};

pub const EXPOSE_ALLOWLIST: &str = "xtask/expose-allowlist.txt";

const LOG_CALLS: [&str; 11] = [
    "always!",
    "error!",
    "warn!",
    "info!",
    "debug!",
    "log!",
    "emergency(",
    "event(",
    "output_debug_string",
    "write_log_line(",
    "write_panic_entry(",
];

fn calls_log_seam(contents: &str) -> bool {
    let code = lex::rust_code(contents);
    whole_ident_at(&code, "log").any(|i| {
        code.get(i.saturating_add(3)..)
            .is_some_and(|after| after.trim_start().starts_with('('))
    })
}

/// The log call in a file that also calls `expose_*`.
fn log_beside_expose(contents: &str) -> Option<&'static str> {
    if !contents.contains("expose_") {
        return None;
    }
    LOG_CALLS
        .into_iter()
        .find(|c| contents.contains(c))
        .or_else(|| calls_log_seam(contents).then_some("log("))
}

pub fn expose_problems(files: &[(String, String)], allow: &BTreeSet<String>) -> Vec<String> {
    let mut stale = allow.clone();
    let mut out = Vec::new();
    for (path, text) in files {
        if let Some(call) = log_beside_expose(text)
            && !stale.remove(path)
        {
            out.push(format!(
                "{path}: calls `expose_*` and `{call}` in one file; move the log call out or add \
                 the file to {EXPOSE_ALLOWLIST} after checking no exposed value reaches it"
            ));
        }
        out.extend(expose_in_protections_violation(path, text));
    }
    out.extend(
        stale
            .iter()
            .map(|path| format!("{EXPOSE_ALLOWLIST}: `{path}` no longer needs its row; remove it")),
    );
    out
}

const NO_EXPOSE_DIR: &str = "crates/blackops3patch/src/protections/";

fn expose_in_protections_violation(path: &str, contents: &str) -> Option<String> {
    (path.starts_with(NO_EXPOSE_DIR) && contents.contains("expose_")).then(|| {
        format!(
            "{path}: `expose_` is banned under {NO_EXPOSE_DIR}; a protection inspects only the \
             input its site hands it"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    fn problems(files: &[(&str, &str)], allow: &[&str]) -> Vec<String> {
        let files: Vec<(String, String)> = files
            .iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect();
        expose_problems(&files, &set(allow))
    }

    fn fails(src: &str) -> bool {
        !problems(&[("crates/blackops3patch/src/net/x.rs", src)], &[]).is_empty()
    }

    #[test]
    fn a_file_that_exposes_and_logs_needs_a_row_and_a_row_needs_its_file() {
        let both = "let b = p.expose_bytes(w);\nlogging::info!(\"{:?}\", b);\n";
        let files = [("a.rs", both), ("b.rs", "logging::info!(\"x\");\n")];
        let p = problems(&files, &[]);
        assert_eq!(p.len(), 1, "{p:?}");
        assert!(
            p[0].starts_with("a.rs: calls `expose_*` and `info!`"),
            "{p:?}"
        );
        assert_eq!(problems(&files, &["a.rs"]), Vec::<String>::new());
        assert_eq!(
            problems(&files, &["a.rs", "b.rs", "gone.rs"]),
            ["b.rs", "gone.rs"].map(|f| format!(
                "xtask/expose-allowlist.txt: `{f}` no longer needs its row; remove it"
            ))
        );
    }

    #[test]
    fn expose_with_a_log_seam_call_fails() {
        for src in [
            "fx.log(Level::Info, format_args!(\"{:?}\", p.expose_raw()));",
            "log(Level::Warn, format_args!(\"{:?}\", k.expose_bytes(w)));",
            "let b = p.expose_raw();\nlog (format_args!(\"{b:?}\"));",
            "let u = \"http://x\"; log(\"a\");\nlet b = p.expose_bytes(w);",
        ] {
            assert!(fails(src), "{src}");
        }
        for src in [
            "x.expose_raw(); catalog(1); dialog (2); backlog_len();",
            "/// Turns on the trace log (see FILES).\nx.expose_raw();",
            "// log(x)\nx.expose_raw();",
            "let s = \"log(x)\";\nx.expose_raw();",
        ] {
            assert!(!fails(src), "{src}");
        }
    }

    #[test]
    fn source_rule_rejects_expose_in_protections_dir() {
        let dir = "crates/blackops3patch/src/protections/net/probe.rs";
        assert!(expose_in_protections_violation(dir, "let k = pw.expose_secret();").is_some());
        assert!(expose_in_protections_violation(dir, "// never expose_ here").is_some());
        assert!(expose_in_protections_violation(dir, "fn inspect() {}").is_none());
        assert!(
            expose_in_protections_violation(
                "crates/blackops3patch/src/net/lobby.rs",
                "pw.expose_secret()"
            )
            .is_none()
        );
        assert!(
            expose_in_protections_violation(
                "crates/blackops3patch/src/protections_extra.rs",
                "expose_x"
            )
            .is_none()
        );
    }

    #[test]
    fn expose_alone_or_log_alone_passes() {
        assert!(!fails("let b = p.expose_bytes(w);"));
        assert!(!fails("logging::warn!(\"x\");"));
        for call in LOG_CALLS {
            assert!(fails(&format!("x.expose_raw();\n{call}")), "{call}");
        }
        for call in ["logging::event(TAG, a);", "logging::detail_event(TAG, a);"] {
            assert!(fails(&format!("x.expose_raw();\n{call}")), "{call}");
        }
    }

    #[test]
    fn every_exported_log_macro_is_a_log_call() {
        let exported: Vec<String> = include_str!("../../../crates/logging/src/lib.rs")
            .split("#[macro_export]")
            .skip(1)
            .filter_map(|m| m.split_once("macro_rules! ")?.1.split_whitespace().next())
            .map(|name| format!("{name}!"))
            .collect();
        assert!(exported.len() > 1, "{exported:?}");
        for call in &exported {
            assert!(LOG_CALLS.contains(&call.as_str()), "{call}");
        }
    }
}
