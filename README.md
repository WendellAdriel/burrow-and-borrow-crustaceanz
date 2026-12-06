<p align="center"><img src="public/icon.png" width="128" alt="Crustaceanz icon"></p>

# Burrow & Borrow: Crustaceanz

The Crustaceanz server of [Burrow & Borrow](https://github.com/WendellAdriel/burrow-and-borrow), a Go vs Rust arena shooter. This [Laravel for Rust](https://laravel.com/rust) app runs every crab, human or bot. Its peer, [burrow-and-borrow-gopherz](https://github.com/WendellAdriel/burrow-and-borrow-gopherz), runs the gophers on Laravel for Go, and both share one arena.

Play it at **https://burrow-and-borrow.laravel.cloud**. Opening this server's own URL redirects there.

## How it works

- **A server tick is the game loop.** The app registers two Laravel ticks inside the web server process: `arena-step` runs 20 times a second and `arena-meter` measures the process once a second. The step moves every crab and bullet under one `RwLock<World>`, applies hits on crabs, and signals a `watch` channel that wakes the players.
- **A Tokio task per crab.** Every bot runs its own task that picks a target after each step, then walks and shoots. Every human gets a task that renders that player's view into a binary frame after each step and writes it to the socket. A slow browser misses frames and never holds up the step.
- **An axum WebSocket on the hot path.** `/ws` upgrades through axum. The first message is a `join`, then the client sends 7-byte input messages and the server sends binary frames.
- **The link.** The Gopherz server dials this server's `/link` socket with `ARENA_LINK_SECRET` as a bearer token. Each side sends a binary `tick` 20 times a second with its own faction's players and events. Crustaceanz decides hits on crabs and scores hits by crabs, and owns the odd power-up IDs. When the link drops, crabs keep playing against their bots.
- **The protocol.** [`protocol/`](protocol) is a copy of the client repo's protocol folder: the spec, the shared map, and golden vectors that the codecs and the name filter are tested against. Update it with `make protocol-sync` from a sibling checkout of the client repo. Never edit it by hand.
- **Stats.** `/stats` returns both factions' scores and headcounts, both servers' meters, and the link's round trip.

## Benchmarks

Measured on Laravel Cloud on 2026-12-06. Each server runs as one `flex-512mb` replica, the smallest app instance size Cloud offers. Both are in `us-east-2`, and the link's round trip is about 25 ms.

| Load per server | Runtime | Tasks | RAM (RSS) | CPU | Step | Sent |
| --- | --- | --- | --- | --- | --- | --- |
| 20 bots, no players | Go 1.27 | 35 goroutines | about 23 MB | 1% of one CPU | 105 µs | none |
| 20 bots, no players | Rust 1.100 | 24 Tokio tasks | about 29 MB | 0.5% of one CPU | 40 µs | none |
| 40 players firing and turning | Go 1.27 | 94 goroutines | about 29 MB | 13% of one CPU | 260 µs | about 2.4 MB/s |
| 40 players firing and turning | Rust 1.100 | 44 Tokio tasks | about 34 MB | 8% of one CPU | 100 µs | about 2.4 MB/s |

In the 40-player run, 40 load-test sockets on each server sent input 30 times a second for 65 s, from two addresses. All 80 stayed open to the end, and each got about 19.5 frames a second, averaging about 3 KB each. Step is the mean time of one 20 Hz world step, sampled every 5 s.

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
| `CLIENT_URL` | `https://burrow-and-borrow.laravel.cloud` | Where `/` redirects, and the origin allowed to open game sockets |
| `ARENA_LINK_SECRET` | none | Shared bearer token for the link. Without it, the link is refused |
| `ARENA_BOTS_PER_SIDE` | `20` | The fewest crabs kept in the arena. Each human replaces one bot, and humans on either side can raise it |
| `ARENA_MAX_PLAYERS` | `40` | Most human players connected at once |
| `ARENA_MAX_PER_IP` | `20` | Most games one IP address may have open at once |

## Checks

```shell
make check   # rustfmt, clippy with warnings denied, tests, cargo audit, cargo deny
```

## Deployment

The app runs on [Laravel Cloud](https://cloud.laravel.com) as one `flex-512mb` replica with no autoscaling, because the world lives in that process's memory. Several replicas would each run a separate world. Cloud builds it with `cargo build --release --locked`.

## License

Burrow & Borrow is open-source software licensed under the [MIT license](LICENSE.md).
