# Architecture

How the patch, loader and installer work, and the rules every change follows.

## Startup

```
game starts -> dsound.dll (loader) -> game window appears -> blackops3patch_activate
  -> check the game build -> stop the integrity checks -> install hooks and byte patches
  -> peer authentication -> settings watcher
```

- **The loader** forwards every DirectSound call to the system DLL, waits for the game window and calls
  the patch's one export. If the patch cannot be loaded, it tells the player.
- **The game build** is identified before anything is read or written. An unknown build is refused, and the
  player chooses between closing the game (the default) and playing unprotected.
- **A step that fails before anything is changed** can be tried again. After that, activation never runs
  twice.
- **Hooks** are all created first, then enabled together. A failed hook is logged and the rest go on.
- **A failed filter on remote input** blocks online play for the session. Other failed protections show
  a message naming what is missing.

## Design

Decisions are pure Rust, tested on Linux. A thin `#[cfg(windows)]` layer touches memory, Win32, MinHook
and the game. When a branch in that layer needs a test, it moves into the pure part behind a trait.

Shared values exist once: names and formats in `contracts`, game addresses and layouts in `game-data`,
wire limits in `netauth`. Tests import them, and the installer UI gets them from the Rust side.

## Hooks

- `hooks/table.rs` holds one row per hook: its name, address and detour. Tests tie each row to its
  address.
- Steam interface functions are replaced in the interface's function table. A few single instructions
  are changed as byte patches.
- **Return-address check.** Some game functions loop forever when called from outside the game's own
  code. They are listed in `addr::RETURN_CHECKED`, and their detours use `tail_jump_detour!`, which
  *jumps* to the original instead of calling it. Check every new hook target and direct call for this.

## Protections

A protection is a check on one kind of untrusted input. The older ones are part of their hook and always
on. The switchable ones share a framework in `protections/`:

- `inspect` looks at the input and returns the kind of problem, or nothing. It does not allocate, lock,
  log or panic.
- `check::<P>()` runs it at a site and applies the mode: `off`, `observe` or `enforce`. A block takes the
  game's own path for bad input.
- `registry.rs` gives each its stage, default mode and lock. A stable protection is locked to enforce;
  only a beta can be switched.
- Settings can change a mode and nothing else. There are no configurable limits and no remote control.
- A bad setting never turns a running protection off.

The first block is logged at once, then at most one line every 5 seconds per protection. NET-057 names each refused player instead, at most once a
second. The startup
checklist (`lifecycle/checklist.rs`) names every protection as active, off or not active; the installer
reads it to show whether the last start was protected. With the debug log off, only the rows that are not
active and the result are written.

## Log

`crates/logging` writes one file and keeps it open while the debug log is on, with one write per line and no
forced flush. With it off, the file is open only while the game starts and for a later `NOTE`. There are two kinds of line:

- **Events** (`logging::event`, `detail_event`) are for players: a word from `journal.rs`, then plain text. The
  last few are also kept in memory for a crash entry, whatever the setting.
- **Details** (`logging::info!` and the rest) are for developers: level, thread, module, message.

`journal.rs` follows the lobby and the menus once a second, on the settings watcher.

[ADDING-A-PROTECTION.md](ADDING-A-PROTECTION.md) has the steps, and [PEER-AUTH.md](PEER-AUTH.md) covers
peer authentication.

## Crashes

The exception hook handles faults in this order:

| Fault | Action |
| --- | --- |
| Access violation at a known crash site | Continue at a safe point, and count it |
| C++ or .NET exception | Leave it to its own handler |
| Any other access violation, or an exception that cannot continue | Write an entry to `crash.log`, and freeze the game if it is fatal |
| Anything else | Leave it alone |

The crash path takes none of the patch's locks and does not use the process heap. The folder of `crash.log` is
opened at install, and the first entry creates the file with one kernel call. The exception is written before
the details are gathered. An entry holds the exception, module name, offset, a likely culprit, the protections
that fired and the last events.

## Threads and locks

| Thread | Does |
| --- | --- |
| Activation | Installs everything, once |
| Settings watcher | Re-reads the settings every second, writes log summaries, re-applies what the game undoes, follows the lobby for the log |
| Auth worker | All handshake arithmetic |
| Game threads | Run the detours |

Lock order: lifecycle, integrity-check patches, module locks, logger. No module lock is held across a
game or Steam call, and nothing is logged under a lifecycle, auth or game lock.

## Installer

`installer/ui` (React) calls `installer/src-tauri` (thin commands), which calls `installer/core` (all
behaviour).

- **Commands** accept a game folder, which is checked first, and otherwise only fixed choices. The web
  view cannot widen what the tool does.
- **The game version** in the chosen folder is read again before every launch and when the window regains
  focus. An unknown or unreadable one is not started. If Steam would start another copy, the player is
  asked first.
- **Files** are replaced through a temporary file and a rename. Links are refused.
- **Administrator rights** are asked for only when the folder needs them. The elevated copy receives only
  the folder, confirms it with the player and refuses to start programs or open pages.
- **A `dsound.dll` from something else** is moved aside at install and put back at uninstall.
- **The password** is stored only in `blackops3patch.conf`, which on Linux only the player can read.
- **Network use** is only the update check, and only after the player turns it on or clicks the button.
- **The DLL search** on Windows is limited to System32, so a DLL left in Downloads is not loaded.
- **IPC types** are generated: run `cargo xtask bindings` after changing a command.

## Rules

`cargo xtask check` enforces most of these.

**Panics.** Every artifact aborts on panic, so panics are prevented: `unwrap`, `expect`, `panic!` and
indexing are lint errors. Detours are `extern "system"` or `"C"`, never `-unwind`. A game call may
`longjmp`, so hold no guard or `Drop` value across one.

**Untrusted values.** Values from peers, files and game memory use checked or wrapping arithmetic, and
bounds are checked before slicing. Every parser of untrusted bytes has a property test that it never
panics.

**`unsafe`.** Every block has a one-line `// SAFETY:` note. In the DLL it belongs only in detours,
`mem.rs`, `hooks/` and `#[cfg(windows)]` modules. The exceptions are in `xtask/unsafe-allowlist.txt`.

**Game memory.** Read it through `game_data::Memory`: `ProbedMemory` where a read may fail, and
`DirectMemory` only for memory the game guarantees.

**Addresses and layouts.** They live only in `game-data`, under a name. A literal address, offset, size
or stride elsewhere fails the check; values that are not the game's are listed in
`xtask/literal-allowlist.txt`. Add an address only after verifying it on the supported build.

**Privacy.** No log line holds a player name, Steam ID, folder path, password, key or peer data. Secret types print
`<redacted>`.

**Comments.** Only the licence header, a short explanation where a function needs one, the protection
label (`// NET-034: ...`) and `// SAFETY:` notes.

**Dependencies.** A new crate in a shipped artifact must be added to `xtask/allowed-deps.txt`. Prefer std
or a few lines of our own, except for cryptography, which is never written by hand.

**Compatibility.** Security comes first. The patch does not try to work with other patches or with
unpatched players.
