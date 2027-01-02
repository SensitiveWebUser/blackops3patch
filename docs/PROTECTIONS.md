# Protections

Every protection has an ID (such as `NET-045`), used in the logs, in the code and here. The list
covers the attacks and crashes known so far in what players, servers, maps and mods can send.
A gap in the numbers is an unused ID.

[Network and lobby](#network-and-lobby) · [Steam, menus and scripts](#steam-menus-and-scripts) ·
[Crashes and install](#crashes-and-install) · [Settings and startup](#settings-and-startup) ·
[Betas](#betas) · [Privacy](#privacy) · [Known limits](#known-limits)

## How it works

- Protections are **always on**, except betas, which you can switch.
- Bad input is dropped, or cut to a safe size, before the game reads it.
- If a part that filters other players' traffic fails to start, **online play is blocked** for that
  session and a message says so. Campaign, offline and split-screen still work.
- That does not cover EXC-033, EXC-038, NET-019, NET-027, STEAM-024 or a beta that has a hook of its own.
  If one of these fails to start, a message names it and online play goes on.
- If the settings file is there but cannot be read when the game starts, or is only half written, **online play
  waits for it**. After 5 seconds a message says that online play is off until the file can be read. The game itself never waits.
- Supported game version: September 2026 (exe from Steam build 24784313). On any other the patch changes nothing and says so.

### Modes

| Mode | What it does |
| --- | --- |
| `off` | The check does not run |
| `observe` | Logs what it would block, and lets it through. Betas start here |
| `enforce` | Blocks it |

Set a beta on the installer's **Labs** tab, or in `blackops3patch.conf`:

```
protection.beta=observe        # every beta
protection.NET-047=enforce     # one ID; wins over protection.beta
```

The file is read again every second. Deleting a line restores the default, and a value the patch does
not know is ignored. Betas marked *restart* need a game restart to turn on if they were `off` when the
game started. CFG-017 is set once at the start: any change to it needs a restart.

### Log

`blackops3patch.log` always records how each game start went. With **Debug log** on (`debuglog=1`) it also
shows what happens while you play. Lines for players to read start with one of these words:

| Word | Says |
| --- | --- |
| `LOG` | The version, when the file is opened |
| `START` | Whether the game is protected, and why not |
| `NOTE` | Something you may need to act on |
| `LOBBY`, `MATCH` | Players joining and leaving, a new host, leaving the menus and coming back |
| `PEER` | Whether a player has the patch and passed the identity check, or why they are not connected |
| `REFUSED` | A player or a message that was turned away, and why |
| `BLOCKED`, `FIXED`, `SEEN` | Bad input that was dropped, repaired or only recorded, for NET-034, STEAM-018, CFG-017 and higher numbers. What others log is in the detail lines |
| `WOULD BLOCK`, `WOULD FIX` | The same for a beta that only observes |

The other lines are details:

- at the start, one line per protection: `protect: <ID> <mode> active`, `off`, `NOT ACTIVE: <part>` or, for
  CFG-017 only, `skipped: game or patch folder is not local`. With **Debug log** off, the `active` lines
  are left out;
- while you play, counts: `protect: <ID> last Ns: checked N, passed N, blocked N`. A protection that is not
  a beta and only passed is counted when you return to the menus, or after 10 minutes;
- for rare checks, a line per call: `protect: <ID> checked <what>: ` and the result, such as `passed` or
  `blocked`. At most one a second per protection, and 16 in 5 seconds for all together.

A `BLOCKED`, `FIXED`, `SEEN` or `WOULD` line is written at most once every 5 seconds per protection, and
each kind of refusal, also one that a beta only observes, at most once a second. At 16 MB the file becomes
`blackops3patch.old.log` and a new one starts.

## Network and lobby

Patched players prove themselves to each other with a key exchange tied to the network password, and
every packet carries a tag (NET-045). Anything without a valid tag is dropped before the game reads
it.

| ID | Protects against | Notes |
| --- | --- | --- |
| NET-003 | Game packets with a bad checksum or under 2 bytes | Dropped before anything is read |
| NET-005 | Lobby type out of range (signed fields) |  |
| NET-006 | Lobby type out of range (unsigned fields) |  |
| NET-007 | Bad lobby data mask |  |
| NET-008 | NAT type out of range | Set to "unknown" |
| NET-009 | Lobby debug printers that walk peer messages | They do nothing |
| NET-010 | Message type past the end of the name table |  |
| NET-011 | Raw P2P join and command packets | Dropped, as is any packet too short to carry a type |
| NET-012 | Lobby messages from non-friends in friends-only mode | A host you just asked for lobby details may answer. A dedicated server you joined by `connect` still passes |
| NET-013 | Instant messages other than lobby messages | Includes join requests |
| NET-015 | Oversized instant messages |  |
| NET-016 | Lobby messages the game's own reader refuses | Checked before the game sees them |
| NET-017 | Strangers reading your lobby details | In friends-only and privacy mode |
| NET-018 | Malformed lobby-list responses |  |
| NET-019 | Instant messages sent straight to the lobby handler | Re-applied if the game rebuilds the lobby |
| NET-020 | Invites and joins from non-friends | In friends-only and privacy mode |
| NET-021 | Unknown out-of-band commands | Only the commands the game needs pass |
| NET-022 | A server forcing a content preload | Outside campaign |
| NET-023 | Bad menu-response arguments or IDs |  |
| NET-024 | Menu event index outside its table |  |
| NET-025 | A player who is not the host ending the game or killing the server | They get a temporary ban |
| NET-026 | Presence data listing more players than a party holds | Cut to the limit |
| NET-027 | The extra Steam game-server endpoint | Never started |
| NET-034 | Lobby counts that are too large or negative |  |
| NET-035 | Reads past the end of a lobby message |  |
| NET-036 | Join-party messages that overfill the member list |  |
| NET-037 | Lobby-state messages with oversized or inconsistent lists |  |
| NET-038 | Lobby-game-state messages with oversized or inconsistent lists | At most 12 map votes per player |
| NET-039 | Host heartbeats with more than 18 nominees |  |
| NET-040 | Lobby message types outside the game's range | Includes the types some mods add |
| NET-041 | A forged "the host left" message | Only the host can send it |
| NET-042 | Rare lobby message types: stats upload, server-list info, voice | [Beta](#betas) |
| NET-043 | Lobby types that belong to no session |  |
| NET-044 | A client confirming commands you never sent | The client is dropped |
| NET-045 | Forged traffic, password guessing and players posing as others | Every packet is authenticated: [PEER-AUTH.md](PEER-AUTH.md) |
| NET-046 | A host writing past the config-string arrays | The connection ends |
| NET-047 | A server changing protected or saved game settings | [Beta](#betas) |
| NET-048 | A player asking the host to disconnect someone else | [Beta](#betas) |
| NET-049 | Voice pieces of zero length | The piece is skipped |
| NET-050 | Leader-only lobby commands from someone who is not the leader | [Beta](#betas) |
| NET-051 | A player setting another player's connectivity | [Beta](#betas) |
| NET-052 | A player overwriting another player's lobby content | [Beta](#betas) |
| NET-053 | Voice pieces that run past the packet, or a speaker who does not exist | The packet is refused |
| NET-054 | A player answering a join question for someone else | [Beta](#betas) |
| NET-055 | A player answering a host-migration test for someone else | [Beta](#betas) |
| NET-056 | Host migration started towards someone not in the lobby | [Beta](#betas) |
| NET-057 | Connections from players who are not friends or in your lobby | [Beta](#betas), on by default. In friends-only and privacy mode |

## Steam, menus and scripts

| ID | Protects against | Notes |
| --- | --- | --- |
| STEAM-001 | Steam filters that are missing or misplaced | Groundwork for the other Steam protections |
| STEAM-002 | Raw P2P packets of refused kinds, read through Steam | Also when you host |
| STEAM-003 | An out-of-date friends list | Groundwork for friends-only mode. If Steam gives no answer, the last list stays |
| STEAM-004 | Lobby chat from outsiders, or with hostile text |  |
| STEAM-005 | Lobbies open to the public | Always created friends only |
| STEAM-006 | Bad input ending the game without a crash record | Goes to the crash handler instead |
| STEAM-007 | Broken, missing or over-long on-screen text |  |
| STEAM-008 | Broken, missing or over-long menu model text |  |
| STEAM-009 | Over-long menu model paths |  |
| STEAM-010 | Reads past the menu node pool |  |
| STEAM-011 | Character index outside its table |  |
| STEAM-012 | A negative or huge size reaching a memory copy |  |
| STEAM-013 | A server subscribing you to Workshop items | Unless you turn on automatic mod installs |
| STEAM-014 | A server running Lua commands on your PC |  |
| STEAM-015 | A server opening your browser |  |
| STEAM-016 | Version text that overflows its buffer |  |
| STEAM-018 | Host message text that overflows its buffer | Cut short |
| STEAM-019 | Host menu events with an impossible argument count | Dropped |
| STEAM-020 | Videos and cinematics started from a network address |  |
| STEAM-021 | The demo recorder's animation list overflowing |  |
| STEAM-024 | The game's debug server, reachable from the network | Never started |
| STEAM-025 | Player icon IDs outside their table |  |
| STEAM-027 | Mods and maps loading a DLL without asking | [Beta](#betas) |
| STEAM-030 | Server error text used as a format string | Shown as plain text |
| STEAM-031 | Over-long script module names and paths |  |
| STEAM-032 | Oversized P2P packets that freeze a host | Discarded |
| STEAM-033 | Scripts opening files, shares or programs as links | Only `https` web links, after you choose OK. After a Cancel, mods cannot ask again for 30 seconds |
| STEAM-034 | Floods of host menu events | [Beta](#betas) |
| STEAM-035 | Scripts opening files through Lua's `io` library | [Beta](#betas). Records only |
| STEAM-036 | Scripts starting programs through Lua's `io.popen` | [Beta](#betas) |
| STEAM-037 | Map files that load more data than they asked memory for | [Beta](#betas). Records only |
| STEAM-038 | Scripts changing the patch's files or reading its settings | The file looks missing to the script |
| STEAM-039 | Map file chunks larger than their buffers | Cut to fit |
| STEAM-040 | Map files that point outside the memory they loaded | [Beta](#betas). Records only |
| STEAM-041 | Broken text codes that hang or crash the text reader | The broken part becomes a full stop |
| STEAM-042 | Malformed Steam ticket messages between players | Dropped |

## Crashes and install

Known crashes that others can trigger are recovered, and the game goes on. Any other crash, except a stack
overflow, leaves one short entry in `crash.log`, which does not exist until then.

| ID | Protects against | Notes |
| --- | --- | --- |
| EXC-001 | Killcam animation crash |  |
| EXC-002 | Zombie barrier weapon crash |  |
| EXC-003 | Script animation-rate crash |  |
| EXC-004 | Orphaned script thread crash |  |
| EXC-005 | Character index crash |  |
| EXC-006 | Lua menu crash |  |
| EXC-007 | Missing localized string crash (first place) | An empty string is used |
| EXC-008 | Missing localized string crash (second place) | An empty string is used |
| EXC-009 | Missing localized string crash (third place) | An empty string is used |
| EXC-010 | Online session crash |  |
| EXC-011 | Missing script client field crash (first place) |  |
| EXC-012 | Missing client field crash (second place) |  |
| EXC-013 | Missing client field crash (third place) |  |
| EXC-014 | Missing client field in a client script | Becomes a script error |
| EXC-015 | Missing client field in a server script | Becomes a script error |
| EXC-016 | Zetsubou No Shima crash |  |
| EXC-017 | Entity impact-type crash |  |
| EXC-018 | Bone lookup crash |  |
| EXC-019 | Crash recovery running where it should not | Only known crash sites recover |
| EXC-020 | A script error that would end the game without a record |  |
| EXC-021 | Crash entries that are unbounded or hold personal data | See [Privacy](#privacy) |
| EXC-022 | A crashed game that keeps running | It stops once the entry is written |
| EXC-023 | A crash handler that is only half installed |  |
| EXC-028 | The patch starting twice or only in part |  |
| EXC-029 | Game builds the patch does not know | Nothing is changed, and a message offers to close the game |
| EXC-031 | Protections installed twice or out of order |  |
| EXC-033 | Votes started by other players, and incoming voice | Voice is off until you turn it on |
| EXC-034 | Game hooks that are missing or misplaced | Groundwork |
| EXC-035 | A client sending the host a bad `sl` command |  |
| EXC-036 | Valid lobby data refused because its length was read as negative | A fix, not a security hole |
| EXC-037 | Over-long tokens in command text |  |
| EXC-038 | Bytes read as negative numbers |  |
| EXC-039 | The game's integrity checks undoing the patch | All or nothing |
| EXC-040 | Integrity checks that return while the game loads |  |

## Settings and startup

| ID | Protects against | Notes |
| --- | --- | --- |
| CFG-001 | Over-long values in the settings file |  |
| CFG-002 | A typo turning friends-only mode off |  |
| CFG-003 | Friends-only and mod-install settings used before they are read | Groundwork |
| CFG-004 | Over-long or empty player names |  |
| CFG-005 | Over-long, missing or empty passwords | Never logged |
| CFG-007 | Settings changes that are missed or read half-written | Groundwork. Online play waits for a file that cannot be read at start or is only half written |
| CFG-008 | Settings reaching the game before its build is known |  |
| CFG-011 | Mod and map names with path, control or odd characters |  |
| CFG-015 | Campaign scripts that claim more data than they hold |  |
| CFG-016 | A predictable value in game memory | Set from the start time |
| CFG-017 | DLLs loaded from a network share or drive | [Beta](#betas) |

## Betas

These only watch until you set them to enforce, except NET-057, which enforces from the start. If one
breaks something, set it to observe and send a report.

| ID | Name in Labs | What enforce does |
| --- | --- | --- |
| NET-042 | Rare lobby message types | Drops stats uploads, server-list info and voice sent as lobby messages. May break matchmaking |
| NET-047 (*restart*) | Server-set game settings | Refuses a server's change to a protected, cheat or saved setting |
| NET-048 (*restart*) | Disconnects of other players | As host, ignores a request to disconnect someone else |
| NET-050 (*restart*) | Lobby commands from non-leaders | As host, ignores a disconnect sent by someone who is not the leader. Other leader actions are only recorded |
| NET-051 (*restart*) | Connectivity set for other players | As host, ignores a player setting another player's connectivity |
| NET-052 (*restart*) | Content relays not from the host | Ignores changes to another player's lobby content unless the host sent them |
| NET-054 (*restart*) | Join answers for other players | Ignores a player answering a join question for someone else |
| NET-055 (*restart*) | Migration replies for other players | Ignores a player answering a host-migration test for someone else |
| NET-056 (*restart*) | Migrations to someone not in the lobby | Ignores a host migration towards a player who is not in the lobby |
| NET-057 | Connections from strangers | Refuses a Steam connection from anyone but your friends, players in your lobby, a host you are joining, and players they bring: a friend's party, or a friend of someone in the game who joins alone |
| STEAM-027 | Ask before native libraries | Asks you before a script loads a DLL, and asks you to confirm a Yes. Your answer is remembered, and no answer in 60 seconds means no. While a question about a link is open, a new library is refused without asking. Cancel at the second question means no until the game is closed |
| STEAM-034 | UI-notify floods | Drops a host's menu events that arrive far faster than normal |
| STEAM-035 | Files opened by mod scripts | Nothing more: it only records |
| STEAM-036 (*restart*) | Programs started by mod scripts | The program does not start, and the script is told it failed |
| STEAM-037 (*restart*) | Map data that does not fit | Nothing more: it only records |
| STEAM-040 (*restart*) | Map pointers that lead nowhere | Nothing more: it only records |
| CFG-017 (*restart*) | No DLLs from network locations | Windows refuses DLLs from network shares for the session. Not used if the game itself is on one. Wine and Proton may ignore it |

NET-048, NET-051, NET-054 and NET-055 let split-screen guests through, so another player's guest can
still be affected.

## Privacy

The patch sends nothing to us or to any website. When a friend asks to join a lobby you are in, it gives
their Steam ID to that lobby's host ([Vouching](PEER-AUTH.md#11-vouching)). Its files are in the `blackops3patch` folder next to the game.

| File | Holds | Safe to share? |
| --- | --- | --- |
| `blackops3patch.conf` | Your settings, **including your network password** | Never |
| `blackops3patch.log`, `blackops3patch.old.log` | What the patch did | Yes |
| `blackops3patch-mods.conf` | Your answers about mods that load a DLL: each file's name, its checksum and whether you allowed it | Yes. It shows which mods you use |
| `dsound.dll.before-blackops3patch` | A `dsound.dll` that was in the game folder before the patch, kept for uninstall | No need to: it is another program's file |
| `crash.log` | For each crash: the error, the module's file name, a likely culprit, which of the protections from NET-034, STEAM-018 and CFG-017 up fired, the last events and, after a script error, the game's own error text | Yes, after a look at that text |

The patch writes no player name, Steam ID, IP address, password, key or full folder path in a log. It can
name a mod or map. Other players appear as `peer 1`, `peer 2` and so on.

## Known limits

- **Maps and mods can run programs on your PC.** The patch is not a sandbox. STEAM-036 can stop
  scripts starting programs, but only watches by default.
- **Game traffic is not encrypted.** It is only checked for who sent it.
- **A player you let in is still trusted as themselves.** The patch checks who sent a message and that
  it is well formed, not whether they mean well.
- **Without a network password**, someone able to fake a Steam identity could sit between you and a
  host. A password closes this.
- **A dedicated server you choose to join** is trusted with what it relays about other players.
- **Mods that add their own lobby types** do not work with the patch.
- **Mods built on T7Overcharged**, such as All-around Enhancement, do not load with the patch.
