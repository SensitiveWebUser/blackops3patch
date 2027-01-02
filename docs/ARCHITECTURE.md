# Architecture

How the patch, loader and installer work, and the rules every change follows.

## Startup

```
game starts -> dsound.dll (loader) -> game window appears -> blackops3patch_activate
  -> check the game build -> stop the integrity checks -> install hooks and byte patches
  -> read the settings -> peer authentication -> settings watcher
```

- **The loader** forwards every DirectSound call to the system DLL, waits for the game window and calls
  the patch's one export. If the patch cannot be loaded, it tells the player.
- **The game build** is identified before anything is read or written. An unknown build is refused, and the
  player chooses between closing the game (the default) and playing unprotected.
- **A step that fails before anything is changed** can be tried again. After that, activation never runs
  twice.
- **Hooks** are all created first, then enabled together, or one by one if that fails. A failed hook is
  logged and the rest go on.
- **A failed filter on remote input** blocks online play for the session. The few exceptions are in
  [PROTECTIONS.md](PROTECTIONS.md#how-it-works). Other failed protections show a message naming what is
  missing.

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
- `gate::<P>()` runs it at a site and applies its mode: `off`, `observe` or `enforce`. A block takes the
  game's own path for bad input.
- `registry.rs` gives each its stage, default mode and lock. A stable protection is locked to enforce;
  only a beta can be switched.
- `once.rs` marks input that several checks see, such as a lobby message. Only the first that acts on it
  adds one to the total of bad inputs at the end of a match.
- Settings can change a mode and nothing else. There are no configurable limits and no remote control.
- A bad setting never turns a running protection off.

The first block is logged at once, then at most one line every 5 seconds per protection. NET-057 instead
logs refused connections as `peer N`, at most one line a second, with a count of those left out.

The startup checklist (`lifecycle/checklist.rs`) names every protection as active, off or not active; the
installer reads it to show whether the last start was protected. With the debug log off, only the rows
that are not active and the result are written.

[ADDING-A-PROTECTION.md](ADDING-A-PROTECTION.md) has the steps for adding one, and
[PEER-AUTH.md](PEER-AUTH.md) covers peer authentication.

## Log

`crates/logging` writes one file and keeps it open while the debug log is on, with one write per line and no
forced flush. With it off, the file is open only while the game starts and for a later `NOTE`. There are two kinds of line:

- **Events** (`logging::event`, `detail_event`) are for players: a word from `journal.rs`, then plain text. The
  last few are also kept in memory for a crash entry, whatever the setting.
- **Details** (`logging::info!` and the rest) are for developers: level, thread, module, message.

`journal.rs` follows the lobby and the menus once a second, on the settings watcher.

## Crashes

The exception hook handles faults in this order:

| Fault | Action |
| --- | --- |
| Access violation at a known crash site | Continue at a safe point, and count it |
| C++ or .NET exception | Leave it to its own handler |
| Any other access violation, or an exception that cannot continue | Write an entry to `crash.log`, and freeze the game if it is fatal, or end it if it cannot be frozen |
| Anything else | Leave it alone |

A second handler sees what no other handler took, C++ and .NET exceptions included. It writes an entry, then
the game ends as it would without the patch. A stack overflow gets no entry.

The crash path takes none of the patch's locks and does not use the process heap. The folder of `crash.log` is
opened at install, and the first entry creates the file with one kernel call. The exception is written before
the details are gathered. An entry holds the exception, module name, offset, a likely culprit, the protections
that fired and the last events.

## Threads and locks

| Thread | Does |
| --- | --- |
| Activation | Installs everything, once |
| Settings watcher | Re-reads the settings every second, waits for a settings file that could not be read at start, writes log summaries, re-applies what the game undoes, follows the lobby for the log |
| Auth worker | All handshake arithmetic |
| Message boxes | Show boxes, one at a time on each thread, and keep them in front of the game. The one for a link also opens it. A link and a native library are never asked about at the same time |
| Game threads | Run the detours. A question about a native library can hold one for up to 60 seconds. While a link question is open, a library without an answer is refused at once |

**Settings at start.** Activation reads the settings twice and never waits for them: before it checks the game
version, for the log, the protection modes and the settings that count only from game start, and again after the
hooks, for everything. If the file is there but cannot be read the second time, or is only half written, peer
authentication stays at `Starting`, which refuses remote traffic, and the settings watcher tries again every
100 ms. Once the settings are applied, it opens online play and logs how long it waited. After 5 seconds it
applies the defaults, shows one box and goes on trying every second. A missing file means the defaults, without
a wait. A file that goes missing during the wait counts as deleted only after it was missing for 2 seconds. The
voice limit and the DLL rule of CFG-017 are set once, from the first read. When the settings applied later ask
for something else, the log names them as needing a game restart. The watcher holds no lock while it waits.

Lock order: lifecycle, integrity-check patches, module locks, logger. No module lock is held across a
game or Steam call, except the game's own session lookup, which can run under the auth locks. Nothing is
logged under an auth or game lock. The install logs, and shows its start-failure boxes, while it holds the
lifecycle lock.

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
  the folder, the action and whether settings were left unsaved. It confirms the folder with the player
  and refuses to start programs or open pages.
- **A `dsound.dll` from something else** is moved aside at install and put back at uninstall.
- **The password** is stored only in `blackops3patch.conf`. On Linux one account can read it: the owner of
  the folder or, when the file cannot be given to them, the player who saved it. Copy keeps
  it out of the clipboard history.
- **Network use** is only the update check, and only after the player turns it on or clicks the button.
- **The DLL search** on Windows is limited to System32, so a DLL left in Downloads is not loaded.
- **IPC types** are generated: run `cargo xtask bindings` after changing a command.

## Rules

`cargo xtask check` enforces most of these.

**Panics.** Every artifact aborts on panic, so panics are prevented: `unwrap`, `expect`, `panic!` and
indexing are lint errors. Detours are `extern "system"` or `"C"`, never `-unwind`. A game call may
`longjmp`, so hold no guard or `Drop` value across one, unless the next receive clears what a skipped
drop leaves.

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

**Comments.** Only the licence header, a short note on what a method does, returns or expects, the
protection label (`// NET-034: ...`) and one-line `// SAFETY:` notes.

**Dependencies.** A new crate in the DLLs or in `installer/core` must be added to
`xtask/allowed-deps.txt`. One that only the installer's window uses shows up in `THIRD-PARTY-NOTICES.txt`.
Prefer std or a few lines of our own, except for cryptography, which is never written by hand.

**Compatibility.** Security comes first. The patch does not try to work with other patches or with
unpatched players.
