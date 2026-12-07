<p align="center"><img src="public/icon.png" width="128" alt="Crustaceanz icon"></p>

# Burrow & Borrow: Crustaceanz

The Crustaceanz server of [Burrow & Borrow](https://github.com/WendellAdriel/burrow-and-borrow), Total War between Go and Rust. This [Laravel for Rust](https://laravel.com/rust) app runs every crab. Its peer, [burrow-and-borrow-gopherz](https://github.com/WendellAdriel/burrow-and-borrow-gopherz), runs the gophers on Laravel for Go, and both fight on one battlefield that people watch.

Watch it at **https://burrow-and-borrow.laravel.cloud**. Opening this server's own URL redirects there.

## How it works

- **A server tick is the war loop.** The app registers two Laravel ticks inside the web server process: `arena-step` runs 20 times a second and `arena-meter` measures the process and sends viewers the battle stats once a second. The step moves every crab and bullet under one `RwLock<World>`, applies hits on crabs, and ends the battle at the top of each UTC hour.
- **A Tokio task per crab.** Every troop is a bot with its own task that picks a target after each step, then walks and shoots. Every viewer gets a task that renders the part of the map they look at into a binary frame 10 times a second. A slow browser misses frames and never holds up the step.
- **Reinforcements.** `POST /troops?class=` adds a crab of the chosen class (grunt, heavy, scout, sniper or medic), a grunt when the class is blank. Each IP address waits per class between adds: 1 s for a grunt, 2 s for a scout, 3 s for a sniper or medic and 5 s for a heavy. A side holds up to `WAR_MAX_TROOPS` alive, at most 20 of them heavies. A side under `WAR_BASE_TROOPS` gets new base troops at once.
- **The link.** The Gopherz server dials this server's `/link` socket with `ARENA_LINK_SECRET` as a bearer token. Each side sends a binary `tick` 20 times a second with its own troops and events. Crustaceanz decides hits on crabs, counts Borrow Checker blocks, and sends its totals once a second and its final totals at the hour, so Gopherz can save the battle.
- **The protocol.** [`protocol/`](protocol) is a copy of the client repo's protocol folder: the spec, the shared map, and golden vectors the codecs are tested against. Update it with `make protocol-sync` from a sibling checkout of the client repo. Never edit it by hand.
- **Stats.** `/stats` returns the battle so far: both factions' totals, the heroes, both servers' meters, and the link's round trip.

## Benchmarks

Measured on 2026-12-07 in a 2-CPU Linux sandbox, both servers on one machine as release builds, so the link's round trip is under 1 ms. Each side held 200 troops, the `WAR_MAX_TROOPS` cap, and each server had 40 viewer sockets looking at a random 1600 × 900 part of the map that moved every 2 s, for 55 s.

| Server | Runtime | Tasks | RAM (RSS) | CPU | Step, mean of samples | Step, worst sample | Sent |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Gopherz | Go 1.27 | about 297 goroutines | 35 to 37 MB | 6 to 9% of one CPU | about 400 µs | 508 µs | 290 to 460 KB/s |
| Crustaceanz | Rust 1.100 | about 244 Tokio tasks | 40 to 42 MB | 5 to 7% of one CPU | about 290 µs | 637 µs | 340 to 600 KB/s |

All 80 viewers stayed open and each got about 9.8 frames a second at about 8 KB/s. A step must finish within 50 ms, so 200 a side leaves plenty of room. Laravel Cloud numbers on `flex-512mb` will follow the first deploy.

## Running locally

You need the Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml). Both servers read the same `ARENA_LINK_SECRET`.

```shell
cp .env.example .env
cargo build
./target/debug/app key:generate
ARENA_LINK_SECRET=dev-secret ./target/debug/app serve --port 8102
```

Start the Gopherz server on port 8101 with the same secret, then run the client as its README describes.

| Variable | Default | Purpose |
| --- | --- | --- |
| `CLIENT_URL` | `https://burrow-and-borrow.laravel.cloud` | Where `/` redirects, and the origin allowed to watch and add troops |
| `ARENA_LINK_SECRET` | none | Shared bearer token for the link. Without it, the link is refused |
| `WAR_BASE_TROOPS` | `20` | The fewest crabs kept alive |
| `WAR_MAX_TROOPS` | `200` | Most crabs alive at once, base and added |
| `WAR_MAX_VIEWERS` | `500` | Most viewer sockets at once |
| `ARENA_MAX_PER_IP` | `20` | Most viewer sockets one IP address may hold |

## Checks

```shell
make check   # rustfmt, clippy with warnings denied, tests, cargo audit, cargo deny
```

## Deployment

The app runs on [Laravel Cloud](https://cloud.laravel.com) as one `flex-512mb` replica with no autoscaling, because the world lives in that process's memory. Several replicas would each run a separate world. Cloud builds it with `cargo build --release --locked`.

## License

Burrow & Borrow is open-source software licensed under the [MIT license](LICENSE.md).
