# lightandxmas
A multiplayer game of hide and seek. Santa flies around catching characters. Characters unfreeze each other and deliver gifts to spawn more.

You play Santa. You fly a reindeer sleigh around the house and hunt the
hiders: gingerbread men, candy canes, marching ornaments, teddy bears,
stockings, and elves. Each hider you tag is set down frozen under the
Christmas tree in the middle of the room. Any hider still free can thaw
the frozen ones by sneaking up to the tree. Bots always hide. With more
than one person in the room, the sleigh passes from person to person each
round. The music is Christmas carols: Jingle Bells, Deck the Halls, and
Silent Night.

Santa holds Space (or Jump) to climb and lets go to glide down.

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
