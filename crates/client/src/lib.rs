//! The browser app's pure parts, built for the host too so `cargo test`
//! covers them. The wasm shell in `main.rs` drives them.

pub mod carols;
pub mod costume;
pub mod draw;
pub mod gait;
pub mod input;
pub mod minimap;
pub mod music;
pub mod presents;
pub mod probe;
pub mod rooms;
pub mod scenery;
pub mod sound;
pub mod touch;
pub mod ui;
