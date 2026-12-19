# Assets

The build embeds `elves.bin` if it is here, else `figures.bin`
(`crates/art/build.rs` decides). lightrender's `src/figure.rs` describes
the byte layout of both.

## elves.bin (not committed)

The player figures the game ships with: an elf man and an elf woman from
Quaternius's Characters - Fantasy Races Kit (Standard). Their licence, the
Quaternius Asset License, lets the game include them, but does not allow
redistributing the assets themselves. This repository is public, so the
baked file is gitignored. Bake it locally before you build a release.
`scripts/deploy-web.sh` refuses to deploy without it.

The bake puts each elf's body, hair, and eyes into one mesh over one
1024 x 1024 texture. The horns in the kit's files are left out. The
texture's alpha marks the underwear and the hair, which take the player's
colour.

`scripts/fetch-elves.sh` downloads both packs from itch.io (the free
Standard tiers), checks them against pinned hashes, caches them in
`~/lightglts/quaternius`, and runs the bake. By hand, from the repository root,
with the two Quaternius downloads unzipped:

```sh
cargo run --release -p art --example bake_figures -- \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard.glb" \
    "Universal Animation Library[Standard]/Unreal-Godot/UAL1_Standard_RM.glb" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Male.glb" \
    "Characters - Fantasy Races Kit[Standard]/Exports/GLB (Godot-Unreal)/Elf_Female.glb" \
    crates/art/assets/elves.bin
```

The in-place library file supplies the poses. The root-motion (`_RM`) file
supplies the distance each locomotion loop travels.

## figures.bin

The fallback when `elves.bin` is missing, so a fresh clone builds and its
tests run. All of it is the work of Quaternius (<https://quaternius.com>),
released under CC0 1.0 (public domain), so it is committed.

- **Clips.** Universal Animation Library (Standard): Idle_Loop, Walk_Loop,
  Jog_Fwd_Loop, Sprint_Loop, and Jump_Loop, sampled at 30 Hz.
- **Characters.** Two textured human bodies, a man and a woman, rigged to the
  library's 65-joint skeleton, with 512 x 512 skin textures and a dark suit.
  They were recovered from the GLBs embedded in the 2026-11-29 morning
  release build. The source files are lost, so this file cannot be baked
  again. It is format version 1, which has no dye mask: the suit is found by
  colour when the file loads.

## beasts.bin

The animals: a deer, a stag, a fox, and a
wolf, from Quaternius's Ultimate Animated Animal Pack
(<https://quaternius.com/packs/ultimateanimatedanimals.html>), released
under CC0 1.0 (public domain), so it is committed. Each animal keeps its
own skeleton and plays its own Idle, Walk, Gallop, and Gallop_Jump clips.
Each material's flat colour becomes one cell of a small palette texture,
with no dye mask. The bake turns each to face +Z with its feet on the
ground and scales it to a set height. It measures how far each loop
travels by how fast a planted hoof slides back.

`scripts/fetch-animals.sh` downloads the four GLBs from poly.pizza, checks
them against pinned hashes, and bakes them again.

## props.bin

The Christmas tree and its far twin, grown by the baker itself
(`examples/bake_props`, ported from lightandexplore's forest trees), with
no downloads: a tapered trunk, 110 boughs turned round it by the golden
angle, and a spray of needle cards along each. The fir is about 2,300
triangles and its far twin about 480. The bark and needle textures are
painted by the bake too.

The same file contains a curved Opera House shell and Sydney's ground and
skyline. Both are drawn from `cities/sydney.bin` in the lightglts repo (map data
[© OpenStreetMap contributors](https://www.openstreetmap.org/copyright),
ODbL). Roads, parks and paths share nine texture tiles with transparent
water so the harbour can ripple underneath. The skyline uses mapped
building outlines and tower sections from 24 m up. Heights come from
tagged heights or storey counts. The baker draws window patterns, trim
and roof details procedurally. The game supplies the low buildings,
bridge, trees and players separately.

To refresh the map, run `just bake sydney` in lightglts, then `just props`
here. To rebuild the art alone with the current map from the repository
root, run

```sh
cargo run --release -p art --example bake_props -- @fir-0 @fir-0-far @sydney @shell crates/art/assets/props.bin
```

lightrender's `src/model.rs` describes the byte layout.

## music/

The recorded carols, one for each stretch of a round, by Kevin MacLeod
(incompetech.com), licensed under Creative Commons Attribution 3.0
(<https://creativecommons.org/licenses/by/3.0/>). The game credits him in
the corner of the screen. Each was taken from Wikimedia Commons as Ogg
Vorbis and converted to 128 kbps MP3 with its tags stripped, nothing else
changed.

| File | Recording | Commons file |
|---|---|---|
| `lobby.mp3` | Jingle Bells (90bpm) | `Jingle_Bells_(90bpm)_(Kevin_MacLeod)_(ISRC_USUAN1100187).oga` |
| `hiding.mp3` | Jingle Bells (Calm) | `Jingle_Bells_(Calm)_(Kevin_MacLeod)_(ISRC_USUAN1100188).oga` |
| `seeking.mp3` | We Wish You a Merry Christmas | `We_Wish_you_a_Merry_Christmas_(Kevin_MacLeod_)_(ISRC_USUAN1100369).oga` |
| `results.mp3` | Silent Night | `Silent_Night_(Kevin_MacLeod)_(ISRC_USUAN1100075).oga` |

Each Commons file is at `https://commons.wikimedia.org/wiki/File:` plus its
name. The tense end of a chase plays `seeking.mp3` 15% faster.

