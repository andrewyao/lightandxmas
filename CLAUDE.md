# CLAUDE.md

lightandxmas: a multiplayer Christmas freeze-tag game in Rust, played in a toy-scale living room (`world/house.rs`). The seeker is Santa, whose sleigh flies (`physics::Stride::fly`); a tag sets the hider down frozen under the tree in the middle (`rules::free_slot`); a hider thaws a frozen one by reaching it, and is then safe for `THAW_GRACE_SECS`. The host picks the round's size (`LobbyConfig::players`, host and bots included) and a `Difficulty`, which sets how clever bots play and how many Santas there are (`rules::santas`: one per 3, 4, or 5 players, at least one, never everyone). Start counts down `rules::COUNTDOWN_SECS` (`Phase::Starting`) while humans may still join; then bots fill the seats humans left, and `authority::seat` draws the Santas from all players, humans and bots alike, with the room's `rng`. Everyone else hides in one of ten costumes (`game::costume::WARDROBE`, fixed by id), and the costume's `Build` sets how it moves (`rules::stride`): some run fast but jump low, some only walk but jump high, and the angel flies. The host also picks a `MapChoice`: the living room, or the real streets round a landmark (`lightcity::Landmark`: Union Square, Rockefeller Center, Sydney Harbour), built by `world/streets.rs` from an OpenStreetMap snapshot embedded by lightcity as an eighth-size model (`STREETS_SCALE`, 8 m to the unit) with buildings flatter still (`RISE_SCALE`, 20 m to the unit up), so avatars walk the streets as giants about as tall as a block, and the camera there rides behind them, over the blocks (`client::draw::follow`). Each landmark plays in its own square (`Landmark::play`), with houses and gifts in step with its area; the sea comes from OSM water multipolygons, and famous structures (`streets::Sight`: the Opera House, an arch bridge) are drawn as themselves. There the tree stands at the landmark, and gifts go to lit doors on real buildings about the streets (`World::houses`). The browser client (wasm32, Leptos chrome, wgpu canvas on WebGPU or WebGL2) talks over a WebSocket to an axum room server.

## Commands

```sh
just check                  # every gate a commit must pass: test, clippy -D warnings, wasm check, trunk build
cargo test -p game <name>   # one test by name substring
just props                  # redraw Sydney's ground and skyline from lightcity's map, after it changes
just serve                  # release web build, then the server on :8080 (PORT, LIGHTXMAS_DIST override)
```

Run `just check` before committing. `trunk` must be installed for the `web` gate.

## Crates

- `game`: the rules, worlds, bots, and the whole sync protocol, with no I/O. No tokio, no wasm-bindgen, no clock, no OS randomness. `rng` (seeded PCG32) is the only randomness, and time comes in as arguments, so a whole round runs headless in a test. `authority::Room` is the server half, `replica::Replica` the client half, and `wire` is the byte format. Shells treat `Frame` as opaque.
- `art`: the figures, animals, and scenery models, and their bakers. It embeds them and installs them into lightrender (`art::installed()`), the renderer shared with lightandexplore and lightlifesim, pinned in the root `Cargo.toml`. lightrender knows nothing about the game; callers describe a frame as lit shapes and wedges seen through a `View`, and it renders headless PNGs natively.
- `server` and `cloudflare`: thin wrappers that run `game::Room` in lightrooms' shells (tokio + axum, and Cloudflare Durable Objects), from the lightrender repo; `game::Room` implements `lightrooms::Game`. `GET /ws/{room}` upgrades; everything else serves `crates/client/dist`. The server's integration tests in `crates/server/tests` stay here.
- `lightcity` (the lightglts repo, a sibling checkout, pinned in the root `Cargo.toml`): the real maps every game shares, as `Streets`, with `Landmark` and the OpenStreetMap bake tool (`just bake` there). It holds the map only; scale, looks, and what blocks belong here in `world/streets.rs`. The game never fetches; a later live fetch (any spot) would go through the same `Streets::decode`.
- `client`: `lib.rs` holds the pure parts, built for the host too so `cargo test` covers them; `main.rs` is the wasm shell.

Keep game logic in `game`, not in the shells. Logic shared by server, bots, and prediction (such as `physics`) has one implementation.

## Seeing a change

```sh
cargo run -p client --example scenes -- [out-dir] [union-square|rockefeller|sydney]   # the house (or a landmark's streets) to PNGs
```

In the browser, `window.__lightxmas.state()` returns the JSON in `client::probe`, and `input(fwd, strafe, yaw)` / `release()` steer without a keyboard (`crates/client/src/debug.rs`). Use them for automated browser checks.

## Rust rules

- **Input from the network is hostile.** A malformed or oversized frame, a bad room name, or a client that stops reading must give an error or a disconnect, never a panic or unbounded memory. Decode through `wire` and return `WireError`. Use `get()` and checked or saturating math on input-derived numbers, and cap anything sized by input.
- **Non-test code doesn't panic on fallible paths.** Return a `Result` with `?`, or use `let … else`/`if let`. `expect` only for a true internal invariant, with a message saying why it holds (`"checked above"`). No `unwrap()` outside tests.
- **No `unsafe`.** The workspace sets `unsafe_code = "forbid"`.
- **Determinism.** `game` code must give the same result from the same seed and inputs. Use `BTreeMap`/`BTreeSet` rather than hash maps, and no wall-clock time or thread RNG there.
- **Prove it:** a bug fix lands with a test that failed before it. Fix a lint rather than `#[allow]` it; an allow carries a one-line reason.

## Commit messages

Do not add a `Co-Authored-By` (or similar co-author) trailer to commit messages or PR descriptions.
