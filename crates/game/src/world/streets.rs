//! A neighbourhood from OpenStreetMap: the streets round a landmark, with
//! the big tree standing at the landmark in the middle.
//!
//! `Streets` is the map as data: outlines and lines in local metres, the
//! landmark at the origin, the main street grid along the axes. A bake
//! tool (`crates/osmbake`) builds it from OpenStreetMap ahead of time, and
//! `build` turns it into the world at `STREETS_SCALE`, an eighth of a
//! unit to the metre. Buildings stand flatter still (`RISE_SCALE`, a
//! twentieth) except in Sydney, whose baked skyline keeps its true height.
//! Avatars are giants about the streets, one to two of them wide, as tall
//! as an ordinary block and hidden only by the towers.
//! Famous sights keep their true shape and stand over everything.
//! The tree that hangs the frozen stands its full 28 u in the middle,
//! filling the plaza, with its pads; buildings are solid blocks to run
//! round and fly over, a few of them houses with a lit door that gifts are
//! delivered to; the streets, parks, plazas, and the sea lie flat under
//! the snow; and a famous sight (`Sight`) is drawn as itself.
//!
//! Map data © OpenStreetMap contributors, under the ODbL.

use serde::{Deserialize, Serialize};

use super::house::{BULBS, STAR, presents, tree};
use super::nav::NavGrid;
use super::{
    Builder, Footprint, House, MAX_PROPS, Material, Paint, Setting, Shape, Solid, World, paint,
};
use crate::geom::{Aabb2, Vec2, Vec3, yaw_toward};
use crate::model::Landmark;
use crate::physics::blocks;
use crate::wire::WireError;

/// World units to the map's metre: the streets are a model an eighth
/// size, so a kilometre of city plays in a square as big as the living
/// room.
pub const STREETS_SCALE: f32 = 0.125;

/// World units to the map's metre upward outside Sydney: buildings stand
/// 40% as tall as their footprints make them, so an avatar comes up to the roofs of an
/// ordinary block of seven storeys and only the towers stand over it.
pub const RISE_SCALE: f32 = 1.0 / 20.0;

/// `m` metres of the map across, in world units.
const fn metres(m: f32) -> f32 {
    m * STREETS_SCALE
}

/// `m` metres of a building's height, in world units.
const fn rise(m: f32) -> f32 {
    m * RISE_SCALE
}

/// How much flatter than the ground's scale buildings stand.
const SQUAT: f32 = RISE_SCALE / STREETS_SCALE;
/// The sleigh flies at least as high as over the room: over the treetop.
pub const STREETS_SKY: f32 = 1.0;
/// At Santa's end of the ease, the sleigh tops the tallest roof in play by
/// this much.
const OVER_ROOFS: f32 = 4.0;
/// No building stands nearer the tree than this: the tree, its pads, and
/// the presents round it fill the plaza.
const TREE_CLEAR: f32 = 12.5;
/// The lowest building a house's door fits in.
const HOUSE_LEAST: f32 = 0.9;
/// Glowing gifts lying about the streets at once.
pub const STREETS_GIFTS: u16 = 10;
/// A house's doorstep, where gifts are delivered, is this far out from
/// its wall.
const DOORSTEP: f32 = 1.2;
/// Nothing that blocks stands nearer a doorstep than this.
const STOOP: f32 = 0.9;
/// No house to deliver to stands nearer the tree than this.
const AWAY_FROM_TREE: f32 = 25.0;
/// How tall a doorway and the wreath over it stand, at most: on a lower
/// building they shrink to fit.
const DOORWAY: f32 = 1.9;
/// The narrowest wall a door goes in.
const DOOR_WALL: f32 = 1.2;
/// Extras (sidewalks, snow on the roofs, lit windows) stop short of
/// `MAX_PROPS` by this, leaving room for whatever comes after them.
const SPARE: usize = 400;
/// The longest one strip of street is drawn.
const STRIP: f32 = 50.0;

const ASPHALT: Paint = paint([62, 64, 72], Material::Concrete);
const LINE: Paint = paint([236, 200, 90], Material::Plain);
const PAVING: Paint = paint([170, 164, 156], Material::Stone);
const SIDEWALK: Paint = paint([186, 184, 180], Material::Concrete);
const SNOW: Paint = paint([238, 242, 250], Material::Plain);
const PARK: Paint = paint([214, 228, 220], Material::Plain);
const WATER: Paint = paint([34, 64, 104], Material::Metal);
const LOT: Paint = paint([96, 98, 104], Material::Concrete);
const PINE: Paint = paint([60, 116, 70], Material::Foliage);
const TRUNK: Paint = paint([92, 62, 40], Material::Bark);
const MAT: Paint = paint([255, 214, 120], Material::Glow);
const WINDOW_DOOR: Paint = paint([255, 196, 110], Material::Glow);
const FRAME: Paint = paint([176, 40, 48], Material::Wood);
const WREATH: Paint = paint([36, 96, 52], Material::Foliage);
const BOW: Paint = paint([210, 30, 40], Material::Fabric);

/// The facades a building of each use may wear.
fn facades(kind: Use) -> &'static [Paint] {
    const SHOP: [Paint; 3] = [
        paint([150, 70, 56], Material::Brick),
        paint([196, 180, 150], Material::Stone),
        paint([120, 124, 132], Material::Concrete),
    ];
    const HOTEL: [Paint; 2] = [
        paint([222, 206, 178], Material::Plaster),
        paint([170, 96, 72], Material::Brick),
    ];
    const OFFICE: [Paint; 3] = [
        paint([132, 150, 170], Material::Tile),
        paint([150, 150, 156], Material::Concrete),
        paint([96, 110, 128], Material::Metal),
    ];
    const HOME: [Paint; 4] = [
        paint([214, 186, 196], Material::Wood),
        paint([186, 208, 214], Material::Wood),
        paint([232, 214, 170], Material::Plaster),
        paint([164, 92, 72], Material::Brick),
    ];
    const STONE: [Paint; 2] = [
        paint([200, 194, 180], Material::Stone),
        paint([176, 168, 152], Material::Stone),
    ];
    const PLAIN: [Paint; 3] = [
        paint([184, 170, 150], Material::Concrete),
        paint([160, 100, 80], Material::Brick),
        paint([206, 200, 188], Material::Plaster),
    ];
    match kind {
        Use::Shop => &SHOP,
        Use::Hotel => &HOTEL,
        Use::Office | Use::TowerPart { .. } => &OFFICE,
        Use::Home => &HOME,
        Use::Church | Use::Civic => &STONE,
        Use::Plain => &PLAIN,
    }
}

/// How a street of each class is drawn: how wide, in what, and how high
/// its top lies, so narrower ones draw over wider.
fn street(class: Class) -> (f32, Paint, f32) {
    match class {
        Class::Major => (metres(14.0), ASPHALT, 0.06),
        Class::Minor => (metres(9.0), ASPHALT, 0.06),
        Class::Lane => (metres(5.0), ASPHALT, 0.07),
        Class::Path => (metres(3.0), PAVING, 0.08),
    }
}

/// The map the game embeds for `landmark`.
pub fn baked(landmark: Landmark) -> &'static [u8] {
    match landmark {
        Landmark::UnionSquare => include_bytes!("../../maps/union-square.bin"),
        Landmark::Rockefeller => include_bytes!("../../maps/rockefeller.bin"),
        Landmark::Sydney => include_bytes!("../../maps/sydney.bin"),
    }
}

/// Lays out `s` in `b`: ground, streets, buildings, street trees, the
/// tree in the middle, then `stations` houses about the streets that
/// gifts are delivered to, then sidewalks, snow, and lit windows as the
/// props allow.
pub(super) fn build(b: &mut Builder, s: &Streets, stations: usize, setting: Setting) {
    let harbour = setting == Setting::Harbour;
    let original = s;
    let s = &scaled(s, STREETS_SCALE, rise_scale(setting));
    b.bounds = Aabb2::centered(Vec2::ZERO, Vec2::new(s.play, s.play));
    if harbour {
        // The client draws the baked ground. Mark the limit with small
        // spaced lights, leaving the harbour open between them.
        for i in 0..32 {
            let t = (i as f32 / 16.0 - 1.0) * s.play;
            for (x, z) in [(t, s.play), (s.play, -t), (-t, -s.play), (-s.play, t)] {
                b.deco(
                    Shape::Cylinder,
                    Vec3::new(x, 0.11, z),
                    Vec3::new(0.42, 0.22, 0.42),
                    MAT,
                );
            }
        }
    } else {
        streets_and_parks(b, s);
    }
    // Each building's boxes, kept for the houses, and every roof they
    // leave, for the extras.
    let mut blocks: Vec<(Aabb2, f32)> = Vec::new();
    let mut roofs: Vec<Roof> = Vec::new();
    for (raw, bld) in original.buildings.iter().zip(&s.buildings) {
        if harbour && raw.bridge_pylon() {
            continue;
        }
        let tone = b.pick(facades(bld.kind));
        let wall = paint(
            tone.color,
            if harbour {
                Material::Waterfront
            } else {
                Material::Festive
            },
        );
        let parts = building_boxes(&bld.outline);
        // The harbour mesh follows the complete outline. Keep the same
        // narrow collision strips for movement, doors and the camera.
        let modelled = harbour && raw.in_skyline();
        for r in parts {
            let inside = b.bounds.overlaps(&r);
            // Across open water even low buildings on the far shore show.
            if !inside && !harbour && bld.height < SKYLINE {
                continue;
            }
            if modelled {
                if inside {
                    b.solids.push(Solid {
                        shape: Footprint::Aabb(r),
                        base: metres(raw.base()),
                        height: bld.height,
                    });
                }
                if matches!(raw.kind, Use::TowerPart { .. }) {
                    continue;
                }
            } else {
                massing(b, r, bld.height, bld.kind, wall, inside, &mut roofs);
            }
            blocks.push((r, bld.height));
        }
    }
    for &p in &s.trees {
        if b.bounds.grow(-1.0).contains(p) && p.length() > TREE_CLEAR {
            let garden = harbour && p.x > metres(390.0) && p.y < metres(480.0);
            street_tree(b, p, garden);
        }
    }
    for icon in &s.icons {
        match icon.sight {
            Sight::OperaHouse => opera_house(b, icon.a, icon.b),
            Sight::ArchBridge => arch_bridge(b, icon.a, icon.b),
        }
    }
    b.structural();
    tree(b);
    presents(b);
    // Doors only where a walker can get to them.
    let mut ground = World::open();
    ground.bounds = b.bounds;
    ground.solids = b.solids.clone();
    ground.pads = b.pads.clone();
    let grid = NavGrid::new(&ground);
    houses(b, &blocks, stations, |p| grid.in_largest(p));
    let room = |b: &Builder| b.props.len() + SPARE < MAX_PROPS;
    if harbour {
        // The pavements are in the ground texture. Leave the roofs free
        // of snow. The added rooftop details mustn't move spawns or gifts.
        let placement = b.rng.clone();
        for roof in &roofs {
            if room(b) {
                kit(b, roof);
            }
        }
        *b.rng = placement;
        return;
    }
    for &(r, _) in &blocks {
        if room(b) && b.bounds.overlaps(&r) {
            flat(b, r.grow(metres(3.0)), 0.1, SIDEWALK);
        }
    }
    for roof in roofs.iter().filter(|r| r.inside) {
        if room(b) {
            cap(b, roof);
        }
    }
    for roof in &roofs {
        if room(b) {
            kit(b, roof);
        }
    }
    for roof in &roofs {
        if room(b) {
            awnings(b, roof);
        }
    }
}

fn streets_and_parks(b: &mut Builder, s: &Streets) {
    edge(b);
    for a in &s.areas {
        let (paint, top) = match a.kind {
            Ground::Park => (PARK, 0.02),
            Ground::Plaza => (PAVING, 0.03),
            Ground::Water => (WATER, 0.025),
            Ground::Parking => (LOT, 0.015),
        };
        for r in boxes(&a.outline, 1.0, 0.25) {
            flat(b, r, top, paint);
        }
    }
    // Footpaths are too fine to see at this scale; past the play area
    // only the main roads show.
    let near = b.bounds.grow(4.0);
    for r in &s.roads {
        let shown = match r.class {
            Class::Path => false,
            Class::Major => true,
            Class::Minor | Class::Lane => r.line.iter().any(|&p| near.contains(p)),
        };
        if shown {
            road(b, r);
        }
    }
}

/// A top of a building: where it is, how high, what the building is,
/// whether it is its highest, and whether it is in play.
#[derive(Copy, Clone, Debug)]
struct Roof {
    r: Aabb2,
    y: f32,
    kind: Use,
    tone: [u8; 3],
    crown: bool,
    inside: bool,
    /// The building's whole footprint, its shopfronts at its foot.
    ground: bool,
}

/// Beyond the play area, buildings lower than this are left out: the ones
/// in play hide them.
const SKYLINE: f32 = rise(24.0);

/// A tower this tall, on a box this wide each way, steps back as it rises.
const TOWER: f32 = rise(40.0);
const TOWER_WIDE: f32 = metres(14.0);
/// A house no taller than this, and no wider than `COTTAGE_WIDE` across
/// its narrower side, gets a pitched roof.
const COTTAGE: f32 = rise(18.0);
const COTTAGE_WIDE: f32 = metres(24.0);

/// Box `r` of a building `h` tall in `wall`: blocking if `inside` the play
/// area, drawn only beyond it. A tower steps back at three fifths of its
/// height and wears a crown. Its roofs go in `roofs`.
fn massing(
    b: &mut Builder,
    r: Aabb2,
    h: f32,
    kind: Use,
    wall: Paint,
    inside: bool,
    roofs: &mut Vec<Roof>,
) {
    let (w, d) = (r.max.x - r.min.x, r.max.y - r.min.y);
    let stand = |b: &mut Builder, r: Aabb2, y0: f32, y1: f32| {
        let c = r.center();
        if inside && y0 == 0.0 {
            b.block(r, y1, wall);
        } else {
            b.deco(
                Shape::Box,
                Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
                Vec3::new(r.max.x - r.min.x, y1 - y0, r.max.y - r.min.y),
                wall,
            );
        }
    };
    let roof = |r: Aabb2, y: f32, crown: bool, ground: bool| Roof {
        r,
        y,
        kind,
        tone: wall.color,
        crown,
        inside,
        ground,
    };
    if wall.material != Material::Waterfront && h > TOWER && w >= TOWER_WIDE && d >= TOWER_WIDE {
        let base = h * 0.6;
        let upper = inset(r, 0.15);
        let top = inset(r, 0.32);
        let crown = h * 0.06;
        stand(b, r, 0.0, base);
        stand(b, upper, 0.0, h);
        stand(b, top, h, h + crown);
        roofs.push(roof(r, base, false, true));
        roofs.push(roof(upper, h, false, false));
        roofs.push(roof(top, h + crown, true, false));
    } else {
        stand(b, r, 0.0, h);
        roofs.push(roof(r, h, true, true));
    }
}

/// `r` drawn in by `share` of its width and depth on every side.
fn inset(r: Aabb2, share: f32) -> Aabb2 {
    let half = Vec2::new(r.max.x - r.min.x, r.max.y - r.min.y) * (0.5 * (1.0 - 2.0 * share));
    Aabb2::centered(r.center(), half)
}

fn darker(c: [u8; 3], k: f32) -> [u8; 3] {
    c.map(|v| (f32::from(v) * k) as u8)
}

/// A roof's edge: a cottage's pitched roof under snow, or else a cornice
/// round the top with snow lying on it.
fn cap(b: &mut Builder, roof: &Roof) {
    let r = roof.r;
    let (w, d) = (r.max.x - r.min.x, r.max.y - r.min.y);
    let c = r.center();
    if roof.crown && roof.kind == Use::Home && roof.y <= COTTAGE && w.min(d) <= COTTAGE_WIDE {
        // A prism's ridge runs along Z: turned a quarter if the house is
        // wider than deep, so the ridge runs along its length.
        let (across, along, yaw) = if w > d {
            (d, w, std::f32::consts::FRAC_PI_2)
        } else {
            (w, d, 0.0)
        };
        let pitch = across * 0.35 * SQUAT;
        b.turned(
            Shape::Prism,
            Vec3::new(c.x, roof.y + pitch / 2.0, c.y),
            Vec3::new(across + 0.16, pitch, along + 0.16),
            yaw,
            SNOW,
        );
        return;
    }
    if roof.inside {
        b.deco(
            Shape::Box,
            Vec3::new(c.x, roof.y - 0.05, c.y),
            Vec3::new(w + 0.14, 0.14, d + 0.14),
            paint(darker(roof.tone, 0.7), Material::Stone),
        );
    }
    b.deco(
        Shape::Box,
        Vec3::new(c.x, roof.y + 0.05, c.y),
        Vec3::new(w + 0.1, 0.08, d + 0.1),
        SNOW,
    );
}

const TANK: Paint = paint([112, 76, 50], Material::Wood);
const TANK_HAT: Paint = paint([70, 66, 64], Material::Metal);
const PLANT: Paint = paint([136, 140, 146], Material::Metal);

/// What stands on a flat roof in play: a wooden water tank on its stand,
/// or a box of machinery, now and then.
fn kit(b: &mut Builder, roof: &Roof) {
    let r = roof.r;
    let (w, d) = (r.max.x - r.min.x, r.max.y - r.min.y);
    let cottage = roof.y <= COTTAGE && roof.kind == Use::Home;
    if !roof.crown || !roof.inside || w < 1.6 || d < 1.6 || cottage {
        return;
    }
    let spot = Vec2::new(
        b.rng.range(r.min.x + 0.7, r.max.x - 0.7),
        b.rng.range(r.min.y + 0.7, r.max.y - 0.7),
    );
    let y = roof.y + 0.1;
    if roof.y < rise(48.0) && b.rng.chance(0.3) {
        b.deco(
            Shape::Cylinder,
            Vec3::new(spot.x, y + 0.2 * SQUAT, spot.y),
            Vec3::new(0.5, 0.4 * SQUAT, 0.5),
            PLANT,
        );
        b.deco(
            Shape::Cylinder,
            Vec3::new(spot.x, y + 0.75 * SQUAT, spot.y),
            Vec3::new(0.62, 0.7 * SQUAT, 0.62),
            TANK,
        );
        b.deco(
            Shape::Cone,
            Vec3::new(spot.x, y + 1.25 * SQUAT, spot.y),
            Vec3::new(0.7, 0.3 * SQUAT, 0.7),
            TANK_HAT,
        );
    } else if b.rng.chance(0.4) {
        b.deco(
            Shape::Box,
            Vec3::new(spot.x, y + 0.2 * SQUAT, spot.y),
            Vec3::new(0.8, 0.4 * SQUAT, 0.55),
            PLANT,
        );
    }
}

const AWNINGS: [Paint; 4] = [
    paint([170, 30, 40], Material::Fabric),
    paint([30, 96, 56], Material::Fabric),
    paint([232, 226, 210], Material::Fabric),
    paint([40, 70, 140], Material::Fabric),
];
/// A storey, in world units, as the facade draws it.
const STOREY: f32 = rise(3.3);

/// An awning over the shopfront on each side of a shop or hotel that
/// faces the street, at the top of its ground floor's windows.
fn awnings(b: &mut Builder, roof: &Roof) {
    if !roof.inside || !roof.ground {
        return;
    }
    if !matches!(roof.kind, Use::Shop | Use::Hotel | Use::Plain) || roof.y < 2.0 * STOREY {
        return;
    }
    let r = roof.r;
    // The ground floor's height as the facade divides this building.
    let floors = (roof.y / STOREY).floor().max(1.0);
    let at = roof.y / floors * 0.74;
    let colour = b.pick(&AWNINGS);
    for k in 0..4 {
        let (wall, out, along) = side(r, k);
        let front = wall + out * 0.6;
        let open = b
            .solids
            .iter()
            .filter(|s| blocks(s, 0.0))
            .all(|s| s.shape.distance(front) > 0.1);
        if along < 1.5 || !open {
            continue;
        }
        let mid = wall + out * 0.18;
        let size = if out.x != 0.0 {
            Vec3::new(0.36, 0.06, along - 0.3)
        } else {
            Vec3::new(along - 0.3, 0.06, 0.36)
        };
        b.deco(Shape::Box, Vec3::new(mid.x, at, mid.y), size, colour);
    }
}

const SAILS: Paint = paint([244, 242, 232], Material::Tile);
const PODIUM: Paint = paint([196, 168, 132], Material::Stone);
const GIRDER: Paint = paint([112, 120, 128], Material::Metal);
const DECK: Paint = paint([82, 84, 90], Material::Concrete);
const GRANITE: Paint = paint([204, 188, 160], Material::Stone);

/// An opera house of shells like sails, on a podium along `a` to `b`, the
/// shells' mouths toward the tree: two halls side by side and a
/// restaurant's small pair at the front.
fn opera_house(b: &mut Builder, a: Vec2, z: Vec2) {
    // The front is the end nearer the tree.
    let (front, back) = if a.length() < z.length() {
        (a, z)
    } else {
        (z, a)
    };
    let len = front.distance(back);
    let along = (back - front) * (1.0 / len);
    let across = Vec2::new(along.y, -along.x);
    let wide = len * 0.62;
    let yaw = yaw_toward(along);
    let rise = metres(8.0);
    let mid = front.lerp(back, 0.5);
    if b.bounds.contains(mid) {
        b.solid(
            Footprint::Segment {
                a: front + along * (wide / 2.0),
                b: back - along * (wide / 2.0),
                radius: wide / 2.0,
            },
            rise,
        );
    }
    b.turned(
        Shape::Box,
        Vec3::new(mid.x, rise / 2.0, mid.y),
        Vec3::new(wide, rise, len),
        yaw,
        PODIUM,
    );
    // Bronze strip, projecting terrace and a broad flight of
    // sandstone steps down to the forecourt.
    for (y, h, scale, finish) in [
        (
            rise * 0.66,
            0.36,
            1.006,
            paint([69, 58, 52], Material::Metal),
        ),
        (rise, 0.14, 1.025, PODIUM),
    ] {
        b.turned(
            Shape::Box,
            Vec3::new(mid.x, y, mid.y),
            Vec3::new(wide * scale, h, len * scale),
            yaw,
            finish,
        );
    }
    // Mullions along the podium's waterfront galleries.
    for i in 0..36 {
        for side in [-0.5, 0.5] {
            let c = front + along * (len * (i as f32 + 0.5) / 36.0) + across * (wide * side);
            b.turned(
                Shape::Box,
                Vec3::new(c.x, rise * 0.66, c.y),
                Vec3::new(0.18, 0.39, 0.065),
                yaw,
                PODIUM,
            );
        }
    }
    for i in 0..8 {
        let c = front - along * (i as f32 * 0.26);
        let h = rise * (1.0 - i as f32 / 8.0);
        b.turned(
            Shape::Box,
            Vec3::new(c.x, h / 2.0, c.y),
            Vec3::new(wide * 0.69, h, 0.29),
            yaw,
            PODIUM,
        );
    }
    // A pair of halls, staggered, each culminating in two opposing
    // vaults. The small restaurant sits beside the forecourt.
    for (off, start, k) in [(-0.19, 0.14, 0.95), (0.2, 0.12, 0.85), (-0.32, 0.0, 0.31)] {
        for (t, tall, long, reverse) in [
            (0.15, 28.0, 0.25, true),
            (0.34, 50.0, 0.34, true),
            (0.57, 58.0, 0.38, false),
            (0.77, 31.0, 0.24, false),
        ] {
            let c = front + along * (len * (start + k * t)) + across * (wide * off);
            let h = metres(tall) * k;
            b.turned(
                Shape::Shell,
                Vec3::new(c.x, rise + h / 2.0, c.y),
                Vec3::new(wide * 0.41 * k, h, len * long * k),
                yaw + if reverse { std::f32::consts::PI } else { 0.0 },
                SAILS,
            );
        }
    }
}

/// A steel arch bridge whose arch springs from `a` and `b`: two ribs of
/// top and bottom chords, a deck hung under them and carried on past the
/// granite pylons at each end, and lights along the top.
fn arch_bridge(b: &mut Builder, a: Vec2, z: Vec2) {
    let span = a.distance(z);
    let along = (z - a) * (1.0 / span);
    // Sized as the Harbour Bridge is to its 503 m arch.
    let metres = |m: f32| metres(m) * span / metres(503.0);
    let across = Vec2::new(along.y, -along.x);
    let yaw = yaw_toward(along);
    let deck_y = metres(49.0);
    let deck_w = metres(49.0);
    let mid = a.lerp(z, 0.5);
    let height = metres(134.0);
    b.turned(
        Shape::BridgeArch,
        Vec3::new(mid.x, height / 2.0, mid.y),
        Vec3::new(deck_w, height, span),
        yaw,
        GIRDER,
    );
    // The deck, on over the approaches, in strips no longer than `STRIP`.
    let run = span * 0.3;
    let (start, end) = (a - along * run, z + along * run);
    let length = span + 2.0 * run;
    let strips = (length / STRIP).ceil().max(1.0);
    for k in 0..strips as usize {
        let c = start.lerp(end, (k as f32 + 0.5) / strips);
        b.turned(
            Shape::Box,
            Vec3::new(c.x, deck_y, c.y),
            Vec3::new(deck_w, metres(6.0), length / strips),
            yaw,
            DECK,
        );
    }
    // Parapets catch the light along each side of the deck.
    for side in [-0.48, 0.48] {
        let c = mid + across * (deck_w * side);
        b.turned(
            Shape::Box,
            Vec3::new(c.x, deck_y + metres(3.7), c.y),
            Vec3::new(metres(1.0), metres(1.5), length),
            yaw,
            GRANITE,
        );
    }
    // Piers under the approaches.
    for end in [a, z] {
        let out = if end == a { -along } else { along };
        for k in 1..4 {
            let c = end + out * (run * k as f32 / 4.0 + metres(30.0));
            b.turned(
                Shape::Box,
                Vec3::new(c.x, deck_y / 2.0, c.y),
                Vec3::new(deck_w * 0.8, deck_y, metres(6.0)),
                yaw,
                GRANITE,
            );
        }
    }
    // A pair of pylons at each end, either side of the deck.
    for end in [a, z] {
        let out = if end == a { -along } else { along };
        for side in [-1.0f32, 1.0] {
            let c = end + out * metres(12.0) + across * (side * deck_w * 0.42);
            let tall = metres(89.0);
            if b.bounds.contains(c) {
                b.solid(
                    Footprint::Circle {
                        center: c,
                        radius: metres(14.0),
                    },
                    tall,
                );
            }
            b.turned(
                Shape::Box,
                Vec3::new(c.x, tall / 2.0, c.y),
                Vec3::new(metres(26.0), tall, metres(26.0)),
                yaw,
                GRANITE,
            );
            b.turned(
                Shape::Box,
                Vec3::new(c.x, tall + metres(4.0), c.y),
                Vec3::new(metres(20.0), metres(8.0), metres(20.0)),
                yaw,
                GRANITE,
            );
        }
    }
}

/// A low snowbank along each side of the play area, where the streets
/// stop.
fn edge(b: &mut Builder) {
    let (lo, hi) = (b.bounds.min, b.bounds.max);
    let (w, d) = (hi.x - lo.x, hi.y - lo.y);
    for (c, size) in [
        (Vec2::new(0.0, lo.y), Vec2::new(w + 2.0, 2.0)),
        (Vec2::new(0.0, hi.y), Vec2::new(w + 2.0, 2.0)),
        (Vec2::new(lo.x, 0.0), Vec2::new(2.0, d + 2.0)),
        (Vec2::new(hi.x, 0.0), Vec2::new(2.0, d + 2.0)),
    ] {
        b.deco(
            Shape::Rounded,
            Vec3::new(c.x, 0.3, c.y),
            Vec3::new(size.x, 0.6, size.y),
            SNOW,
        );
    }
}

/// `r` laid flat on the ground, its top at `top`.
fn flat(b: &mut Builder, r: Aabb2, top: f32, paint: Paint) {
    let c = r.center();
    b.deco(
        Shape::Box,
        Vec3::new(c.x, top / 2.0, c.y),
        Vec3::new(r.max.x - r.min.x, top, r.max.y - r.min.y),
        paint,
    );
}

/// A street along `r`'s line: a strip turned along each piece, a disc at
/// each end and sharp bend so the pieces join, and dashes down the middle of a main
/// road.
fn road(b: &mut Builder, r: &Road) {
    let (w, paint, top) = street(r.class);
    let last = r.line.len().saturating_sub(1);
    for (i, &p) in r.line.iter().enumerate() {
        let bend = i > 0 && i < last && {
            let into = (p - r.line[i - 1]).normalize_or_zero();
            let out = (r.line[i + 1] - p).normalize_or_zero();
            into.x * out.x + into.y * out.y < 0.97
        };
        if i > 0 && i < last && !bend {
            continue;
        }
        b.deco(
            Shape::Cylinder,
            Vec3::new(p.x, top / 2.0, p.y),
            Vec3::new(w, top, w),
            paint,
        );
    }
    for piece in r.line.windows(2) {
        let (a, z) = (piece[0], piece[1]);
        let d = z - a;
        let len = d.length();
        if len < 0.1 {
            continue;
        }
        let yaw = yaw_toward(d);
        // In strips no longer than `STRIP`, so no prop outgrows the world.
        let strips = (len / STRIP).ceil().max(1.0);
        let along = len / strips;
        for k in 0..strips as usize {
            let mid = a + d * ((k as f32 + 0.5) / strips);
            b.turned(
                Shape::Box,
                Vec3::new(mid.x, top / 2.0, mid.y),
                Vec3::new(w, top, along),
                yaw,
                paint,
            );
        }
        if r.class == Class::Major {
            // A centre line down the middle, in the same strips.
            for k in 0..strips as usize {
                let mid = a + d * ((k as f32 + 0.5) / strips);
                b.turned(
                    Shape::Box,
                    Vec3::new(mid.x, top + 0.01, mid.y),
                    Vec3::new(0.08, 0.02, along),
                    yaw,
                    LINE,
                );
            }
        }
    }
}

/// Broad canopies in the Botanic Garden, Christmas firs elsewhere.
fn street_tree(b: &mut Builder, p: Vec2, garden: bool) {
    let tall = b.rng.range(1.4, 2.2);
    b.solid(
        Footprint::Circle {
            center: p,
            radius: 0.2,
        },
        tall,
    );
    if garden {
        b.deco(
            Shape::Cylinder,
            Vec3::new(p.x, tall * 0.29, p.y),
            Vec3::new(0.16, tall * 0.58, 0.16),
            TRUNK,
        );
        // The same four draws as the bulbs, keeping gameplay placements
        // independent of which kind of tree stands here.
        for k in 0..4 {
            let a = k as f32 * 1.7 + b.rng.range(0.0, 1.0);
            let r = tall * 0.21;
            let shade = [[44, 100, 82], [62, 124, 86], [83, 143, 93], [90, 151, 99]][k];
            b.deco(
                Shape::Blob,
                Vec3::new(
                    p.x + a.cos() * r,
                    tall * (0.54 + k as f32 * 0.06),
                    p.y + a.sin() * r,
                ),
                Vec3::new(0.77 * tall, 0.59 * tall, 0.77 * tall),
                paint(shade, Material::Foliage),
            );
        }
        return;
    }
    b.deco(
        Shape::Cylinder,
        Vec3::new(p.x, 0.15, p.y),
        Vec3::new(0.16, 0.3, 0.16),
        TRUNK,
    );
    b.deco(
        Shape::Fir,
        Vec3::new(p.x, tall / 2.0 + 0.15, p.y),
        Vec3::new(tall * 0.55, tall, tall * 0.55),
        PINE,
    );
    for k in 0..4 {
        let a = k as f32 * 1.7 + b.rng.range(0.0, 1.0);
        let y = 0.45 + k as f32 * (tall - 0.6) / 4.0;
        let r = tall * 0.25 * (1.0 - (y - 0.15) / tall);
        let bulb = BULBS[(k + p.x.abs() as usize) % BULBS.len()];
        b.deco(
            Shape::Sphere,
            Vec3::new(p.x + a.cos() * r, y, p.y + a.sin() * r),
            Vec3::new(0.14, 0.14, 0.14),
            bulb,
        );
    }
}

/// Up to `n` houses to deliver gifts to, spread over the streets: each
/// a block of a real building, its door in a wall that faces open ground.
/// Houses stand as far apart as they can, then closer if too few fit.
fn houses(b: &mut Builder, blocks: &[(Aabb2, f32)], n: usize, reachable: impl Fn(Vec2) -> bool) {
    let inner = b.bounds.grow(-3.0);
    let mut order: Vec<usize> = (0..blocks.len())
        .filter(|&i| {
            let (r, h) = blocks[i];
            let c = r.center();
            inner.contains(c) && c.length() > AWAY_FROM_TREE && h >= HOUSE_LEAST
        })
        .collect();
    for i in (1..order.len()).rev() {
        order.swap(i, b.rng.below(i + 1));
    }
    let mut spread = (b.bounds.max.x - b.bounds.min.x) * 0.6 / (n.max(1) as f32).sqrt();
    let start = b.houses.len();
    for _ in 0..4 {
        for &i in &order {
            if b.houses.len() - start >= n {
                return;
            }
            let (r, h) = blocks[i];
            if b.houses
                .iter()
                .any(|x| x.center.distance(r.center()) < spread)
            {
                continue;
            }
            let turn = b.rng.below(4);
            for k in 0..4 {
                let (wall, out, along) = side(r, (k + turn) % 4);
                let door = wall + out * DOORSTEP;
                if along >= DOOR_WALL && doorstep_clear(b, inner, door) && reachable(door) {
                    house(b, r, h, wall, out);
                    break;
                }
            }
        }
        spread /= 2.0;
    }
}

/// The middle of `r`'s `k`th side, the way out of it, and how long it is.
fn side(r: Aabb2, k: usize) -> (Vec2, Vec2, f32) {
    let c = r.center();
    let (w, d) = (r.max.x - r.min.x, r.max.y - r.min.y);
    match k {
        0 => (Vec2::new(c.x, r.max.y), Vec2::new(0.0, 1.0), w),
        1 => (Vec2::new(r.max.x, c.y), Vec2::new(1.0, 0.0), d),
        2 => (Vec2::new(c.x, r.min.y), Vec2::new(0.0, -1.0), w),
        _ => (Vec2::new(r.min.x, c.y), Vec2::new(-1.0, 0.0), d),
    }
}

fn doorstep_clear(b: &Builder, inner: Aabb2, door: Vec2) -> bool {
    inner.contains(door)
        && !b.keep_out.iter().any(|k| k.contains(door))
        && b.solids
            .iter()
            .filter(|s| blocks(s, 0.0))
            .all(|s| s.shape.distance(door) > STOOP)
}

/// The house in block `r`, `h` tall: a lit doorway in the wall at `wall`
/// with a wreath over it and a glowing mat on the doorstep out along
/// `out`, and a star over the roof to find it by.
fn house(b: &mut Builder, r: Aabb2, h: f32, wall: Vec2, out: Vec2) {
    let door = wall + out * DOORSTEP;
    let flat_on = |w: f32, t: f32| {
        if out.x != 0.0 {
            Vec3::new(t, 0.0, w)
        } else {
            Vec3::new(w, 0.0, t)
        }
    };
    let at = |p: Vec2, y: f32| Vec3::new(p.x, y, p.y);
    // The doorway, wreath and all, fits under a low roof.
    let k = (h / DOORWAY).min(1.0);
    let size = |w: f32, tall: f32, t: f32| {
        let f = flat_on(w, t);
        Vec3::new(f.x, tall * k, f.z)
    };
    let on = |p: Vec2, y: f32| at(p, y * k);
    b.deco(
        Shape::Box,
        on(wall + out * 0.05, 0.55),
        size(0.7, 1.1, 0.08),
        WINDOW_DOOR,
    );
    b.deco(
        Shape::Box,
        on(wall + out * 0.03, 0.62),
        size(0.95, 1.24, 0.05),
        FRAME,
    );
    b.deco(
        Shape::Sphere,
        on(wall + out * 0.1, 1.5),
        size(0.5, 0.5, 0.14),
        WREATH,
    );
    b.deco(
        Shape::Sphere,
        on(wall + out * 0.16, 1.3),
        size(0.18, 0.14, 0.1),
        BOW,
    );
    b.deco(
        Shape::Cylinder,
        at(door, 0.07),
        Vec3::new(1.4, 0.14, 1.4),
        MAT,
    );
    let c = r.center();
    b.deco(
        Shape::Sphere,
        at(c, h + 1.5),
        Vec3::new(1.0, 1.0, 1.0),
        STAR,
    );
    b.deco(
        Shape::Cylinder,
        at(c, h + 0.5),
        Vec3::new(0.08, 1.0, 0.08),
        TRUNK,
    );
    b.keep_out
        .push(Aabb2::centered(door, Vec2::new(DOORSTEP, DOORSTEP)));
    b.houses.push(House {
        center: c,
        door,
        facing: yaw_toward(out),
    });
}

/// How many times higher than over the room the sleigh may fly in
/// `world`, so at Santa's end of the ease it clears every roof in play.
pub(super) fn sky(world: &World) -> f32 {
    let roofs = world
        .solids
        .iter()
        .filter(|s| world.bounds.overlaps(&s.shape.bounds()))
        .map(|s| s.height)
        .fold(0.0, f32::max);
    let (santa_top, _) = crate::rules::Knob::SleighTop.ends(1);
    ((roofs + OVER_ROOFS) / santa_top).clamp(STREETS_SKY, super::MAX_SKY)
}

fn rise_scale(setting: Setting) -> f32 {
    if setting == Setting::Harbour {
        STREETS_SCALE
    } else {
        RISE_SCALE
    }
}

/// `s` with every place times `k` and every height times `up`.
fn scaled(s: &Streets, k: f32, up: f32) -> Streets {
    let line = |ps: &[Vec2]| ps.iter().map(|&p| p * k).collect();
    Streets {
        name: s.name.clone(),
        play: s.play * k,
        icons: s
            .icons
            .iter()
            .map(|i| Icon {
                sight: i.sight,
                a: i.a * k,
                b: i.b * k,
            })
            .collect(),
        buildings: s
            .buildings
            .iter()
            .map(|b| Building {
                outline: line(&b.outline),
                height: b.height * up,
                kind: b.kind,
            })
            .collect(),
        roads: s
            .roads
            .iter()
            .map(|r| Road {
                line: line(&r.line),
                class: r.class,
            })
            .collect(),
        areas: s
            .areas
            .iter()
            .map(|a| Area {
                outline: line(&a.outline),
                kind: a.kind,
            })
            .collect(),
        trees: line(&s.trees),
    }
}

/// The first byte of an encoded `Streets`.
pub const STREETS_VERSION: u8 = 2;
/// The largest encoded map `decode` reads.
pub const MAX_STREETS_BYTES: usize = 4 << 20;
pub const MAX_BUILDINGS: usize = 4096;
pub const MAX_ROADS: usize = 16384;
pub const MAX_AREAS: usize = 4096;
pub const MAX_TREES: usize = 2048;
/// Points in one outline or line.
pub const MAX_POINTS: usize = 512;
/// No point lies farther out than this, along either axis.
pub const MAX_STREETS_REACH: f32 = 1600.0;
/// The smallest and largest play square, by its half side.
pub const PLAY_RANGE: std::ops::RangeInclusive<f32> = 100.0..=1200.0;
pub const MAX_ICONS: usize = 16;
/// The tallest a building may stand.
pub const MAX_STOREY_HEIGHT: f32 = 300.0;
const MAX_NAME: usize = 64;

/// What a building is, which picks its look.
/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Use {
    Plain,
    Shop,
    Hotel,
    Office,
    Home,
    Church,
    Civic,
    /// An upper section of a mapped building. Bottom in whole metres.
    TowerPart {
        base: u16,
    },
}

/// How big a street is, which sets its width and look.
/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    /// A main road with lanes.
    Major,
    /// A side street.
    Minor,
    /// An alley or service road.
    Lane,
    /// A footpath across a park or plaza.
    Path,
}

/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ground {
    Park,
    Plaza,
    Water,
    Parking,
}

/// A building's footprint, as a simple polygon, and how tall it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Building {
    pub outline: Vec<Vec2>,
    pub height: f32,
    pub kind: Use,
}

fn building_boxes(outline: &[Vec2]) -> Vec<Aabb2> {
    let parts = boxes(outline, 0.5, 0.0625);
    if parts
        .iter()
        .any(|&r| Footprint::Aabb(r).distance(Vec2::ZERO) < TREE_CLEAR)
    {
        return Vec::new();
    }
    parts
}

impl Building {
    pub fn base(&self) -> f32 {
        match self.kind {
            Use::TowerPart { base } => f32::from(base),
            _ => 0.0,
        }
    }

    // Both abutments are also tagged as buildings. The bridge already
    // supplies their granite towers and collision shapes.
    fn bridge_pylon(&self) -> bool {
        self.height == 89.0
            && self
                .outline
                .iter()
                .any(|p| p.y < -600.0 && p.x.abs() < 300.0)
    }

    fn in_skyline(&self) -> bool {
        self.height >= 24.0
    }

    /// Buildings in the baked Sydney model, in original map metres.
    /// Apply exactly the same plaza clearance as the collision geometry.
    pub fn in_sydney_model(&self) -> bool {
        !self.bridge_pylon()
            && self.in_skyline()
            && !building_boxes(
                &self
                    .outline
                    .iter()
                    .map(|&p| p * STREETS_SCALE)
                    .collect::<Vec<_>>(),
            )
            .is_empty()
    }
}

/// A street's centreline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Road {
    pub line: Vec<Vec2>,
    pub class: Class,
}

/// A patch of ground, as a simple polygon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub outline: Vec<Vec2>,
    pub kind: Ground,
}

/// A famous structure drawn as itself rather than as a block.
/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sight {
    /// Shells like sails on a podium, along its axis from `a` to `b`.
    OperaHouse,
    /// A steel arch springing from pylons at `a` and `b`, a deck hung
    /// from it.
    ArchBridge,
}

/// Where a `Sight` stands: its axis, end to end.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Icon {
    pub sight: Sight,
    pub a: Vec2,
    pub b: Vec2,
}

/// A neighbourhood in local metres: X east and Y south along the street
/// grid, the landmark at the origin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Streets {
    /// The landmark, as people call it.
    pub name: String,
    /// Half the side of the square played in; what lies beyond it is
    /// skyline.
    pub play: f32,
    pub buildings: Vec<Building>,
    pub roads: Vec<Road>,
    pub areas: Vec<Area>,
    /// Street trees.
    pub trees: Vec<Vec2>,
    pub icons: Vec<Icon>,
}

impl Streets {
    // Only this exact snapshot has a matching ground texture. A custom
    // map with the same name still needs its own geometry.
    pub(super) fn setting(&self) -> Setting {
        if self.name == Landmark::Sydney.name() && self.encode() == baked(Landmark::Sydney) {
            Setting::Harbour
        } else {
            Setting::Outdoors
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![STREETS_VERSION];
        out.extend(postcard::to_allocvec(self).expect("in-memory encode cannot fail"));
        out
    }

    /// Reads a map, which may come from the network, and holds it to the
    /// caps above so building a world from it stays bounded.
    pub fn decode(bytes: &[u8]) -> Result<Streets, WireError> {
        if bytes.len() > MAX_STREETS_BYTES {
            return Err(WireError::Malformed);
        }
        let (&version, body) = bytes.split_first().ok_or(WireError::Malformed)?;
        if version != STREETS_VERSION {
            return Err(WireError::Version { got: version });
        }
        let streets: Streets = match postcard::take_from_bytes(body) {
            Ok((s, [])) => s,
            _ => return Err(WireError::Malformed),
        };
        if streets.within_limits() {
            Ok(streets)
        } else {
            Err(WireError::Malformed)
        }
    }

    fn within_limits(&self) -> bool {
        let near = |p: &Vec2| {
            p.x.is_finite()
                && p.y.is_finite()
                && p.x.abs() <= MAX_STREETS_REACH
                && p.y.abs() <= MAX_STREETS_REACH
        };
        let line = |ps: &[Vec2], least: usize| {
            (least..=MAX_POINTS).contains(&ps.len()) && ps.iter().all(near)
        };
        self.name.len() <= MAX_NAME
            && PLAY_RANGE.contains(&self.play)
            && self.icons.len() <= MAX_ICONS
            && self
                .icons
                .iter()
                .all(|i| near(&i.a) && near(&i.b) && i.a.distance(i.b) > 1.0)
            && self.buildings.len() <= MAX_BUILDINGS
            && self.roads.len() <= MAX_ROADS
            && self.areas.len() <= MAX_AREAS
            && self.trees.len() <= MAX_TREES
            && self
                .buildings
                .iter()
                .all(|b| line(&b.outline, 3) && (b.base()..=MAX_STOREY_HEIGHT).contains(&b.height))
            && self.roads.iter().all(|r| line(&r.line, 2))
            && self.areas.iter().all(|a| line(&a.outline, 3))
            && self.trees.iter().all(near)
    }
}

/// `outline` cut into axis-aligned boxes: rows `step` deep, each row's
/// spans taken across its middle, and a row merged into the box above
/// when its span matches to within `snap`. A rectangle along the axes
/// comes out as one box.
pub(crate) fn boxes(outline: &[Vec2], step: f32, snap: f32) -> Vec<Aabb2> {
    let (lo, hi) = outline.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        (lo.min(p.y), hi.max(p.y))
    });
    if outline.len() < 3 || !(hi - lo).is_finite() || step <= 0.0 {
        return Vec::new();
    }
    let rows = ((hi - lo) / step).ceil().clamp(1.0, 4096.0) as usize;
    let depth = (hi - lo) / rows as f32;
    let round = |v: f32| (v / snap).round() * snap;
    let mut done: Vec<Aabb2> = Vec::new();
    // Boxes still open at the row above, by span.
    let mut open: Vec<Aabb2> = Vec::new();
    for row in 0..rows {
        let (y0, y1) = (lo + row as f32 * depth, lo + (row + 1) as f32 * depth);
        let y = (y0 + y1) / 2.0;
        let mut xs: Vec<f32> = outline
            .iter()
            .zip(outline.iter().cycle().skip(1))
            .filter(|(a, b)| (a.y <= y) != (b.y <= y))
            .map(|(a, b)| round(a.x + (y - a.y) / (b.y - a.y) * (b.x - a.x)))
            .collect();
        xs.sort_by(f32::total_cmp);
        let mut next = Vec::new();
        for pair in xs.chunks_exact(2) {
            let (x0, x1) = (pair[0], pair[1]);
            if x1 - x0 < snap {
                continue;
            }
            match open.iter().position(|b| {
                (b.min.x - x0).abs() < snap * 0.5 && (b.max.x - x1).abs() < snap * 0.5
            }) {
                Some(i) => {
                    let mut b = open.swap_remove(i);
                    b.max.y = y1;
                    next.push(b);
                }
                None => next.push(Aabb2 {
                    min: Vec2::new(x0, y0),
                    max: Vec2::new(x1, y1),
                }),
            }
        }
        done.append(&mut open);
        open = next;
    }
    done.append(&mut open);
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{RADIUS, blocks};
    use crate::world::nav::NavGrid;
    use crate::world::{MIN_CONNECTED, SPAWNS, Setting, World};

    fn square() -> Streets {
        Streets {
            name: "Test Square".into(),
            play: 200.0,
            buildings: vec![Building {
                outline: vec![
                    Vec2::new(30.0, 30.0),
                    Vec2::new(50.0, 30.0),
                    Vec2::new(50.0, 60.0),
                    Vec2::new(30.0, 60.0),
                ],
                height: 20.0,
                kind: Use::Shop,
            }],
            roads: vec![Road {
                line: vec![Vec2::new(-100.0, 20.0), Vec2::new(100.0, 20.0)],
                class: Class::Major,
            }],
            areas: Vec::new(),
            trees: vec![Vec2::new(10.0, 25.0)],
            icons: vec![Icon {
                sight: Sight::ArchBridge,
                a: Vec2::new(-40.0, -80.0),
                b: Vec2::new(40.0, -80.0),
            }],
        }
    }

    #[test]
    fn a_map_round_trips_and_a_bad_one_is_refused() {
        let s = square();
        assert_eq!(Streets::decode(&s.encode()), Ok(s.clone()));

        let mut far = s.clone();
        far.trees.push(Vec2::new(1e6, 0.0));
        let mut tall = s.clone();
        tall.buildings[0].height = 1e4;
        let mut point = s.clone();
        point.roads[0].line.truncate(1);
        let mut many = s.clone();
        many.trees = vec![Vec2::ZERO; MAX_TREES + 1];
        let mut cramped = s.clone();
        cramped.play = 10.0;
        let mut dot = s.clone();
        dot.icons[0].b = dot.icons[0].a;
        for bad in [far, tall, point, many, cramped, dot] {
            assert_eq!(Streets::decode(&bad.encode()), Err(WireError::Malformed));
        }
        let mut wrong = s.encode();
        wrong[0] = 99;
        assert_eq!(Streets::decode(&wrong), Err(WireError::Version { got: 99 }));
        assert_eq!(Streets::decode(&[]), Err(WireError::Malformed));
        let mut trailing = s.encode();
        trailing.push(0);
        assert_eq!(Streets::decode(&trailing), Err(WireError::Malformed));
        let huge = vec![STREETS_VERSION; MAX_STREETS_BYTES + 1];
        assert_eq!(Streets::decode(&huge), Err(WireError::Malformed));
    }

    #[test]
    fn a_rectangle_along_the_axes_is_one_box() {
        let b = boxes(&square().buildings[0].outline, 1.0, 0.25);
        assert_eq!(
            b,
            vec![Aabb2 {
                min: Vec2::new(30.0, 30.0),
                max: Vec2::new(50.0, 60.0)
            }]
        );
    }

    #[test]
    fn an_l_is_two_boxes_and_a_slanted_one_covers_its_area() {
        let l = [
            Vec2::new(0.0, 0.0),
            Vec2::new(20.0, 0.0),
            Vec2::new(20.0, 10.0),
            Vec2::new(10.0, 10.0),
            Vec2::new(10.0, 30.0),
            Vec2::new(0.0, 30.0),
        ];
        assert_eq!(boxes(&l, 1.0, 0.25).len(), 2);

        // A diamond 20 across: area 200.
        let diamond = [
            Vec2::new(0.0, -10.0),
            Vec2::new(10.0, 0.0),
            Vec2::new(0.0, 10.0),
            Vec2::new(-10.0, 0.0),
        ];
        let b = boxes(&diamond, 1.0, 0.25);
        let area: f32 = b
            .iter()
            .map(|b| (b.max.x - b.min.x) * (b.max.y - b.min.y))
            .sum();
        assert!((area - 200.0).abs() < 8.0, "{area}");
        assert!(b.len() <= 20, "{}", b.len());
    }

    #[test]
    fn junk_outlines_cut_to_nothing() {
        assert!(boxes(&[], 1.0, 0.25).is_empty());
        assert!(boxes(&[Vec2::ZERO, Vec2::new(1.0, 1.0)], 1.0, 0.25).is_empty());
        let flat = [Vec2::ZERO, Vec2::new(5.0, 0.0), Vec2::new(9.0, 0.0)];
        assert!(boxes(&flat, 1.0, 0.25).is_empty());
    }

    #[test]
    fn sydney_leaves_room_for_detail_and_keeps_the_harbour_open() {
        let map = Streets::decode(baked(Landmark::Sydney)).unwrap();
        let world = World::streets(11, &map, super::super::MAX_HOUSES);
        assert!(
            world.props.len() + SPARE < MAX_PROPS,
            "{} props",
            world.props.len()
        );
        assert!(world.props.iter().any(|p| p.shape == Shape::BridgeArch));
        // Salesforce Tower and Quay Quarter's twisting sections.
        assert!(world.solids.iter().any(|s| s.height == metres(263.0)));
        let quay = Vec2::new(144.0, 241.0) * STREETS_SCALE;
        for levels in [0.0, 24.0, 48.0, 73.0, 106.0, 151.0].windows(2) {
            assert!(
                world.solids.iter().any(|s| s.shape.bounds().contains(quay)
                    && s.base == metres(levels[0])
                    && s.height == metres(levels[1])),
                "missing Quay Quarter section {levels:?}"
            );
        }
        assert_eq!(map.buildings.iter().filter(|b| b.bridge_pylon()).count(), 2);
        assert!(world.props.iter().any(|p| p.shape == Shape::Shell));
        assert!(
            !world
                .props
                .iter()
                .any(|p| p.color == SNOW.color && p.size.x >= world.bounds.max.x * 2.0)
        );
    }

    #[test]
    fn a_different_map_with_the_same_name_keeps_its_own_ground() {
        let mut map = square();
        map.name = Landmark::Sydney.name().into();
        assert_eq!(map.setting(), Setting::Outdoors);
    }

    #[test]
    fn every_baked_map_decodes_and_builds_a_playable_world() {
        for l in Landmark::ALL {
            let s = Streets::decode(baked(l)).expect("the baked map decodes");
            assert_eq!(s.name, l.name());
            assert!(s.buildings.len() > 100, "{l:?}: {}", s.buildings.len());
            let started = std::time::Instant::now();
            let w = World::streets(3, &s, 3);
            let took = started.elapsed();
            assert!(took.as_secs_f32() < 5.0, "{l:?} built in {took:?}");
            assert!(
                w.within_limits(),
                "{l:?}: {} solids {} props",
                w.solids.len(),
                w.props.len()
            );
            let expected = match l {
                Landmark::Sydney => Setting::Harbour,
                _ => Setting::Outdoors,
            };
            assert_eq!(w.setting, expected);
            let (santa_top, _) = crate::rules::Knob::SleighTop.ends(1);
            let roofs = w
                .solids
                .iter()
                .filter(|x| w.bounds.overlaps(&x.shape.bounds()))
                .map(|x| x.height)
                .fold(0.0, f32::max);
            assert!(
                w.sky * santa_top > roofs,
                "{l:?}: sleigh under a {roofs} roof"
            );
            assert_eq!(w, World::streets(3, &s, 3), "{l:?} deterministic");

            let grid = NavGrid::new(&w);
            assert!(
                grid.connectivity() >= MIN_CONNECTED,
                "{l:?}: {}",
                grid.connectivity()
            );
            assert_eq!(w.spawns.len(), SPAWNS, "{l:?}");
            assert!(w.gift_spots.len() > usize::from(w.gifts), "{l:?}");
            // Three to each living room's worth of ground.
            let rooms = (s.play * STREETS_SCALE / super::super::HALF_EXTENT).powi(2);
            assert_eq!(
                w.houses.len(),
                (3.0 * rooms.max(1.0)).ceil() as usize,
                "{l:?}"
            );
            for (i, h) in w.houses.iter().enumerate() {
                assert!(
                    h.center.length() > AWAY_FROM_TREE,
                    "{l:?}: a house, not the tree"
                );
                for o in &w.houses[i + 1..] {
                    assert!(
                        h.center.distance(o.center) > 20.0,
                        "{l:?}: houses spread out"
                    );
                }
                let out = crate::geom::facing(h.facing);
                assert!(
                    w.solids
                        .iter()
                        .any(|s| s.shape.distance(h.door - out * DOORSTEP) < 0.01),
                    "{l:?}: the door is in a building's wall"
                );
                assert!(
                    grid.in_largest(h.door),
                    "{l:?}: door {:?} reachable",
                    h.door
                );
                assert!(
                    w.solids
                        .iter()
                        .filter(|x| blocks(x, 0.0))
                        .all(|x| x.shape.distance(h.door) > RADIUS),
                    "{l:?}: nothing stands on a doorstep"
                );
            }
            // The tree and its pads stand in the middle, as in the room.
            for i in 0..crate::world::HANG_COLUMNS {
                let p = crate::world::tree_slot(i);
                assert!(
                    w.pads
                        .iter()
                        .any(|d| d.center.distance(Vec2::new(p.x, p.z)) < 0.01),
                    "{l:?}: a pad under slot {i}"
                );
            }
            println!(
                "{l:?}: {} solids, {} props, connected {:.3}, built in {took:?}",
                w.solids.len(),
                w.props.len(),
                grid.connectivity()
            );
        }
    }

    #[test]
    fn a_map_that_will_not_decode_falls_back_to_the_room() {
        let room = World::for_map(crate::model::MapChoice::Room, 5, 2);
        assert_eq!(room.setting, Setting::Indoors);
        assert_eq!(room.sky, 1.0);
        let street = World::for_map(
            crate::model::MapChoice::Streets(Landmark::UnionSquare),
            5,
            2,
        );
        assert_eq!(street.setting, Setting::Outdoors);
        assert_eq!(street.sky, STREETS_SKY);
    }

    #[test]
    fn an_avatar_stands_about_as_tall_as_a_block_and_under_the_towers() {
        let area = |ps: &[Vec2]| {
            let n = ps.len();
            (0..n)
                .map(|i| ps[i].x * ps[(i + 1) % n].y - ps[(i + 1) % n].x * ps[i].y)
                .sum::<f32>()
                .abs()
                / 2.0
        };
        for l in Landmark::ALL {
            let map = Streets::decode(baked(l)).expect("baked maps decode");
            let s = scaled(&map, STREETS_SCALE, rise_scale(map.setting()));
            // Each building in play by how much ground it covers: what an
            // avatar walking the streets has round it.
            let mut ground: Vec<(f32, f32)> = s
                .buildings
                .iter()
                .filter(|b| {
                    b.outline
                        .iter()
                        .all(|p| p.x.abs() < s.play && p.y.abs() < s.play)
                })
                .map(|b| (b.height, area(&b.outline)))
                .collect();
            ground.sort_by(|a, b| a.0.total_cmp(&b.0));
            let half = ground.iter().map(|g| g.1).sum::<f32>() / 2.0;
            let mut covered = 0.0;
            let median = ground
                .iter()
                .find(|g| {
                    covered += g.1;
                    covered >= half
                })
                .map_or(0.0, |g| g.0);
            let top = ground.last().map_or(0.0, |g| g.0);
            let me = crate::physics::HEIGHT;
            assert!(
                (0.6 * me..=2.5 * me).contains(&median),
                "{l:?}: a middling building {median} u tall to an avatar's {me}"
            );
            assert!(top > 4.0 * me, "{l:?}: the tallest is only {top} u");
        }
    }
}
