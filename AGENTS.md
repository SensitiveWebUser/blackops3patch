# Rules for agents

These rules are for any AI agent or tool that changes this repository. People follow them too:
[CONTRIBUTING.md](CONTRIBUTING.md) covers the rest.

## The project

A Rust security patch for the Steam version of Black Ops III on PC, with its installer and website.
AGPL-3.0-or-later.

| Read | For |
|---|---|
| [docs/README.md](docs/README.md) | What ships, the repository layout and the list of documents |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | How the parts work, and the rules every change follows |
| [docs/BUILD.md](docs/BUILD.md) | Building, testing, CI, pull requests and releases |
| [docs/ADDING-A-PROTECTION.md](docs/ADDING-A-PROTECTION.md) | Adding a protection. It is done by hand, step by step |

## Commands

```bash
./build                         # release build in the container, into out/
./build --check --test          # the gate and the tests, in the container
./build --help                  # every option
cargo xtask check               # the gate: run it before every commit
cargo xtask test                # the tests, but not the installer window's
cargo xtask protections --run   # check the protection manifests and run their tests
```

In `installer/ui` and in `website`:

```bash
bun install
bun test
bun run fmt          # format
bun run fmt:check    # what the gate runs
bun run build
```

Turn on the Git hooks once: `git config core.hooksPath .githooks`. A commit then runs
`cargo xtask check --fast` and the lints and tests for the parts it changes. A push does the same for
the parts its commits change.
The hooks are a quick warning. Run the gate and the tests yourself before a pull request.

The gate checks formatting, lints, the source and comment rules, dependencies, manifests and generated
files. When it fails, fix the cause. Do not weaken a check or add to an allowlist to get past it.

## Hard rules

- **Security over compatibility.** Add nothing to make the patch work with other patches or with
  unpatched players.
- **Supported game builds only.** September 2026, and later builds only once every address on them is
  verified. Nothing older. An unknown build is refused. Never guess an address at run time.
- **Detours jump, never call.** Some game functions loop forever when called from the DLL. Their detours
  tail-jump to the original. Check every new hook target and direct call
  ([Hooks](docs/ARCHITECTURE.md#hooks)).
- **Shipped game behaviour is the spec.** An odd-looking game quirk stays until a test in the game proves
  it can go.
- **The container build is the release build.** Never call a `--native`, gnu or plain `cargo` build a
  release build.
- **No game files.** Never commit, share or quote game files or bytes from them. That includes images,
  dumps and anything a `--devdump` build writes.
- **Protection numbers are never reused.** Take the next number after the highest in the area's manifest.
  Never fill a gap.
- **Windows.** Say that a change was tested on Windows or in the game only when it was. Linux tests do
  not show that a hook works in the game.

## Comments

Only these are allowed:

1. The two licence header lines: SPDX and copyright.
2. A short note on what a method does, returns or expects, directly above it. Three lines at most.
3. The protection label: `// NET-034: what it protects against.`
4. A one-line `// SAFETY:` note on every `unsafe` block. It names the condition that holds.

Nothing else: no file headers, "why" notes, history, addresses or references to documents. TOML, YAML
and shell follow the same rule. Tool directives and action version pins stay.

## Documents

- Same facts, fewest words. Plain words and short sentences.
- No history, no reasons for past decisions and no game addresses.
- `docs/PROTECTIONS.md` is kept by hand. The gate does not check its rows, so update it when a protection
  changes.
- Workflows are in `.github/workflows/`. [docs/BUILD.md](docs/BUILD.md#ci) describes them: keep it true.

## Branches and pull requests

- Commit on a branch. Never commit to `main`.
- Pull requests are squash-merged, one commit each.
- Release notes are built from pull request titles. Write the title for players: what changed for them,
  in a few plain words. Never leave a branch name or a default title.
- Every pull request has a description: one or two sentences on what changed, then anything a reviewer
  must know, such as what was not tested. Follow the template.
- Keep both true. When later commits change what the pull request does, update the title and the
  description before it is merged.
- Labels: `major` for a major update, none for a smaller one, `skip-notes` for website, CI, tests,
  documents and version bumps.
- Report a new vulnerability privately first ([SECURITY.md](SECURITY.md)). In code, commits and pull
  requests, name the kind of input, never how to build it.
