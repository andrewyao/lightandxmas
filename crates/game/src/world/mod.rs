//! The scene: what blocks movement and sight, and what the engine draws.
//!
//! The server generates a house `World` once per round and sends it whole
//! in `RoundStart`. Clients never run the generators, so native and wasm float
//! or RNG drift cannot desync the scene.

mod house;
pub mod streets;

pub use house::{HANG_COLUMNS, tree_slot};
pub(crate) mod nav;

use serde::{Deserialize, Serialize};

use crate::geom::{Aabb2, Footprint, Vec2, Vec3, clip, finite};
use crate::model::MapChoice;
use crate::physics::launch_speed;
use crate::rng::Rng;
use nav::NavGrid;
use streets::Streets;

/// Half the side of the square play area.
pub const HALF_EXTENT: f32 = 60.0;
/// Half the side of `World::open`'s field.
const OPEN_HALF: f32 = 20.0;
/// Every world has this many spawn points, enough for a full room.
pub const SPAWNS: usize = 48;
/// The share of walkable cells that must be one connected region.
pub const MIN_CONNECTED: f32 = 0.85;
const MAX_ATTEMPTS: u64 = 32;
pub const PAD_RADIUS: f32 = 0.7;
/// No coordinate or size in a world reaches farther than this: the drawn
/// ground's edge. Scenery far outside the play area still fits.
pub const MAX_REACH: f32 = 400.0;
/// Caps on a world's lists, well above any generator's output.
pub const MAX_SOLIDS: usize = 16384;
pub const MAX_PROPS: usize = 32768;
pub const MAX_SPAWNS: usize = 256;
pub const MAX_PADS: usize = 64;
pub const MAX_HOUSES: usize = 64;
pub const MAX_GIFT_SPOTS: usize = 256;
/// As many glowing gifts lie out at once as this share of the room's gift
/// boxes.
pub const GLOWING: f32 = 0.2;
/// Random floor spots a world offers for glowing gifts to lie on.
pub const GIFT_POOL: usize = 96;
/// Gingerbread Houses in a world generated without a count.
pub const DEFAULT_HOUSES: usize = 2;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Box,
    Cylinder,
    /// Its base at the bottom of its size, its tip at the top.
    Cone,
    /// An ellipsoid filling its size.
    Sphere,
    /// A box with its edges rounded off, filling its size: a cushion, a
    /// toy, a present.
    Rounded,
    /// A lumpy ball filling its size: a sack, a bush.
    Blob,
    /// The Christmas tree, its foot at the bottom of its size and its tip
    /// at the top, its boughs reaching out across the rest.
    Fir,
    /// A wedge: flat across the bottom of its size, rising to a ridge
    /// along Z at the top. A roof.
    Prism,
    /// One glazed vault, rising toward its +Z end.
    Shell,
    /// Two steel ribs and hangers above a bridge deck along Z.
    BridgeArch,
}

/// What a surface is made of. The renderer draws each as a pattern over
/// the prop's colour.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Material {
    Plain,
    Wood,
    Plaster,
    Concrete,
    Tile,
    Fabric,
    Metal,
    Brick,
    /// Needles and leaves.
    Foliage,
    /// Rough wood: a trunk, a log.
    Bark,
    Stone,
    /// Lit from within: fairy lights, a fire, the night through a window.
    Glow,
    /// A building's wall: rows of windows a storey high, lit shops on the
    /// ground floor, bulbs under the roof, and wreaths and garlands.
    Festive,
    /// A waterfront facade, with continuous windows across the building.
    Waterfront,
}

/// One drawable. `center` and `size` are world space with Y up. A cylinder's
/// `size.x` is its diameter. Colours are sRGB.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Prop {
    pub shape: Shape,
    pub center: Vec3,
    pub size: Vec3,
    pub color: [u8; 3],
    pub material: Material,
    /// Turned about Y by this (`geom::facing`): a street running
    /// off the grid.
    #[serde(deserialize_with = "finite")]
    pub yaw: f32,
}

/// Where a world stands, which sets its light and its ground.
/// WIRE STABILITY: append-only.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Setting {
    /// The living room: lamplight, a plank floor.
    #[default]
    Indoors,
    /// The streets on a snowy night.
    Outdoors,
    /// Sydney at dusk, with the foreshore laid over open water.
    Harbour,
}

/// The highest `World::sky` may be.
pub const MAX_SKY: f32 = 8.0;

/// A colour on a material: how the generators name a finish.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
struct Paint {
    color: [u8; 3],
    material: Material,
}

const fn paint(color: [u8; 3], material: Material) -> Paint {
    Paint { color, material }
}

/// Its footprint extruded from `base` to `height`. Blocks movement, sight,
/// and the camera inside that span; its top can be stood on.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Solid {
    pub shape: Footprint,
    #[serde(deserialize_with = "finite")]
    pub height: f32,
    #[serde(deserialize_with = "finite")]
    pub base: f32,
}

impl Solid {
    /// Standing on the ground, from y = 0 to `height`.
    pub fn ground(shape: Footprint, height: f32) -> Solid {
        Solid {
            shape,
            height,
            base: 0.0,
        }
    }
}

/// A glowing disc on a surface at height `y`. An avatar standing on it is
/// thrown upward at `boost` u/s.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pad {
    pub center: Vec2,
    #[serde(deserialize_with = "finite")]
    pub radius: f32,
    #[serde(deserialize_with = "finite")]
    pub y: f32,
    #[serde(deserialize_with = "finite")]
    pub boost: f32,
}

/// A Gingerbread House. A hider who brings a gift to its door unwraps it,
/// and a new friend comes out.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct House {
    /// The middle of its footprint.
    pub center: Vec2,
    /// On the floor just outside its door: deliveries are made here, and
    /// new friends come out here.
    pub door: Vec2,
    /// The way out of the door, as a yaw (`geom::facing`).
    #[serde(deserialize_with = "finite")]
    pub facing: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct World {
    /// Avatars are kept inside this box.
    pub bounds: Aabb2,
    pub solids: Vec<Solid>,
    pub props: Vec<Prop>,
    /// Walkable, mutually reachable, and spread apart. Index 0 is the seeker's.
    pub spawns: Vec<Vec2>,
    pub pads: Vec<Pad>,
    pub houses: Vec<House>,
    /// Random reachable spots on the floor, anywhere in the room. Each
    /// round lays its glowing gifts on `gifts` of them drawn at random,
    /// and a new one appears on a free one after a delivery.
    pub gift_spots: Vec<Vec3>,
    /// How many glowing gifts lie out at once: a fifth as many as the
    /// dull gift boxes about the room.
    pub gifts: u16,
    pub setting: Setting,
    /// The round's `Tuning::sleigh_top` times this: 1 in the room, more
    /// in the streets, where the roofs are higher.
    #[serde(deserialize_with = "finite")]
    pub sky: f32,
    /// Which solids lie near each spot, built when first asked for. Not
    /// sent: each side builds its own.
    #[serde(skip)]
    pub(crate) near: Nearby,
}

/// How far round a spot `World::solids_near` promises every solid: past
/// the reindeer's nose and a step's travel.
pub(crate) const NEAR: f32 = 4.0;

/// A grid over the world, `NEAR` a cell, listing in each cell, in order,
/// the solids within `NEAR` of it.
#[derive(Clone, Debug, Default)]
pub(crate) struct Nearby(std::sync::OnceLock<Box<NearGrid>>);

/// Two worlds are alike whatever either has worked out about itself.
impl PartialEq for Nearby {
    fn eq(&self, _: &Nearby) -> bool {
        true
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NearGrid {
    min: Vec2,
    w: usize,
    h: usize,
    /// The solids it was built over: if they have changed since, it is
    /// not used.
    count: usize,
    cells: Vec<Vec<u32>>,
}

impl NearGrid {
    fn new(world: &World) -> NearGrid {
        let area = world.bounds.grow(NEAR);
        let cols = |d: f32| ((d / NEAR).ceil().max(1.0) as usize).min(4096);
        let (w, h) = (cols(area.max.x - area.min.x), cols(area.max.y - area.min.y));
        let mut cells = vec![Vec::new(); w * h];
        for (i, s) in world.solids.iter().enumerate() {
            let b = s.shape.bounds().grow(2.0 * NEAR);
            let at =
                |v: f32, o: f32, n: usize| (((v - o) / NEAR).floor().max(0.0) as usize).min(n - 1);
            let (x0, x1) = (at(b.min.x, area.min.x, w), at(b.max.x, area.min.x, w));
            let (y0, y1) = (at(b.min.y, area.min.y, h), at(b.max.y, area.min.y, h));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells[y * w + x].push(i as u32);
                }
            }
        }
        NearGrid {
            min: area.min,
            w,
            h,
            count: world.solids.len(),
            cells,
        }
    }

    fn cell(&self, p: Vec2) -> Option<&[u32]> {
        let (x, y) = ((p.x - self.min.x) / NEAR, (p.y - self.min.y) / NEAR);
        let inside = x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h;
        inside.then(|| self.cells[y as usize * self.w + x as usize].as_slice())
    }
}

/// The solids `World::solids_near` gives, in the order `solids` holds them.
pub(crate) enum Near<'a> {
    Listed(std::slice::Iter<'a, u32>, &'a [Solid]),
    All(std::slice::Iter<'a, Solid>),
}

impl<'a> Iterator for Near<'a> {
    type Item = &'a Solid;

    fn next(&mut self) -> Option<&'a Solid> {
        match self {
            Near::Listed(ids, solids) => ids.find_map(|&i| solids.get(i as usize)),
            Near::All(all) => all.next(),
        }
    }
}

impl Clone for Near<'_> {
    fn clone(&self) -> Self {
        match self {
            Near::Listed(ids, solids) => Near::Listed(ids.clone(), solids),
            Near::All(all) => Near::All(all.clone()),
        }
    }
}

impl World {
    /// Every solid within `NEAR` of `p`, and maybe some farther, in the
    /// order `solids` holds them: what a body at `p` could touch.
    pub(crate) fn solids_near(&self, p: Vec2) -> Near<'_> {
        let grid = self.near.0.get_or_init(|| Box::new(NearGrid::new(self)));
        match grid.cell(p).filter(|_| grid.count == self.solids.len()) {
            Some(ids) => Near::Listed(ids.iter(), &self.solids),
            None => Near::All(self.solids.iter()),
        }
    }

    /// An empty 40 m field, for tests and tools.
    pub fn open() -> World {
        World {
            bounds: Aabb2::centered(Vec2::ZERO, Vec2::new(OPEN_HALF, OPEN_HALF)),
            solids: Vec::new(),
            props: Vec::new(),
            spawns: Vec::new(),
            pads: Vec::new(),
            houses: Vec::new(),
            gift_spots: Vec::new(),
            gifts: 0,
            setting: Setting::Indoors,
            sky: 1.0,
            near: Nearby::default(),
        }
    }

    /// A house with `DEFAULT_HOUSES` Gingerbread Houses in it,
    /// deterministic in `seed`.
    pub fn generate(seed: u64) -> World {
        World::with_houses(seed, DEFAULT_HOUSES)
    }

    /// A house with `houses` Gingerbread Houses in it, or as many as fit,
    /// deterministic in `seed`. Retries with `seed + 1` until the walkable
    /// area is at least `MIN_CONNECTED` connected.
    pub fn with_houses(seed: u64, houses: usize) -> World {
        generate_counted(seed, houses.min(MAX_HOUSES)).0
    }

    /// The world for a round on `map`, deterministic in `seed`, with
    /// `houses` Gingerbread Houses in the room or gift stations round the
    /// tree in the streets.
    pub fn for_map(map: MapChoice, seed: u64, houses: usize) -> World {
        match map {
            MapChoice::Room => World::with_houses(seed, houses),
            // The baked maps are tested to decode; were one not to, the
            // round still has somewhere to play.
            MapChoice::Streets(l) => match Streets::decode(streets::baked(l)) {
                Ok(s) => World::streets(seed, &s, houses),
                Err(_) => World::with_houses(seed, houses),
            },
        }
    }

    /// The streets of `s`, with `stations` houses to deliver to for each
    /// living room's worth of ground, and gifts in step.
    pub fn streets(seed: u64, s: &Streets, stations: usize) -> World {
        let mut rng = Rng::new(seed);
        let mut b = Builder::new(&mut rng);
        let rooms = (s.play * streets::STREETS_SCALE / HALF_EXTENT)
            .max(1.0)
            .powi(2);
        let stations = (stations as f32 * rooms).ceil() as usize;
        let setting = streets::setting(s);
        streets::build(&mut b, s, stations.min(MAX_HOUSES), setting);
        let mut world = World {
            bounds: b.bounds,
            solids: b.solids,
            props: b.props,
            spawns: Vec::new(),
            pads: b.pads,
            houses: b.houses,
            gift_spots: Vec::new(),
            gifts: (f32::from(streets::STREETS_GIFTS) * rooms).ceil() as u16,
            setting,
            sky: streets::STREETS_SKY,
            near: Nearby::default(),
        };
        world.sky = streets::sky(&world);
        place(&mut world, &mut rng);
        world
    }

    /// Distance from `from` along the segment to `to` where it first enters a
    /// solid, each solid being its footprint extruded from its base to its
    /// height. `Some(0.0)` when `from` starts inside one. Grazing a surface
    /// is not a hit. The follow camera pulls in to this.
    pub fn ray_hit(&self, from: Vec3, to: Vec3) -> Option<f32> {
        let d = Vec3::new(to.x - from.x, to.y - from.y, to.z - from.z);
        let (p, flat) = (Vec2::new(from.x, from.z), Vec2::new(d.x, d.z));
        let nearest = self
            .solids
            .iter()
            .filter_map(|s| {
                let span = s.shape.line_span(p, flat)?;
                let span = clip(span, from.y, d.y, s.base, s.height)?;
                let span = (span.0.max(0.0), span.1.min(1.0));
                (span.0 < span.1).then_some(span.0)
            })
            .min_by(f32::total_cmp)?;
        Some(nearest * (d.x * d.x + d.y * d.y + d.z * d.z).sqrt())
    }

    /// Whether every size and place lies within `MAX_REACH` of the origin,
    /// and the lists within the counts the round state can index. A world
    /// from the network is checked before anything loops over its sizes.
    pub(crate) fn within_limits(&self) -> bool {
        let near = |v: f32| v.abs() <= MAX_REACH;
        let near2 = |p: Vec2| near(p.x) && near(p.y);
        let near3 = |p: Vec3| near(p.x) && near(p.y) && near(p.z);
        let size = |v: f32| (0.0..=MAX_REACH).contains(&v);
        let footprint = |f: &Footprint| match *f {
            Footprint::Aabb(a) => near2(a.min) && near2(a.max),
            Footprint::Circle { center, radius } => near2(center) && size(radius),
            Footprint::Segment { a, b, radius } => near2(a) && near2(b) && size(radius),
        };
        near2(self.bounds.min)
            && near2(self.bounds.max)
            && self.solids.len() <= MAX_SOLIDS
            && self.props.len() <= MAX_PROPS
            // A bridge expands to several hundred beams on the client.
            && self.props.iter().filter(|p| p.shape == Shape::BridgeArch).count() <= streets::MAX_ICONS
            && self.spawns.len() <= MAX_SPAWNS
            && self.pads.len() <= MAX_PADS
            && self.houses.len() <= MAX_HOUSES
            && self.gift_spots.len() <= MAX_GIFT_SPOTS
            && self
                .solids
                .iter()
                .all(|s| footprint(&s.shape) && near(s.base) && near(s.height))
            && self
                .props
                .iter()
                .all(|p| near3(p.center) && size(p.size.x) && size(p.size.y) && size(p.size.z))
            && self.spawns.iter().all(|&p| near2(p))
            && self
                .pads
                .iter()
                .all(|p| near2(p.center) && size(p.radius) && near(p.y) && near(p.boost))
            && self
                .houses
                .iter()
                .all(|h| near2(h.center) && near2(h.door) && near(h.facing))
            && self.gift_spots.iter().all(|&p| near3(p))
            && (0.5..=MAX_SKY).contains(&self.sky)
            && self.props.iter().all(|p| p.yaw.abs() <= 8.0)
    }

    /// Whether a level ray at height `y` from `a` reaches `b`. Solids no
    /// taller than `y` do not block.
    pub fn ray_clear(&self, a: Vec2, b: Vec2, y: f32) -> bool {
        self.ray_hit(Vec3::new(a.x, y, a.y), Vec3::new(b.x, y, b.y))
            .is_none()
    }
}

fn square() -> Aabb2 {
    Aabb2::centered(Vec2::ZERO, Vec2::new(HALF_EXTENT, HALF_EXTENT))
}

/// The world and how many seeds it tried.
pub(crate) fn generate_counted(seed: u64, houses: usize) -> (World, u64) {
    let mut best: Option<(f32, World)> = None;
    for attempt in 0..MAX_ATTEMPTS {
        let mut rng = Rng::new(seed.wrapping_add(attempt));
        let mut b = Builder::new(&mut rng);
        house::build(&mut b, houses);
        let mut world = World {
            bounds: b.bounds,
            solids: b.solids,
            props: b.props,
            spawns: Vec::new(),
            pads: b.pads,
            houses: b.houses,
            gift_spots: Vec::new(),
            gifts: (b.gift_boxes as f32 * GLOWING).round().max(1.0) as u16,
            setting: Setting::Indoors,
            sky: 1.0,
            near: Nearby::default(),
        };
        let connected = place(&mut world, &mut rng);
        if connected >= MIN_CONNECTED && world.spawns.len() == SPAWNS {
            return (world, attempt + 1);
        }
        if best.as_ref().is_none_or(|(c, _)| connected > *c) {
            best = Some((connected, world));
        }
    }
    let (_, world) = best.expect("MAX_ATTEMPTS > 0");
    (world, MAX_ATTEMPTS)
}

/// Spawn points and gift spots for `world`, drawn from `rng`. Returns how
/// much of the walkable ground is one connected region.
fn place(world: &mut World, rng: &mut Rng) -> f32 {
    let grid = NavGrid::new(world);
    world.spawns = grid.spawns(rng, SPAWNS);
    world.gift_spots = (0..GIFT_POOL)
        .filter_map(|_| grid.random_reachable(rng))
        .map(|i| grid.center(i))
        .map(|p| Vec3::new(p.x, 0.0, p.y))
        .collect();
    grid.connectivity()
}

/// Accumulates matching props and solids, and keeps placements apart.
struct Builder<'a> {
    rng: &'a mut Rng,
    /// The play area. The square unless a scene sets its own before placing
    /// anything.
    bounds: Aabb2,
    solids: Vec<Solid>,
    props: Vec<Prop>,
    pads: Vec<Pad>,
    houses: Vec<House>,
    /// How many wrapped gift boxes stand about the room.
    gift_boxes: usize,
    /// Regions nothing may be placed in, such as doorways.
    keep_out: Vec<Aabb2>,
    /// `solids[..structure]` are walls. Furniture may sit flush against them.
    structure: usize,
}

impl<'a> Builder<'a> {
    fn new(rng: &'a mut Rng) -> Builder<'a> {
        Builder {
            rng,
            bounds: square(),
            solids: Vec::new(),
            props: Vec::new(),
            pads: Vec::new(),
            houses: Vec::new(),
            gift_boxes: 0,
            keep_out: Vec::new(),
            structure: 0,
        }
    }

    /// Marks every solid so far as a wall.
    fn structural(&mut self) {
        self.structure = self.solids.len();
    }

    /// A box that blocks, drawn from the ground to `height`.
    fn block(&mut self, b: Aabb2, height: f32, paint: Paint) {
        let c = b.center();
        self.solids.push(Solid::ground(Footprint::Aabb(b), height));
        self.props.push(Prop {
            shape: Shape::Box,
            center: Vec3::new(c.x, height / 2.0, c.y),
            size: Vec3::new(b.max.x - b.min.x, height, b.max.y - b.min.y),
            color: paint.color,
            material: paint.material,
            yaw: 0.0,
        });
    }

    /// A cylinder that blocks, drawn from the ground to `height`.
    fn pillar(&mut self, center: Vec2, radius: f32, height: f32, paint: Paint) {
        self.solids
            .push(Solid::ground(Footprint::Circle { center, radius }, height));
        self.props.push(Prop {
            shape: Shape::Cylinder,
            center: Vec3::new(center.x, height / 2.0, center.y),
            size: Vec3::new(radius * 2.0, height, radius * 2.0),
            color: paint.color,
            material: paint.material,
            yaw: 0.0,
        });
    }

    /// A box that blocks from `y0` to `y1`, drawn there: a table top, a
    /// shelf, a tree canopy. Avatars walk under it if `y0` clears their heads.
    fn platform(&mut self, shape: Shape, b: Aabb2, y0: f32, y1: f32, paint: Paint) {
        let c = b.center();
        let footprint = match shape {
            Shape::Box | Shape::Rounded | Shape::Prism | Shape::Shell | Shape::BridgeArch => {
                Footprint::Aabb(b)
            }
            Shape::Cylinder | Shape::Cone | Shape::Sphere | Shape::Blob | Shape::Fir => {
                Footprint::Circle {
                    center: c,
                    radius: (b.max.x - b.min.x) / 2.0,
                }
            }
        };
        self.solids.push(Solid {
            shape: footprint,
            height: y1,
            base: y0,
        });
        self.deco(
            shape,
            Vec3::new(c.x, (y0 + y1) / 2.0, c.y),
            Vec3::new(b.max.x - b.min.x, y1 - y0, b.max.y - b.min.y),
            paint,
        );
    }

    /// A launch pad on the surface at `y` that throws feet `apex` above it.
    /// Keeps other things off it.
    fn pad(&mut self, center: Vec2, y: f32, apex: f32) {
        self.pads.push(Pad {
            center,
            radius: PAD_RADIUS,
            y,
            boost: launch_speed(apex),
        });
        self.keep_out
            .push(Aabb2::centered(center, Vec2::new(PAD_RADIUS, PAD_RADIUS)));
    }

    /// Blocks without a prop of its own. The caller draws it in parts.
    fn solid(&mut self, shape: Footprint, height: f32) {
        self.solids.push(Solid::ground(shape, height));
    }

    /// Drawn only. Canopies, roofs, shelves above head height.
    fn deco(&mut self, shape: Shape, center: Vec3, size: Vec3, paint: Paint) {
        self.turned(shape, center, size, 0.0, paint);
    }

    /// Drawn only, turned about Y by `yaw`.
    fn turned(&mut self, shape: Shape, center: Vec3, size: Vec3, yaw: f32, paint: Paint) {
        self.props.push(Prop {
            shape,
            center,
            size,
            color: paint.color,
            material: paint.material,
            yaw,
        });
    }

    /// Whether `b` lies inside the play area, clear of walls and keep-out
    /// regions, and at least `gap` from every other solid.
    fn fits(&self, b: Aabb2, gap: f32) -> bool {
        let area = self.bounds;
        let grown = b.grow(gap);
        let (walls, rest) = self.solids.split_at(self.structure);
        area.contains(b.min)
            && area.contains(b.max)
            && !self.keep_out.iter().any(|k| k.overlaps(&b))
            && !walls.iter().any(|s| s.shape.bounds().overlaps(&b))
            && !rest.iter().any(|s| s.shape.bounds().overlaps(&grown))
    }

    fn count(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.rng.below(hi - lo + 1)
    }

    fn pick<T: Copy>(&mut self, xs: &[T]) -> T {
        xs[self.rng.below(xs.len())]
    }

    /// Walls just outside the play area, so the camera and sight stop there.
    fn perimeter(&mut self, height: f32, paint: Paint) {
        let (lo, hi, t) = (self.bounds.min, self.bounds.max, 0.5);
        for b in [
            Aabb2 {
                min: Vec2::new(lo.x - t, lo.y - t),
                max: Vec2::new(hi.x + t, lo.y),
            },
            Aabb2 {
                min: Vec2::new(lo.x - t, hi.y),
                max: Vec2::new(hi.x + t, hi.y + t),
            },
            Aabb2 {
                min: Vec2::new(lo.x - t, lo.y),
                max: Vec2::new(lo.x, hi.y),
            },
            Aabb2 {
                min: Vec2::new(hi.x, lo.y),
                max: Vec2::new(hi.x + t, hi.y),
            },
        ] {
            self.block(b, height, paint);
        }
        self.structural();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{RADIUS, blocks};

    #[test]
    fn solids_near_finds_every_solid_within_reach_in_order_and_notices_new_ones() {
        let s = streets::Streets::decode(streets::baked(crate::model::Landmark::UnionSquare))
            .expect("the baked map decodes");
        let mut world = World::streets(3, &s, 3);
        let mut rng = Rng::new(9);
        let span = world.bounds.max - world.bounds.min;
        for _ in 0..400 {
            let p = world.bounds.min
                + Vec2::new(rng.range(-0.1, 1.1) * span.x, rng.range(-0.1, 1.1) * span.y);
            let near: Vec<&Solid> = world.solids_near(p).collect();
            let within: Vec<&Solid> = world
                .solids
                .iter()
                .filter(|s| s.shape.distance(p) <= NEAR)
                .collect();
            let kept: Vec<&Solid> = near
                .iter()
                .copied()
                .filter(|s| s.shape.distance(p) <= NEAR)
                .collect();
            assert_eq!(kept, within, "at {p:?}");
            let order: Vec<usize> = near
                .iter()
                .filter_map(|n| world.solids.iter().position(|s| std::ptr::eq(s, *n)))
                .collect();
            assert!(order.windows(2).all(|w| w[0] < w[1]), "in order at {p:?}");
        }
        // A solid added after the grid is built is still found.
        let p = Vec2::new(1.0, 1.0);
        world.solids_near(p).count();
        world.solids.push(Solid::ground(
            Footprint::Circle {
                center: p,
                radius: 0.5,
            },
            1.0,
        ));
        assert!(world.solids_near(p).any(|s| s.shape.distance(p) == 0.0));
    }

    #[test]
    fn the_house_is_120_u_across_with_cover_in_every_40_u_square() {
        for seed in 0..3 {
            let w = World::generate(seed);
            assert_eq!(w.bounds, Aabb2::centered(Vec2::ZERO, Vec2::new(60.0, 60.0)));
            for i in 0..3 {
                for j in 0..3 {
                    let min = w.bounds.min + Vec2::new(i as f32, j as f32) * 40.0;
                    let tile = Aabb2 {
                        min,
                        max: min + Vec2::new(40.0, 40.0),
                    };
                    let cover = w
                        .solids
                        .iter()
                        .filter(|s| tile.contains(s.shape.bounds().center()))
                        .count();
                    assert!(cover >= 12, "{seed}: {cover} in {tile:?}");
                }
            }
        }
    }

    #[test]
    fn a_long_world_navigates_and_spawns_across_its_whole_length() {
        let mut rng = Rng::new(5);
        let mut b = Builder::new(&mut rng);
        b.bounds = Aabb2 {
            min: Vec2::new(-60.0, -15.0),
            max: Vec2::new(70.0, 15.0),
        };
        b.perimeter(2.0, paint([1, 2, 3], Material::Plain));
        let mut world = World::open();
        world.bounds = b.bounds;
        world.solids = b.solids;
        let grid = NavGrid::new(&world);
        assert!(grid.connectivity() > 0.99);
        let (west, east) = (Vec2::new(-58.0, 13.0), Vec2::new(68.0, -13.0));
        assert!(grid.in_largest(west) && grid.in_largest(east));
        let goal = grid.cell(east).expect("east is on the grid");
        let path = grid.path(west, goal).expect("end to end");
        assert!(path.last().is_some_and(|p| p.distance(east) < 0.5));
        let spawns = grid.spawns(&mut Rng::new(1), 16);
        assert_eq!(spawns.len(), 16);
        let xs = spawns.iter().map(|p| p.x);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        assert!(lo < -50.0 && hi > 60.0, "spread end to end: {lo}..{hi}");
    }

    #[test]
    fn the_house_is_deterministic_connected_and_spawnable_across_20_seeds() {
        let mut worst_attempts = 0;
        for seed in 0..20 {
            let (world, attempts) = generate_counted(seed, DEFAULT_HOUSES);
            worst_attempts = worst_attempts.max(attempts);
            assert!(attempts < MAX_ATTEMPTS, "seed {seed} never connected");
            assert_eq!(world, World::generate(seed), "seed {seed}");

            let grid = NavGrid::new(&world);
            assert!(
                grid.connectivity() >= MIN_CONNECTED,
                "seed {seed}: {}",
                grid.connectivity()
            );
            assert_eq!(world.spawns.len(), SPAWNS);
            for (i, s) in world.spawns.iter().enumerate() {
                assert!(grid.in_largest(*s), "{seed} spawn {i} reachable");
                assert!(
                    world
                        .solids
                        .iter()
                        .filter(|x| blocks(x, 0.0))
                        .all(|x| x.shape.distance(*s) > RADIUS),
                    "{seed} spawn {i} clear"
                );
            }
        }
        assert!(worst_attempts <= 4, "needed {worst_attempts} attempts");
    }

    #[test]
    fn the_house_holds_the_gingerbread_houses_asked_for_with_doors_one_can_reach() {
        for (seed, n) in [(0, 1), (1, 2), (2, 3), (3, 5), (4, 12)] {
            let w = World::with_houses(seed, n);
            assert_eq!(w.houses.len(), n, "seed {seed}");
            let grid = NavGrid::new(&w);
            for h in &w.houses {
                assert!(h.center.length() > 15.0, "{seed}: clear of the tree");
                assert!(
                    grid.in_largest(h.door),
                    "{seed}: door {:?} reachable",
                    h.door
                );
                let out = crate::geom::facing(h.facing);
                assert!(out.dot(-h.center) > 0.0, "{seed}: the door faces the tree");
                assert!(
                    w.solids
                        .iter()
                        .filter(|x| blocks(x, 0.0))
                        .all(|x| x.shape.distance(h.door) > RADIUS),
                    "{seed}: nothing stands on the doorstep"
                );
            }
            assert!(w.within_limits());
        }
        assert_eq!(World::generate(7).houses.len(), DEFAULT_HOUSES);
    }

    #[test]
    fn a_fifth_as_many_gifts_glow_as_boxes_stand_and_their_spots_spread_over_the_floor() {
        for seed in 0..10 {
            let w = World::generate(seed);
            let grid = NavGrid::new(&w);
            for g in &w.gift_spots {
                assert_eq!(g.y, 0.0, "on the floor");
                assert!(
                    grid.in_largest(Vec2::new(g.x, g.z)),
                    "{seed}: {g:?} reachable"
                );
            }
            assert!(w.gift_spots.len() >= GIFT_POOL / 2, "{seed}");
            assert!(
                usize::from(w.gifts) < w.gift_spots.len(),
                "{seed}: free spots"
            );
            let boxes = w
                .props
                .iter()
                .filter(|p| {
                    let wrapped = house::WRAP.iter().any(|x| x.color == p.color);
                    wrapped && p.shape == Shape::Rounded && p.center.y * 2.0 == p.size.y
                })
                .count();
            let share = f32::from(w.gifts) / boxes as f32;
            assert!(
                (0.12..0.28).contains(&share),
                "{seed}: {} of {boxes}",
                w.gifts
            );
            // Spread over the whole room, not bunched by the furniture.
            let quarters = [(-1.0, -1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)];
            for (sx, sz) in quarters {
                assert!(
                    w.gift_spots
                        .iter()
                        .any(|g| g.x * sx > 0.0 && g.z * sz > 0.0),
                    "{seed}: spots in every quarter"
                );
            }
        }
    }

    #[test]
    fn spawns_are_spread_and_the_seekers_is_far_from_every_other() {
        for seed in 0..10 {
            let s = World::generate(seed).spawns;
            for i in 0..s.len() {
                for j in i + 1..s.len() {
                    let d = s[i].distance(s[j]);
                    let want = if i == 0 { 8.0 } else { 6.0 };
                    assert!(d >= want, "seed {seed}: spawns {i}-{j} {d}");
                }
            }
        }
    }

    #[test]
    fn the_house_has_pads_that_reach_the_top_of_what_they_stand_by() {
        for seed in 0..6 {
            let w = World::generate(seed);
            for i in 0..HANG_COLUMNS {
                let p = tree_slot(i);
                assert!(
                    w.pads
                        .iter()
                        .any(|d| d.center.distance(Vec2::new(p.x, p.z)) < 0.01),
                    "{seed}: a pad under slot {i}"
                );
            }
            assert!(w.pads.len() >= 3, "{seed}: {} pads", w.pads.len());
            for d in &w.pads {
                assert!(
                    w.solids
                        .iter()
                        .filter(|s| blocks(s, d.y))
                        .all(|s| s.shape.distance(d.center) >= d.radius),
                    "{seed}: pad at {:?} is clear",
                    d.center
                );
                let apex = d.y + d.boost * d.boost / (2.0 * crate::physics::GRAVITY);
                let under_slots = (0..3 * HANG_COLUMNS)
                    .map(tree_slot)
                    .filter(|p| Vec2::new(p.x, p.z).distance(d.center) < 0.01)
                    .collect::<Vec<_>>();
                if !under_slots.is_empty() {
                    // Round the tree: it throws a rescuer past every slot
                    // it stands under.
                    assert_eq!(under_slots.len(), 3, "{seed}: three tiers over it");
                    for p in under_slots {
                        assert!(apex > p.y, "{seed}: apex {apex} under slot {p:?}");
                    }
                    continue;
                }
                // What it stands by, short of a shelf it passes under.
                let beside = w
                    .solids
                    .iter()
                    .filter(|s| s.shape.distance(d.center) < d.radius + 1.0 && s.base < apex)
                    .map(|s| s.height)
                    .fold(0.0, f32::max);
                assert!(
                    beside > d.y,
                    "{seed}: pad at {:?} y {} stands by something",
                    d.center,
                    d.y
                );
                assert!(apex > beside + 1.0, "{seed}: apex {apex} over {beside}");
            }
            for s in &w.spawns {
                assert!(
                    w.pads
                        .iter()
                        .all(|d| d.y > 0.0 || d.center.distance(*s) > d.radius),
                    "{seed}: spawn {s:?} on a floor pad"
                );
            }
        }
    }

    #[test]
    fn seeds_produce_different_houses() {
        let one = World::generate(1);
        assert_ne!(one, World::generate(2));
        assert!(one.solids.len() > 10, "it has obstacles");
        assert!(one.props.len() >= one.solids.len(), "every solid is drawn");
    }
}
