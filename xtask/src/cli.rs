// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Profile {
    Release,
    InGameDebug,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Command {
    Build { profile: Profile, devdump: bool },
    Check { fast: bool },
    Test,
    Fuzz(Vec<String>),
    Dist { installer: bool, zip: bool },
    Protections { run: bool },
    Locate(LocateQuery),
    Disasm { at: String, len: Option<u32> },
    VerifyRedirects,
    Notices,
    Bindings,
    Help,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LocateQuery {
    Name(String),
    String(String),
    Pattern(String),
}

pub fn parse(args: &[String]) -> Result<Command, String> {
    let Some((cmd, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    match cmd.as_str() {
        "help" | "--help" | "-h" => no_args(rest, Command::Help),
        "check" => match rest {
            [] => Ok(Command::Check { fast: false }),
            [a] if a == "--fast" => Ok(Command::Check { fast: true }),
            [a, ..] => Err(format!("unexpected argument `{a}`")),
        },
        "test" => no_args(rest, Command::Test),
        "fuzz" => Ok(Command::Fuzz(rest.to_vec())),
        "build" => {
            let f = Flags::parse(rest, &["--debug", "--release", "--devdump"])?;
            Ok(Command::Build {
                profile: if f.debug {
                    Profile::InGameDebug
                } else {
                    Profile::Release
                },
                devdump: f.devdump,
            })
        }
        "dist" => {
            if rest.iter().any(|a| a.starts_with("--devdump")) {
                return Err(String::from(DEVDUMP_NEVER_DISTRIBUTED));
            }
            let f = Flags::parse(rest, &["--no-installer", "--zip"])?;
            Ok(Command::Dist {
                installer: !f.no_installer,
                zip: f.zip,
            })
        }
        "protections" => match rest {
            [] => Ok(Command::Protections { run: false }),
            [a] if a == "--run" => Ok(Command::Protections { run: true }),
            [a, ..] => Err(format!("unexpected argument `{a}`")),
        },
        "locate" => locate(rest),
        "disasm" => disasm(rest),
        "verify-redirects" => no_args(rest, Command::VerifyRedirects),
        "notices" => no_args(rest, Command::Notices),
        "bindings" => no_args(rest, Command::Bindings),
        other => Err(format!("unknown command `{other}`")),
    }
}

const DEVDUMP_NEVER_DISTRIBUTED: &str = "--devdump is for `cargo xtask build` only: a devdump DLL \
     is never staged, zipped or embedded in an installer";

const LOCATE_USAGE: &str =
    "usage: cargo xtask locate <addr-name | --string <text> | --pattern <hex bytes, ?? wildcards>>";

fn locate(rest: &[String]) -> Result<Command, String> {
    let q = match rest {
        [flag, v] if flag == "--string" => LocateQuery::String(v.clone()),
        [flag, v] if flag == "--pattern" => LocateQuery::Pattern(v.clone()),
        [one] => match one.split_once('=') {
            Some(("--string", v)) => LocateQuery::String(v.to_owned()),
            Some(("--pattern", v)) => LocateQuery::Pattern(v.to_owned()),
            _ if one.starts_with("--") => return Err(LOCATE_USAGE.to_owned()),
            _ => LocateQuery::Name(one.clone()),
        },
        _ => return Err(LOCATE_USAGE.to_owned()),
    };
    Ok(Command::Locate(q))
}

fn disasm(rest: &[String]) -> Result<Command, String> {
    const USAGE: &str = "usage: cargo xtask disasm <rva | addr-name> [len, decimal or 0x hex]";
    let (at, len) = match rest {
        [at] => (at, None),
        [at, len] => {
            let n = match len.strip_prefix("0x") {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => len.parse(),
            }
            .map_err(|_| format!("bad length `{len}`\n{USAGE}"))?;
            if n == 0 || n > crate::locate::MAX_DISASM_LEN {
                return Err(format!(
                    "length must be 1..=0x{:X}",
                    crate::locate::MAX_DISASM_LEN
                ));
            }
            (at, Some(n))
        }
        _ => return Err(USAGE.to_owned()),
    };
    Ok(Command::Disasm {
        at: at.clone(),
        len,
    })
}

fn no_args(rest: &[String], cmd: Command) -> Result<Command, String> {
    match rest.first() {
        None => Ok(cmd),
        Some(a) => Err(format!("unexpected argument `{a}`")),
    }
}

struct Flags {
    debug: bool,
    no_installer: bool,
    zip: bool,
    devdump: bool,
}

impl Flags {
    fn parse(args: &[String], allowed: &[&str]) -> Result<Flags, String> {
        let (mut debug, mut release, mut no_installer, mut zip, mut devdump) =
            (false, false, false, false, false);
        for a in args {
            match a.as_str() {
                s if allowed.contains(&s) => match s {
                    "--debug" => debug = true,
                    "--release" => release = true,
                    "--zip" => zip = true,
                    "--devdump" => devdump = true,
                    _ => no_installer = true,
                },
                other => return Err(format!("unexpected argument `{other}`")),
            }
        }
        if debug && release {
            return Err(String::from("--debug and --release are exclusive"));
        }
        Ok(Flags {
            debug,
            no_installer,
            zip,
            devdump,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Command, String> {
        let v: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
        parse(&v)
    }

    #[test]
    fn no_arguments_is_help() {
        assert_eq!(p(&[]), Ok(Command::Help));
        assert_eq!(p(&["help"]), Ok(Command::Help));
        assert_eq!(p(&["--help"]), Ok(Command::Help));
        assert_eq!(p(&["-h"]), Ok(Command::Help));
    }

    #[test]
    fn fuzz_passes_its_arguments_on() {
        assert_eq!(p(&["fuzz"]), Ok(Command::Fuzz(vec![])));
        let args = ["conf", "--seconds", "5"].map(str::to_owned).to_vec();
        assert_eq!(
            p(&["fuzz", "conf", "--seconds", "5"]),
            Ok(Command::Fuzz(args))
        );
    }

    #[test]
    fn build_defaults_to_release() {
        assert_eq!(
            p(&["build"]),
            Ok(Command::Build {
                profile: Profile::Release,
                devdump: false
            })
        );
        assert_eq!(p(&["build", "--release"]), p(&["build"]));
        assert_eq!(
            p(&["build", "--debug"]),
            Ok(Command::Build {
                profile: Profile::InGameDebug,
                devdump: false
            })
        );
    }

    #[test]
    fn build_and_dist_take_no_target_flags() {
        for t in [
            &["--gnu"][..],
            &["--msvc"],
            &["--target", "gnu"],
            &["--target", "msvc"],
            &["--target=x86_64-pc-windows-msvc"],
        ] {
            for cmd in ["build", "dist"] {
                let args = [&[cmd][..], t].concat();
                assert!(p(&args).is_err(), "{args:?}");
            }
        }
    }

    #[test]
    fn build_rejects_unknown_or_incomplete_flags() {
        assert!(p(&["build", "--frobnicate"]).is_err());
        assert!(p(&["build", "--release", "--debug"]).is_err());
        assert!(p(&["build", "--zip"]).is_err());
        assert!(p(&["build", "--no-installer"]).is_err());
    }

    #[test]
    fn build_takes_devdump() {
        assert_eq!(
            p(&["build", "--devdump", "--debug"]),
            Ok(Command::Build {
                profile: Profile::InGameDebug,
                devdump: true
            })
        );
    }

    #[test]
    fn dist_refuses_devdump_feature() {
        for args in [
            &["dist", "--devdump"][..],
            &["dist", "--no-installer", "--zip", "--devdump"],
            &["dist", "--devdump=1"],
        ] {
            let e = p(args).unwrap_err();
            assert!(e.contains("never"), "{args:?}: {e}");
        }
        assert!(matches!(
            p(&["dist", "--zip", "--no-installer"]),
            Ok(Command::Dist { .. })
        ));
    }

    #[test]
    fn dist_defaults_and_flags() {
        let d = |installer, zip| Ok(Command::Dist { installer, zip });
        assert_eq!(p(&["dist"]), d(true, false));
        assert_eq!(p(&["dist", "--no-installer"]), d(false, false));
        assert_eq!(p(&["dist", "--no-installer", "--zip"]), d(false, true));
        assert_eq!(p(&["dist", "--zip"]), d(true, true));
        assert!(p(&["dist", "--debug"]).is_err());
    }

    #[test]
    fn argument_free_commands_reject_arguments() {
        assert_eq!(p(&["check"]), Ok(Command::Check { fast: false }));
        assert_eq!(p(&["test"]), Ok(Command::Test));
        assert!(p(&["check", "--fix"]).is_err());
        assert!(p(&["test", "x"]).is_err());
    }

    #[test]
    fn check_takes_only_the_fast_flag() {
        assert_eq!(p(&["check", "--fast"]), Ok(Command::Check { fast: true }));
        assert!(p(&["check", "--fast", "--fast"]).is_err());
        assert!(p(&["check", "--fast", "x"]).is_err());
    }

    #[test]
    fn ci_is_not_a_command() {
        assert!(p(&["ci"]).is_err());
    }

    #[test]
    fn protections_flags() {
        let pr = |run| Ok(Command::Protections { run });
        assert_eq!(p(&["protections"]), pr(false));
        assert_eq!(p(&["protections", "--run"]), pr(true));
        assert!(p(&["protections", "--fix"]).is_err());
        assert!(p(&["protections", "--run", "--run"]).is_err());
    }

    #[test]
    fn locate_takes_one_name_string_or_pattern() {
        let loc = |q| Ok(Command::Locate(q));
        assert_eq!(
            p(&["locate", "LOBBY_MSG_RW_PACKAGE_ELEMENT"]),
            loc(LocateQuery::Name("LOBBY_MSG_RW_PACKAGE_ELEMENT".to_owned()))
        );
        assert_eq!(
            p(&["locate", "--string", "a b"]),
            loc(LocateQuery::String("a b".to_owned()))
        );
        assert_eq!(
            p(&["locate", "--string=a b"]),
            loc(LocateQuery::String("a b".to_owned()))
        );
        assert_eq!(
            p(&["locate", "--pattern", "48 8D ?? 05"]),
            loc(LocateQuery::Pattern("48 8D ?? 05".to_owned()))
        );
        assert!(p(&["locate"]).is_err());
        assert!(p(&["locate", "--string"]).is_err());
        assert!(p(&["locate", "a", "b"]).is_err());
        assert!(p(&["locate", "--frobnicate", "x"]).is_err());
    }

    #[test]
    fn disasm_takes_an_rva_or_name_and_an_optional_length() {
        assert_eq!(
            p(&["disasm", "0x1EE9C60"]),
            Ok(Command::Disasm {
                at: "0x1EE9C60".to_owned(),
                len: None
            })
        );
        assert_eq!(
            p(&["disasm", "X", "0x40"]),
            Ok(Command::Disasm {
                at: "X".to_owned(),
                len: Some(0x40)
            })
        );
        assert_eq!(
            p(&["disasm", "X", "64"]),
            Ok(Command::Disasm {
                at: "X".to_owned(),
                len: Some(64)
            })
        );
        assert!(p(&["disasm"]).is_err());
        assert!(p(&["disasm", "X", "0"]).is_err());
        assert!(p(&["disasm", "X", "lots"]).is_err());
        assert!(p(&["disasm", "X", "0x10001"]).is_err(), "over the cap");
        assert!(p(&["disasm", "X", "1", "2"]).is_err());
    }

    #[test]
    fn verify_redirects_takes_no_arguments() {
        assert_eq!(p(&["verify-redirects"]), Ok(Command::VerifyRedirects));
        assert_eq!(p(&["notices"]), Ok(Command::Notices));
        assert_eq!(p(&["bindings"]), Ok(Command::Bindings));
        assert!(p(&["verify-redirects", "x"]).is_err());
    }

    #[test]
    fn unknown_command_is_an_error() {
        assert!(p(&["deploy"]).is_err());
    }
}
