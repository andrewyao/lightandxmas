# lightandxmas
A Christmas freeze-tag game for multiple players. The seeker freezes the
hiders it catches, and a hider thaws a frozen teammate by reaching it.

## Setup

`rust-toolchain.toml` installs stable Rust and the `wasm32-unknown-unknown`
target the first time you run cargo. You also need:

- [just](https://github.com/casey/just) to run the recipes in `justfile`
- [trunk](https://trunkrs.dev) to build the web client (`cargo install trunk --locked`)

Deploying, or running the Cloudflare Worker locally, also needs Node (for
`npx wrangler`) and worker-build. worker-build goes in the repo's
git-ignored `.tools`. Its version has to match the `worker` crate in
`crates/cloudflare/Cargo.toml`:

```sh
cargo install worker-build --version 0.9.0 --locked --root .tools
```

`scripts/deploy-web.sh` adds `.tools/bin` to `PATH` for you.

## Running

`just serve` builds the web client and serves it with the room server on
port 8080.

The public build lives at andrewyao.app/xmas/. `scripts/deploy-web.sh` builds
the client into the andrewyao.app site repo's `public/xmas` and deploys the
rooms Worker in `crates/cloudflare`. It does not commit or push the site.
