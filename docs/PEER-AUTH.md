# Peer authentication (NET-045)

The protocol two patched players use to prove who they are and to tag every packet between them. Read
it before changing `crates/netauth`, `crates/netauth-engine`, `net/auth/` or anything on the wire.

- Protocol and all sizes and timers: `crates/netauth` (`limits.rs`).
- Engine (handshakes, sessions, queues, locks): `crates/netauth-engine`.
- Game hooks: `crates/blackops3patch/src/net/auth/`.

## 1. What it does

Each pair of players runs a CPace handshake over Steam P2P and gets a session with its own keys. Every
datagram and instant message then carries a 16-byte trailer; anything without a valid one is dropped
before the game parses it. The network password, if set, is the CPace password. Without one, the
handshake is an unauthenticated Diffie-Hellman exchange bound to both Steam identities.

Every player needs the patch. The one exemption is a [dedicated server](#10-dedicated-servers) the
player chose to join.

| Attacker | What stops them | What remains |
|---|---|---|
| Outsider forging packets | Needs a valid 64-bit tag under a key only two players share | Can join as themselves; attempts are rate-limited |
| Someone listening | No offline password test from what they record | Reads game traffic: nothing is encrypted |
| Someone on the network path | Changed packets fail the tag | Can drop or delay traffic |
| Member of the lobby | Keys are per pair; sender and address must match the session | Can send anything as themselves |
| Replayer | Counter and 1024-bit window per direction and class | Reordering inside the window |
| Password guesser | One online guess per handshake, then lockouts | A host you join gets one guess per handshake you start |
| Man in the middle at join | Needs Steam to report a false sender, and with a password also a guess | A join without a password, if Steam's sender reporting is subverted |

A password change does not remove players already in the lobby.

## 2. Primitives

| Use | Primitive | Crate |
|---|---|---|
| Password-authenticated key exchange | CPace-RISTR255-SHA512 (draft-irtf-cfrg-cpace-13) | `curve25519-dalek`, `sha2` |
| Key expansion, confirm tags | Keyed BLAKE2b-256, BLAKE2b-128 | `blake2` |
| Per-packet tag | SipHash-2-4, 64 bit | `siphasher` |
| Randomness | System RNG | `windows-sys` |

Secrets are wiped on drop, print `<redacted>` and are never logged. Tags are compared in constant time.

## 3. Handshake

Carried only as Steam P2P messages of a private type that never reaches the game. The peer's identity
is the sender Steam reports.

### Messages

Little-endian, exact lengths:

```
hdr     = version u8 (= 2) | kind u8 | 0x00 | 0x00
Init    (I to R) = hdr(1) | idx_i u32 | Y_a [32]                  40 B
Reply   (R to I) = hdr(2) | idx_i u32 | idx_r u32 | Y_b [32]      44 B
Confirm (I to R) = hdr(3) | idx_i u32 | idx_r u32 | mac_i [16]    28 B
Accept  (R to I) = hdr(4) | idx_i u32 | idx_r u32 | mac_r [16]    28 B
Reject  (R to I) = hdr(5) | idx_i u32 | idx_r u32 | reason u8     13 B
```

Reject reasons: 1 confirm failed, host has no password; 2 busy or rate-limited; 3 version (reserved,
never sent); 4 confirm failed, host has a password. A wrong length, unknown version or kind, nonzero
reserved byte or zero index is malformed. Any layout change bumps `HS_VERSION` and the key labels;
versions are not negotiated.

### Keys

```
DSI  = "CPaceRistretto255"            CI = "bo3p net v2"
sid  = "bo3p" | xuid_i u64 | xuid_r u64 | idx_i u32
g    = with a password: from_uniform_bytes(SHA-512(lv_cat(DSI, PRS, zpad, CI, sid)))
       without:         the ristretto255 base point
Y_a  = encode(y_a * g)        Y_b = encode(y_b * g)
K    = encode(y * decode(Y_peer)); a failed decode or K = identity aborts
ISK  = SHA-512(lv_cat(DSI | "_ISK", sid, K) | lv_cat(Y_a, ADa) | lv_cat(Y_b, ADb))
       ADa = "",  ADb = idx_r u32 LE
KDF(l)  = BLAKE2b-256(key = ISK, data = l)
mac_i   = BLAKE2b-128(key = KDF("bo3p hs v2 confirm i"), data = Y_a | Y_b)
mac_r   = BLAKE2b-128(key = KDF("bo3p hs v2 confirm r"), data = Y_a | Y_b)
dg_i2r, dg_r2i, im_i2r, im_r2i = first 16 bytes of KDF("bo3p hs v2 dg i2r"), "... dg r2i",
                                 "... im i2r", "... im r2i"
```

`PRS` is the password as the conf reader cleans it: outer ASCII whitespace trimmed, at most 1023
bytes, case-sensitive.

### Flow

```
I (initiator)                                R (responder)
 Init ------------------------------------>  rate check, new responder slot
                 <------------------- Reply
 Confirm --------------------------------->  compare mac_i
                                             ok:  install the session, send Accept
                                             bad: Reject, count the failure
                 <--------- Accept / Reject
 compare mac_r, install, send queued traffic
```

- **Resends:** `Init` and `Confirm` go again after 1 and 2 seconds; the handshake ends after 6. A
  repeated message gets the stored answer.
- **Both sides start:** the lower Steam ID stays initiator.
- **Lost `Accept`:** a packet that verifies under the new keys installs the session too.
- **Rekey:** at counter 0x7000_0000 a new handshake starts. The old session still receives for 2 seconds.
- **Lost session:** if a peer that has been silent for 10 seconds leaves a send unanswered for 500 ms,
  a new handshake starts. Recent instant messages are kept and sent again under the new session.
  A received packet makes this side start a handshake in one case only: a game packet with an unknown
  session index, from the address of a known player with no verified packet in the last 10 seconds. At most
  once every 5 seconds per player, within the normal limits.

## 4. Sessions

One session per peer, for the lobby and the match. It holds a random index for each side, one key per
direction and class (datagram, instant message), a send counter and a receive window per class, the
peer's proven addresses and the password generation used.

- **Member** sessions belong to the host, players in the lobby and the host being joined. Everyone else
  is a **Query** session, such as a lobby being browsed.
- At most 64 sessions, 24 of them Query, so strangers cannot push out members. A Member the lobby stops
  listing becomes Query after 30 seconds. For 30 more, sessions that others start cannot push it out.
  An idle session closes after 10 minutes.
- **Password change:** the previous password is kept so that current members can rekey. Query sessions
  close, and handshakes in progress with strangers stop.

## 5. Packets

### Trailer

```
+0  idx      u32 LE   the receiver's index for this session
+4  counter  u32 LE   bit 31 = flag (datagram: slack restored; instant message: must be 0),
                      bits 0-30 = 1..=0x7FFF_FFFF
+8  tag      u64 LE   SipHash-2-4(direction key, MAC input)
```

### MAC input

```
datagram : 'D' | hdr u8 | idx u32 | counter u32 | body_len u16 | body
IM       : 'I' | im_type u8 | idx u32 | counter u32 | body_len u32 | body
control  : 'C' | ctl u8 | idx u32 | counter u32 | len u16 (= 8) | token
```

### Sending

- The trailer is appended when it fits. A full datagram whose last 16 bytes are zero has them replaced
  by the trailer, and the receiver restores them. Anything else that does not fit is refused.
- Fragmented messages are spaced so that every fragment has room for a trailer; bundles too long to
  seal are split at entry boundaries.
- Traffic for a peer without a session waits in a bounded queue while the handshake runs.
- A packet whose peer cannot be determined is refused, never sent unsealed.

### Receiving

1. Check the length, then find the session by index.
2. Drop a source address that belongs to another player, and a counter already seen.
3. Compute one tag and compare it in constant time.
4. Check that the sender and destination inside the packet match the session.
5. Commit the counter, remove the trailer and deliver.

A rejected packet is dropped and the next one is read, with a bound per call so a flood cannot stall a
frame. Cheap checks come first, so most forgeries cost no tag computation.

A command to the server must come as its own packet. Inside another message it is refused, and the next
message is read.

## 6. Address proof

A valid datagram proves who sealed it, not that they receive at its source address. So an address counts
as a peer's only after the peer answers a challenge sent there.

```
+0   marker  FF FF FF FF 00
+5   ctl     u8               1 challenge, 2 response
+6   token   [8]
+14  trailer [16]                                               = 30 B
token = SipHash-2-4(k_path, 'R' | peer u64 | adr.kind u32 | adr.bytes [12] | epoch u32)
epoch = now_ms / 2000; the current and previous epochs are accepted
```

- Datagrams from an unproven address are held, up to 16 in all, 8 per peer and 4 seconds, and handed to
  the game once the address is proven. The game does not resend a join request, so they are not dropped.
- A proof never takes an address from a peer that is still sending from its proven one, so a relay cannot
  move a player's traffic to itself.
- A player whose address changes is bound to the new one about 10 seconds after the old one goes quiet.
- Challenges are limited to one per 250 ms and 16 per 10 seconds for each peer. A response is never
  larger than its challenge.

## 7. Rate limits

Keyed by the Steam-reported sender, so nobody can lock out someone else.

| Limit | Value |
|---|---|
| Handshakes started by one peer | 8 per 10 s |
| Handshakes started by everyone | 64 per s |
| Failed confirms before a lockout | 10 in 60 s, or more than 30 in 10 min |
| Lockout | 30 s, doubling for repeats up to 15 min |
| Handshakes in progress | 16 started here, 16 started by others |
| Queued traffic | 64 datagrams (16 per peer), 16 instant messages |

The same limits apply to handshakes this side starts, because a hostile host could test a guess with
each. When 128 identities are failing at once, only known peers may start a handshake.

## 8. Threads and locks

- A worker thread runs all curve arithmetic. Game threads only compare tags.
- Auth locks are only ever tried, in the order `Driver, Sessions, Addr, DgQ, ImQ, CtlQ, Hold, Prs`. A busy
  lock is treated as packet loss.
- Nothing is sent, logged or shown while an auth lock is held.
- Every loop and table is bounded. Handshake messages leave from the game's own send calls.

## 9. When it cannot start

Every hook in `hooks::AUTH_SET` and `hooks::ONLINE_EXTRA`, every byte patch in `hooks::ONLINE_PATCHES`,
the Steam replacements and the worker are needed. If any is missing, authentication is unavailable for the
session: remote input is dropped, the player is told once, and campaign, offline and split-screen still
work.

While the settings file is there but was not read yet, authentication has not started: remote input is dropped
in the same way, and it starts once the settings, with the password, are in force.

A failed join shows one message, at most once a minute:

| Cause | Text |
|---|---|
| Passwords differ | Could not join: lobby password does not match. |
| Only the host has a password | Could not join: this lobby needs a password. |
| Only you have a password | Could not join: this lobby has no password; clear yours. |
| Too many attempts | Could not join: too many attempts. Wait a moment and try again. |
| Anything else | Could not join: authentication with the host failed. |

When the host started the handshake, a password that does not match also shows the last text.

With `debuglog=1`, `auth:` lines give refusal kinds and counts every 5 seconds, never a key, tag, Steam
ID, address or password.

## 10. Dedicated servers

A stock dedicated server cannot answer a handshake. With `allowdedicatedservers=1` (the default), the
server address the player typed in a `connect` or `reconnect` command is exempt:

- Only that one IPv4 address, on the game's Demonware transport and on any port. It must be typed as a
  literal `a.b.c.d` or `a.b.c.d:port`. Nothing a remote party sends can create, widen or extend the
  exemption.
- An address or Steam ID known to belong to a player is never exempt.
- Instant messages are exempt only for the one game-server Steam ID the join asks. Until the client
  reaches the server, only its info response is accepted.
- It speaks only as itself: a fragment from it that names a player as the sender is refused.
- That server's lobby messages pass friends-only and privacy mode. No other game-server ID's do.
- Its out-of-band commands are limited to the ones a server needs. Every other protection still applies.
- It ends when the client disconnects, connects elsewhere or joins another lobby, when the setting is
  turned off, or when the `connect` leads nowhere: after 30 seconds, or 10 minutes once the client has
  asked to join the server's lobby.

## 11. Vouching

In friends-only and privacy mode NET-057 refuses Steam connections from strangers, and a handshake needs a
connection. A player it should let through is therefore announced to the host first:

- **A friend of someone in the game.** When a friend asks a player for the details of a lobby someone else
  hosts, that player's patch sends the host one instant message of a private type, sealed like any other.
  Its body is the friend's Steam ID, 8 bytes. It goes to each host at most once per 5 seconds for each
  friend. A player whose patch is too old to send it cannot bring friends.
- **A friend's party.** The host reads the members from the friend's own join request. Nobody else's request
  brings a party.

The host takes the first only from a player in a lobby it hosts, at most 4 in 30 seconds from each: a fifth is
refused. A record covers one player ID and who vouched for it, and there are at most 90. It lasts 30 seconds and
allows the connection, nothing else: the handshake, the password and every other protection still apply.
Vouched players cannot vouch for others until they are in the lobby.
