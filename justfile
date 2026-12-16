# Every gate a commit must pass.
check: test clippy wasm web

test:
    cargo test --workspace

clippy:
    cargo clippy --workspace --all-targets -- -D warnings

wasm:
    cargo check -p game -p art -p client -p cloudflare --target wasm32-unknown-unknown

web:
    cd crates/client && trunk build

# Fetch a landmark's streets from OpenStreetMap into crates/game/maps (union-square, rockefeller, sydney, or all).
bake landmark="all":
    cargo run -p osmbake -- {{landmark}}
    if [ "{{landmark}}" = "sydney" ] || [ "{{landmark}}" = "all" ]; then just props; fi

# Redraw the ground from the local Sydney map, and rebuild the scenery.
props:
    cargo run --release -p art --example bake_props -- @fir-0 @fir-0-far @sydney @shell crates/art/assets/props.bin

serve:
    cd crates/client && trunk build --release && cd ../.. && cargo run -p server

# Build against ../lightrender instead of the pinned rev (not committed).
link:
    mkdir -p .cargo
    printf '[patch."https://github.com/andrewyao/lightrender"]\nlightrender = { path = "../lightrender/crates/lightrender" }\nlightmath = { path = "../lightrender/crates/lightmath" }\nlightaudio = { path = "../lightrender/crates/lightaudio" }\n' > .cargo/config.toml

# Back to the pinned rev.
unlink:
    rm -f .cargo/config.toml
