# Security policy

## Reporting a problem

Please report security problems **privately**: on this repository's **Security** tab choose
**Report a vulnerability**. Only the maintainers see the report. Do not open a public issue, and do
not post a working attack anywhere before a fix is out: other players would be exposed.

Useful to include:

- what an attacker can do, and from where (same lobby, server, Workshop map or mod, anywhere online);
- the patch version and the game build ("Copy diagnostics" in the installer has both);
- how to reproduce it, or the part of the code you think is wrong;
- `crashes.log`, if the game crashed. The trace log contains your player name, and can contain folder
  paths, which may include your Windows or Linux user name; remove them if you like.

Never send `blackops3patch.conf` (it holds your network password), game files or memory dumps.

## What counts

- A way for another player, a server, or Workshop content to crash the game, run code or bypass a
  protection while the patch is active.
- A flaw in the patch's own code: player authentication, the loader, the installer.

A problem in the unpatched game counts too if the patch could block it. Cheating, bans and problems
with other mods do not.

## Supported versions

Only the newest release, on the game versions it supports: September 2026 (exe from Steam build
24784313). Fixes come as a new release; older ones are not updated. This is a volunteer project:
there is no promised response time and no reward.
