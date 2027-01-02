# BlackOps3Patch for developers

A Rust security patch for the Steam version of Black Ops III, with its installer and website. Players
want the [top-level README](../README.md).

## What ships

| File | What it is |
|---|---|
| `blackops3patch.dll` | The patch. Loaded into the game, it hooks the functions that read untrusted input |
| `dsound.dll` | The loader. Windows loads it from the game folder; it forwards DirectSound to the system DLL and starts the patch |
| `BlackOps3Patch` | The installer for Windows and Linux, with both DLLs embedded |

Supported game version: September 2026 (exe from Steam build 24784313). On any other the patch shows a message and changes nothing.

Everything except the two DLLs lives in a `blackops3patch` folder beside them: the settings
(`blackops3patch.conf`, read again every second), the logs and the player's answers about mods.

## Build

You need Docker or Podman:

```bash
./build              # DLLs and installers, into out/
./build --check      # lints and source rules
./build --test       # the tests
```

Everything else is in [BUILD.md](BUILD.md).

## Documentation

| Document | Read it for |
|---|---|
| [PROTECTIONS.md](PROTECTIONS.md) | Every protection, the modes, the logs and the known limits |
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the parts fit together, and the rules every change follows |
| [PEER-AUTH.md](PEER-AUTH.md) | The protocol that authenticates players to each other |
| [BUILD.md](BUILD.md) | Building, testing, CI and releases |
| [ADDING-A-PROTECTION.md](ADDING-A-PROTECTION.md) | Adding a protection, step by step |
| [protections/README.md](../protections/README.md) | The manifest that lists every protection |
| [i18n/README.md](../installer/ui/src/i18n/README.md) | Adding an installer language |
| [SECURITY.md](../SECURITY.md) | Reporting a vulnerability |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Reporting problems and sending changes |
| [CODE_OF_CONDUCT.md](../CODE_OF_CONDUCT.md) | How we treat each other, and how to report abuse |
| [AGENTS.md](../AGENTS.md) | The rules for AI agents and tools that change the code |

## Repository layout

| Path | What it holds |
|---|---|
| `crates/blackops3patch` | `blackops3patch.dll` |
| `crates/dsound-proxy` | `dsound.dll` |
| `crates/contracts` | Names, file formats and values the DLLs and the installer share |
| `crates/game-data` | Game knowledge as data: addresses, struct layouts, limits, build detection |
| `crates/netauth`, `crates/netauth-engine` | Peer authentication: the protocol, and the engine around it |
| `crates/pe`, `crates/logging` | PE file reader, log |
| `crates/fuzz` | Fuzz targets. Never shipped |
| `installer/core`, `installer/src-tauri`, `installer/ui` | The installer's logic, Tauri shell and React interface |
| `protections/` | One manifest per area, listing every protection with its code and tests |
| `website/` | The public website |
| `xtask/` | `cargo xtask`: build, check, test and packaging commands |
| `docker/` | The build container |

Inside `crates/blackops3patch/src`:

| Module | What it does |
|---|---|
| `exports.rs`, `lifecycle/` | Entry point, install order, startup checklist |
| `hooks/` | MinHook binding and the table of hooks |
| `arxan.rs` | Keeps the game's integrity checks from undoing the patch |
| `net/` | Lobby and packet checks; `net/auth/` connects peer authentication to the game |
| `steam/` | Replaced Steam interface functions, friends list, chat filter |
| `lua/` | Limits on what game scripts can load, open and start |
| `game/` | Menus, cinematics, map files, campaign fixes, text |
| `exceptions/` | Crash recovery and `crash.log` |
| `protections/` | Switchable protections: checks, modes, counters |
| `attacks/` | Tests that feed each protection hostile input |
| `config_watch.rs`, `settings.rs` | Live settings |
| `journal.rs`, `report.rs` | What the log and the message boxes tell the player |
| `close_game.rs`, `front.rs` | Closing the game safely, and keeping message boxes in front of it. `dsound.dll` compiles `front.rs` too, so that file may use only `std` and the `windows-sys` features both crates turn on |
| `image_load_policy.rs` | No DLLs from network locations (CFG-017) |
| `mem.rs`, `paths.rs`, `panic.rs`, `state.rs` | Shared helpers and state |
| `devdump.rs`, `hang.rs` | Developer builds only: the game dump, and thread dumps when the game hangs |

## Licence

AGPL-3.0-or-later: [LICENSE](../LICENSE), [NOTICE](../NOTICE) and
[THIRD-PARTY-NOTICES.txt](../THIRD-PARTY-NOTICES.txt).
