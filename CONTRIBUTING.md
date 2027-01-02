# Contributing

Thank you for helping. This is a volunteer project, so answers can take a while.

## Reporting a problem

- **Something does not work.** Open an issue with the "Something went wrong" form. It asks for the
  installer's diagnostics and says what the logs contain. Issues are public.
- **A security problem.** Report it privately: see [SECURITY.md](SECURITY.md). Do not open an issue and
  do not post a working attack.

Never attach `blackops3patch.conf`, game files or memory dumps.

## Setting up

You need Docker or Podman. Nothing else:

```bash
./build                  # DLLs and installers, into out/
./build --check --test   # the gate and the tests
```

To work without the container, [docs/BUILD.md](docs/BUILD.md#without-the-container) lists what to
install. [docs/README.md](docs/README.md) shows where everything is.

To check your work as you go, turn on the Git hooks once:

```bash
git config core.hooksPath .githooks
```

Each commit then runs the quick checks and the tests for the parts you staged. Each push does the same
for the parts its commits change. A check whose tool is missing is skipped with a line saying so, and so
is a new branch with no `main` to compare it with; `git config hooks.strict true` makes that a failure.
The hooks check the files on disk. `--no-verify` skips them, and `git config hooks.checkOnPush false`
turns the push check off. CI runs every check except `actionlint`.

## Before you open a pull request

1. Read [AGENTS.md](AGENTS.md). It holds the code, comment and document rules, for people and for
   tools.
2. Run the gate: `cargo xtask check`, or `./build --check`. It checks formatting, lints, the source rules
   and dependencies.
3. Run the tests: `cargo xtask test`, or `./build --test`.
4. Format what you changed: `cargo fmt --all` for Rust, and `bun run fmt` in `installer/ui` or `website`.
5. Update the documents your change makes wrong.

Tests run on Linux and Windows, but hooks only run in the game. If you could not try a change in the
game on Windows, say so in the pull request. That is fine; claiming a test that did not happen is not.

A new crate in the DLLs or in `installer/core` must be added to `xtask/allowed-deps.txt`. One that only
the installer's window uses shows up in `THIRD-PARTY-NOTICES.txt`. Run `cargo xtask notices` for both.

## Pull requests

- Work on a branch. Pull requests are squash-merged into `main`, one commit each.
- Keep each one to a single change.
- The release notes are built from pull request titles. Write the title for players: what changed for
  them, in a few plain words. Put the detail in the description.
- A maintainer sets the label. [docs/BUILD.md](docs/BUILD.md#pull-requests) explains them.

## Game files

Never include game files, parts of them or bytes copied from them: not in code, tests, issues or pull
requests. Tests that need the game read your own copy from a path you set
([docs/BUILD.md](docs/BUILD.md#testing)).

## Licence

The project is licensed under the GNU Affero General Public License, version 3 or any later version
(AGPL-3.0-or-later): see [LICENSE](LICENSE) and [NOTICE](NOTICE). By sending a contribution you agree
that it is licensed the same way. You keep your copyright. There is nothing to sign.

Source files start with these two lines, in the file's own comment style. The gate checks them:

```
SPDX-License-Identifier: AGPL-3.0-or-later
Copyright (C) 2026 The BlackOps3Patch Authors
```

Only send work you have the right to license this way. Do not copy code from a project without a
licence, or with one that AGPL-3.0-or-later does not allow.

## Conduct

Everyone follows the [code of conduct](CODE_OF_CONDUCT.md). It also says how to report abuse.
