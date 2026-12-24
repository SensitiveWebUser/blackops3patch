// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 The BlackOps3Patch Authors
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod cover;
mod input;
mod mutate;
mod run;
mod targets;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

const USAGE: &str = "usage: bo3p-fuzz [TARGET] [--seconds N] [--seed N] | TARGET --repro FILE";

struct Args {
    target: Option<String>,
    seconds: u64,
    seed: u64,
    repro: Option<PathBuf>,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut out = Args {
        target: None,
        seconds: 60,
        seed: 0,
        repro: None,
    };
    let mut it = args;
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
        let number = |v: String| v.parse().map_err(|_| format!("bad number `{v}`"));
        match a.as_str() {
            "--seconds" => out.seconds = number(value()?)?,
            "--seed" => out.seed = number(value()?)?,
            "--repro" => out.repro = Some(value()?.into()),
            f if f.starts_with('-') => return Err(format!("unexpected argument `{f}`")),
            _ if out.target.is_some() => return Err(format!("unexpected argument `{a}`")),
            _ => out.target = Some(a),
        }
    }
    if out.repro.is_some() && out.target.is_none() {
        return Err("--repro needs a target".to_owned());
    }
    Ok(out)
}

fn fuzz(a: &Args) -> Result<bool, String> {
    let picked: Vec<_> = targets::ALL
        .iter()
        .filter(|t| a.target.as_deref().is_none_or(|n| n == t.name))
        .collect();
    if picked.is_empty() {
        let names: Vec<_> = targets::ALL.iter().map(|t| t.name).collect();
        return Err(format!("no such target; targets: {}", names.join(", ")));
    }
    if let Some(file) = &a.repro {
        let bytes = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        return Ok(run::repro(picked[0], &bytes));
    }
    let mut ok = true;
    for t in picked {
        ok &= run::timed(t, a.seed, Duration::from_secs(a.seconds));
    }
    Ok(ok)
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)).and_then(|a| run::with_stack(|| fuzz(&a))) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
