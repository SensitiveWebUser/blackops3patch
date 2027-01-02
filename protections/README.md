# Protection manifests

Each protection is listed once, with its code and its tests, in the file for its area: `net.toml`,
`steam-hooks.toml`, `exceptions.toml` or `config.toml`. The plain-language list is
[docs/PROTECTIONS.md](../docs/PROTECTIONS.md); adding one is covered in
[docs/ADDING-A-PROTECTION.md](../docs/ADDING-A-PROTECTION.md).

```toml
[[protection]]
id = "NET-034"                       # area and number; unique, never reused
title = "Refuse an oversized or negative lobby count or size on the package read path"
guards = "Lobby counts that are too large or negative"
rust = ["crates/blackops3patch/src/protections/net/member_count.rs#inspect"]
tests = ["crates/blackops3patch/src/protections/net/member_count.rs#member_count_19_flagged"]
attack = "crates/blackops3patch/src/attacks/net.rs#net_034_043_005_006_lying_counts_and_lobby_indices_fail_the_read"
stage = "stable"                     # stable | beta
default_mode = "enforce"             # off | observe | enforce
lock = "enforce"                     # enforce | free
activity = "summary"                 # startup | summary | each | none
```

- `rust` and `tests` are `path#item`, relative to the repository root.
- `attack` is the test that sends the hostile input and shows it stopped, and a normal one let through.
  Do not repeat it in `tests`. When no test can send that input, give `no_attack = "why"` instead: the
  protection takes no input, or only the running game executes it.
- `like = "EXC-001"` adds that entry's `rust` and `tests`, and its `attack` or `no_attack` when this entry
  gives neither. The entry it names has no `like` itself.
- `stage`, `default_mode` and `lock` go together, and only on a protection with a row in `registry.rs`,
  which must match. `off` is only for a beta.
- Describe the kind of input, never how to build it. Addresses do not belong here.

`activity` says what the debug log shows:

| Value | For |
| --- | --- |
| `startup` | Something done once at install |
| `summary` | Frequent checks, counted. Logged within seconds when the kind of result changes, otherwise once a minute. A stable check that only passes waits for the return to the menus or 10 minutes |
| `each` | Rare checks, one line per call, at most one a second per protection |
| `none` | Nothing to log; `activity_reason` says why |

`summary` and `each` need a record in `crates/blackops3patch/src/protections/activity.rs`.

## Checks

```bash
cargo xtask protections         # check the manifests and print the list
cargo xtask protections --run   # also run every listed test
```

The check fails when a listed function or test does not exist, a test is ignored or only compiles on
Windows, an entry and its registry, activity or checklist row disagree, or a field is missing or unknown.
