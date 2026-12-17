//! lightandxmas `game`: the rules, the world, and the whole sync protocol,
//! with no I/O.
//!
//! - `geom`       ground-plane vectors, footprints, the yaw convention.
//! - `costume`    what each hider wears, and how that lets it move.
//! - `gifts`      the glowing gifts hiders carry to the Gingerbread Houses.
//! - `model`      ids, roles, `Input`, `Phase`, `LobbyConfig`, the roster.
//! - `rng`        a seeded PCG32. The only source of randomness.
//! - `world`      the house generator, `World`, `ray_hit`, the server-only nav grid.
//! - `physics`    one fixed step, shared by server, bots, and prediction.
//! - `rules`      speeds, the catch and thaw tests, phase lengths, limits.
//! - `score`      catches, gifts, and rescues, and the standings they rank.
//! - `bots`       seeker and hider brains that emit `Input`s.
//! - `authority`  the server half. `Room`: lobby, membership, rounds, ticks.
//! - `replica`    the client half. Prediction, reconciliation, interpolation.
//! - `rooms`      the room list's shape and the cap on running rooms.
//! - `wire`       the byte format both halves speak. Shells see `Frame` only.
//!
//! `Room` and `Replica` are plain structs with `&mut self` methods, so a whole
//! round runs headlessly in a test. No tokio, no wasm-bindgen, no clock, no
//! OS randomness. The shell passes the seed to `Room::new`, calls
//! `Room::tick` every 50 ms, and passes `now_ms` to the `Replica`.

mod authority;
mod bots;
pub mod costume;
pub mod geom;
mod gifts;
mod model;
pub mod physics;
mod replica;
mod rng;
pub mod rooms;
pub mod rules;
mod score;
mod wire;
mod world;

pub use authority::{Room, Step, To};
pub use costume::{Build, Costume};
pub use geom::{Aabb2, Footprint, Vec2, Vec3};
pub use gifts::{Gift, GiftId, GiftState, Picker};
pub use model::{
    AvatarState, Body, ConnId, Control, Difficulty, Input, Landmark, Link, LobbyConfig, MapChoice,
    Member, Part, Phase, PlayerId, Refusal, Role, Seat, Status, Tick,
};
pub use replica::{AvatarView, Event, Replica, ViewState};
pub use score::{CATCH_POINTS, GIFT_POINTS, RESCUE_POINTS, Score, Standing, standings};
pub use wire::{Frame, WireError};
pub use world::streets;
pub use world::{
    DEFAULT_HOUSES, House, Material, Pad, Prop, Setting, Shape, Solid, World, tree_slot,
};
