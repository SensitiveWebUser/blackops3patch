# Building and testing

## `./build`

Needs only Docker or Podman, and builds in a pinned container. This is the release build: CI and the
release workflow run the same script.

```bash
./build                 # DLLs and installers, into out/
./build --dll           # the two DLLs only
./build --installer     # the installers only (Linux and Windows)
./build --check         # cargo xtask check
./build --test          # cargo xtask test
./build --zip           # everything, plus the DLL zip for a release
./build --native        # use the host's toolchain instead of a container (Linux only)
./build --clean         # remove build output, container caches and build images
./build --help          # every option
```

For a test in the game, `./build --dll` is enough: it skips both installers, which take the longest.

Compiled packages are kept between builds in a Docker volume of this checkout's own. A new Rust version or a
change in `docker/` starts a new one and removes the old volume and image. `--clean` removes the volume and
the images too: run it before you delete or move a checkout. The next build then downloads the toolchain
again, which takes several minutes.

Options combine, and checks and tests run first. The Windows files are built with MSVC's CRT and SDK by
clang on Linux; `docker/msvc.env` pins the versions. The container is `linux/amd64`; other machines run
it emulated.

A build made with `--native` or directly with `cargo` is fine for development, but do not release it.

## Without the container

| For | You need |
|---|---|
| Tests and checks | Rust through rustup (`rust-toolchain.toml` picks the version), a C compiler and bun |
| Windows lints in `check` | mingw-w64 with posix threads |
| The Windows files, from Linux | LLVM and `cargo-xwin` |
| The Windows files, on Windows | Visual Studio Build Tools and the Windows SDK |
| The installer interface and website | bun |
| The installer on Linux | An x86-64 host, pkg-config, `libwebkit2gtk-4.1-dev`, `libgtk-3-dev` |

`cargo xtask` does the work behind `./build`:

```bash
cargo xtask build               # both DLLs, verified
cargo xtask dist                # DLLs, then installers with the DLLs embedded
cargo xtask check               # formatting, lints, source rules, dependencies, manifests, generated files
cargo xtask check --fast        # the same without lints, interface checks, and the installer's IPC types and window tests
cargo xtask test                # the tests, but not the installer window's
cargo xtask protections --run   # check the protection manifests and run their tests
cargo xtask fuzz [target]       # fuzz one target or all
cargo xtask notices             # regenerate THIRD-PARTY-NOTICES.txt after a dependency change
cargo xtask bindings            # regenerate the installer's IPC types after a command change
cargo xtask --help              # every command
```

On Linux, `build` and `dist` need the environment that `./build` sets up: run `./build --native --dll` or
`./build --native --installer` instead.

`build` and `dist` verify what they produce: exact exports, no unexpected runtime DLLs, no local paths in
the files, and the right file names.

`--devdump` builds a developer-only DLL for research on your own copy of the game. Never distribute it, or
any file it writes.

## Testing

```bash
cargo test                      # Rust tests, on Linux or Windows
cargo test -p blackops3patch --lib attacks::   # hostile input against every protection
cd installer/ui && bun test     # installer interface
cd website && bun test          # website
```

Before a commit, run `./build --check --test`. It skips the installer's IPC types and the tests of its
window. After a change in `installer/src-tauri` or `installer/core`, also run `./build --check --installer`.

- **Attack tests** (`crates/blackops3patch/src/attacks/`) feed protections hostile input built from the
  game's object layouts, and assert that it is refused and nothing outside it is read.
- **Image tests** check every address, layout and limit against the real game. They need your own
  decrypted image in `BO3P_EXE`; without one they pass and say they checked nothing. With plain
  `cargo test` its path must be absolute. Never commit game files.
- **Fuzzing** covers the parsers listed in `crates/fuzz/src/targets/mod.rs`. `cargo test` runs a short
  fixed set. A failing input is saved in `target/fuzz/failures`; replay it with
  `cargo xtask fuzz <target> --repro <file>`.
- **Hooks only run in the game**, so Linux tests cannot show that a change works there. Try it on the
  supported build with `debuglog=1`, using a DLL from `./build --dll` (or `cargo xtask build` on Windows),
  with or without `--debug`. A plain `cargo` development build stops the game on harmless overflows.

To work on the installer interface in a browser with a fake backend, run `bun run preview:mock` in
`installer/ui`. `src/testing/mockPreview.ts` lists its options.

## CI

| Workflow | Runs on | Does |
|---|---|---|
| `ci.yml` | Every pull request, and `main` | `cargo xtask test` on Linux (Rust, installer interface and website tests), the Rust tests on Windows, `cargo deny` and `bun audit`. A pull request also runs `cargo xtask check` and `shellcheck` and builds the installer interface; `main` runs `./build --check --all` instead |
| `release.yml` | A `vX.Y.Z` or `vX.Y.Z-beta.N` tag | Checks the source and the dependency advisories, tests and builds, then creates a draft release (a pre-release for a beta) |
| `pages.yml` | Changes to `website/` | Tests and builds the website, and publishes it from `main` |
| `fuzz.yml` | By hand | Runs the ten-second lock-order test, then fuzzes every target for a chosen time |
| `deps.yml` | `main` | Brings the `deps` branch up to date with `main` |

A new push to a pull request or to `main` stops the run before it. A release can only be tagged on a commit
whose run finished, so to tag an older one, re-run it first while no newer run is going. `main` keeps its build
for 7 days. No CI or release run uses a cache, and `cache-mode: none` makes GitHub refuse one.

Actions, tools and container images are pinned by hash or version. bun and Dependabot wait 7 days before
they take a new version. Dependabot waits 30 for a major version of a crate or npm package and 14 for Rust,
and opens its updates against the `deps` branch, which must exist.

## Pull requests

Pull requests are squash-merged, one commit each. The release notes list every one merged since the last
stable release, with its author, so write the title for players: what changed for them, in a few plain
words. Put one or two sentences of detail in the description.

| Label | In the release notes |
|---|---|
| `major` | Under **Major updates** |
| none | Under **Smaller updates** |
| `skip-notes` | Left out: website, CI, tests, documents, version bumps |

The rest of the notes comes from `docs/templates/RELEASE-NOTES.md`.

## Releasing

1. Set the version, such as `0.2.0` or `0.2.0-beta.1`, in `[workspace.package]` of `Cargo.toml` and run
   `cargo update --workspace`. Label that pull request `skip-notes`.
2. Test the build in the game, on Windows and on Linux.
3. Merge into `main` and wait for CI to pass there.
4. Push the tag `v<version>`. The workflow refuses a commit without a passing CI run, builds the files,
   signs their provenance and creates a **draft** release. It stops if the tag was moved or deleted
   meanwhile.
5. Check the files against `SHA256SUMS`.
6. Read the notes, reword any line a player would not understand, and publish the draft by hand. A
   published release's files cannot be changed; its notes can.
7. Download the run's `symbols` artifact and keep it: reading that release's crash reports needs it, and
   GitHub deletes it after 90 days.

To check that a downloaded file was built here:
`gh attestation verify <file> --repo SensitiveWebUser/blackops3patch`.
