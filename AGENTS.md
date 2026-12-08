# Laravel for Rust Application

This is the Crustaceanz game server for Burrow & Borrow, a Laravel for Rust application with no frontend. The Burrow & Borrow client (`WendellAdriel/burrow-and-borrow`) hosts the watch page and the history, and connects here over WebSockets. The Gopherz server (`WendellAdriel/burrow-and-borrow-gopherz`) links to this one so both factions fight on one battlefield.

## Project Layout

- `src/app.rs` — Application configuration (`Application::configure()`) and routing.
- `src/routes/game.rs` — The bare routes: `/` redirects to the client, `/ws` serves viewers, `/link` serves the Gopherz server, `/troops` adds crabs, `/stats` serves the battle.
- `src/http/handlers/` — Request handlers organized by resource.
- `src/config/` — Application configuration structs (`arena.rs` reads `CLIENT_URL` and `ARENA_LINK_SECRET`).
- `tests/` — Feature tests (`#[laravel::test]`) and WebSocket tests against a real listener.

## Game rules

- The rules live in `protocol/PROTOCOL.md` and both servers implement them. A rule change lands in the client's `protocol/`, then in both engines with mirrored tests (`arena/*_test.go` in Gopherz, `src/arena/tests.rs` in Crustaceanz), so the two servers never disagree.
- The five maps in `protocol/maps/` come from the client's `scripts/generate-map.mjs`. Regenerate them with `make map` there rather than editing them.

## Commands

- Run every check CI runs: `make check` (fmt check, clippy with `-D warnings`, tests, `cargo audit`, `cargo deny check`)
- Run tests: `cargo test` (filter by name, e.g. `cargo test link`)
- Lint Rust: `cargo clippy --all-targets -- -D warnings`
- Format Rust: `cargo fmt`

## Conventions

- Check the installed framework docs first. Never guess Laravel for Rust APIs from Laravel PHP or other Rust frameworks—use the `writing-laravel-rust-apps` skill to locate and read the exact Markdown docs for the installed `laravel-rust` version.
- Check sibling files before adding new code and match the application's existing patterns. Be disciplined about creating new folders—organize cleanly by domain, keep a model's factory and policy in the same file as the model, and group small sets of events or listeners together rather than splitting every type into its own file.
- Keep handlers lean and resource-oriented, using standard CRUD actions (`index`, `show`, `create`, `store`, `edit`, `update`, `destroy`). When an operation doesn't fit those verbs, create a focused sub-resource handler module rather than adding custom verb functions to an existing resource.
- Write expressive, direct, idiomatic Rust. Favor clear domain names, short cohesive functions, and shallow structure over layers of indirection (no speculative repositories or abstract wrappers). Use comments sparingly—only for a non-obvious *why*, never to narrate what the code does.
- Keep tests straightforward and focused on app behavior. Write HTTP feature tests (`app.get`, `app.post`, etc.) with subsystem fakes (`queue::fake`, `mail::fake`, etc.), and test jobs, listeners, and scheduled logic directly in their own test files. Verify changes with real tests rather than throwaway scripts, and do not test framework behavior itself.

## Skills

Load the relevant skill under `.agents/skills/` when working on these areas:

- `writing-laravel-rust-apps` — Locating version-matched framework docs, application structure, resource handlers, action functions, and Rust style.
- `testing-laravel-rust-apps` — Writing feature tests, database/factory/seeder setup, faking subsystems, and testing jobs and scheduled code directly.
- `upgrading-laravel-rust` — Upgrading `laravel-rust` to the latest release and applying applicable changes from the bundled `docs/upgrade.md`.
