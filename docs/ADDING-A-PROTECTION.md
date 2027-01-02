# Adding a protection

A protection adds a check on input that another player, a server, or a map or mod can send. It never
loosens an existing check.

Please report a new vulnerability privately first ([SECURITY.md](../SECURITY.md)). In code, commits and
notes, name the kind of input, never how to build it.

## Stage and mode

| Kind | Stage | Default mode | Lock |
| --- | --- | --- | --- |
| Proven, and tested in the game | stable | enforce | enforce |
| New, for a confirmed serious problem | beta | enforce | free |
| New, or unconfirmed | beta | observe | free |

## Steps

The example adds `NET-058`, called `some_check`.

1. **Choose the ID.** Take the next number after the highest in the area's manifest (`NET`, `STEAM`, `EXC`
   or `CFG`). Never use a gap: those numbers are taken.

2. **Find the site.** `crates/blackops3patch/src/protections/sites.rs` has one function per place where
   untrusted input arrives, already called from its hook. If none fits, add a hook:
   - its address in `game_data::addr` and offsets in `game_data::layout`, verified on the supported build;
   - a row in `hooks/table.rs`. A beta's own hook takes its switch as the gate
     (`&crate::protections::registry::NET_058`). An always-on protection's hook has no gate and is marked
     `.protective()`;
   - if the function checks its return address, an entry in `addr::RETURN_CHECKED` and a
     `tail_jump_detour!` ([Hooks](ARCHITECTURE.md#hooks));
   - if it filters remote input and is always on, a place in `hooks::ONLINE_EXTRA`
     (`hooks::ONLINE_PATCHES` for a byte patch). If it is always on but does not filter remote input, a
     place in `LEFT_OUT` in the table test.

3. **Write the tests first**, in `protections/net/some_check.rs`: the smallest input with the bad shape is
   flagged, input at the legal limit passes, and a property test shows `inspect` never panics. When
   only a few inputs exist, a table of all of them replaces the property test.

   Add an attack test in `crates/blackops3patch/src/attacks/` that sends the hostile input through the
   hook's own function and shows the game's handler does not run, then that a normal input still reaches
   it. A switchable protection also gets a row in `attacks/modes.rs`, which checks its switch and tries it
   off, on observe and on enforce. In the manifest entry, name the attack test as `attack` and list the
   `attacks/modes.rs` test in `tests`.

4. **Write the check** in the same file. `member_count.rs` is a short one to copy:

   ```rust
   input_class! {
       pub enum SomeCheckClass {
           TooLong => "some-too-long",
       }
   }

   pub struct SomeCheck;

   impl Protection for SomeCheck {
       const ID: &'static str = "NET-058";
       type Input<'a> = PackageFieldInput<'a>;
       type Class = SomeCheckClass;

       fn switch() -> &'static Switch {
           &registry::NET_058
       }

       // NET-058: What it protects against.
       fn inspect(input: &PackageFieldInput<'_>) -> Option<Evidence<SomeCheckClass>> {
           ...
       }
   }
   ```

   The label repeats the `title` or the `guards` of the manifest entry. The gate checks it.

   `inspect` does not allocate, lock, log or panic. Never put a value from a password, key or peer
   identity in `Evidence::value`.

5. **Register it:**
   - `protections/net/mod.rs`: the module;
   - `protections/registry.rs`: a row, with the same words as `guards` in the manifest:
     `NET_058 = "NET-058", Stage::Beta, Mode::Observe, Lock::Free, activity, "What it protects against";`
   - `protections/activity.rs`: a `records!` row in the same order as the registry, and the new input
     class in `class_codes_and_names_are_pinned`;
   - `protections/sites.rs`: a `gate::<SomeCheck>` call in the site function;
   - `lifecycle/checklist.rs`: a `NEEDS` row naming the hooks it needs;
   - `protections/net.toml` in the repository root: the [manifest entry](../protections/README.md).

6. **For a beta, add it to Labs:** `contracts::protect::FREE_BETAS`, `beta_ids!` in
   `installer/core/src/labs.rs` (then `cargo xtask bindings`), and the `labs.name.NET-058` and
   `labs.tip.NET-058` texts in `installer/ui/src/i18n/en.ts`. In `contracts::protect`, a beta that
   enforces by default also goes in `ENFORCED_BETAS`, and one that only records in `RECORD_ONLY_BETAS`.
   Put it in the list of the same name in `installer/ui/src/testing/fakeBackend.ts` too: no check compares
   them. Its group goes in `GROUP_OF` in `installer/ui/src/features/labs/LabsPane.tsx`.

7. **Document it:** a row in [PROTECTIONS.md](PROTECTIONS.md), and one under Betas for a beta. Mark a
   beta (*restart*) when its hook is gated.

8. **Run the checks:** `./build --check --test`. They catch most missed steps, but not a missing
   row in PROTECTIONS.md.

9. **Try it in the game** on the supported build with `debuglog=1`: host and join a lobby and play a full
   match. Normal play must not log a block. For a beta, change its mode while playing and check the log
   shows it.

To make a beta stable, change its row in `registry.rs` and its manifest entry to stable, enforce and
enforce, and remove it from Labs and from every list in step 6. If it has a hook of its own, remove the
gate from its row in `hooks/table.rs` and mark the hook `.protective()`. If it filters remote input, add
the hook to `hooks::ONLINE_EXTRA`; if not, to `LEFT_OUT` in the table test. Then update its rows in
[PROTECTIONS.md](PROTECTIONS.md).

To remove a protection, delete its code, manifest entry and registry row, and never use its number again.
