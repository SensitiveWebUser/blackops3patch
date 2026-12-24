// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::BTreeSet;

pub fn third_party(line: &str) -> Option<(&str, &str)> {
    let mut words = line.split_whitespace();
    let name = words.next()?;
    let version = words.next()?.strip_prefix('v')?;
    if !version.contains('.') {
        return None;
    }
    let local = words.any(is_path_source);
    (!local).then_some((name, version))
}

fn is_path_source(word: &str) -> bool {
    let Some(p) = word.strip_prefix('(') else {
        return false;
    };
    let b = p.as_bytes();
    p.starts_with('/')
        || p.starts_with("\\\\")
        || (b.first().is_some_and(u8::is_ascii_alphabetic)
            && matches!(b.get(1..3), Some(b":\\" | b":/")))
}

pub fn parse_tree(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .filter_map(third_party)
        .map(|(name, _)| name.to_owned())
        .collect()
}

pub fn parse_allowlist(text: &str) -> BTreeSet<String> {
    text.lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn unexpected(found: &BTreeSet<String>, allowed: &BTreeSet<String>) -> Vec<String> {
    found
        .difference(allowed)
        .map(|n| format!("dependency `{n}` is not in xtask/allowed-deps.txt"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TREE: &str = "\
blackops3patch v0.0.1 (/w/crates/blackops3patch)
blackops3patch-contracts v0.0.1 (/w/crates/contracts)
zeroize v1.9.1
blackops3patch-pe v0.0.1 (C:\\w\\crates\\pe)
minhook v0.9.0
tracing-attributes v0.1.31 (proc-macro)
proc-macro2 v1.0.107
proc-macro2 v1.0.107 (*)
windows-sys v0.61.2 (*)

";

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn tree_output_keeps_third_party_names_only() {
        assert_eq!(
            parse_tree(TREE),
            set(&[
                "minhook",
                "proc-macro2",
                "tracing-attributes",
                "windows-sys",
                "zeroize"
            ])
        );
    }

    #[test]
    fn git_and_registry_sources_are_third_party() {
        let tree = "\
forked v0.1.0 (https://github.com/x/forked?rev=abc#abc1234)
alt v1.2.0 (registry `corp`)
sparse v1.0.0 (sparse+https://example.com/index/)
local v0.0.1 (/w/crates/local)
unc v0.0.1 (\\\\server\\share\\crate)
fwd v0.0.1 (C:/w/crates/fwd)
";
        assert_eq!(parse_tree(tree), set(&["alt", "forked", "sparse"]));
        assert_eq!(
            third_party("forked v0.1.0 (https://github.com/x/forked#abc1234) (*)"),
            Some(("forked", "0.1.0"))
        );
        assert_eq!(third_party("local v0.0.1 (/w/crates/local) (*)"), None);
        assert_eq!(third_party("spaced v0.0.1 (/w/my dir/spaced)"), None);
    }

    #[test]
    fn tree_ignores_cargo_noise_lines() {
        assert!(parse_tree("    Blocking waiting for file lock on package cache\n").is_empty());
        assert!(parse_tree("warning: something\n").is_empty());
    }

    #[test]
    fn allowlist_ignores_comments_and_blank_lines() {
        let text = "# header\n\nzeroize\n  minhook   # build of MinHook only\nwindows-sys\n";
        assert_eq!(
            parse_allowlist(text),
            set(&["minhook", "windows-sys", "zeroize"])
        );
    }

    #[test]
    fn unexpected_names_are_reported_sorted() {
        let found = set(&["zeroize", "evil", "aaa"]);
        let allowed = set(&["zeroize"]);
        let p = unexpected(&found, &allowed);
        assert_eq!(p.len(), 2);
        assert!(p[0].contains("aaa") && p[1].contains("evil"), "{p:?}");
        assert!(unexpected(&set(&["zeroize"]), &allowed).is_empty());
    }
}
