// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

use crate::error::ErrorCode;

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResumeAction {
    Install,
    Uninstall,
}

impl ResumeAction {
    fn word(self) -> &'static str {
        match self {
            ResumeAction::Install => "install",
            ResumeAction::Uninstall => "uninstall",
        }
    }

    fn parse(v: &str) -> Option<Self> {
        [ResumeAction::Install, ResumeAction::Uninstall]
            .into_iter()
            .find(|a| a.word() == v)
    }
}

#[cfg_attr(feature = "specta", derive(specta::Type))]
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct StartupArgs {
    pub dir: Option<String>,
    pub resume: Option<ResumeAction>,
    pub settings_unsaved: bool,
    #[serde(skip)]
    pub wait_pid: Option<u32>,
    pub refused: Option<ErrorCode>,
}

const SETTINGS_UNSAVED: &str = "--settings-unsaved";

pub fn parse_startup_args<I: IntoIterator<Item = String>>(args: I) -> StartupArgs {
    let mut out = StartupArgs::default();
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dir" => out.dir = it.next(),
            "--wait-pid" => out.wait_pid = it.next().and_then(|v| v.parse().ok()),
            SETTINGS_UNSAVED => out.settings_unsaved = true,
            "--resume" => out.resume = it.next().and_then(|v| ResumeAction::parse(&v)),
            _ => {}
        }
    }
    out
}

pub fn checked(mut args: StartupArgs) -> StartupArgs {
    args.refused = args
        .dir
        .as_deref()
        .and_then(|d| crate::guard::require_game_dir(std::path::Path::new(d)).err())
        .map(|e| ErrorCode::from_io(&e));
    if args.refused.is_some() {
        args.dir = None;
    }
    args
}

pub fn elevation_params(
    dir: &str,
    resume: ResumeAction,
    settings_unsaved: bool,
    pid: u32,
) -> String {
    let mut params = format!(
        "--dir {} --resume {} --wait-pid {pid}",
        quote_arg(dir),
        resume.word()
    );
    if settings_unsaved {
        params.push(' ');
        params.push_str(SETTINGS_UNSAVED);
    }
    params
}

/// The inverse of CommandLineToArgvW for one argument; backslashes double only before a quote.
fn quote_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', 2 * backslashes + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', backslashes));
                out.push(c);
                backslashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', 2 * backslashes));
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{stub_game_dir, tmpdir};

    #[test]
    fn checked_drops_a_dir_that_is_not_the_games() {
        let game = stub_game_dir("startup");
        let plain = tmpdir("startup-plain");
        let args = |dir: Option<String>| StartupArgs {
            dir,
            resume: Some(ResumeAction::Uninstall),
            settings_unsaved: true,
            wait_pid: Some(7),
            refused: None,
        };
        let refused = StartupArgs {
            refused: Some(ErrorCode::NotAGameDir),
            ..args(None)
        };
        let g = game.to_str().unwrap().to_string();
        assert_eq!(checked(args(Some(g.clone()))), args(Some(g)));
        assert_eq!(
            checked(args(Some(plain.to_str().unwrap().to_string()))),
            refused
        );
        assert_eq!(
            checked(args(Some(
                plain.join("missing").to_str().unwrap().to_string()
            ))),
            refused
        );
        assert_eq!(checked(args(None)), args(None));
    }

    fn split_like_commandlinetoargvw(s: &str) -> Vec<String> {
        let chars: Vec<char> = s.chars().collect();
        let mut args = Vec::new();
        let mut cur = String::new();
        let mut in_arg = false;
        let mut quoted = false;
        let mut i = 0;
        while let Some(&c) = chars.get(i) {
            match c {
                ' ' | '\t' if !quoted => {
                    if in_arg {
                        args.push(std::mem::take(&mut cur));
                        in_arg = false;
                    }
                    i += 1;
                }
                '\\' => {
                    let n = chars[i..].iter().take_while(|&&c| c == '\\').count();
                    i += n;
                    in_arg = true;
                    if chars.get(i) == Some(&'"') {
                        cur.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            cur.push('"');
                            i += 1;
                        }
                    } else {
                        cur.extend(std::iter::repeat_n('\\', n));
                    }
                }
                '"' => {
                    in_arg = true;
                    if quoted && chars.get(i + 1) == Some(&'"') {
                        cur.push('"');
                        i += 2;
                    } else {
                        quoted = !quoted;
                        i += 1;
                    }
                }
                _ => {
                    cur.push(c);
                    in_arg = true;
                    i += 1;
                }
            }
        }
        if in_arg {
            args.push(cur);
        }
        args
    }

    #[test]
    fn split_like_commandlinetoargvw_matches_the_documented_examples() {
        let split = split_like_commandlinetoargvw;
        assert_eq!(split(r#""a b c" d e"#), ["a b c", "d", "e"]);
        assert_eq!(split(r#""ab\"c" "\\" d"#), [r#"ab"c"#, r"\", "d"]);
        assert_eq!(split(r#"a\\\b d"e f"g h"#), [r"a\\\b", "de fg", "h"]);
        assert_eq!(split(r#"a\\\"b c d"#), [r#"a\"b"#, "c", "d"]);
        assert_eq!(split(r#"a\\\\"b c" d e"#), [r"a\\b c", "d", "e"]);
    }

    #[test]
    fn elevation_params_round_trip_through_windows_argv_rules() {
        for dir in [
            r"C:\Program Files (x86)\Steam\steamapps\common\Call of Duty Black Ops III",
            r"D:\Games\BO3\",
            r"E:\a b\c\\",
            "C:\\Users\\Zo\u{eb}\\OneDrive - Contoso\\Spiele\\Black Ops \u{2162}",
            r"\\nas\games\steamapps\common\Call of Duty Black Ops III",
            r"\\?\C:\Games\BO3",
            r"\\?\UNC\nas\games\BO3\",
            r#"C:\odd"quote\BO3"#,
            "C:\\tab\there",
        ] {
            for (resume, unsaved) in [
                (ResumeAction::Install, false),
                (ResumeAction::Install, true),
                (ResumeAction::Uninstall, false),
            ] {
                let p = elevation_params(dir, resume, unsaved, 4242);
                let back = parse_startup_args(split_like_commandlinetoargvw(&p));
                assert_eq!(back.dir.as_deref(), Some(dir), "{p}");
                assert_eq!(back.resume, Some(resume), "{p}");
                assert_eq!(back.settings_unsaved, unsaved, "{p}");
                assert_eq!(back.wait_pid, Some(4242));
            }
        }
    }

    #[test]
    fn parse_ignores_unknown_and_keeps_the_last_dir() {
        let a = parse_startup_args(["--x", "--dir", "a", "--dir", "b"].map(String::from));
        assert_eq!(
            (a.dir.as_deref(), a.resume, a.wait_pid),
            (Some("b"), None, None)
        );
    }

    #[test]
    fn the_resume_action_is_the_one_asked_for() {
        let un =
            parse_startup_args(["--dir", "D:\\BO3", "--resume", "uninstall"].map(String::from));
        assert_eq!(un.resume, Some(ResumeAction::Uninstall));
        let p = elevation_params("D:\\BO3", ResumeAction::Uninstall, false, 1);
        assert!(p.contains("--resume uninstall"), "{p}");
        assert!(
            !p.contains("--resume install") && !p.contains("--resume-install"),
            "{p}"
        );
        for bad in [
            &["--resume"][..],
            &["--resume", "x"],
            &["--resume-install"],
            &["--resume", "Install"],
        ] {
            let a = parse_startup_args(bad.iter().map(|s| s.to_string()));
            assert_eq!(a.resume, None, "{bad:?}");
        }
    }

    #[test]
    fn parse_rejects_a_bad_pid_and_a_trailing_flag() {
        let a = parse_startup_args(["--wait-pid", "x", "--dir"].map(String::from));
        assert_eq!((a.dir, a.wait_pid), (None, None));
        assert_eq!(
            parse_startup_args(Vec::<String>::new()),
            StartupArgs::default()
        );
    }
}
