// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

use super::{lex, whole_ident_at};

pub const LOG_CALLS: [&str; 7] = [
    "error!",
    "warn!",
    "info!",
    "debug!",
    "log!",
    "emergency(",
    "output_debug_string",
];

fn calls_log_seam(contents: &str) -> bool {
    let code = lex::rust_code(contents);
    whole_ident_at(&code, "log").any(|i| {
        code.get(i.saturating_add(3)..)
            .is_some_and(|after| after.trim_start().starts_with('('))
    })
}

pub fn expose_violation(
    path: &str,
    contents: &str,
    allowlist: &BTreeSet<String>,
) -> Option<String> {
    let logs = LOG_CALLS
        .iter()
        .copied()
        .find(|c| contents.contains(*c))
        .or_else(|| calls_log_seam(contents).then_some("log("))?;
    if !contents.contains("expose_") || allowlist.contains(path) {
        return None;
    }
    Some(format!(
        "{path}: calls `expose_*` and `{logs}` in one file; move the log call out or add the file \
         to xtask/expose-allowlist.txt after checking no exposed value reaches it"
    ))
}

const NO_EXPOSE_DIR: &str = "crates/blackops3patch/src/protections/";

pub fn expose_in_protections_violation(path: &str, contents: &str) -> Option<String> {
    (path.starts_with(NO_EXPOSE_DIR) && contents.contains("expose_")).then(|| {
        format!(
            "{path}: `expose_` is banned under {NO_EXPOSE_DIR}; a protection inspects only the \
             input its site hands it"
        )
    })
}

pub fn parse_path_list(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn expose_with_log_call_outside_allowlist_fails() {
        let src = "let b = p.expose_bytes(w);\nlogging::info!(\"{:?}\", b);\n";
        let p = expose_violation("crates/blackops3patch/src/net/x.rs", src, &set(&[]));
        assert!(p.is_some_and(|m| m.contains("crates/blackops3patch/src/net/x.rs")));
        assert!(
            expose_violation(
                "crates/blackops3patch/src/net/x.rs",
                src,
                &set(&["crates/blackops3patch/src/net/x.rs"])
            )
            .is_none()
        );
    }

    #[test]
    fn expose_with_a_log_seam_call_fails() {
        let a = set(&[]);
        for src in [
            "fx.log(Level::Info, format_args!(\"{:?}\", p.expose_raw()));",
            "log(Level::Warn, format_args!(\"{:?}\", k.expose_bytes(w)));",
            "let b = p.expose_raw();\nlog (format_args!(\"{b:?}\"));",
        ] {
            assert!(
                expose_violation("crates/blackops3patch/src/x.rs", src, &a).is_some(),
                "{src}"
            );
        }
        let src = "x.expose_raw(); catalog(1); dialog (2); backlog_len();";
        assert!(expose_violation("a.rs", src, &a).is_none());
        let src = "/// Turns on the trace log (see FILES).\nx.expose_raw();";
        assert!(expose_violation("a.rs", src, &a).is_none());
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
        let a = set(&[]);
        assert!(expose_violation("a.rs", "let b = p.expose_bytes(w);", &a).is_none());
        assert!(expose_violation("a.rs", "logging::warn!(\"x\");", &a).is_none());
        for call in LOG_CALLS {
            let src = format!("x.expose_raw();\n{call}");
            assert!(expose_violation("a.rs", &src, &a).is_some(), "{call}");
        }
    }

    #[test]
    fn path_list_parses_comments() {
        assert_eq!(
            parse_path_list("# c\ncrates/a.rs\n\n  crates/b.rs  # why\n"),
            set(&["crates/a.rs", "crates/b.rs"])
        );
    }

    #[test]
    fn a_log_seam_inside_a_string_or_comment_is_not_a_call() {
        let allow = set(&[]);
        let path = "crates/blackops3patch/src/net/x.rs";
        for src in [
            "let u = \"http://x\"; log(\"a\");\nlet b = p.expose_bytes(w);\n",
            "let s = \"a\"; log (s); x.expose_bytes();\n",
        ] {
            assert!(expose_violation(path, src, &allow).is_some(), "{src}");
        }
        for src in [
            "let s = \"log(x)\";\nx.expose_bytes();\n",
            "// log(x)\nx.expose_bytes();\n",
            "catalog(x);\nx.expose_bytes();\n",
        ] {
            assert!(expose_violation(path, src, &allow).is_none(), "{src}");
        }
    }
}
