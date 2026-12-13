//! Bot brains. Each tick a brain looks at the room and returns an `Input`,
//! which goes through the same `physics::step` as a human's.

use std::collections::BTreeMap;

use crate::geom::{Vec2, facing, right, yaw_toward};
use crate::model::{AvatarState, Body, Difficulty, Input, Phase, PlayerId, Role, Status, Tick};
use crate::physics::{GRAVITY, JUMP_APEX, RADIUS, STEP_UP};
use crate::rng::Rng;
use crate::rules::{CATCH_HEIGHT, DT, TICK_HZ, Tuning, in_sight};
use crate::world::PAD_RADIUS;
use crate::world::nav::NavGrid;
use crate::world::{HANG_COLUMNS, Solid, World, tree_slot};

/// How far a hider goes to thaw a frozen teammate.
const RESCUE_DIST: f32 = 30.0;
/// Exploration memory is a grid of squares this wide.
const REGION: f32 = 5.0;
const WAYPOINT_REACHED: f32 = 0.3;
/// Ticks of no progress before a bot gives up on its path.
const STUCK_TICKS: u32 = 10;
/// A seeker jumps for a hider this far above its feet, within reach.
const JUMP_FOR: f32 = 0.3;
/// What bots told their side last tick and before: by the side and whom
/// they saw, where and when. Only Extreme bots tell or listen.
pub(crate) type Intel = BTreeMap<(Role, PlayerId), (Vec2, Tick)>;

/// How long the room keeps what a bot told.
pub(crate) const INTEL_TICKS: u32 = 8 * TICK_HZ;

/// What a brain may see of the room this tick.
pub(crate) struct Senses<'a> {
    pub me: AvatarState,
    pub now: Tick,
    pub phase: Phase,
    pub avatars: &'a [AvatarState],
    pub world: &'a World,
    pub nav: &'a NavGrid,
    pub tuning: Tuning,
    /// What bots on every side have told.
    pub intel: &'a Intel,
}

impl Senses<'_> {
    /// The freshest sighting the brain's side told of a rival still in
    /// play, if newer than `memory` ticks.
    fn tip(&self, memory: u32) -> Option<(Vec2, Tick)> {
        let me = self.me;
        self.avatars
            .iter()
            .filter(|a| a.status == Status::Active && a.role != me.role)
            .filter_map(|a| self.intel.get(&(me.role, a.id)))
            .filter(|(_, at)| at.plus(memory) > self.now)
            .max_by_key(|(_, at)| *at)
            .copied()
    }
}

impl Senses<'_> {
    fn sees(&self, target: Body, dist: f32, half_angle: Option<f32>) -> bool {
        let to = target.pos - self.me.body.pos;
        let d = to.length();
        d < dist
            && half_angle.is_none_or(|h| facing(self.me.body.yaw).dot(to) >= d * h.cos())
            && in_sight(self.me.body, target, self.world)
    }
}

/// What a brain at one `Difficulty` may do.
#[derive(Copy, Clone, Debug)]
struct Skill {
    /// How far a bot sees a rival.
    view_dist: f32,
    /// Half a seeker's field of view, in radians.
    fov_half: f32,
    /// A hider bolts when it sees the seeker this close.
    flee_dist: f32,
    /// Ticks a seeker watches a hider it is not chasing before it gives chase.
    react: u32,
    /// Ticks a seeker keeps hunting a hider after losing sight of it.
    memory: u32,
    /// The share of a hider's run ahead that a seeker leads it by.
    lead: f32,
    /// A searching seeker prefers stale regions, covered cells, and ground
    /// no other seeker is on.
    thorough: bool,
    /// How far, in radians, a searching seeker glances either side of
    /// where it walks.
    scan: f32,
    /// A hider flees out of sight rather than just away, picks cover few
    /// places can see, slips off from a seeker heading its way, and leaves
    /// a guarded teammate frozen.
    sly: bool,
    /// The bot tells its side whom it sees, and acts on what they tell.
    share: bool,
    /// Cells a hider weighs when choosing cover, and a searching seeker
    /// when choosing where to search next.
    hide_picks: u32,
    search_picks: u32,
    /// The chance a seeker with nowhere better to go checks the tree while
    /// anything is frozen under it, for rescuers.
    guard: f32,
}

impl Skill {
    fn of(level: Difficulty) -> Skill {
        let medium = Skill {
            view_dist: 15.0,
            fov_half: 35f32.to_radians(),
            flee_dist: 8.0,
            react: 0,
            memory: 0,
            lead: 0.0,
            thorough: false,
            scan: 0.0,
            sly: false,
            share: false,
            hide_picks: 40,
            search_picks: 12,
            guard: 0.35,
        };
        match level {
            Difficulty::Easy => Skill {
                view_dist: 11.0,
                fov_half: 25f32.to_radians(),
                flee_dist: 4.0,
                react: 12,
                hide_picks: 4,
                guard: 0.15,
                ..medium
            },
            Difficulty::Medium => medium,
            Difficulty::Hard => Skill {
                memory: 4 * TICK_HZ,
                lead: 0.7,
                thorough: true,
                scan: 0.6,
                sly: true,
                search_picks: 24,
                guard: 0.5,
                ..medium
            },
            Difficulty::Extreme => Skill {
                view_dist: 18.0,
                fov_half: 40f32.to_radians(),
                flee_dist: 10.0,
                memory: 8 * TICK_HZ,
                lead: 1.0,
                thorough: true,
                scan: 0.8,
                sly: true,
                share: true,
                hide_picks: 80,
                search_picks: 40,
                ..medium
            },
        }
    }
}

#[derive(Debug)]
pub(crate) struct Brain {
    skill: Skill,
    mind: Mind,
    path: Vec<Vec2>,
    last_pos: Vec2,
    stuck: u32,
    /// The hider a seeker has been watching, and for how many ticks.
    glimpse: Option<(PlayerId, u32)>,
    /// The last sighting of each hider a seeker has had in its sights.
    seen: BTreeMap<PlayerId, Sighting>,
}

/// Where a bot last saw a hider, and its velocity then, per second.
#[derive(Copy, Clone, Debug)]
struct Sighting {
    pos: Vec2,
    vel: Vec2,
    at: Tick,
}

/// Faster than anyone runs: a jump this fast between sightings was a pad's
/// throw or a glitch, not a run.
const MAX_RUN: f32 = 12.0;

/// Records seeing `a` at `now`. Velocity comes from a sighting a few ticks
/// before, smoothed, so one bump on a wall does not throw it.
fn spot(seen: &mut BTreeMap<PlayerId, Sighting>, a: &AvatarState, now: Tick) {
    let vel = match seen.get(&a.id) {
        Some(was) if was.at == now => return,
        Some(was) if (1..=4).contains(&was.at.until(now)) => {
            let secs = was.at.until(now) as f32 * DT;
            let run = (a.body.pos - was.pos) * (1.0 / secs);
            if run.length() > MAX_RUN {
                Vec2::ZERO
            } else {
                (was.vel + run) * 0.5
            }
        }
        _ => Vec2::ZERO,
    };
    seen.insert(
        a.id,
        Sighting {
            pos: a.body.pos,
            vel,
            at: now,
        },
    );
}

/// A seeker combing the ground around `near` for a hider it lost, until
/// `until`.
#[derive(Copy, Clone, Debug)]
struct Hunt {
    near: Vec2,
    until: Tick,
}

#[derive(Debug)]
enum Mind {
    /// Explores, remembering which regions it has stood in.
    Seeker {
        /// The tick it last stood in each region.
        visited: BTreeMap<usize, Tick>,
        chasing: Option<PlayerId>,
        boarding: Option<Board>,
        hunt: Option<Hunt>,
    },
    Hider(Hide),
}

/// A seeker on its way up to a hider out of jumping reach: walking to the
/// pad, then in the air steering for `target`, just inside the near edge of
/// what the hider stands on.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Board {
    pad: Vec2,
    target: Vec2,
    hider: Vec2,
}

/// How far inside the edge of the hider's surface a boarding seeker aims.
const LAND_INSET: f32 = 1.0;
/// The share of a throw's flat reach a boarding seeker counts on: it can't
/// cross a counter's face until it has risen past the top.
const LAND_REACH: f32 = 0.6;
/// How far past the edge of its surface a seeker steps to drop to a hider.
const STEP_OFF: f32 = RADIUS + 0.5;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Hide {
    /// No spot chosen yet.
    Choosing,
    /// Walking to cover or holding it.
    Covered,
    /// Running from a seeker it saw, until `until`.
    Fleeing { until: Tick },
    /// Off to thaw a frozen teammate.
    Rescue(PlayerId),
}

impl Brain {
    pub fn new(role: Role, level: Difficulty) -> Brain {
        Brain {
            skill: Skill::of(level),
            mind: match role {
                Role::Seeker => Mind::Seeker {
                    visited: BTreeMap::new(),
                    chasing: None,
                    boarding: None,
                    hunt: None,
                },
                Role::Hider => Mind::Hider(Hide::Choosing),
            },
            path: Vec::new(),
            last_pos: Vec2::ZERO,
            stuck: 0,
            glimpse: None,
            seen: BTreeMap::new(),
        }
    }

    /// Tells `intel` whom this bot saw this tick, if it shares.
    pub fn tell(&self, s: &Senses, intel: &mut Intel) {
        if !self.skill.share {
            return;
        }
        for (&id, seen) in &self.seen {
            if seen.at == s.now {
                intel.insert((s.me.role, id), (seen.pos, seen.at));
            }
        }
    }

    pub fn think(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        let me = s.me;
        let skill = self.skill;
        if me.status != Status::Active {
            return still(me.body.yaw);
        }
        if !self.path.is_empty() && me.body.pos.distance(self.last_pos) < 0.02 {
            self.stuck += 1;
        } else {
            self.stuck = 0;
        }
        if self.stuck > STUCK_TICKS {
            self.path.clear();
            self.stuck = 0;
        }
        self.last_pos = me.body.pos;
        match &mut self.mind {
            Mind::Seeker {
                visited,
                chasing,
                boarding,
                hunt,
            } => {
                let Phase::Seeking { .. } = s.phase else {
                    return still(me.body.yaw);
                };
                if let Some(r) = region(s.world, me.body.pos) {
                    visited.insert(r, s.now);
                }
                if let Some(b) = *boarding {
                    if me.body.vy != 0.0 {
                        return toward(me.body.pos, b.target);
                    }
                    let landed_high = me.body.y > STEP_UP;
                    let gave_up = self.path.is_empty() && me.body.pos.distance(b.pad) > PAD_RADIUS;
                    if landed_high {
                        // The hider may be out of sight from up here; go to
                        // where it was.
                        *boarding = None;
                        *chasing = None;
                        self.path = vec![b.hider];
                    } else if gave_up {
                        *boarding = None;
                    } else {
                        return self.follow(me.body.pos, me.body.yaw);
                    }
                }
                let target = s
                    .avatars
                    .iter()
                    .filter(|a| a.role == Role::Hider && a.status == Status::Active)
                    .filter(|a| {
                        let fov = (*chasing != Some(a.id)).then_some(skill.fov_half);
                        s.sees(a.body, skill.view_dist, fov)
                    })
                    .min_by(|a, b| {
                        let (da, db) = (
                            a.body.pos.distance(me.body.pos),
                            b.body.pos.distance(me.body.pos),
                        );
                        da.total_cmp(&db)
                    });
                // A hider newly in view is chased only once it has been
                // watched for `react` ticks running.
                let target = match target {
                    Some(t) if *chasing != Some(t.id) && skill.react > 0 => {
                        let n = match self.glimpse {
                            Some((id, n)) if id == t.id => n + 1,
                            _ => 1,
                        };
                        self.glimpse = Some((t.id, n));
                        (n > skill.react).then_some(t)
                    }
                    t => {
                        self.glimpse = None;
                        t
                    }
                };
                if let Some(t) = target {
                    *hunt = None;
                    spot(&mut self.seen, t, s.now);
                    let above = t.body.y - me.body.y;
                    if above > JUMP_APEX + JUMP_FOR {
                        if let Some((pad, target, path)) = board(s, t.body) {
                            *chasing = Some(t.id);
                            *boarding = Some(Board {
                                pad,
                                target,
                                hider: t.body.pos,
                            });
                            self.path = path;
                            return self.follow(me.body.pos, me.body.yaw);
                        }
                        // No pad throws far enough: walking at it only bumps
                        // its wall or bounces on pads, so keep searching.
                    } else {
                        *chasing = Some(t.id);
                        self.path.clear();
                        if -above >= CATCH_HEIGHT {
                            // Walking at a hider at the foot of a counter
                            // paces its lip forever; step off beside the
                            // hider instead, and once off, drop straight down.
                            return match standing_on(s.world, me.body) {
                                Some(top) => {
                                    toward(me.body.pos, top.shape.clear(t.body.pos, STEP_OFF))
                                }
                                None => still(yaw_toward(t.body.pos - me.body.pos)),
                            };
                        }
                        if crosses_pad(s.world, me.body, t.body.pos)
                            && let Some(c) = s.nav.nearest_walkable(t.body.pos)
                            && let Some(mut path) = s.nav.path(me.body.pos, c)
                        {
                            // Straight at it would throw us over its head.
                            path.push(t.body.pos);
                            self.path = path;
                            return self.follow(me.body.pos, me.body.yaw);
                        }
                        let near = t.body.pos.distance(me.body.pos) < s.tuning.catch_dist;
                        let meet = intercept(s, t, self.seen.get(&t.id), skill.lead);
                        return Input {
                            jump: near && above > JUMP_FOR,
                            ..toward(me.body.pos, meet)
                        };
                    }
                }
                if let Some(id) = chasing.take() {
                    self.path.clear();
                    // Out of sight is not out of mind: head where it was
                    // going, then comb the cover around there.
                    if skill.memory > 0
                        && let Some(seen) = self.seen.get(&id)
                    {
                        let gone = seen.at.until(s.now) as f32 * DT;
                        let near = seen.pos + seen.vel * ((gone + 1.0).min(2.5) * skill.lead);
                        *hunt = Some(Hunt {
                            near,
                            until: seen.at.plus(skill.memory),
                        });
                        self.path = s
                            .nav
                            .nearest_walkable(near)
                            .and_then(|c| s.nav.path(me.body.pos, c))
                            .unwrap_or_default();
                    }
                }
                if hunt.is_some_and(|h| s.now >= h.until) {
                    *hunt = None;
                }
                if hunt.is_none()
                    && skill.share
                    && let Some((near, at)) = s.tip(skill.memory)
                {
                    // A teammate saw one: go and look.
                    *hunt = Some(Hunt {
                        near,
                        until: at.plus(skill.memory),
                    });
                    self.path = s
                        .nav
                        .nearest_walkable(near)
                        .and_then(|c| s.nav.path(me.body.pos, c))
                        .unwrap_or_default();
                }
                if self.path.is_empty() {
                    let jailed = s.avatars.iter().any(|a| a.status == Status::Frozen);
                    self.path = match *hunt {
                        Some(h) => sweep(s, h.near, rng),
                        None if jailed && rng.chance(skill.guard) => {
                            {
                            let p = tree_slot(rng.below(HANG_COLUMNS));
                            sweep(s, Vec2::new(p.x, p.z) * 1.6, rng)
                        }
                        }
                        None => explore(s, visited, skill, rng),
                    }
                    .unwrap_or_default();
                }
            }
            Mind::Hider(hide) => {
                let nearest = |a: &&AvatarState, b: &&AvatarState| {
                    let (da, db) = (
                        a.body.pos.distance(me.body.pos),
                        b.body.pos.distance(me.body.pos),
                    );
                    da.total_cmp(&db)
                };
                let seekers = s.avatars.iter().filter(|a| a.role == Role::Seeker);
                let seeker = seekers.clone().min_by(nearest);
                // A sly hider also slips off from a seeker it sees farther
                // out that is heading its way.
                let coming = |k: &AvatarState| {
                    let to_me = (me.body.pos - k.body.pos).normalize_or_zero();
                    skill.sly
                        && facing(k.body.yaw).dot(to_me) > 0.7
                        && s.sees(k.body, skill.view_dist, None)
                };
                let threat = seekers
                    .clone()
                    .filter(|_| matches!(s.phase, Phase::Seeking { .. }))
                    .filter(|k| {
                        k.status == Status::Active
                            && (s.sees(k.body, skill.flee_dist, None) || coming(k))
                    })
                    .min_by(nearest);
                let guarded = |f: &AvatarState| {
                    skill.sly
                        && seekers.clone().any(|k| {
                            k.status == Status::Active
                                && k.body.pos.distance(f.body.pos) < skill.flee_dist
                                && s.sees(k.body, skill.view_dist, None)
                        })
                };
                let frozen = s
                    .avatars
                    .iter()
                    .filter(|a| a.status == Status::Frozen)
                    .filter(|a| a.body.pos.distance(me.body.pos) < RESCUE_DIST)
                    .filter(|a| !guarded(a))
                    .min_by(nearest);
                match (*hide, threat) {
                    (Hide::Fleeing { until }, _) if s.now < until && !self.path.is_empty() => {}
                    (_, Some(k)) => {
                        self.path = flee(s, k.body, skill.sly, rng).unwrap_or_default();
                        *hide = Hide::Fleeing {
                            until: s.now.plus(20),
                        };
                    }
                    (_, None) => match *hide {
                        Hide::Rescue(was) if frozen.is_some_and(|f| f.id == was) => {}
                        _ if let Some(f) = frozen => {
                            self.path = rescue(s, f.body.pos).unwrap_or_default();
                            *hide = Hide::Rescue(f.id);
                        }
                        Hide::Rescue(_) => *hide = Hide::Choosing,
                        Hide::Choosing => {
                            let from = seeker.map_or(me.body.pos, |k| k.body.pos);
                            self.path = cover(s, from, skill, rng).unwrap_or_default();
                            *hide = Hide::Covered;
                        }
                        Hide::Fleeing { .. } => *hide = Hide::Covered,
                        Hide::Covered => {}
                    },
                }
            }
        }
        let walk = self.follow(me.body.pos, me.body.yaw);
        match self.mind {
            Mind::Seeker {
                chasing: None,
                boarding: None,
                ..
            } if skill.scan > 0.0 => glance(walk, s.now, skill.scan),
            _ => walk,
        }
    }

    fn follow(&mut self, pos: Vec2, yaw: f32) -> Input {
        while self
            .path
            .first()
            .is_some_and(|w| w.distance(pos) < WAYPOINT_REACHED)
        {
            self.path.remove(0);
        }
        match self.path.first() {
            Some(&w) => toward(pos, w),
            None => still(yaw),
        }
    }
}

/// Ticks for one look left and right.
const SCAN_TICKS: u32 = 2 * TICK_HZ;

/// `walk` looking up to `scan` radians either side of the way it goes, the
/// look swinging with `now`, and still going the same way.
fn glance(walk: Input, now: Tick, scan: f32) -> Input {
    if walk.mv == Vec2::ZERO {
        return walk;
    }
    let phase = (now.0 % SCAN_TICKS) as f32 / SCAN_TICKS as f32;
    let yaw = walk.yaw + scan * (phase * std::f32::consts::TAU).sin();
    let way = facing(walk.yaw) * walk.mv.x + right(walk.yaw) * walk.mv.y;
    Input {
        yaw,
        mv: Vec2::new(way.dot(facing(yaw)), way.dot(right(yaw))),
        ..walk
    }
}

fn still(yaw: f32) -> Input {
    Input {
        tick: Tick(0),
        mv: Vec2::ZERO,
        yaw,
        jump: false,
        dive: false,
    }
}

fn toward(from: Vec2, to: Vec2) -> Input {
    Input {
        tick: Tick(0),
        mv: Vec2::new(1.0, 0.0),
        yaw: yaw_toward(to - from),
        jump: false,
        dive: false,
    }
}

/// A pad at our level whose throw lands on a surface at `target`'s height,
/// the landing nearest the hider, where to steer in the air, and a path
/// onto the pad.
///
/// Steering at the hider itself carries a seeker along a counter's face
/// rather than over it when the hider is far down the counter, and a pad
/// too far from any surface at that height lands it back on the floor.
/// Either way it boarded again forever. Aiming just inside the nearest edge
/// of a surface in reach lands it on top, and from there it walks.
fn board(s: &Senses, target: Body) -> Option<(Vec2, Vec2, Vec<Vec2>)> {
    let me = s.me.body;
    let pace = s.tuning.speed(s.me.role);
    let tops: Vec<&Solid> = s
        .world
        .solids
        .iter()
        .filter(|o| (o.height - target.y).abs() <= STEP_UP && roomy(o))
        .collect();
    let (pad, landing) = s
        .world
        .pads
        .iter()
        .filter(|d| (d.y - me.y).abs() <= STEP_UP)
        .filter_map(|d| {
            let reach = LAND_REACH * pace * airtime(d.boost, target.y + JUMP_FOR - d.y)?;
            let landing = tops
                .iter()
                .map(|o| {
                    let edge = o.shape.closest(d.center);
                    edge + (edge - d.center).normalize_or_zero() * LAND_INSET
                })
                .filter(|l| l.distance(d.center) <= reach)
                .min_by(|a, b| a.distance(target.pos).total_cmp(&b.distance(target.pos)))?;
            Some((d, landing))
        })
        .min_by(|a, b| {
            let cost = |(d, l): &(&crate::world::Pad, Vec2)| {
                l.distance(target.pos) + d.center.distance(me.pos)
            };
            cost(a).total_cmp(&cost(b))
        })?;
    let near = s.nav.nearest_walkable(pad.center)?;
    let mut path = s.nav.path(me.pos, near)?;
    path.push(pad.center);
    Some((pad.center, landing, path))
}

/// Whether an avatar fits on top of `o`, unlike a door seam or a handle.
fn roomy(o: &Solid) -> bool {
    let b = o.shape.bounds();
    (b.max.x - b.min.x).min(b.max.y - b.min.y) >= 2.0 * RADIUS
}

/// Seconds from leaving the ground at `vy` until falling back through
/// `rise` above it, or `None` if the throw never gets that high.
fn airtime(vy: f32, rise: f32) -> Option<f32> {
    let disc = vy * vy - 2.0 * GRAVITY * rise;
    (disc >= 0.0).then(|| (vy + disc.sqrt()) / GRAVITY)
}

/// Whether walking straight from `body` to `to` steps on a pad at its level.
fn crosses_pad(world: &World, body: Body, to: Vec2) -> bool {
    let d = to - body.pos;
    let len2 = d.dot(d);
    world
        .pads
        .iter()
        .filter(|p| (p.y - body.y).abs() <= STEP_UP)
        .any(|p| {
            let t = if len2 > 0.0 {
                ((p.center - body.pos).dot(d) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (body.pos + d * t).distance(p.center) < p.radius + RADIUS
        })
}

/// The solid whose top `body` stands on, if not the ground.
fn standing_on(world: &World, body: Body) -> Option<&Solid> {
    world
        .solids
        .iter()
        .filter(|o| o.shape.distance(body.pos) < RADIUS && (o.height - body.y).abs() <= STEP_UP)
        .max_by(|a, b| a.height.total_cmp(&b.height))
}

/// Which `REGION`-wide square of `world` holds `p`, numbered row by row.
fn region(world: &World, p: Vec2) -> Option<usize> {
    let b = world.bounds;
    let cols = ((b.max.x - b.min.x) / REGION).ceil() as i32;
    let rows = ((b.max.y - b.min.y) / REGION).ceil() as i32;
    let x = ((p.x - b.min.x) / REGION).floor() as i32;
    let y = ((p.y - b.min.y) / REGION).floor() as i32;
    (x >= 0 && y >= 0 && x < cols && y < rows).then(|| (y * cols + x) as usize)
}

/// Where to run to meet `t`. With `lead` 0, straight at it. Otherwise on
/// a constant bearing: match `lead` of its sideways run and spend the rest
/// of our pace closing, so a hider crossing in front is cut off and one
/// running straight away is chased straight. Close in, straight at it,
/// since a catch needs it in front of us.
fn intercept(s: &Senses, t: &AvatarState, seen: Option<&Sighting>, lead: f32) -> Vec2 {
    let me = s.me.body.pos;
    let to = t.body.pos - me;
    let dist = to.length();
    let Some(seen) = seen else {
        return t.body.pos;
    };
    if lead <= 0.0 || dist < s.tuning.catch_dist * 1.5 {
        return t.body.pos;
    }
    let along = to * (1.0 / dist);
    let side = (seen.vel - along * seen.vel.dot(along)) * lead;
    let pace = s.tuning.speed(s.me.role);
    let left = pace * pace - side.dot(side);
    if left <= 0.0 {
        return t.body.pos;
    }
    let heading = side + along * left.sqrt();
    let aim = me + heading * (dist / pace);
    match s.nav.cell(me + heading.normalize_or_zero() * 1.0) {
        Some(c) if s.nav.walkable(c) => aim,
        _ => t.body.pos,
    }
}

/// How far around a lost hider's likely spot a seeker combs.
const SWEEP: f32 = 8.0;

/// A path to a covered cell near `near`, where a lost hider may have ducked.
fn sweep(s: &Senses, near: Vec2, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..12 {
        let p = near + Vec2::new(rng.range(-SWEEP, SWEEP), rng.range(-SWEEP, SWEEP));
        let Some(c) = s.nav.cell(p).filter(|&c| s.nav.walkable(c)) else {
            continue;
        };
        let at = s.nav.center(c);
        if at.distance(me) < 2.0 {
            continue;
        }
        let score = s.nav.cover(c, 2) as f32 - at.distance(near) * 0.3;
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me, best?.1)
}

/// Seconds away after which a region counts as unsearched.
const STALE_SECS: u32 = 30;

/// A path to a reachable cell, preferring regions not yet visited. A
/// thorough searcher prefers the regions it has been away from longest,
/// covered cells where hiders tuck in, and ground no other seeker is on.
fn explore(
    s: &Senses,
    visited: &BTreeMap<usize, Tick>,
    skill: Skill,
    rng: &mut Rng,
) -> Option<Vec<Vec2>> {
    let me = s.me;
    let thorough = skill.thorough;
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..skill.search_picks {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        let last = region(s.world, at).and_then(|r| visited.get(&r));
        let near = at.distance(me.body.pos) * 0.5;
        let score = if thorough {
            let away = last.map_or(STALE_SECS, |t| t.until(s.now) / TICK_HZ);
            let crowded = s.avatars.iter().any(|a| {
                a.id != me.id && a.role == me.role && a.body.pos.distance(at) < 2.0 * REGION
            });
            away.min(STALE_SECS) as f32 * 3.0 + s.nav.cover(c, 2) as f32 * 4.0
                - near
                - if crowded { 60.0 } else { 0.0 }
        } else {
            (if last.is_none() { 100.0 } else { 0.0 }) - near
        };
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me.body.pos, best?.1)
}

/// A path to a frozen teammate at `at`, ending on it.
fn rescue(s: &Senses, at: Vec2) -> Option<Vec<Vec2>> {
    let mut path = s.nav.path(s.me.body.pos, s.nav.nearest_walkable(at)?)?;
    path.push(at);
    Some(path)
}

/// A path to a cell surrounded by solids and far from `seeker`, preferring
/// cells it can reach before hiding ends. A sly
/// hider also shuns cells open to view from many places.
fn cover(s: &Senses, seeker: Vec2, skill: Skill, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let left = match s.phase {
        Phase::Hiding { until } => s.now.until(until),
        _ => 0,
    };
    let reach = (left as f32 * s.tuning.hider_speed * DT * 0.6).max(3.0);
    let watch: Vec<Body> = if skill.sly {
        (0..8)
            .filter_map(|_| s.nav.random_reachable(rng))
            .map(|c| on_ground(s.nav.center(c)))
            .collect()
    } else {
        Vec::new()
    };
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..skill.hide_picks {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        let far = at.distance(s.me.body.pos);
        let late = if far > reach { 100.0 + far } else { 0.0 };
        let seen_from = watch
            .iter()
            .filter(|w| in_sight(**w, on_ground(at), s.world))
            .count();
        let score =
            s.nav.cover(c, 2) as f32 + at.distance(seeker) * 0.3 - late - seen_from as f32 * 3.0;
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(s.me.body.pos, best?.1)
}

/// A body standing on the ground at `pos`.
fn on_ground(pos: Vec2) -> Body {
    Body {
        pos,
        ..Body::default()
    }
}

/// A path to the sampled cell farthest from `seeker` that does not lie
/// past it. A `sly` hider would rather reach a cell out of the seeker's
/// sight, and soon.
fn flee(s: &Senses, seeker: Body, sly: bool, rng: &mut Rng) -> Option<Vec<Vec2>> {
    let me = s.me.body.pos;
    let away = (me - seeker.pos).normalize_or_zero();
    let mut best: Option<(f32, usize)> = None;
    for _ in 0..30 {
        let c = s.nav.random_reachable(rng)?;
        let at = s.nav.center(c);
        if (at - me).dot(away) < 0.0 {
            continue;
        }
        let score = if sly {
            let hidden = !in_sight(seeker, on_ground(at), s.world);
            at.distance(seeker.pos) * 0.5 - at.distance(me) * 0.5 + if hidden { 25.0 } else { 0.0 }
        } else {
            at.distance(seeker.pos)
        };
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, c));
        }
    }
    s.nav.path(me, best?.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics;
    use crate::rules::{SEEKER_SPEED, can_catch};

    const NO_INTEL: &Intel = &BTreeMap::new();

    fn avatar(id: u32, role: Role, pos: Vec2) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body {
                pos,
                ..Body::default()
            },
            role,
            status: Status::Active,
        }
    }

    /// What a bot sees at tick `now` of a long seek on an open map.
    fn senses<'a>(
        me: AvatarState,
        avatars: &'a [AvatarState],
        world: &'a World,
        nav: &'a NavGrid,
        now: u32,
    ) -> Senses<'a> {
        Senses {
            me,
            now: Tick(now),
            phase: Phase::Seeking {
                until: Tick(10_000),
            },
            avatars,
            world,
            nav,
            tuning: Tuning::default(),
            intel: NO_INTEL,
        }
    }

    /// The first tick, within 30, that a still seeker at `level` gives chase
    /// to a still hider `dist` straight ahead.
    fn notices(level: Difficulty, dist: f32) -> Option<u32> {
        let world = World::open();
        let nav = NavGrid::new(&world);
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, dist));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let avatars = [seeker, hider];
        let mut brain = Brain::new(Role::Seeker, level);
        let mut rng = Rng::new(1);
        (0..30).find(|&t| {
            brain.think(&senses(seeker, &avatars, &world, &nav, t), &mut rng);
            matches!(
                brain.mind,
                Mind::Seeker {
                    chasing: Some(_),
                    ..
                }
            )
        })
    }

    #[test]
    fn an_easy_seeker_bot_sees_less_far_and_chases_late() {
        assert_eq!(notices(Difficulty::Medium, 13.0), Some(0));
        assert_eq!(notices(Difficulty::Easy, 13.0), None, "beyond its sight");
        assert_eq!(notices(Difficulty::Medium, 6.0), Some(0));
        assert_eq!(notices(Difficulty::Easy, 6.0), Some(12), "a beat late");
    }

    /// The pursuit routes are laid out for a seeker a tenth faster than the
    /// hider, so they test a bot's memory and cut-offs, not its speed.
    const CHASE_SPEED: f32 = crate::rules::HIDER_SPEED * 1.1;

    /// Runs a bot seeker at `level` after a hider walking `route` at hider
    /// speed, then standing at its end. The tick of the catch, if any.
    fn pursue(
        level: Difficulty,
        world: &World,
        seeker_at: Vec2,
        route: &[Vec2],
        ticks: u32,
        seed: u64,
    ) -> Option<u32> {
        let nav = NavGrid::new(world);
        let mut rng = Rng::new(seed);
        let mut brain = Brain::new(Role::Seeker, level);
        let mut hider = avatar(2, Role::Hider, route[0]);
        let mut seeker = facing_toward(avatar(1, Role::Seeker, seeker_at), hider);
        let mut leg = 1;
        let step = crate::rules::HIDER_SPEED * DT;
        (0..ticks).find(|&t| {
            if let Some(&to) = route.get(leg) {
                let d = to - hider.body.pos;
                if d.length() <= step {
                    hider.body.pos = to;
                    leg += 1;
                } else {
                    hider.body.pos = hider.body.pos + d.normalize_or_zero() * step;
                }
            }
            let avatars = [seeker, hider];
            let input = brain
                .think(&senses(seeker, &avatars, world, &nav, t), &mut rng)
                .clamped();
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(CHASE_SPEED),
                world,
            );
            can_catch(seeker.body, hider.body, world, Tuning::default())
        })
    }

    #[test]
    fn a_hard_seeker_bot_follows_a_hider_who_ducks_behind_a_wall() {
        let mut world = World::open();
        let block = crate::geom::Aabb2 {
            min: Vec2::new(-2.0, 10.0),
            max: Vec2::new(14.0, 13.0),
        };
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(block),
            3.0,
        ));
        // East past the block, north round its end, and back west behind it.
        let route = [
            Vec2::new(2.0, 8.0),
            Vec2::new(15.5, 8.0),
            Vec2::new(15.5, 15.0),
            Vec2::new(9.0, 15.0),
        ];
        let at = |level, seed| pursue(level, &world, Vec2::new(0.0, -5.0), &route, 200, seed);
        for seed in 1..=6 {
            assert!(at(Difficulty::Hard, seed).is_some(), "seed {seed}: lost it");
        }
        // A medium seeker forgets the hider the moment it is out of sight.
        let lost = (1..=6)
            .filter(|&seed| at(Difficulty::Medium, seed).is_none())
            .count();
        assert!(lost >= 3, "medium lost it on only {lost} seeds");
    }

    #[test]
    fn a_hard_seeker_bot_cuts_off_a_hider_running_across_its_path() {
        let world = World::open();
        let route = [Vec2::new(-15.0, 10.0), Vec2::new(19.0, 10.0)];
        let at = |level| pursue(level, &world, Vec2::new(-6.0, 0.0), &route, 400, 1);
        let (Some(medium), Some(hard)) = (at(Difficulty::Medium), at(Difficulty::Hard)) else {
            panic!("a crossing hider got away");
        };
        assert!(hard < medium, "hard caught at {hard}, medium at {medium}");
    }

    #[test]
    fn a_hard_seeker_bot_glances_aside_and_spots_a_hider_off_its_path() {
        let world = World::open();
        let nav = NavGrid::new(&world);
        // Ahead, but just outside a medium seeker's view of a walk due north,
        // and only further out as it walks.
        let hider = avatar(2, Role::Hider, Vec2::new(9.0, 11.0));
        let spots = |level| {
            let mut brain = Brain::new(Role::Seeker, level);
            brain.path = vec![Vec2::new(0.0, 15.0)];
            let mut seeker = avatar(1, Role::Seeker, Vec2::ZERO);
            let mut rng = Rng::new(1);
            let mut heading = Vec2::ZERO;
            for t in 0..30 {
                let avatars = [seeker, hider];
                let input = brain
                    .think(&senses(seeker, &avatars, &world, &nav, t), &mut rng)
                    .clamped();
                if matches!(
                    brain.mind,
                    Mind::Seeker {
                        chasing: Some(_),
                        ..
                    }
                ) {
                    return true;
                }
                let before = seeker.body.pos;
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::walk(SEEKER_SPEED),
                    &world,
                );
                heading = heading + (seeker.body.pos - before);
            }
            // Searching or not, it kept to its path.
            assert!(
                heading.x.abs() < 0.05 * heading.y,
                "{level:?} went {heading:?}"
            );
            false
        };
        assert!(!spots(Difficulty::Medium), "medium looks only ahead");
        assert!(spots(Difficulty::Hard), "hard looks around");
    }

    #[test]
    fn a_thorough_seeker_bot_searches_covered_ground_first() {
        let mut world = World::open();
        // A cluttered corner, and open grass everywhere else.
        for (x, y) in [(13.0, 13.0), (16.0, 12.0), (12.0, 16.5), (16.5, 16.5)] {
            let post = crate::geom::Aabb2::centered(Vec2::new(x, y), Vec2::new(0.8, 0.8));
            world.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Aabb(post),
                2.0,
            ));
        }
        let nav = NavGrid::new(&world);
        let seeker = avatar(1, Role::Seeker, Vec2::new(-10.0, -10.0));
        let avatars = [seeker];
        let s = senses(seeker, &avatars, &world, &nav, 0);
        let covered = |thorough| {
            (0..20)
                .filter(|&seed| {
                    let level = if thorough {
                        Difficulty::Hard
                    } else {
                        Difficulty::Medium
                    };
                    let path = explore(&s, &BTreeMap::new(), Skill::of(level), &mut Rng::new(seed));
                    let end = path.and_then(|p| p.last().copied()).expect("a path");
                    nav.cell(end).is_some_and(|c| nav.cover(c, 2) > 0)
                })
                .count()
        };
        let (plain, thorough) = (covered(false), covered(true));
        assert!(thorough >= 15, "thorough ended in cover {thorough} of 20");
        assert!(plain <= 5, "plain ended in cover {plain} of 20");
    }

    #[test]
    fn a_sly_hider_bot_flees_out_of_the_seekers_sight() {
        let mut world = World::open();
        for x in [-12.0, -4.0, 4.0, 12.0] {
            let post = crate::geom::Aabb2::centered(Vec2::new(x, 8.0), Vec2::new(1.5, 1.0));
            world.solids.push(crate::world::Solid::ground(
                crate::geom::Footprint::Aabb(post),
                3.0,
            ));
        }
        let nav = NavGrid::new(&world);
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let seeker = facing_toward(avatar(2, Role::Seeker, Vec2::new(0.0, -6.0)), hider);
        let avatars = [hider, seeker];
        let s = senses(hider, &avatars, &world, &nav, 0);
        let hidden = |sly| {
            (0..20)
                .filter(|&seed| {
                    let path = flee(&s, seeker.body, sly, &mut Rng::new(seed));
                    let end = path.and_then(|p| p.last().copied()).expect("a path");
                    !in_sight(seeker.body, on_ground(end), &world)
                })
                .count()
        };
        let (plain, sly) = (hidden(false), hidden(true));
        assert!(sly >= 18, "sly hid {sly} of 20");
        assert!(plain <= 10, "plain hid {plain} of 20");
    }

    /// How a hider bot at `level`, holding cover at the origin, takes the
    /// room's other avatars.
    fn hider_takes(level: Difficulty, others: &[AvatarState]) -> Hide {
        let world = World::open();
        let nav = NavGrid::new(&world);
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let avatars: Vec<AvatarState> = std::iter::once(hider)
            .chain(others.iter().copied())
            .collect();
        let mut brain = Brain::new(Role::Hider, level);
        brain.mind = Mind::Hider(Hide::Covered);
        let s = senses(hider, &avatars, &world, &nav, 0);
        brain.think(&s, &mut Rng::new(1));
        let Mind::Hider(hide) = brain.mind else {
            unreachable!("a hider stays a hider")
        };
        hide
    }

    #[test]
    fn a_sly_hider_bot_slips_off_from_a_seeker_heading_its_way() {
        let hider = avatar(1, Role::Hider, Vec2::ZERO);
        let seeker = facing_toward(avatar(2, Role::Seeker, Vec2::new(0.0, -12.0)), hider);
        let fled = |level| matches!(hider_takes(level, &[seeker]), Hide::Fleeing { .. });
        assert!(
            !fled(Difficulty::Medium),
            "medium waits for it to come close"
        );
        assert!(fled(Difficulty::Hard), "hard slips off");
        let mut away = seeker;
        away.body.yaw += std::f32::consts::PI;
        assert!(
            !matches!(hider_takes(Difficulty::Hard, &[away]), Hide::Fleeing { .. }),
            "nor bolts from one walking away"
        );
    }

    #[test]
    fn a_sly_hider_bot_leaves_a_guarded_teammate_frozen() {
        let mut mate = avatar(3, Role::Hider, Vec2::new(0.0, 10.0));
        mate.status = Status::Frozen;
        // Beside the frozen hider, looking off to the side.
        let mut guard = avatar(2, Role::Seeker, Vec2::new(2.0, 10.0));
        guard.body.yaw = std::f32::consts::FRAC_PI_2;
        let rescues =
            |level, others: &[AvatarState]| matches!(hider_takes(level, others), Hide::Rescue(_));
        assert!(rescues(Difficulty::Medium, &[mate, guard]));
        assert!(!rescues(Difficulty::Hard, &[mate, guard]));
        assert!(rescues(Difficulty::Hard, &[mate]), "unguarded");
    }

    #[test]
    fn an_extreme_seeker_bot_tells_its_side_whom_it_sees() {
        let world = World::open();
        let nav = NavGrid::new(&world);
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, 6.0));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let avatars = [seeker, hider];
        let told = |level| {
            let mut brain = Brain::new(Role::Seeker, level);
            let s = senses(seeker, &avatars, &world, &nav, 7);
            brain.think(&s, &mut Rng::new(1));
            let mut intel = Intel::new();
            brain.tell(&s, &mut intel);
            intel
        };
        let heard = told(Difficulty::Extreme);
        assert_eq!(
            heard.get(&(Role::Seeker, PlayerId(2))),
            Some(&(hider.body.pos, Tick(7)))
        );
        assert!(told(Difficulty::Hard).is_empty(), "hard keeps it");
    }

    #[test]
    fn an_extreme_seeker_bot_goes_where_a_teammate_saw_a_hider() {
        let world = World::open();
        let nav = NavGrid::new(&world);
        // Far out of its own sight.
        let hider = avatar(2, Role::Hider, Vec2::new(15.0, 15.0));
        let seeker = avatar(1, Role::Seeker, Vec2::new(-15.0, -15.0));
        let avatars = [seeker, hider];
        let mut intel = Intel::new();
        intel.insert((Role::Seeker, hider.id), (hider.body.pos, Tick(20)));
        // A hider's own side's tip about it is no use to a seeker.
        intel.insert((Role::Hider, PlayerId(9)), (Vec2::ZERO, Tick(20)));
        let heads_for = |level, now| {
            let mut brain = Brain::new(Role::Seeker, level);
            let s = Senses {
                intel: &intel,
                ..senses(seeker, &avatars, &world, &nav, now)
            };
            brain.think(&s, &mut Rng::new(1));
            brain.path.last().copied()
        };
        let near_tip = |end: Option<Vec2>| end.is_some_and(|e| e.distance(hider.body.pos) < 1.0);
        assert!(near_tip(heads_for(Difficulty::Extreme, 25)), "goes to look");
        assert!(
            !near_tip(heads_for(Difficulty::Hard, 25)),
            "hard never heard"
        );
        let stale = 20 + 8 * TICK_HZ;
        assert!(!near_tip(heads_for(Difficulty::Extreme, stale)), "old news");
    }

    #[test]
    fn a_hider_that_jumps_across_the_map_is_not_read_as_running_there() {
        let mut seen = BTreeMap::new();
        let mut hider = avatar(2, Role::Hider, Vec2::ZERO);
        spot(&mut seen, &hider, Tick(10));
        hider.body.pos = Vec2::new(0.2, 0.0);
        spot(&mut seen, &hider, Tick(11));
        assert!(seen[&hider.id].vel.x > 0.0, "a step is a run");
        hider.body.pos = Vec2::new(15.0, 9.0);
        spot(&mut seen, &hider, Tick(12));
        assert_eq!(
            seen[&hider.id].vel,
            Vec2::ZERO,
            "a jump across the map is not"
        );
    }

    #[test]
    fn a_bot_seeker_catches_a_stationary_hider_in_an_open_field() {
        let world = World::open();
        let nav = NavGrid::new(&world);
        for (seed, hider_at) in [
            (1, Vec2::new(12.0, -9.0)),
            (2, Vec2::new(-15.0, 14.0)),
            (3, Vec2::new(0.0, -6.0)),
        ] {
            let mut rng = Rng::new(seed);
            let mut brain = Brain::new(Role::Seeker, Difficulty::Medium);
            let mut seeker = avatar(1, Role::Seeker, Vec2::ZERO);
            let hider = avatar(2, Role::Hider, hider_at);
            let phase = Phase::Seeking {
                until: Tick(10_000),
            };
            let caught_at = (0..1200).find(|&t| {
                let avatars = [seeker, hider];
                let senses = Senses {
                    me: seeker,
                    now: Tick(t),
                    phase,
                    avatars: &avatars,
                    world: &world,
                    nav: &nav,
                    tuning: Tuning::default(),
                    intel: NO_INTEL,
                };
                let input = brain.think(&senses, &mut rng).clamped();
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::walk(SEEKER_SPEED),
                    &world,
                );
                can_catch(seeker.body, hider.body, &world, Tuning::default())
            });
            assert!(
                caught_at.is_some(),
                "seed {seed}: hider at {hider_at:?} never caught"
            );
        }
    }

    #[test]
    fn a_bot_seeker_rides_a_pad_up_to_a_hider_on_a_counter() {
        let mut world = World::open();
        let counter = crate::geom::Aabb2::centered(Vec2::new(0.0, 8.0), Vec2::new(2.0, 2.0));
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(counter),
            9.0,
        ));
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 4.9),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(12.0),
        });
        let nav = NavGrid::new(&world);
        let mut rng = Rng::new(4);
        let mut brain = Brain::new(Role::Seeker, Difficulty::Medium);
        let mut seeker = avatar(1, Role::Seeker, Vec2::new(0.0, -6.0));
        let mut hider = avatar(2, Role::Hider, Vec2::new(0.0, 6.8));
        hider.body.y = 9.0;
        let phase = Phase::Seeking {
            until: Tick(10_000),
        };
        let caught_at = (0..600).find(|&t| {
            let avatars = [seeker, hider];
            let senses = Senses {
                me: seeker,
                now: Tick(t),
                phase,
                avatars: &avatars,
                world: &world,
                nav: &nav,
                tuning: Tuning::default(),
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng).clamped();
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(SEEKER_SPEED),
                &world,
            );
            can_catch(seeker.body, hider.body, &world, Tuning::default())
        });
        assert!(
            caught_at.is_some(),
            "never caught; ended at {:?}",
            seeker.body
        );
    }

    fn facing_toward(mut a: AvatarState, b: AvatarState) -> AvatarState {
        a.body.yaw = yaw_toward(b.body.pos - a.body.pos);
        a
    }

    /// Runs a bot seeker after a still hider for up to `ticks`. Returns the
    /// tick of the catch, if any, and how many times the seeker left the
    /// ground going up fast enough to be a pad's throw.
    fn chase(
        world: &World,
        mut seeker: AvatarState,
        hider: AvatarState,
        ticks: u32,
    ) -> (Option<u32>, u32) {
        let nav = NavGrid::new(world);
        let mut rng = Rng::new(4);
        let mut brain = Brain::new(Role::Seeker, Difficulty::Medium);
        let phase = Phase::Seeking {
            until: Tick(10_000),
        };
        let mut throws = 0;
        let caught = (0..ticks).find(|&t| {
            let avatars = [seeker, hider];
            let senses = Senses {
                me: seeker,
                now: Tick(t),
                phase,
                avatars: &avatars,
                world,
                nav: &nav,
                tuning: Tuning::default(),
                intel: NO_INTEL,
            };
            let input = brain.think(&senses, &mut rng).clamped();
            let before = seeker.body.vy;
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::walk(SEEKER_SPEED),
                world,
            );
            if before <= 0.0 && seeker.body.vy > physics::launch_speed(JUMP_APEX) + 1.0 {
                throws += 1;
            }
            can_catch(seeker.body, hider.body, world, Tuning::default())
        });
        (caught, throws)
    }

    #[test]
    fn a_bot_seeker_boards_a_long_counter_once_for_a_hider_at_its_far_end() {
        let mut world = World::open();
        let counter = crate::geom::Aabb2::centered(Vec2::new(0.0, 12.0), Vec2::new(15.0, 3.0));
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(counter),
            9.2,
        ));
        world.pads.push(crate::world::Pad {
            center: Vec2::new(-6.0, counter.min.y - 1.6),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(12.2),
        });
        // Near the edge, so the seeker sees it over the counter's lip.
        let mut hider = avatar(2, Role::Hider, Vec2::new(14.0, counter.min.y + 0.5));
        hider.body.y = 9.2;
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::new(8.0, -2.0)), hider);
        let (caught, throws) = chase(&world, seeker, hider, 1200);
        assert!(caught.is_some(), "never caught after {throws} throws");
        assert!(throws <= 2, "{throws} throws");
    }

    #[test]
    fn a_bot_seeker_runs_around_a_pad_between_it_and_a_hider() {
        let mut world = World::open();
        world.pads.push(crate::world::Pad {
            center: Vec2::new(0.0, 4.0),
            radius: PAD_RADIUS,
            y: 0.0,
            boost: physics::launch_speed(6.0),
        });
        let hider = avatar(2, Role::Hider, Vec2::new(0.0, 8.0));
        let seeker = facing_toward(avatar(1, Role::Seeker, Vec2::ZERO), hider);
        let (caught, throws) = chase(&world, seeker, hider, 200);
        assert!(caught.is_some(), "never caught");
        assert_eq!(throws, 0);
    }

    #[test]
    fn a_bot_seeker_on_a_counter_lip_climbs_down_to_a_hider_at_its_foot() {
        let mut world = World::open();
        let wide = world.bounds.max.x;
        let body = crate::geom::Aabb2::centered(Vec2::new(0.0, 12.0), Vec2::new(wide, 3.0));
        let kick = crate::geom::Aabb2 {
            min: body.min + Vec2::new(0.0, 0.9),
            max: body.max,
        };
        world.solids.push(crate::world::Solid::ground(
            crate::geom::Footprint::Aabb(kick),
            1.2,
        ));
        world.solids.push(crate::world::Solid {
            shape: crate::geom::Footprint::Aabb(body),
            base: 1.2,
            height: 9.2,
        });
        // On the lip right above the hider, as a pad's throw can leave it.
        let hider = avatar(2, Role::Hider, Vec2::new(-3.0, body.min.y - 0.1));
        let mut seeker = avatar(1, Role::Seeker, Vec2::new(-3.0, body.min.y - 0.08));
        seeker.body.y = 9.2;
        let seeker = facing_toward(seeker, hider);
        let (caught, _) = chase(&world, seeker, hider, 100);
        assert!(caught.is_some(), "never caught");
    }

    #[test]
    fn a_bot_seeker_waits_while_hiders_hide() {
        let world = World::open();
        let nav = NavGrid::new(&world);
        let mut brain = Brain::new(Role::Seeker, Difficulty::Medium);
        let seeker = avatar(1, Role::Seeker, Vec2::ZERO);
        let avatars = [seeker, avatar(2, Role::Hider, Vec2::new(0.0, 1.0))];
        let senses = Senses {
            me: seeker,
            now: Tick(0),
            phase: Phase::Hiding { until: Tick(100) },
            avatars: &avatars,
            world: &world,
            nav: &nav,
            tuning: Tuning::default(),
            intel: NO_INTEL,
        };
        assert_eq!(brain.think(&senses, &mut Rng::new(1)).mv, Vec2::ZERO);
    }
}
