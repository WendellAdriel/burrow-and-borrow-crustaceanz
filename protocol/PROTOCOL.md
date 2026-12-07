# Burrow & Borrow protocol, version 1

This folder is the source of truth for every message between the client and the two servers, and between the two servers. The Gopherz (Go) and Crustaceanz (Rust) servers keep a copy of this folder, updated with `make protocol-sync`. Never edit those copies by hand.

- `PROTOCOL.md`: this document.
- `map.json`: the arena, shared by both servers and the client.
- `vectors/*.json`: golden vectors. Every codec is tested against them. Regenerate them with `make vectors` in the client repo, which runs `scripts/generate-protocol-vectors.mjs`, an encoder kept separate from every codec.

## Connections

| Connection                     | URL                                    | Who dials          |
| ------------------------------ | -------------------------------------- | ------------------ |
| Player to their faction server | `wss://<faction>.laravel.cloud/ws`     | The client         |
| Server link                    | `wss://crustaceanz.laravel.cloud/link` | The Gopherz server |

- A player connects only to the server of the faction they picked. Servers close a player socket that sends a message over 512 bytes, or that outruns its message budget (code 1008, `slow down`). The budget is a bucket of 200 data messages that refills at 60 a second, so a burst that queued up behind a stalled connection gets through while a flood does not. Pings, pongs and closes do not count. Clients send a new fire or special press after 10 ms and other changes at most 40 times a second. The first message must be a `join` text message, sent within 5 s.
- Each IP address holds at most 20 player sockets on a server (`ARENA_MAX_PER_IP`). A server closes the next one with code 1013 and a reason a person can read.
- The link sends the shared `ARENA_LINK_SECRET` as a bearer token. Both sides open with a `hello` text message and drop the link when the `protocol` numbers differ.
- The server sends the `welcome` text message with its `protocol` number. The client stops when it does not match its own.
- Binary messages carry no version byte. The version is agreed once per connection by `welcome` and `hello`, and changing any layout below means bumping it.

## Common rules

- Every number is little-endian. Every binary message starts with a `u8` kind. Kinds are numbered per direction.
- **Factions**: `0` is Gopherz, `1` is Crustaceanz. In JSON they are the strings `"gopherz"` and `"crustaceanz"`.
- **IDs**: player and bullet IDs are `u32`. Each server allocates its own and sets the top bit (`0x80000000`) for Crustaceanz, so IDs never collide and `id >>> 31` is the faction. ID `0` is never used.
- **Positions** are fixed point in sixteenths of a unit: `u16 = round(clamp(v, 0, 4095.9375) × 16)`. Decoded, a position is `u16 / 16`.
- **Angles** are radians in an `i16`: `units = round(angle × 32768 / π)`, then wrapped into `-32768..32767` modulo 65536, so `7` radians comes out as `7 - 2π`. Decoded, an angle is `units × π / 32768`, so `π` comes back as `-π`.
- **Bad numbers**: encoders write `0` for a position that is NaN, and for an angle that is NaN, infinite, or so large that `angle × 32768 / π` is `2^62` or more.
- **Rounding** is half away from zero in every language. JavaScript's `Math.round` rounds `-0.5` to `0`, so the client rounds the absolute value and restores the sign.
- **Names** are UTF-8, at most 16 bytes. The server cleans a `join` name once: it trims spaces, cuts it to 16 bytes at a character boundary, and closes the socket with code 1008 and the reason `pick a name to play` when nothing is left or the cut name reads as a slur or profanity. The landing page requires a name, and the game page sends a link without one back to it. The filter uses the same word lists in every repo and sees through lookalikes such as `sh1t` and `n.a.z.i`: it lowercases the name, maps lookalikes to letters, drops other decimal digits in any script (`\p{Nd}`) and combining marks (`\p{M}`), splits words on anything that is not a letter (`\p{L}`), and joins runs of single letters. Every filter must pass `vectors/names.json`. Encoders apply the same cut, so they never split a character. Decoders reject longer names and invalid UTF-8.
- **Bot names** are never sent in player records. A bot is `Gopher #n` or `Ferris #n`, where `n` is its ID without the faction bit.
- **Power-up kinds**: `1` speed, `2` rapid fire.

## Player record

Shared by client frames and the link `tick`.

| Field    | Type  | Notes                             |
| -------- | ----- | --------------------------------- |
| id       | u32   |                                   |
| x, y     | u16   | position                          |
| angle    | i16   | aim                               |
| hp       | u8    | `0` means dead                    |
| flags    | u8    | bits below                        |
| name len | u8    | only when the `human` flag is set |
| name     | bytes | only when the `human` flag is set |

Flags: bit 0 `human`, bit 1 `shield` (Borrow Checker), bit 2 `protected` (spawn protection), bit 3 `speed`, bit 4 `rapid`. Bots render slightly faded.

## Client to server

### `join` (text)

```json
{ "type": "join", "name": "Ada" }
```

### Input (binary, kind `1`, exactly 7 bytes)

| Field      | Type | Notes                                                                                |
| ---------- | ---- | ------------------------------------------------------------------------------------ |
| kind       | u8   | `1`                                                                                  |
| buttons    | u8   | bit 0 fire, bit 1 special. Other bits are ignored.                                   |
| move angle | i16  | direction to walk                                                                    |
| move power | u8   | `0` stands still, `255` is full speed. The client clamps and rounds into this range. |
| aim angle  | i16  | direction to shoot                                                                   |

Keyboards send power `0` or `255`. A touch joystick sends anything in between. The client sends input when it changes and at least every 100 ms, which also keeps the socket open through Cloud's 20 s idle timeout, but no more than 40 times a second.

### `ping` (text)

```json
{ "type": "ping" }
```

The client times its round trip once a second, with at most one ping waiting. The server answers with `pong` right after its next frame, so the round trip includes the wait for the step, as input does. The client uses it to predict its own player: it moves them locally at once and compares each frame's position with where it predicted them one round trip earlier. A server that does not know `ping` ignores it, and the client then draws its player from frames alone.

## Server to client

### Frame (binary, kind `1`, 20 per second)

Header:

| Field          | Type | Notes                                                         |
| -------------- | ---- | ------------------------------------------------------------- |
| kind           | u8   | `1`                                                           |
| tick           | u32  |                                                               |
| flags          | u8   | bit 0 `linkUp`: the other faction is visible                  |
| special        | u8   | tenths of a second until the special is ready, `0` when ready |
| respawn        | u8   | tenths of a second until respawn, `0` when alive              |
| score          | u32  | the receiving player's points                                 |
| player count   | u16  | `1..96`                                                       |
| bullet count   | u16  | `0..256`                                                      |
| power-up count | u8   | `0..16`                                                       |

Then the players (player records), bullets, and power-ups.

- The first player is always the receiving player, alive or dead. A dead player keeps their last position, so the camera stays put.
- Players of both factions share the list. The faction comes from the ID's top bit.
- Bullet: `u16 x`, `u16 y`, `i16 angle`, `u8 faction`.
- Power-up: `u8 id`, `u8 kind`, `u16 x`, `u16 y`. Only power-ups waiting to be picked up are sent.
- Encoders send at most 96 players, 256 bullets, and 16 power-ups, dropping the rest. Servers list players and bullets nearest to the receiving player first, so the ones dropped are the farthest. Decoders reject frames over these caps and frames with no players.

### Text messages

```json
{ "type": "welcome", "protocol": 1, "id": 7, "faction": "gopherz", "name": "Ada" }
{ "type": "death", "killer": "Ferris #3", "killerFaction": "crustaceanz" }
{ "type": "scores", "factions": { "gopherz": { "score": 120, "players": 21, "humans": 1 }, "crustaceanz": { ... } }, "top": [{ "name": "Ada", "faction": "gopherz", "score": 31, "bot": false }] }
{ "type": "meter", "gopherz": { ...meter }, "crustaceanz": { ...meter }, "linkRttMillis": 44.5 }
{ "type": "pong" }
```

- `scores` is sent once a second. `top` holds at most 10 players, highest score first.
- `meter` is sent once a second. When the link is down, the other faction's meter and `linkRttMillis` are left out.
- A meter: `{ "runtime": "go1.27.4", "rssBytes": 41943040, "cpuPercent": 12.5, "stepMicros": 85.25, "tasks": 64, "bytesPerSecond": 180000, "players": 23 }`. `tasks` counts goroutines on Gopherz and Tokio tasks on Crustaceanz.

## Server link

### `tick` (binary, kind `16`, 20 per second each way)

| Field        | Type | Notes                                |
| ------------ | ---- | ------------------------------------ |
| kind         | u8   | `16`                                 |
| tick         | u32  | the sender's tick                    |
| player count | u16  | `0..128`, the sender's whole faction |
| players      |      | player records                       |
| event count  | u16  | `0..1024`                            |
| events       |      | `u8 type` and the payload below      |

| Event     | Type | Payload                                                        | Sent by               |
| --------- | ---- | -------------------------------------------------------------- | --------------------- |
| `bullet`  | 1    | `u32 bulletId`, `u32 shooterId`, `u16 x`, `u16 y`, `i16 angle` | the shooter's server  |
| `special` | 2    | `u32 playerId`                                                 | the player's server   |
| `claim`   | 3    | `u8 powerUpId`, `u32 playerId`                                 | the claimant's server |
| `pickup`  | 4    | `u8 powerUpId`, `u32 playerId`                                 | the power-up's owner  |
| `spawn`   | 5    | `u8 powerUpId`                                                 | the power-up's owner  |
| `hit`     | 6    | `u32 bulletId`, `u32 shooterId`, `u32 victimId`                | the victim's server   |
| `kill`    | 7    | `u32 shooterId`, `u32 victimId`                                | the victim's server   |

Every tick lists every player of the sender's faction, so a player missing from a tick has left. A faction never has more than 128 players. A sender holds events over the cap for its next tick rather than dropping them. Encoders skip events of an unknown type. Decoders reject a tick over the caps, an unknown event type, or trailing bytes.

### Text messages

```json
{ "type": "hello", "protocol": 1, "faction": "gopherz" }
{ "type": "scores", "players": [{ "id": 7, "name": "Ada", "score": 31, "bot": false }] }
{ "type": "meter", "meter": { ...meter } }
```

`scores` and `meter` are sent once a second and cover the sender's faction.

- **Sessions**: a server keeps one link session. A new session replaces the old one. The first message each way must be `hello` within 5 s, from the other faction, with the same `protocol`. Otherwise the link closes with code 1008.
- **Round trip**: each side sends a WebSocket ping once a second and reports the latest round trip as `linkRttMillis`.
- **Probe**: `/link/probe` takes the same bearer token and echoes every message back. `link:probe` dials it so a measurement never replaces the live session.
- **Back-pressure**: a sender that can't hand a tick to a peer that is 64 messages behind drops the link, and the reconnect resynchronizes both sides.
- **Reconnect**: the dialer retries after 1 s, doubling up to 10 s, and starts again at 1 s after a session that lasted 10 s.

## Stats

`GET /stats` on either server returns the shared arena as JSON, with `Access-Control-Allow-Origin` set to the client's origin. The landing page shows it. It refreshes once a second.

```json
{
    "linkUp": true,
    "linkRttMillis": 37.1,
    "factions": { "gopherz": { "score": 120, "players": 21, "humans": 1 }, "crustaceanz": { ... } },
    "meters": { "gopherz": { ...meter }, "crustaceanz": { ...meter } }
}
```

While the link is down, `linkRttMillis` and the other faction's meter are left out, and the other faction's score counts as zero.

## Hall of fame

`GET /leaderboard` on the Gopherz server returns the 10 best session scores of named players on both factions, best first, with the same `Access-Control-Allow-Origin` as `/stats`. Bots never appear. Each name keeps its best score per faction. An empty board is an empty list. The landing page shows it and refreshes every 15 s.

```json
{ "top": [{ "name": "Ada", "faction": "gopherz", "score": 90 }] }
```

## Game rules on the wire

- **Mirrors**: each server keeps the other faction's players from the latest `tick` and draws them in frames. It never moves, damages, or scores them itself.
- **Headcount**: bots keep each side at `max(20, humans on either side)`, so a popular faction gets bot opponents to match. Humans count from the `human` flag in each side's records.
- **Bullets** fly in a straight line at 900 units/s for 900 units from the `bullet` event's position and stop at the first obstacle. The map is static and shared, so both servers trace the same path.
- **Hits**: only the victim's server decides a hit. It applies 20 damage and sends `hit`, then `kill` when HP reaches 0. A shielded or spawn-protected player is never hit. The shooter's server removes the bullet and awards +1 per `hit` and +10 per `kill`. A server shows the other faction's bullets from `bullet` events and flies them on the shared map, so it can decide their hits on its own players.
- **Power-ups**: the server that owns a power-up spawns it and resolves claims first come, first served. Gopherz owns even IDs and Crustaceanz owns odd IDs. A player touching another server's power-up makes their server send `claim`, at most once per power-up until it hears back. The owner answers every claim it grants, and its own pickups, with `pickup`. A claim answered by a `pickup` for someone else, or by no `pickup` within 1 s, was refused. Effects start only on `pickup`. A power-up comes back with `spawn` 20 s after a pickup and lasts 8 s on the player.
- **Specials** have a 15 s cooldown. Goroutine Burst fires 12 bullets in a circle, each sent as a `bullet` event after a `special` event. Borrow Checker sets the `shield` flag for 2 s.
- **Link loss**: each side keeps its own faction playing against its bots, clears `linkUp`, and forgets the other side's players, bullets, and power-ups.
- **Link open**: every time the link opens, including the first time, both sides send `hello`, then a `spawn` for every power-up of theirs waiting to be picked up in their first `tick`.
- **Link auth**: the dialer sends `ARENA_LINK_SECRET` as a bearer token over TLS. Gopherz always dials, set by `PEER_URL`.
