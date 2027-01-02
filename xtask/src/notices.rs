// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use std::collections::{BTreeMap, BTreeSet};

use crate::source_checks::json_after;

pub const NOTICE_FILE: &str = "THIRD-PARTY-NOTICES.txt";

pub type Package = (String, String);
pub type Packages = BTreeMap<Package, String>;

pub const UNKNOWN: &str = "UNKNOWN";

const RUST_HEADING: &str = "== Rust crates: ";
const JS_HEADING: &str = "== JavaScript packages: ";
const TEXTS_HEADING: &str = "== Licence texts ==";
const NO_FILE: &str = "--- No licence file in the package (its declared licence applies): ";
const USED_BY: &str = "--- ";

const BUNDLED: [(&str, &str); 1] = [(
    "Microsoft WebView2 SDK loader (WebView2LoaderStatic.lib, linked by webview2-com-sys)",
    "Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
\"AS IS\" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.",
)];

pub fn tree_packages(output: &str) -> BTreeSet<Package> {
    output
        .lines()
        .filter_map(crate::deps::third_party)
        .map(|(name, version)| (name.to_owned(), version.to_owned()))
        .collect()
}

/// The packages the UI bundles. `Err` when the lock file does not list one it depends on.
pub fn bun_runtime(lock: &str) -> Result<BTreeSet<Package>, String> {
    let mut roots = Vec::new();
    let mut entries: BTreeMap<String, (Package, Vec<String>)> = BTreeMap::new();
    let mut section = "";
    for line in lock.lines() {
        if line.starts_with("  \"workspaces\"") {
            section = "workspaces";
        } else if line.starts_with("  \"packages\"") {
            section = "packages";
        } else if section == "workspaces" && line.starts_with("      \"dependencies\"") {
            section = "root-deps";
        } else if section == "root-deps" {
            if line.trim_start().starts_with('}') {
                section = "workspaces";
            } else if let Some(name) = quoted(line.trim_start()) {
                roots.push(name.to_owned());
            }
        } else if section == "packages"
            && let Some(rest) = line.strip_prefix("    \"")
            && let Some((key, after)) = rest.split_once("\": [\"")
            && let Some((spec, tail)) = after.split_once('"')
            && let Some((name, version)) = spec.rsplit_once('@').filter(|(n, _)| !n.is_empty())
        {
            let deps = tail
                .split_once("\"dependencies\": {")
                .and_then(|(_, d)| d.split_once('}'))
                .map(|(d, _)| {
                    d.split(',')
                        .filter_map(|kv| quoted(kv.trim()))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            entries.insert(
                key.to_owned(),
                ((name.to_owned(), version.to_owned()), deps),
            );
        }
    }
    if roots.is_empty() {
        return Err("bun.lock: no runtime dependencies found".to_owned());
    }
    let mut out = BTreeSet::new();
    let mut stack = roots;
    let mut seen = BTreeSet::new();
    while let Some(key) = stack.pop() {
        if !seen.insert(key.clone()) {
            continue;
        }
        let (pkg, deps) = entries
            .get(&key)
            .ok_or_else(|| format!("bun.lock: no package entry for `{key}`"))?;
        out.insert(pkg.clone());
        for d in deps {
            let nested = std::iter::successors(Some(key.as_str()), |k| enclosing(k))
                .map(|k| format!("{k}/{d}"))
                .find(|k| entries.contains_key(k));
            stack.push(nested.unwrap_or_else(|| d.clone()));
        }
    }
    Ok(out)
}

/// The package that holds `key`: `a` for `a/b` and for `a/@scope/b`, none for `@scope/b`.
fn enclosing(key: &str) -> Option<&str> {
    let (head, _) = key.rsplit_once('/')?;
    let scope = head.rfind('/').map_or(0, |i| i + 1);
    if head[scope..].starts_with('@') {
        head[..scope].strip_suffix('/')
    } else {
        Some(head)
    }
}

fn quoted(s: &str) -> Option<&str> {
    s.strip_prefix('"')?.split_once('"').map(|(q, _)| q)
}

pub fn normalise_text(text: &str) -> String {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.join("\n").trim_matches('\n').to_owned()
}

pub fn is_licence_file(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let code = [".RS", ".JS", ".TS", ".JSON", ".TOML", ".MJS", ".CJS"]
        .iter()
        .any(|e| upper.ends_with(e));
    !code
        && [
            "LICENSE",
            "LICENCE",
            "COPYING",
            "NOTICE",
            "UNLICENSE",
            "COPYRIGHT",
        ]
        .iter()
        .any(|p| upper.starts_with(p))
}

const APACHE_APPENDIX: &str = "APPENDIX: How to apply the Apache License to your work.

To apply the Apache License to your work, attach the following boilerplate notice, with the
fields enclosed by brackets \"[]\" replaced with your own identifying information. (Don't include
the brackets!) The text should be enclosed in the appropriate comment syntax for the file format.
We also recommend that a file or class name and description of purpose be included on the same
\"printed page\" as the copyright notice for easier identification within third-party archives.";
const APACHE_NOTICE: &str = "Licensed under the Apache License, Version 2.0 (the \"License\");
you may not use this file except in compliance with the License. You may obtain a copy of the
License at http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software distributed under the License
is distributed on an \"AS IS\" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express
or implied. See the License for the specific language governing permissions and limitations under
the License.";

/// Splits an MIT or Apache-2.0 file into its own lines (the copyright holders) and the licence
/// body. `None` for any other text.
fn split_standard(text: &str) -> Option<(Vec<String>, String)> {
    if let Some(at) = text.find("Permission is hereby granted") {
        if text[..at].contains("=====") {
            return None;
        }
        let own = text[..at]
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect();
        return Some((own, text[at..].to_owned()));
    }
    const END: &str = "END OF TERMS AND CONDITIONS";
    let (body, rest) = text.split_at(text.find(END)? + END.len());
    let start = body.find("Apache License")?;
    if !body[..start].trim().is_empty() {
        return None;
    }
    let (own, tail): (Vec<&str>, Vec<&str>) = rest
        .lines()
        .map(str::trim)
        .partition(|l| l.starts_with("Copyright"));
    let tail = collapse(&tail.join(" "))
        .replace("{}", "[]")
        .replace("https:", "http:");
    let tail = tail
        .strip_prefix(&collapse(APACHE_APPENDIX))
        .unwrap_or(&tail);
    let tail = tail.trim();
    if !tail.is_empty() && tail != collapse(APACHE_NOTICE) {
        return None;
    }
    let own = own
        .into_iter()
        .filter(|l| !l.contains("[yyyy]") && !l.contains("{yyyy}"))
        .map(str::to_owned)
        .collect();
    Some((own, body[start..].to_owned()))
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Merges the texts that share a standard body. A package's own lines are kept in full, except the
/// ones that another of its files already gave.
pub fn fold_standard(
    texts: BTreeMap<String, BTreeSet<Package>>,
) -> BTreeMap<String, BTreeSet<Package>> {
    let mut out = BTreeMap::new();
    let mut folded: BTreeMap<String, (String, BTreeMap<Package, Vec<String>>)> = BTreeMap::new();
    for (text, pkgs) in texts {
        let Some((own, body)) = split_standard(&text) else {
            out.entry(text).or_insert_with(BTreeSet::new).extend(pkgs);
            continue;
        };
        let entry = folded
            .entry(collapse(&body))
            .or_insert_with(|| (body, BTreeMap::new()));
        for p in pkgs {
            let lines = entry.1.entry(p).or_default();
            let known = lines.clone();
            lines.extend(own.iter().filter(|l| !known.contains(l)).cloned());
        }
    }
    for (_, (body, owners)) in folded {
        let mut block = String::new();
        for ((n, v), lines) in &owners {
            if !lines.is_empty() {
                block.push_str(&format!("{n} {v}: {}\n", lines.join(" / ")));
            }
        }
        if !block.is_empty() {
            block.push('\n');
        }
        block.push_str(&body);
        out.entry(block)
            .or_insert_with(BTreeSet::new)
            .extend(owners.into_keys());
    }
    out
}

pub fn render(
    cargo: &Packages,
    bun: &Packages,
    texts: &BTreeMap<String, BTreeSet<Package>>,
    missing: &BTreeMap<Package, String>,
) -> String {
    let mut s = String::from(
        "Third-party notices for blackops3patch\n\
         \n\
         blackops3patch is licensed AGPL-3.0-or-later (LICENSE). Its release files contain code\n\
         from the packages below, each under the licence its authors declare; where a package\n\
         offers a choice (`A OR B`), it is used under an option compatible with\n\
         AGPL-3.0-or-later. The licence texts and notices those packages ship follow the lists.\n\
         \n\
         Generated by `cargo xtask notices`; `cargo xtask check` fails when it is stale.\n",
    );
    for (heading, pkgs) in [(RUST_HEADING, cargo), (JS_HEADING, bun)] {
        s.push_str(&format!("\n{heading}{} packages ==\n", pkgs.len()));
        for ((name, version), licence) in pkgs {
            s.push_str(&format!("{name} {version} {licence}\n"));
        }
    }
    s.push_str(&format!("\n{TEXTS_HEADING}\n"));
    let mut groups: Vec<(&BTreeSet<Package>, &String)> =
        texts.iter().map(|(t, p)| (p, t)).collect();
    groups.sort();
    for (pkgs, text) in groups {
        s.push_str(&text_block(&label(pkgs), text));
    }
    for (what, text) in BUNDLED {
        s.push_str(&text_block(what, text));
    }
    if !missing.is_empty() {
        let names: BTreeSet<Package> = missing.keys().cloned().collect();
        s.push_str(&format!("\n{NO_FILE}{} ---\n", label(&names)));
        for ((n, v), detail) in missing {
            s.push_str(&format!("{n} {v}: {detail}\n"));
        }
    }
    s
}

fn text_block(used_by: &str, text: &str) -> String {
    format!("\n{USED_BY}{used_by} ---\n{}\n", escaped(text))
}

fn escaped(text: &str) -> String {
    text.split('\n')
        .map(|l| {
            if l.starts_with(USED_BY) || l.starts_with("== ") {
                format!(" {l}")
            } else {
                l.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn label(pkgs: &BTreeSet<Package>) -> String {
    pkgs.iter()
        .map(|(n, v)| format!("{n} {v}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Clone, Copy)]
enum Section {
    Rust,
    Js,
    Texts,
}

pub fn parse(text: &str) -> Result<(Packages, Packages, BTreeSet<Package>), String> {
    let (mut cargo, mut bun, mut covered) = (Packages::new(), Packages::new(), BTreeSet::new());
    let mut section: Option<Section> = None;
    for (i, line) in text.lines().enumerate() {
        if line.starts_with(RUST_HEADING) {
            section = Some(Section::Rust);
            continue;
        } else if line.starts_with(JS_HEADING) {
            section = Some(Section::Js);
            continue;
        } else if line == TEXTS_HEADING {
            section = Some(Section::Texts);
            continue;
        } else if line.starts_with("== ") && !matches!(section, Some(Section::Texts)) {
            return Err(format!("line {}: unknown section `{line}`", i + 1));
        }
        let map = match section {
            None => continue,
            Some(Section::Texts) => {
                let names = line
                    .strip_prefix(NO_FILE)
                    .or_else(|| line.strip_prefix(USED_BY))
                    .and_then(|l| l.strip_suffix(" ---"))
                    .filter(|l| !BUNDLED.iter().any(|(what, _)| l == what));
                for item in names.into_iter().flat_map(|l| l.split(", ")) {
                    if let Some((n, v)) = item.split_once(' ') {
                        covered.insert((n.to_owned(), v.to_owned()));
                    }
                }
                continue;
            }
            Some(Section::Rust) => &mut cargo,
            Some(Section::Js) => &mut bun,
        };
        if line.trim().is_empty() {
            continue;
        }
        let mut it = line.splitn(3, ' ');
        let (Some(name), Some(version), Some(licence)) = (it.next(), it.next(), it.next()) else {
            return Err(format!(
                "line {}: not `name version licence`: `{line}`",
                i + 1
            ));
        };
        map.insert((name.to_owned(), version.to_owned()), licence.to_owned());
    }
    Ok((cargo, bun, covered))
}

pub fn problems(text: &str, cargo: &BTreeSet<Package>, bun: &BTreeSet<Package>) -> Vec<String> {
    let (have_cargo, have_bun, covered) = match parse(text) {
        Ok(p) => p,
        Err(e) => return vec![format!("{NOTICE_FILE}: {e}")],
    };
    let mut out = Vec::new();
    for (what, licence) in BUNDLED {
        if !text.contains(&text_block(what, licence)) {
            out.push(format!(
                "{NOTICE_FILE}: {what} has no current licence text; run `cargo xtask notices`"
            ));
        }
    }
    for (kind, want, have) in [
        ("the shipped crates", cargo, &have_cargo),
        ("the UI's runtime packages", bun, &have_bun),
    ] {
        for k in want.iter().filter(|k| !have.contains_key(*k)) {
            out.push(format!(
                "{NOTICE_FILE}: {} {} is in {kind} but not listed; run `cargo xtask notices`",
                k.0, k.1
            ));
        }
        for (k, licence) in have {
            if !want.contains(k) {
                out.push(format!(
                    "{NOTICE_FILE}: {} {} is listed but not in {kind}; run `cargo xtask notices`",
                    k.0, k.1
                ));
            }
            if licence.trim().is_empty() || licence.starts_with(UNKNOWN) {
                out.push(format!(
                    "{NOTICE_FILE}: {} {} has no declared licence",
                    k.0, k.1
                ));
            }
            if !covered.contains(k) {
                out.push(format!(
                    "{NOTICE_FILE}: {} {} has no licence text section; run `cargo xtask notices`",
                    k.0, k.1
                ));
            }
        }
    }
    out
}

pub fn manifest_authors(manifest: &str) -> Vec<String> {
    let Ok(doc) = manifest.parse::<toml::Table>() else {
        return Vec::new();
    };
    doc.get("package")
        .and_then(|p| p.get("authors"))
        .and_then(toml::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

pub fn manifest_licence(manifest: &str) -> Option<String> {
    let doc: toml::Table = manifest.parse().ok()?;
    let pkg = doc.get("package")?.as_table()?;
    if let Some(l) = pkg.get("license").and_then(toml::Value::as_str) {
        return Some(l.to_owned());
    }
    pkg.get("license-file")
        .and_then(toml::Value::as_str)
        .map(|f| format!("see {f}"))
}

pub fn package_json_licence(json: &str) -> Option<String> {
    let mut rest = json_after(json, "license")?;
    if rest.starts_with('{') {
        rest = json_after(rest, "type")?;
    }
    let (value, _) = rest.strip_prefix('"')?.split_once('"')?;
    (!value.is_empty()).then(|| value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUN: &str = r#"{
  "lockfileVersion": 2,
  "workspaces": {
    "": {
      "name": "blackops3patch-ui",
      "dependencies": {
        "react-dom": "^19.0.0",
      },
      "devDependencies": {
        "vite": "^8.0.0",
      },
    },
  },
  "packages": {
    "react-dom": ["react-dom@19.3.1", "", { "dependencies": { "scheduler": "^0.28.0" }, "peerDependencies": { "react": "^19" } }, "sha512-x"],

    "scheduler": ["scheduler@0.28.0", "", {}, "sha512-y"],

    "vite": ["vite@8.3.8", "", { "dependencies": { "rolldown": "1" } }, "sha512-z"],
  }
}
"#;

    fn pk(v: &[(&str, &str)]) -> BTreeSet<Package> {
        v.iter().map(|(a, b)| ((*a).into(), (*b).into())).collect()
    }

    #[test]
    fn tree_output_keeps_third_party_versions() {
        let out = "zeroize v1.9.1\nblackops3patch v0.1.0 (/w/crates/blackops3patch)\n\
                   zeroize v1.9.1 (*)\nwarning: x\nwindows-sys v0.61.2\n";
        assert_eq!(
            tree_packages(out),
            pk(&[("windows-sys", "0.61.2"), ("zeroize", "1.9.1")])
        );
    }

    #[test]
    fn bun_runtime_follows_dependencies_only() {
        assert_eq!(
            bun_runtime(BUN),
            Ok(pk(&[("react-dom", "19.3.1"), ("scheduler", "0.28.0")]))
        );
    }

    #[test]
    fn bun_runtime_takes_the_nearest_copy_of_a_nested_package() {
        let lock = r#"
  "workspaces": {
    "": {
      "dependencies": {
        "@s/a": "1",
      },
    },
  },
  "packages": {
    "@s/a": ["@s/a@1.0.0", "", { "dependencies": { "@s/b": "1", "d": "2" } }, "sha512-a"],

    "@s/b": ["@s/b@9.0.0", "", {}, "sha512-b"],

    "d": ["d@1.0.0", "", {}, "sha512-c"],

    "e": ["e@1.0.0", "", {}, "sha512-d"],

    "@s/a/@s/b": ["@s/b@1.0.0", "", { "dependencies": { "d": "2", "e": "1" } }, "sha512-e"],

    "@s/a/d": ["d@2.0.0", "", {}, "sha512-f"],
"#;
        assert_eq!(
            bun_runtime(lock),
            Ok(pk(&[
                ("@s/a", "1.0.0"),
                ("@s/b", "1.0.0"),
                ("d", "2.0.0"),
                ("e", "1.0.0")
            ]))
        );
    }

    #[test]
    fn bun_runtime_refuses_a_lock_file_it_cannot_follow() {
        let no_scheduler = BUN.replace("    \"scheduler\": [", "    \"other\": [");
        assert!(bun_runtime(&no_scheduler).is_err_and(|e| e.contains("`scheduler`")));
        let no_root = BUN.replace("    \"react-dom\": [", "    \"other\": [");
        assert!(bun_runtime(&no_root).is_err_and(|e| e.contains("`react-dom`")));
        assert!(bun_runtime("{}").is_err());
    }

    #[test]
    fn bun_runtime_skips_dev_tools_and_their_platform_packages() {
        let lock = r#"{
  "lockfileVersion": 2,
  "workspaces": {
    "": {
      "dependencies": {
        "react": "^19.0.0",
      },
      "devDependencies": {
        "@types/react": "^19.3.3",
        "typescript": "^7.0.2",
      },
    },
  },
  "packages": {
    "@types/react": ["@types/react@19.3.3", "", { "dependencies": { "csstype": "^3.2.2" } }, "sha512-a"],

    "@typescript/typescript-linux-x64": ["@typescript/typescript-linux-x64@7.0.2", "", { "os": "linux", "cpu": "x64" }, "sha512-b"],

    "csstype": ["csstype@3.2.3", "", {}, "sha512-c"],

    "react": ["react@19.3.1", "", {}, "sha512-d"],

    "typescript": ["typescript@7.0.2", "", { "optionalDependencies": { "@typescript/typescript-linux-x64": "7.0.2" }, "bin": { "tsc": "bin/tsc" } }, "sha512-e"],
  }
}
"#;
        assert_eq!(bun_runtime(lock), Ok(pk(&[("react", "19.3.1")])));
    }

    #[test]
    fn licence_files_by_name() {
        for yes in [
            "LICENSE",
            "LICENSE-MIT",
            "license.txt",
            "COPYING",
            "NOTICE",
            "UNLICENSE",
        ] {
            assert!(is_licence_file(yes), "{yes}");
        }
        for no in [
            "README.md",
            "license.rs",
            "src",
            "licenses.json",
            "Cargo.toml",
        ] {
            assert!(!is_licence_file(no), "{no}");
        }
        assert_eq!(normalise_text("\u{feff}\r\nMIT  \r\nx\r\n\r\n"), "MIT\nx");
    }

    #[test]
    fn render_and_parse_round_trip_and_problems_are_per_line() {
        let cargo: Packages = [(
            ("zeroize".to_owned(), "1.9.1".to_owned()),
            "Apache-2.0 OR MIT".to_owned(),
        )]
        .into();
        let bun: Packages = [(("react".to_owned(), "19.3.1".to_owned()), "MIT".to_owned())].into();
        let texts: BTreeMap<String, BTreeSet<Package>> =
            [("MIT text".to_owned(), pk(&[("zeroize", "1.9.1")]))].into();
        let missing = [(("react".to_owned(), "19.3.1".to_owned()), "MIT".to_owned())].into();
        let text = render(&cargo, &bun, &texts, &missing);
        let (c, b, covered) = parse(&text).unwrap();
        assert_eq!((c, b), (cargo, bun));
        assert_eq!(covered, pk(&[("react", "19.3.1"), ("zeroize", "1.9.1")]));
        let want_cargo = pk(&[("zeroize", "1.9.1")]);
        let want_bun = pk(&[("react", "19.3.1")]);
        assert!(problems(&text, &want_cargo, &want_bun).is_empty());
        let (what, _) = BUNDLED[0];
        for stale in [
            text.replace(what, "Another loader"),
            text.replace("Microsoft Corporation", "Another"),
        ] {
            let p = problems(&stale, &want_cargo, &want_bun);
            assert_eq!(p.len(), 1, "{p:?}");
            assert!(p[0].contains(what), "{p:?}");
        }
        let p = problems(&text, &pk(&[("zeroize", "1.9.2")]), &want_bun);
        assert_eq!(p.len(), 2, "{p:?}");
        assert!(
            p.iter()
                .any(|l| l.contains("zeroize 1.9.2") && l.contains("not listed"))
        );
        let bad = text.replace("Apache-2.0 OR MIT", UNKNOWN);
        assert_eq!(problems(&bad, &want_cargo, &want_bun).len(), 1);
        let untexted = text.replace("--- zeroize 1.9.1 ---", "");
        assert!(
            problems(&untexted, &want_cargo, &want_bun)
                .iter()
                .any(|l| l.contains("no licence text"))
        );
        assert!(!problems("== Rust crates: 1 ==\nbroken\n", &pk(&[]), &pk(&[])).is_empty());
    }

    #[test]
    fn text_lines_that_look_like_structure_stay_text() {
        let cargo: Packages = [(("a".to_owned(), "1".to_owned()), "MIT".to_owned())].into();
        let texts: BTreeMap<String, BTreeSet<Package>> = [(
            "== Terms ==\n--- b 2 ---\nbody".to_owned(),
            pk(&[("a", "1")]),
        )]
        .into();
        let text = render(&cargo, &Packages::new(), &texts, &BTreeMap::new());
        assert!(
            text.contains("\n == Terms ==\n --- b 2 ---\nbody\n"),
            "{text}"
        );
        let (c, _, covered) = parse(&text).unwrap();
        assert_eq!(c, cargo);
        assert_eq!(covered, pk(&[("a", "1")]), "the text line names no package");
        let raw = text.replace(" == Terms ==", "== Terms ==");
        assert!(parse(&raw).is_ok());
        assert!(parse("== Bogus ==\n").is_err());
    }

    #[test]
    fn apache_split_needs_the_title_inside_its_own_body() {
        let gpl_then_apache = "GNU GENERAL PUBLIC LICENSE\nEND OF TERMS AND CONDITIONS\n\
                               Also see the Apache License.\n";
        assert_eq!(split_standard(gpl_then_apache), None);
        let apache = "Apache License\nVersion 2.0\nEND OF TERMS AND CONDITIONS\n\
                      Copyright 2020 A\nCopyright [yyyy] [name]\n";
        let (own, body) = split_standard(apache).unwrap();
        assert_eq!(own, vec!["Copyright 2020 A".to_owned()]);
        assert!(body.starts_with("Apache License") && body.ends_with("CONDITIONS"));
    }

    #[test]
    fn an_apache_file_with_terms_outside_its_body_is_kept_whole() {
        let body = "Apache License\nVersion 2.0\nEND OF TERMS AND CONDITIONS\n";
        let appendix = format!("{APACHE_APPENDIX}\n\nCopyright [yyyy] [name]\n\n{APACHE_NOTICE}\n");
        let braces = appendix
            .replace("[]", "{}")
            .replace("[yyyy] [name]", "{yyyy} {name}")
            .replace("http:", "https:");
        for tail in ["", APACHE_NOTICE, &appendix, &braces] {
            let (own, kept) = split_standard(&format!("  {body}{tail}")).expect(tail);
            assert!(own.is_empty() && kept == body.trim_end(), "{tail}");
        }
        let exception = "---- LLVM Exceptions to the Apache 2.0 License ----\nAs an exception, \
                         portions embedded into an Object form.\n";
        for whole in [
            format!("{body}{appendix}{exception}"),
            format!("{body}{exception}"),
            format!("{body}Copyright 2020 A\n  and the terms of B\n"),
            format!("Extra terms\n{body}"),
        ] {
            assert_eq!(split_standard(&whole), None, "{whole}");
            let texts = [(whole.clone(), pk(&[("a", "1")]))].into();
            assert!(fold_standard(texts).contains_key(&whole));
        }
    }

    #[test]
    fn standard_bodies_fold_and_keep_each_copyright() {
        let mit = |who: &str| {
            format!(
                "MIT License\n\nCopyright (c) {who}\n\nPermission is hereby granted, free of \
                 charge.\nTHE SOFTWARE IS PROVIDED \"AS IS\"."
            )
        };
        let texts: BTreeMap<String, BTreeSet<Package>> = [
            (mit("A"), pk(&[("a", "1")])),
            (mit("B").replace(" free", "  free"), pk(&[("b", "2")])),
            (mit("B").replace(" free", "   free"), pk(&[("b", "2")])),
            (mit("C\nand\nD\nand\nE"), pk(&[("d", "4")])),
            ("Unlicense".to_owned(), pk(&[("c", "3")])),
        ]
        .into();
        let out = fold_standard(texts);
        assert_eq!(out.len(), 2);
        let (block, pkgs) = out.iter().find(|(t, _)| t.contains("Permission")).unwrap();
        assert_eq!(pkgs, &pk(&[("a", "1"), ("b", "2"), ("d", "4")]));
        assert!(block.contains("a 1: MIT License / Copyright (c) A"));
        assert!(block.contains("b 2: MIT License / Copyright (c) B\n"));
        assert!(block.contains("Copyright (c) C / and / D / and / E\n"));
        assert_eq!(block.matches("Permission").count(), 1);
    }

    #[test]
    fn a_combined_file_with_an_mit_part_is_kept_whole() {
        let whole = "=====\nmatching.go\n\nOther terms.\n\n=====\nCopyright (c) A\n\n\
                     Permission is hereby granted, free of charge.";
        assert_eq!(split_standard(whole), None);
        let texts = [(whole.to_owned(), pk(&[("a", "1")]))].into();
        assert!(fold_standard(texts).contains_key(whole));
    }

    #[test]
    fn licence_readers() {
        assert_eq!(
            manifest_licence("[package]\nname=\"a\"\nlicense = \"MIT OR Apache-2.0\"\n").as_deref(),
            Some("MIT OR Apache-2.0")
        );
        assert_eq!(
            manifest_licence("[package]\nname=\"a\"\nlicense-file = \"LICENSE.md\"\n").as_deref(),
            Some("see LICENSE.md")
        );
        assert_eq!(
            package_json_licence("{\"name\":\"a\",\"license\": \"ISC\"}").as_deref(),
            Some("ISC")
        );
        assert_eq!(
            package_json_licence("{\"license\": {\"type\": \"MIT\", \"url\": \"x\"}}").as_deref(),
            Some("MIT")
        );
        assert_eq!(package_json_licence("{\"name\":\"a\"}"), None);
    }

    #[test]
    fn the_checked_in_notice_lists_the_ui_runtime_and_texts_for_all() {
        let text = include_str!("../../THIRD-PARTY-NOTICES.txt");
        let (cargo, bun, covered) = parse(text).unwrap();
        let want_bun = bun_runtime(include_str!("../../installer/ui/bun.lock")).unwrap();
        assert_eq!(bun.keys().cloned().collect::<BTreeSet<_>>(), want_bun);
        assert!(!cargo.is_empty());
        assert!(cargo.keys().chain(bun.keys()).all(|k| covered.contains(k)));
    }
}
