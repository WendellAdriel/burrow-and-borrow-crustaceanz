# Burrow & Borrow protocol, version 3

This folder is the source of truth for every message between the watch page and the two servers, and between the two servers. The Gopherz (Go) and Crustaceanz (Rust) servers keep a copy of this folder, updated with `make protocol-sync`. Never edit those copies by hand.

- `PROTOCOL.md`: this document.
- `maps/<arena>.json`: the five battlefields (`forest`, `desert`, `snow`, `swamp`, `ruins`), shared by both servers and the client. `make map` in the client repo writes them from `scripts/generate-map.mjs`, which uses a fixed seed per arena. Each map is mirrored left to right, so neither side gets better ground.
- `tags.json`: the words troop tags are made of.
- `vectors/*.json`: golden vectors. Every codec is tested against them. Regenerate them with `make vectors` in the client repo, which runs `scripts/generate-protocol-vectors.mjs`, an encoder kept separate from every codec.

Version 2 turns the arena into a war people watch. Nobody plays. Each server runs its own faction's troops, a new battle starts every hour, and viewers add troops to either side.

## Connections

| Connection         | URL                                                             | Who dials         |
| ------------------ | --------------------------------------------------------------- | ----------------- |
| Viewer to a server | `wss://<faction>.laravel.cloud/ws`                              | The watch page    |
| Server link        | `wss://crustaceanz.laravel.cloud/link`                          | Gopherz           |
| Add a troop        | `POST https://<faction>.laravel.cloud/troops`                   | The watch page    |
| Battle so far      | `GET https://<faction>.laravel.cloud/stats`                     | The watch page    |
| Battle history     | `GET https://gopherz.laravel.cloud/battles` and `/battles/{id}` | The history pages |

- Both servers see the whole battle: their own troops and the other side's from the link. A viewer watches through either one.
- Servers accept viewer sockets and troop adds only from the client's Origin.
- A server closes a viewer socket that sends a message over 512 bytes, or that outruns its message budget (code 1008, `slow down`). The budget is a bucket of 200 data messages that refills at 60 a second. Pings, pongs and closes do not count.
- Each IP address holds at most 20 viewer sockets on a server (`ARENA_MAX_PER_IP`), and a server holds at most `WAR_MAX_VIEWERS` (500). A server closes the next one with code 1013 and a reason a person can read.
- The link sends the shared `ARENA_LINK_SECRET` as a bearer token. Both sides open with a `hello` text message and drop the link when the `protocol` numbers differ.
- The server sends `welcome` with its `protocol` number as soon as a viewer connects. The client stops when it does not match its own.
- Binary messages carry no version byte. The version is agreed once per connection by `welcome` and `hello`, and changing any layout below means bumping it.

## Common rules

- Every number is little-endian. Every binary message starts with a `u8` kind. Kinds are numbered per direction.
- **Factions**: `0` is Gopherz, `1` is Crustaceanz. In JSON they are the strings `"gopherz"` and `"crustaceanz"`.
- **IDs**: troop and bullet IDs are `u32`. Each server allocates its own and sets the top bit (`0x80000000`) for Crustaceanz, so IDs never collide and `id >>> 31` is the faction. ID `0` is never used, and means "nobody" where a message names a troop.
- **Positions** are fixed point in eighths of a unit: `u16 = round(clamp(v, 0, 8191.875) × 8)`. Decoded, a position is `u16 / 8`.
- **Angles** are radians in an `i16`: `units = round(angle × 32768 / π)`, then wrapped into `-32768..32767` modulo 65536, so `7` radians comes out as `7 - 2π`. Decoded, an angle is `units × π / 32768`, so `π` comes back as `-π`.
- **Bad numbers**: encoders write `0` for a position that is NaN, and for an angle that is NaN, infinite, or so large that `angle × 32768 / π` is `2^62` or more.
- **Rounding** is half away from zero in every language. JavaScript's `Math.round` rounds `-0.5` to `0`, so the client rounds the absolute value and restores the sign.
- **Tags**: every troop has a tag of an adjective and a noun from `tags.json`, such as `Brave Pincer`. The wire carries the two indices. The adjective comes from `adjectives` and the noun from the troop's faction list in `nouns`. Tags may repeat. In JSON a tag is the joined string, at most 16 bytes.
- **Power-up kinds**: `1` speed, `2` rapid fire, `3` medkit, `4` damage, `5` ricochet, `6` overshield, `7` rally. In JSON they are lowercase names.
- **Classes**: `0` grunt, `1` heavy, `2` scout, `3` sniper, `4` medic. In JSON they are those names.
- **Arenas**: a battle's arena is `["forest", "desert", "snow", "swamp", "ruins"][floor(battle / 3600) mod 5]`, so both servers and the client agree without saying so. `vectors/arenas.json` pins the order.

## Troop record

Shared by viewer frames and the link `tick`. Always 15 bytes.

| Field     | Type | Notes                          |
| --------- | ---- | ------------------------------ |
| id        | u32  |                                |
| x, y      | u16  | position                       |
| angle     | i16  | aim                            |
| hp        | u8   | `0` means dead                 |
| flags     | u8   | bits below                     |
| adjective | u8   | index into `adjectives`        |
| noun      | u8   | index into the faction's nouns |
| class     | u8   | the troop's class              |

Flags: bit 0 `reinforcement` (a viewer added it), bit 1 `shield` (Borrow Checker), bit 2 `protected` (spawn protection), bit 3 `speed`, bit 4 `rapid`, bit 5 `damage`, bit 6 `ricochet`, bit 7 `overshield`. Decoders keep the flags and the class as sent and act only on the values they know.

## Viewer to server

### `view` (text)

```json
{ "type": "view", "x": 3200, "y": 1800, "w": 1600, "h": 900 }
```

The part of the map the viewer sees, in world units: the top left corner and the size. The server sends troops and bullets inside it plus a 200-unit margin, and treats a view over 4000 × 2500 as that size around its center. Until the first `view`, it uses 1600 × 900 around the map's center. The client sends `view` when the camera moves, at most 10 times a second, and at least every 10 s, which keeps the socket open through Cloud's 20 s idle timeout.

## Server to viewer

### Frame (binary, kind `1`, 10 per second)

| Field          | Type | Notes                                        |
| -------------- | ---- | -------------------------------------------- |
| kind           | u8   | `1`                                          |
| tick           | u32  | the server's step                            |
| flags          | u8   | bit 0 `linkUp`: the other faction is visible |
| ace            | u32  | the Ace's ID, `0` for none                   |
| veteran        | u32  | the Veteran's ID, `0` for none               |
| troop count    | u16  | `0..600`                                     |
| bullet count   | u16  | `0..1024`                                    |
| power-up count | u8   | `0..48`                                      |

Then the troops (troop records), bullets, and power-ups inside the view.

- Bullet: `u16 x`, `u16 y`, `i16 angle`, `u8 faction`.
- Power-up: `u8 id`, `u8 kind`, `u16 x`, `u16 y`. Only power-ups waiting to be picked up are sent.
- Encoders send at most 600 troops, 1024 bullets, and 48 power-ups, dropping the rest. Servers list troops and bullets nearest the view's center first, so the ones dropped are at the edges. Decoders reject frames over these caps.
- The Ace and the Veteran may be outside the view, or dead. The client marks them when they are in the frame.

### Minimap (binary, kind `2`, once a second)

| Field       | Type | Notes               |
| ----------- | ---- | ------------------- |
| kind        | u8   | `2`                 |
| troop count | u16  | `0..2048`           |
| troops      |      | 3 bytes each, below |

Each troop alive on either side: `u8 x`, `u8 y`, `u8 faction`. `x` and `y` are cells of 32 units, `min(floor(max(v, 0) / 32), 255)`, so a troop at 3210 is in cell 100. NaN is cell 0. Decoded, the vectors keep the cells. Encoders drop troops over the cap, and decoders reject a count over it.

### Text messages

```json
{ "type": "welcome", "protocol": 3, "server": "gopherz", "arena": "snow" }
{ "type": "battle", ...battle }
```

`battle` is sent once a second. It is the battle so far, described in [Battle](#battle).

## Server link

### `tick` (binary, kind `16`, 20 per second each way)

| Field       | Type | Notes                                          |
| ----------- | ---- | ---------------------------------------------- |
| kind        | u8   | `16`                                           |
| tick        | u32  | the sender's step                              |
| troop count | u16  | `0..1024`, every troop of the sender's faction |
| troops      |      | troop records                                  |
| event count | u16  | `0..4096`                                      |
| events      |      | `u8 type` and the payload below                |

| Event     | Type | Payload                                                                                | Sent by               |
| --------- | ---- | -------------------------------------------------------------------------------------- | --------------------- |
| `bullet`  | 1    | `u32 bulletId`, `u32 shooterId`, `u16 x`, `u16 y`, `i16 angle`, `u8 class`, `u8 flags` | the shooter's server  |
| `special` | 2    | `u32 troopId`                                                                          | the troop's server    |
| `claim`   | 3    | `u8 powerUpId`, `u32 troopId`                                                          | the claimant's server |
| `pickup`  | 4    | `u8 powerUpId`, `u32 troopId`                                                          | the power-up's owner  |
| `spawn`   | 5    | `u8 powerUpId`                                                                         | the power-up's owner  |
| `hit`     | 6    | `u32 bulletId`, `u32 shooterId`, `u32 victimId`                                        | the victim's server   |
| `kill`    | 7    | `u32 bulletId`, `u32 shooterId`, `u32 victimId`                                        | the victim's server   |

A `bullet` carries the shooter's class and its troop flags when it fired, so the victim's server knows the bullet's range and damage even after the shooter is gone.

Every tick lists every troop of the sender's faction, alive or dead this step, so a troop missing from a tick is gone. A sender holds events over the cap for its next tick rather than dropping them. Encoders skip events of an unknown type. Decoders reject a tick over the caps, an unknown event type, or trailing bytes.

### Text messages

```json
{ "type": "hello", "protocol": 3, "faction": "gopherz" }
{ "type": "stats", "battle": 1796659200, "process": "4f1c9a2e", "final": false, ...faction stats }
```

`stats` is sent once a second and covers the sender's faction in the battle named by `battle`:

```json
{
    "type": "stats",
    "battle": 1796659200,
    "process": "4f1c9a2e",
    "final": false,
    "totals": { ...totals },
    "ace": { "id": 12, "tag": "Brave Gopher", "faction": "gopherz", "class": "grunt", "kills": 9, "at": 1290.5 },
    "classAces": { "grunt": { ...ace }, "heavy": null, "scout": null, "sniper": { ...ace }, "medic": null },
    "veteran": { "id": 31, "tag": "Calm Digger", "faction": "gopherz", "seconds": 812.25 },
    "viewers": 4,
    "meter": { ...meter },
    "runtime": { ...runtime },
    "lead": { "changes": 3, "biggest": { "faction": "gopherz", "kills": 9 } }
}
```

- `ace`, each of `classAces`, and `veteran` are the sender's best, or `null`. The receiver keeps the better of both sides.
- `process` names the sender's running process. It changes when the server restarts.
- `final` is `true` on the one `stats` a server sends for a battle right after it ends, before resetting.
- `lead` is sent only by Gopherz, which counts lead changes for both servers. Crustaceanz leaves it out.

- **Sessions**: a server keeps one link session. A new session replaces the old one. The first message each way must be `hello` within 5 s, from the other faction, with the same `protocol`. Otherwise the link closes with code 1008.
- **Round trip**: each side sends a WebSocket ping once a second and reports the latest round trip as `linkRttMillis`.
- **Probe**: `/link/probe` takes the same bearer token and echoes every message back. `link:probe` dials it so a measurement never replaces the live session.
- **Back-pressure**: a sender that can't hand a tick to a peer that is 64 messages behind drops the link, and the reconnect resynchronizes both sides.
- **Reconnect**: the dialer retries after 1 s, doubling up to 10 s, and starts again at 1 s after a session that lasted 10 s.

## Battle

The `battle` message, `GET /stats` (the same object without `type`), and saved battles share these fields:

```json
{
    "id": 1796659200,
    "arena": "snow",
    "sandstorm": false,
    "airdrop": { "x": 4000, "y": 1300, "kind": "overshield" },
    "startedAt": "2026-12-07T16:00:00Z",
    "endsAt": "2026-12-07T17:00:00Z",
    "linkUp": true,
    "linkRttMillis": 37.1,
    "averageLinkRttMillis": 38.4,
    "viewers": 12,
    "leadChanges": 3,
    "biggestLead": { "faction": "gopherz", "kills": 9 },
    "factions": { "gopherz": { ...totals }, "crustaceanz": { ...totals } },
    "ace": { ...ace },
    "classAces": { "grunt": { ...ace }, "heavy": null, "scout": null, "sniper": null, "medic": null },
    "veteran": { ...veteran },
    "runtime": { "gopherz": { ...runtime }, "crustaceanz": { ...runtime } },
    "meters": { "gopherz": { ...meter }, "crustaceanz": { ...meter } }
}
```

- `id` is the battle's start in Unix seconds. Battles start on the hour in UTC.
- While the link is down, `linkRttMillis` and the other faction's `meter` are left out, and its `totals` and `runtime` stay as they were last heard. `biggestLead`, `ace` and `veteran` are `null` until there is one.

Totals for one faction:

```json
{
    "alive": 20,
    "peakAlive": 34,
    "fielded": 52,
    "reinforcements": 12,
    "kills": 30,
    "deaths": 32,
    "shots": 900,
    "hits": 210,
    "specials": 14,
    "specialEffect": 6,
    "powerUps": 5,
    "averageLifespanSeconds": 42.5,
    "classes": {
        "grunt": { "fielded": 34, "kills": 20, "deaths": 21 },
        "heavy": { "fielded": 4, "kills": 3, "deaths": 2 },
        "scout": { "fielded": 5, "kills": 1, "deaths": 4 },
        "sniper": { "fielded": 5, "kills": 5, "deaths": 2 },
        "medic": { "fielded": 4, "kills": 1, "deaths": 3 }
    }
}
```

- `fielded` counts every troop that took the field, base and reinforcement. `reinforcements` counts the ones viewers added.
- `kills` are the faction's troops' kills, and the winner has more. Equal kills are a draw.
- `hits` count bullets that hit an enemy, so accuracy is `hits / shots`.
- `specialEffect` is Goroutine Burst kills for Gopherz and Borrow Checker blocks for Crustaceanz.
- `averageLifespanSeconds` is over the faction's troops that died, `0` until one does.
- `classes` splits `fielded`, `kills` and `deaths` by the troop's class, always with all five classes.

Runtime for one server over the battle:

```json
{
    "runtime": "go1.27.4",
    "peakRssBytes": 52428800,
    "averageCpuPercent": 14.5,
    "peakCpuPercent": 31,
    "averageStepMicros": 310.5,
    "peakStepMicros": 1280,
    "peakTasks": 260,
    "peakTroops": 180
}
```

A meter is one server's numbers right now: `{ "runtime": "go1.27.4", "rssBytes": 41943040, "cpuPercent": 12.5, "stepMicros": 85.25, "tasks": 64, "bytesPerSecond": 180000, "troops": 23, "viewers": 3 }`. `tasks` counts goroutines on Gopherz and Tokio tasks on Crustaceanz.

- **Ace**: the troop with the most kills in the battle, on either side, with its `class`. `at` is the second of the battle it reached that count, and the earlier one wins a tie. `classAces` holds the Ace of each class the same way, `null` for a class with no kills yet.
- **Veteran**: the troop that stayed alive the longest in the battle, living or dead. `seconds` is that life so far.
- **Lead change**: the faction ahead on kills changes. Being level is not a lead, so ahead, level, then ahead again for the same faction is no change. `biggestLead` is the widest gap in kills and who held it.

## Adding troops

`POST /troops?class=heavy` on a faction's server adds one troop of the class to that faction. `class` is one of `grunt`, `heavy`, `scout`, `sniper` or `medic`, and a grunt when left out. It needs no body, which keeps it a simple request with no CORS preflight, and answers with the client's `Access-Control-Allow-Origin`.

| Status | Body                                                                                                              | Meaning                                      |
| ------ | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| 201    | `{ "id": 2147483693, "tag": "Brave Pincer", "faction": "crustaceanz", "class": "heavy", "x": 7700.5, "y": 2410 }` | added, here is where it starts               |
| 429    | `{ "message": "...", "retryAfterMillis": 400 }`                                                                   | the class's wait per IP has not passed yet   |
| 409    | `{ "message": "..." }`                                                                                            | the faction is at its cap, or has 20 heavies |
| 422    | `{ "message": "..." }`                                                                                            | an unknown class                             |
| 403    |                                                                                                                   | another Origin                               |

- **Waits**: each IP waits between the troops of one class it adds on a server: grunt 1 s, scout 2 s, sniper and medic 3 s, heavy 5 s. Each class waits on its own, and a refused add starts no wait.
- **Heavies**: a faction has at most 20 heavies alive, inside its cap.

## Rules on the wire

- **Troops**: every troop is a bot. Each side keeps at least 20 troops alive (base troops). Viewers add reinforcements while the side has fewer than `WAR_MAX_TROOPS` (200) alive. A troop that dies is gone for the battle. A side that drops under 20 alive gets new base troops at once. New troops start in their faction's spawn zone with 2 s of spawn protection.
- **Battles**: a battle runs from one UTC hour to the next. At the hour each server sends its `final` stats, removes every troop, resets its totals, and spawns 20 new troops.
- **Mirrors**: each server keeps the other faction's troops from the latest `tick` and shows them in frames. It never moves, damages, or credits them itself.
- **Classes**:

    | Class  | Radius | HP  | Speed | Damage | Range | Fire every | Bot sight |
    | ------ | ------ | --- | ----- | ------ | ----- | ---------- | --------- |
    | grunt  | 20     | 100 | 260   | 20     | 900   | 0.25 s     | 900       |
    | heavy  | 40     | 250 | 170   | 35     | 900   | 0.5 s      | 900       |
    | scout  | 14     | 50  | 360   | 15     | 700   | 0.25 s     | 1300      |
    | sniper | 20     | 80  | 220   | 60     | 1600  | 1.25 s     | 1600      |
    | medic  | 20     | 100 | 260   | 10     | 700   | 0.4 s      | 900       |

    Rapid fire halves the fire interval. Base troops take their class from a rotation of ten that restarts each battle: grunt, heavy, grunt, scout, grunt, sniper, grunt, medic, grunt, grunt. Reinforcements take the class the viewer chose.

- **Medics** heal every other living troop of their faction within 150 units of them (center to center) by 5 HP a second, up to the troop's class HP. A troop near several Medics still heals 5 HP a second, and a Medic never heals itself.
- **Bullets** fly in a straight line at 900 units/s for their class's range from the `bullet` event's position and stop at the first obstacle. The map is static and shared, so both servers trace the same path.
- **Hits**: only the victim's server decides a hit, against the victim's class radius. It applies the bullet's class damage and sends `hit`, then `kill` when HP reaches 0. A shielded or spawn-protected troop is never hit, and the bullet flies on. The shooter's server removes the bullet and counts the hit and the kill.
- **Airdrop**: every 10 minutes of a battle, at minute 0, 10, ... 50, a crate lands at the map's next `airdrops` spot on the center line. It holds ricochet, overshield or damage, in that order. Drop `n` has power-up ID `254 + n mod 2`, so Gopherz owns the even drops and Crustaceanz the odd ones, and it is claimed and picked up like any power-up. It never comes back, and it goes away when the next drop lands. Both servers know the schedule from the wall clock and place both crates themselves. A `spawn` for the other side's crate shows it at the latest drop landed by the receiver's clock, and a spawn that comes before that drop lands there waits for it, so the two clocks may differ a little. `battle.airdrop` is the crate waiting on the map, or `null`.
- **Power-ups**: the server that owns a power-up spawns it and resolves claims first come, first served. Gopherz owns even IDs and Crustaceanz odd IDs, each on its own half of the map. A troop touching another server's power-up makes its server send `claim`, at most once per power-up until it hears back. The owner answers every claim it grants, and its own pickups, with `pickup`. A claim answered by a `pickup` for someone else, or by no `pickup` within 1 s, was refused. Effects start only on `pickup`. A spot's power-up comes back with `spawn` 20 s after a pickup.
- **Effects**: speed, rapid fire, damage and ricochet last 8 s on the troop. A medkit heals 50 HP, up to the troop's class HP. An overshield absorbs the next 40 damage, then breaks, and a new one tops it back up to 40. A rally banner gives Speed for 4 s to the troop and every living ally within 400 units of it, keeping a longer Speed already running.
- **Boosted bullets**: a `bullet` event's flags carry the shooter's `damage` and `ricochet` flags when it fired. A damage bullet does twice its class damage. A ricochet bullet bounces once off the first obstacle or arena edge it meets, at the mirrored angle, starting 0.5 units off the surface, and flies on with the rest of its range. It stops at the second one. A bullet that starts inside an obstacle stops there.
- **Arena change**: at the hour each server loads the new battle's map. Every power-up spot on it starts waiting, its own and the other side's, so no `spawn` is sent for them.
- **Terrain**: a troop's zone is the one its center is in. In water a troop moves at half its speed. On ice its velocity closes the gap to the one it wants by 2× the gap a second (at most all of it in one step), so it speeds up slowly and slides after it stops. After an obstacle or the edge stops part of its move on ice, its velocity is the move it made. Elsewhere it moves at the velocity it wants.
- **Sight**: bots see half their class's sight in fog (swamp) and while a sandstorm blows (desert). A sandstorm blows for the first 120 s of every 300 s of the battle, by the wall clock, and `battle.sandstorm` is set meanwhile. Viewers always see everything.
- **Specials** have a 15 s cooldown. Goroutine Burst fires 7 bullets in a 60° fan around the aim, each sent as a `bullet` event after a `special` event. Burst bullets are Grunt bullets (class `0`) whatever the shooter's class. Borrow Checker sets the `shield` flag for 1.25 s.
- **Link loss**: each side keeps its war going against nobody, clears `linkUp`, and forgets the other side's troops, bullets, and power-ups.
- **Link open**: every time the link opens, including the first time, both sides send `hello`, then a `spawn` for every power-up of theirs waiting to be picked up in their first `tick`.
- **Link auth**: the dialer sends `ARENA_LINK_SECRET` as a bearer token over TLS. Gopherz always dials, set by `PEER_URL`.

## Battle history

Gopherz saves every finished battle. Both answers carry the client's `Access-Control-Allow-Origin`.

- `GET /battles?page=n` lists finished battles newest first, 20 a page: `{ "battles": [{ "id", "startedAt", "endedAt", "winner", "kills": { "gopherz", "crustaceanz" }, "partial" }], "page": 1, "more": true }`. `winner` is `"gopherz"`, `"crustaceanz"` or `"draw"`.
- `GET /battles/{id}` returns one finished battle: the list fields plus `stats`, the [Battle](#battle) object at its end, and `timeline`, one point a minute: `{ "minute": 0, "kills": { "gopherz", "crustaceanz" }, "alive": { ... }, "rssBytes": { ... } }`. An unknown ID answers 404.
