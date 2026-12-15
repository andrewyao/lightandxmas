//! One fixed step of movement. The server, the bots, and `Replica`
//! prediction all run this same function, so prediction replays exactly what
//! the server does.
//!
//! A walker is an upright cylinder. Santa rides a set of overlapping
//! cylinders with his team. A walker has radius `RADIUS` on the ground
//! plane, from its feet at `Body::y` up to `HEIGHT`. A solid blocks it only
//! where their vertical spans meet, so it walks under anything higher than
//! its head and stands on anything lower than its feet.

use crate::geom::{Vec2, facing, right};
use crate::model::{Body, Input};
use crate::rules::DT;
use crate::world::{Solid, World};

/// Radius of a single avatar on the ground plane.
pub const RADIUS: f32 = 0.3;
/// From an avatar's feet to the top of its head.
pub const HEIGHT: f32 = 0.98;
/// Downward acceleration, in u/s².
pub const GRAVITY: f32 = 24.0;
/// How high a jump from standing lifts the feet.
pub const JUMP_APEX: f32 = 1.0;
/// Falling never gets faster than this, in u/s.
const MAX_FALL: f32 = 40.0;
/// Ledges up to this far above the feet are walked onto, not into.
pub const STEP_UP: f32 = 0.25;
/// How far past contact a push-out lands, so float error cannot leave the
/// circle a hair inside.
const SKIN: f32 = 1e-3;
/// Feet within this of the floor are standing on it.
const STANDING: f32 = 1e-3;
const SUBSTEPS: usize = 2;
const PUSH_ROUNDS: usize = 4;

/// How an avatar may move this step: its speed, how high it jumps, and
/// whether it flies.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Stride {
    pub speed: f32,
    /// The sleigh and its team turn and slide as one.
    pub sleigh: bool,
    /// How high a jump from standing lifts the feet. A flyer never jumps.
    pub jump_apex: f32,
    /// Wings or a sleigh: holding jump climbs at `rise` up to its `top`,
    /// and letting go glides down no faster than `glide`.
    pub flight: Option<Flight>,
}

/// A flyer's vertical speeds, in u/s.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Flight {
    /// Climbing while jump is held.
    pub rise: f32,
    /// Sinking, at most, when it is let go.
    pub glide: f32,
    /// Dropping while dive is held.
    pub dive: f32,
    /// Feet never fly higher than this.
    pub top: f32,
}

impl Flight {
    /// Santa's sleigh.
    pub const SLEIGH: Flight = Flight {
        rise: RISE,
        glide: GLIDE,
        dive: DIVE,
        top: FLY_TOP,
    };

    /// Every vertical speed times `k`, under the same top.
    pub fn scaled(self, k: f32) -> Flight {
        Flight {
            rise: self.rise * k,
            glide: self.glide * k,
            dive: self.dive * k,
            top: self.top,
        }
    }
}

impl Stride {
    /// On foot, jumping `JUMP_APEX` high.
    pub fn walk(speed: f32) -> Stride {
        Stride::hop(speed, JUMP_APEX)
    }

    /// On foot, jumping `jump_apex` high.
    pub fn hop(speed: f32, jump_apex: f32) -> Stride {
        Stride {
            speed,
            sleigh: false,
            jump_apex,
            flight: None,
        }
    }

    /// In Santa's sleigh.
    pub fn fly(speed: f32) -> Stride {
        Stride::sleigh(speed, Flight::SLEIGH)
    }

    pub fn sleigh(speed: f32, flight: Flight) -> Stride {
        Stride {
            sleigh: true,
            ..Stride::wings(speed, flight)
        }
    }

    /// Flying with `flight`'s vertical speeds.
    pub fn wings(speed: f32, flight: Flight) -> Stride {
        Stride {
            speed,
            sleigh: false,
            jump_apex: 0.0,
            flight: Some(flight),
        }
    }

    pub fn flies(self) -> bool {
        self.flight.is_some()
    }
}

/// A flying sleigh climbs this fast, in u/s, while jump is held.
pub const RISE: f32 = 7.0;
/// And sinks no faster than this when it is let go.
pub const GLIDE: f32 = 4.0;
/// And drops this fast while dive is held.
pub const DIVE: f32 = 14.0;
/// An angel's top, and `Flight::SLEIGH`'s before the round's
/// `Tuning::sleigh_top` sets it: above the mantel and the bookcase, below
/// the top of the tree.
pub const FLY_TOP: f32 = 22.0;

/// The upward speed that lifts the feet `apex` above where they leave.
pub fn launch_speed(apex: f32) -> f32 {
    (2.0 * GRAVITY * apex.max(0.0)).sqrt()
}

/// Whether `s` is in the way of an avatar whose feet are at `y`.
pub(crate) fn blocks(s: &Solid, y: f32) -> bool {
    s.base < y + HEIGHT && s.height > y + STEP_UP
}

/// Turns to `input.yaw`, moves `speed * DT` along `input.mv` (already
/// clamped) sliding along whatever blocks at the avatar's height, then
/// falls, lands, or jumps `stride.jump_apex` high. Never ends inside a solid: a
/// substep whose push-out cannot settle keeps the previous position.
pub fn step(body: Body, input: &Input, stride: Stride, world: &World) -> Body {
    let mut yaw = input.yaw;
    let dir = facing(yaw) * input.mv.x + right(yaw) * input.mv.y;
    let delta = dir * (stride.speed * DT / SUBSTEPS as f32);
    let mut pos = body.pos;
    let team;
    // Keep steering relative to the camera even when the nose cannot turn
    // into a wall. Never let a turn alone shove the player through a wall.
    if stride.sleigh && yaw != body.yaw && !sleigh_fits(Body { yaw, ..body }, world) {
        yaw = body.yaw;
    }
    let circles: &[Circle] = if stride.sleigh {
        team = team_circles(yaw);
        &team
    } else {
        &WALKER
    };
    for _ in 0..SUBSTEPS {
        if let Some(next) = settle(pos + delta, body.y, world, circles) {
            pos = next;
        }
    }
    let (y, vy) = vertical(pos, body.y, body.vy, input, stride, world, circles);
    Body { pos, yaw, y, vy }
}

/// One step for an avatar that may not move: it keeps its yaw and only
/// falls until it lands.
pub fn fall(body: Body, world: &World) -> Body {
    let input = Input {
        yaw: body.yaw,
        ..Input::default()
    };
    step(body, &input, Stride::walk(0.0), world)
}

/// The highest surface under an avatar at `p` whose feet are at `y`: the
/// floor, or the top of whatever it stands on or over within a step.
pub fn ground(p: Vec2, y: f32, world: &World) -> f32 {
    world
        .solids_near(p)
        .filter(|s| over(s, p) && s.height <= y + STEP_UP)
        .map(|s| s.height)
        .fold(0.0, f32::max)
}

/// The circle at `p` overlaps `s`'s footprint.
fn over(s: &Solid, p: Vec2) -> bool {
    s.shape.distance(p) < RADIUS
}

/// `input.jump` asks for a jump this step, or for a flyer to climb at its
/// `rise`, and `input.climb` for a flyer to hold a vertical speed.
fn vertical(
    p: Vec2,
    y: f32,
    vy: f32,
    input: &Input,
    stride: Stride,
    world: &World,
    circles: &[Circle],
) -> (f32, f32) {
    let flies = stride.flies();
    let jump = input.jump;
    let under = world.solids_near(p).filter(|s| overlaps(s, p, circles));
    let floor = under
        .clone()
        .filter(|s| s.height <= y + STEP_UP)
        .map(|s| s.height)
        .fold(0.0, f32::max);
    let ceiling = under
        .filter(|s| s.base > y + STEP_UP)
        .map(|s| s.base - HEIGHT)
        .fold(stride.flight.map_or(f32::INFINITY, |f| f.top), f32::min);
    let climb = if jump { Some(1.0) } else { input.climb };
    match (climb, stride.flight) {
        (Some(r), Some(f)) if r >= 0.0 && vy <= f.rise => {
            return ((y + r * f.rise * DT).min(ceiling).max(floor), 0.0);
        }
        (Some(r), Some(f)) if r < 0.0 && y > floor => {
            let y = (y + r * f.dive * DT).max(floor);
            return (y, if y > floor { r * f.dive } else { 0.0 });
        }
        _ => {}
    }
    let mut vy = vy;
    if y <= floor + STANDING && vy <= 0.0 {
        let pad = world
            .pads
            .iter()
            .filter(|_| !flies)
            .find(|d| (d.y - floor).abs() < STANDING && d.center.distance(p) < d.radius);
        vy = match pad {
            Some(d) => d.boost,
            None if jump && !flies => launch_speed(stride.jump_apex),
            None => return (floor, 0.0),
        };
    }
    // Exact for constant gravity, so the apex is the same at any tick rate.
    // A flyer past its glide speed sinks at it.
    let glide = stride.flight.map(|f| f.glide);
    let (mut y, mut vy) = if let Some(g) = glide.filter(|&g| vy - GRAVITY * DT < -g) {
        (y - g * DT, -g)
    } else {
        (
            y + vy * DT - 0.5 * GRAVITY * DT * DT,
            (vy - GRAVITY * DT).max(-MAX_FALL),
        )
    };
    if y > ceiling {
        (y, vy) = (ceiling.max(floor), vy.min(0.0));
    }
    if y <= floor {
        (y, vy) = (floor, 0.0);
    }
    (y, vy)
}

/// Reindeer roots in the sleigh frame, shared with the renderer.
pub const DEER_FORWARD: f32 = 1.18;
pub const DEER_SIDE: f32 = 0.32;

/// A conservative radius around all the circles for rejecting distant solids.
pub(crate) const TEAM_REACH: f32 = DEER_FORWARD + 0.82;

type Circle = (Vec2, f32);
const WALKER: [Circle; 1] = [(Vec2::ZERO, RADIUS)];

fn team_circles(yaw: f32) -> [Circle; 6] {
    let f = facing(yaw);
    let side = right(yaw) * DEER_SIDE;
    let rump = f * (DEER_FORWARD - 0.12);
    let head = f * (DEER_FORWARD + 0.28);
    [
        (f * -0.4, 0.52),
        (f * 0.34, 0.50),
        (rump + side, 0.34),
        (rump - side, 0.34),
        (head + side, 0.34),
        (head - side, 0.34),
    ]
}

pub(crate) fn sleigh_fits(body: Body, world: &World) -> bool {
    fits(body.pos, body.y, world, &team_circles(body.yaw))
}

pub(crate) fn under_sleigh(s: &Solid, body: Body) -> bool {
    overlaps(s, body.pos, &team_circles(body.yaw))
}

fn overlaps(s: &Solid, p: Vec2, circles: &[Circle]) -> bool {
    (circles.len() == 1 || s.shape.distance(p) <= TEAM_REACH)
        && circles
            .iter()
            .any(|&(offset, r)| s.shape.distance(p + offset) < r)
}

fn fits(p: Vec2, y: f32, world: &World, circles: &[Circle]) -> bool {
    circles.iter().all(|&(offset, r)| {
        let margin = Vec2::new(r, r);
        let q = p + offset;
        q.clamp(world.bounds.min + margin, world.bounds.max - margin) == q
    }) && !world
        .solids_near(p)
        .any(|s| blocks(s, y) && overlaps(s, p, circles))
}

fn settle(mut p: Vec2, y: f32, world: &World, circles: &[Circle]) -> Option<Vec2> {
    for _ in 0..PUSH_ROUNDS {
        let start = p;
        for &(offset, r) in circles {
            let margin = Vec2::new(r, r);
            p = p.clamp(
                world.bounds.min + margin - offset,
                world.bounds.max - margin - offset,
            );
        }
        let mut pushed = false;
        for s in world.solids_near(p).filter(|s| blocks(s, y)) {
            if circles.len() > 1 && s.shape.distance(p) > TEAM_REACH {
                continue;
            }
            for &(offset, r) in circles {
                let q = p + offset;
                if s.shape.distance(q) < r {
                    p = p + (s.shape.clear(q, r + SKIN) - q);
                    pushed = true;
                }
            }
        }
        if !pushed {
            return Some(p);
        }
        if p == start {
            break;
        }
    }
    fits(p, y, world, circles).then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Aabb2, Footprint};
    use crate::model::Tick;
    use crate::rng::Rng;
    use crate::rules::{HIDER_SPEED, SEEKER_SPEED};

    fn walk(mv: Vec2, yaw: f32) -> Input {
        Input {
            tick: Tick(0),
            mv,
            yaw,
            jump: false,
            climb: None,
        }
    }

    fn jump() -> Input {
        Input {
            jump: true,
            ..Input::default()
        }
    }

    fn slab(world: &mut World, b: Aabb2, base: f32, height: f32) {
        world.solids.push(Solid {
            shape: Footprint::Aabb(b),
            height,
            base,
        });
    }

    /// A 4 u wide slab from y = 1 to y = 3 (in plan), `base` to `height`.
    fn ahead(base: f32, height: f32) -> World {
        let mut world = World::open();
        let b = Aabb2 {
            min: Vec2::new(-2.0, 1.0),
            max: Vec2::new(2.0, 3.0),
        };
        slab(&mut world, b, base, height);
        world
    }

    /// Feet heights for `ticks` steps of `input`, from `body`.
    fn heights(mut body: Body, input: &Input, ticks: usize, world: &World) -> Vec<Body> {
        (0..ticks)
            .map(|_| {
                body = step(body, input, Stride::walk(HIDER_SPEED), world);
                body
            })
            .collect()
    }

    #[test]
    fn reindeer_stop_at_a_wall_that_an_angel_can_approach() {
        let world = ahead(0.0, 2.0);
        let start = Body {
            pos: Vec2::new(0.0, -2.0),
            ..Body::default()
        };
        let forward = walk(Vec2::new(1.0, 0.0), 0.0);
        let ride = |stride| (0..20).fold(start, |b, _| step(b, &forward, stride, &world));
        let santa = ride(Stride::fly(SEEKER_SPEED));
        assert!(sleigh_fits(santa, &world));
        assert!((santa.pos.y + 0.8).abs() < 0.01);
        let angel = ride(Stride::wings(SEEKER_SPEED, Flight::SLEIGH));
        assert!((angel.pos.y - (1.0 - RADIUS)).abs() < 0.01);
    }

    #[test]
    fn turning_and_diving_keep_the_team_clear() {
        let world = ahead(0.0, 2.0);
        let fly = Stride::fly(SEEKER_SPEED);
        let sideways = Body {
            yaw: std::f32::consts::FRAC_PI_2,
            ..Body::default()
        };
        let turned = step(sideways, &Input::default(), fly, &world);
        assert_eq!(turned, sideways, "the turn would bury the deer");
        let aloft = Body { y: 2.1, ..sideways };
        let dive = Input {
            climb: Some(-1.0),
            ..Input::default()
        };
        let landed = step(aloft, &dive, fly, &world);
        assert_eq!(landed.yaw, 0.0);
        assert_eq!(landed.y, 2.0, "only the reindeer are over the slab");
        let ceiling = ahead(1.1, 2.0);
        let raised = step(Body::default(), &jump(), fly, &ceiling);
        assert_eq!(raised.y, 1.1 - HEIGHT);
    }

    #[test]
    fn a_sleigh_climbs_while_jump_is_held_up_to_its_ceiling_and_glides_down() {
        let world = World::open();
        let fly = Stride::fly(SEEKER_SPEED);
        let mut body = Body::default();
        for _ in 0..20 {
            body = step(body, &jump(), fly, &world);
        }
        assert!(
            (body.y - RISE).abs() < 0.2,
            "a second of climbing: {}",
            body.y
        );
        for _ in 0..200 {
            body = step(body, &jump(), fly, &world);
        }
        assert_eq!(body.y, FLY_TOP, "capped");
        let let_go = Input::default();
        let mut last = body.y;
        for _ in 0..40 {
            body = step(body, &let_go, fly, &world);
            assert!(last - body.y <= GLIDE * DT + 1e-4, "glides, not falls");
            last = body.y;
        }
        assert!(body.y < FLY_TOP - 5.0);
        for _ in 0..200 {
            body = step(body, &let_go, fly, &world);
        }
        assert_eq!(body.y, 0.0, "lands");
    }

    #[test]
    fn a_flyer_climbs_no_higher_than_its_top() {
        let world = World::open();
        let low = Stride::wings(
            SEEKER_SPEED,
            Flight {
                top: 6.0,
                ..Flight::SLEIGH
            },
        );
        let mut body = Body::default();
        for _ in 0..200 {
            body = step(body, &jump(), low, &world);
        }
        assert_eq!(body.y, 6.0);
    }

    #[test]
    fn a_diving_sleigh_drops_fast_and_lands_but_a_walker_ignores_dive() {
        let world = World::open();
        let fly = Stride::fly(SEEKER_SPEED);
        let aloft = Body {
            y: 10.0,
            ..Body::default()
        };
        let dive = Input {
            climb: Some(-1.0),
            ..Input::default()
        };
        let dived = step(aloft, &dive, fly, &world);
        assert!((aloft.y - dived.y - DIVE * DT).abs() < 1e-4, "{dived:?}");
        let glided = step(aloft, &Input::default(), fly, &world);
        assert!(dived.y < glided.y - 0.4, "faster than a glide");
        let mut body = aloft;
        for _ in 0..20 {
            body = step(body, &dive, fly, &world);
        }
        assert_eq!((body.y, body.vy), (0.0, 0.0), "landed");
        let walker = heights(Body::default(), &dive, 5, &world);
        assert!(walker.iter().all(|b| b.y == 0.0));
    }

    #[test]
    fn a_sleigh_holds_its_height_at_zero_climb_and_moves_in_proportion() {
        let world = World::open();
        let fly = Stride::fly(SEEKER_SPEED);
        let aloft = Body {
            y: 10.0,
            ..Body::default()
        };
        let at = |climb: f32| Input {
            climb: Some(climb),
            ..Input::default()
        };
        let mut body = aloft;
        for _ in 0..40 {
            body = step(body, &at(0.0), fly, &world);
        }
        assert_eq!((body.y, body.vy), (10.0, 0.0), "level");
        let up = step(aloft, &at(0.5), fly, &world);
        assert!((up.y - aloft.y - 0.5 * RISE * DT).abs() < 1e-4, "{up:?}");
        let down = step(aloft, &at(-0.25), fly, &world);
        assert!(
            (aloft.y - down.y - 0.25 * DIVE * DT).abs() < 1e-4,
            "{down:?}"
        );
        let walker = heights(Body::default(), &at(1.0), 5, &world);
        assert!(walker.iter().all(|b| b.y == 0.0), "walkers ignore climb");
    }

    #[test]
    fn a_walker_holding_jump_only_hops() {
        let world = World::open();
        let peak = heights(Body::default(), &jump(), 60, &world)
            .iter()
            .map(|b| b.y)
            .fold(0.0, f32::max);
        assert!(peak <= JUMP_APEX + 0.01, "{peak}");
    }

    fn touches_blocking(world: &World, body: Body) -> Option<Solid> {
        world
            .solids
            .iter()
            .find(|s| blocks(s, body.y) && s.shape.distance(body.pos) < RADIUS - 1e-4)
            .copied()
    }

    #[test]
    fn random_walks_and_jumps_never_end_inside_a_solid_and_still_get_somewhere() {
        let world = World::generate(11);
        let mut rng = Rng::new(5);
        let mut travelled = 0.0;
        let mut highest: f32 = 0.0;
        for spawn in &world.spawns {
            let mut body = Body {
                pos: *spawn,
                ..Body::default()
            };
            let start = body.pos;
            for t in 0..400 {
                if t % 20 == 0 {
                    body.yaw = rng.range(-4.0, 4.0);
                }
                let input = Input {
                    jump: rng.chance(0.1),
                    ..walk(Vec2::new(1.0, rng.range(-1.0, 1.0)), body.yaw)
                }
                .clamped();
                body = step(body, &input, Stride::walk(SEEKER_SPEED), &world);
                assert_eq!(touches_blocking(&world, body), None, "at {body:?}");
                assert!(body.y >= 0.0, "under the floor: {body:?}");
                assert!(world.bounds.grow(-RADIUS + 1e-4).contains(body.pos));
                highest = highest.max(body.y);
            }
            travelled += body.pos.distance(start);
        }
        assert!(travelled > 50.0, "avatars moved {travelled}");
        assert!(highest > 0.5, "avatars jumped");
    }

    #[test]
    fn a_jump_from_rest_rises_its_apex_and_lands_where_it_left() {
        let world = World::open();
        let path = heights(Body::default(), &jump(), 1, &world);
        let rest = heights(path[0], &Input::default(), 40, &world);
        let apex = rest.iter().map(|b| b.y).fold(path[0].y, f32::max);
        assert!((apex - JUMP_APEX).abs() < 0.05, "apex {apex}");
        let last = rest[39];
        assert_eq!((last.y, last.vy), (0.0, 0.0), "landed");
    }

    #[test]
    fn holding_jump_in_the_air_does_not_jump_again_until_landing() {
        let world = World::open();
        let path = heights(Body::default(), &jump(), 60, &world);
        let takeoffs = path
            .windows(2)
            .filter(|w| w[0].vy <= 0.0 && w[1].vy > 0.0)
            .count();
        let airtime = path.iter().take_while(|b| b.y > 0.0).count();
        assert!(airtime > 8, "one jump lasts {airtime} ticks");
        assert!(takeoffs <= 60 / airtime, "{takeoffs} hops in 60 ticks");
        let apex = path.iter().map(|b| b.y).fold(0.0, f32::max);
        assert!(apex < JUMP_APEX + 0.05, "no double jump: {apex}");
    }

    #[test]
    fn a_jump_lands_on_a_knee_high_ledge_but_not_a_head_high_one() {
        for (height, lands) in [(0.8, true), (1.5, false)] {
            let world = ahead(0.0, height);
            let mut body = Body::default();
            // 12 ticks at 4 u/s ends 2.4 u ahead, on the ledge's far half.
            for t in 0..12 {
                let input = Input {
                    jump: t == 0,
                    ..walk(Vec2::new(1.0, 0.0), 0.0)
                };
                body = step(body, &input, Stride::walk(HIDER_SPEED), &world);
            }
            if lands {
                assert_eq!(body.y, height, "on top: {body:?}");
                assert!(body.pos.y > 1.0 + RADIUS, "over the ledge: {body:?}");
            } else {
                assert_eq!(body.y, 0.0, "still on the floor: {body:?}");
                assert!(body.pos.y < 1.0 - RADIUS + 0.01, "stopped at it: {body:?}");
            }
        }
    }

    #[test]
    fn a_low_step_is_walked_onto_and_walking_off_a_ledge_falls() {
        let world = ahead(0.0, STEP_UP * 0.8);
        let mut body = Body::default();
        let fwd = walk(Vec2::new(1.0, 0.0), 0.0);
        for _ in 0..10 {
            body = step(body, &fwd, Stride::walk(HIDER_SPEED), &world);
        }
        assert_eq!(body.y, STEP_UP * 0.8, "stepped up: {body:?}");
        let world = ahead(0.0, 2.0);
        let mut body = Body {
            pos: Vec2::new(0.0, 2.5),
            y: 2.0,
            ..Body::default()
        };
        let path = heights(body, &fwd, 30, &world);
        body = path[29];
        assert!(body.pos.y > 3.0 + RADIUS, "walked off: {body:?}");
        assert_eq!(body.y, 0.0, "fell to the floor: {body:?}");
        assert!(
            path.iter().any(|b| b.y > 0.0 && b.y < 2.0),
            "fell, not teleported"
        );
    }

    #[test]
    fn avatars_walk_under_a_high_platform_but_not_a_low_one() {
        for (base, passes) in [(1.2, true), (0.6, false)] {
            let world = ahead(base, base + 0.5);
            let path = heights(Body::default(), &walk(Vec2::new(1.0, 0.0), 0.0), 30, &world);
            let end = path[29].pos.y;
            assert_eq!(end > 3.0, passes, "base {base}: ended at {end}");
            assert!(
                path.iter().all(|b| b.y == 0.0),
                "base {base} stays on the floor"
            );
        }
    }

    #[test]
    fn jumping_under_a_platform_bumps_the_head_and_falls_back() {
        let base = 1.6;
        let world = ahead(base, 2.0);
        let start = Body {
            pos: Vec2::new(0.0, 2.0),
            ..Body::default()
        };
        let first = step(start, &jump(), Stride::walk(HIDER_SPEED), &world);
        let path = heights(first, &Input::default(), 30, &world);
        let top = path.iter().map(|b| b.y).fold(first.y, f32::max);
        assert!(top + HEIGHT <= base + 1e-4, "head stays under: {top}");
        assert!(top > base - HEIGHT - 0.1, "reached the underside: {top}");
        assert_eq!(path[29].y, 0.0);
    }

    #[test]
    fn a_pad_throws_an_avatar_to_its_apex_and_lands_it_on_a_counter() {
        let mut world = ahead(0.0, 9.0);
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 0.0),
            radius: 0.7,
            y: 0.0,
            boost: launch_speed(12.0),
        });
        let still = heights(Body::default(), &Input::default(), 30, &world);
        let apex = still.iter().map(|b| b.y).fold(0.0, f32::max);
        assert!((apex - 12.0).abs() < 0.6, "apex {apex}");

        let mut body = Body::default();
        let mut top = Body::default();
        for t in 0..60 {
            // Rise clear of the counter's face, then steer over its middle.
            let fwd = if t > 3 && body.pos.y < 2.0 { 1.0 } else { 0.0 };
            body = step(
                body,
                &walk(Vec2::new(fwd, 0.0), 0.0),
                Stride::walk(HIDER_SPEED),
                &world,
            );
            if body.y == 9.0 && body.vy == 0.0 {
                top = body;
                break;
            }
        }
        assert_eq!(top.y, 9.0, "landed on the counter: {body:?}");
        assert!((1.0..3.0).contains(&top.pos.y), "on top of it: {top:?}");
    }

    #[test]
    fn a_pad_does_not_throw_santas_sleigh() {
        let mut world = World::open();
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 0.0),
            radius: 0.7,
            y: 0.0,
            boost: launch_speed(12.0),
        });
        let mut body = Body::default();
        for _ in 0..10 {
            body = step(body, &Input::default(), Stride::fly(SEEKER_SPEED), &world);
        }
        assert_eq!(
            (body.y, body.vy),
            (0.0, 0.0),
            "the sleigh stays down: {body:?}"
        );
        let hider = step(
            Body::default(),
            &Input::default(),
            Stride::walk(HIDER_SPEED),
            &world,
        );
        assert!(
            hider.vy > 0.0,
            "the same pad still throws a hider: {hider:?}"
        );
    }

    #[test]
    fn walking_diagonally_into_a_wall_slides_along_it() {
        let mut world = World::open();
        world.solids.push(Solid::ground(
            Footprint::Aabb(Aabb2 {
                min: Vec2::new(-10.0, 1.0),
                max: Vec2::new(10.0, 2.0),
            }),
            2.0,
        ));
        let mut body = Body::default();
        let yaw = std::f32::consts::FRAC_PI_4;
        for _ in 0..40 {
            body = step(
                body,
                &walk(Vec2::new(1.0, 0.0), yaw),
                Stride::walk(HIDER_SPEED),
                &world,
            );
        }
        assert!(
            (body.pos.y - (1.0 - RADIUS)).abs() < 0.01,
            "pressed against the wall: {body:?}"
        );
        assert!(body.pos.x > 4.0, "slid along it: {body:?}");
    }

    #[test]
    fn seeker_covers_exactly_1_4_times_the_hider_distance() {
        let world = World::open();
        let input = walk(Vec2::new(1.0, 0.0), 0.0);
        let (mut h, mut s) = (Body::default(), Body::default());
        for _ in 0..20 {
            h = step(h, &input, Stride::walk(HIDER_SPEED), &world);
            s = step(s, &input, Stride::walk(SEEKER_SPEED), &world);
        }
        assert!((h.pos.y - 4.0).abs() < 1e-4, "hider makes 4 u/s: {h:?}");
        assert!((s.pos.y / h.pos.y - 1.4).abs() < 1e-5, "{s:?} vs {h:?}");
        assert!((SEEKER_SPEED / HIDER_SPEED - 1.4).abs() < 1e-6);
    }

    #[test]
    fn diagonal_input_is_no_faster_than_straight() {
        let world = World::open();
        let diag = walk(Vec2::new(1.0, 1.0), 0.3).clamped();
        let straight = walk(Vec2::new(1.0, 0.0), 0.3);
        let a = step(Body::default(), &diag, Stride::walk(HIDER_SPEED), &world);
        let b = step(
            Body::default(),
            &straight,
            Stride::walk(HIDER_SPEED),
            &world,
        );
        assert!((a.pos.length() - b.pos.length()).abs() < 1e-5);
    }
}
