//! Bot brains. Each tick a brain looks at the room and returns an `Input`,
//! which goes through the same `physics::step` as a human's.

use std::collections::BTreeMap;

use crate::geom::{Vec2, facing, right, yaw_toward};
use crate::gifts::{Gift, GiftId, GiftState};
use crate::model::{AvatarState, Body, Difficulty, Input, Phase, PlayerId, Role, Status, Tick};
use crate::physics::{RADIUS, STEP_UP, blocks};
use crate::rng::Rng;
use crate::rules::{CATCH_HEIGHT, DT, TICK_HZ, Tuning, can_pick_up, in_sight};
use crate::world::nav::NavGrid;
use crate::world::{HANG_COLUMNS, Solid, World, tree_slot};

/// How far a hider goes to thaw a frozen teammate.
const RESCUE_DIST: f32 = 30.0;
/// How far a hider goes for a glowing gift.
const ERRAND_DIST: f32 = 45.0;
/// The chance each tick that a hider settled in cover thinks again about
/// fetching a gift, before its `Skill::errand`.
const ERRAND_THOUGHT: f32 = 0.02;
const WAYPOINT_REACHED: f32 = 0.3;
/// Ticks of pushing without moving before a bot gives up on where it goes.
const STUCK_TICKS: u32 = 10;
/// Santa's lookout height: over the bookcase, under the top of the tree.
const LOOKOUT_Y: f32 = 20.0;
/// Feet this high see over the furniture, all round and farther.
const ALOFT_SIGHT_Y: f32 = 8.0;
const ALOFT_RANGE: f32 = 2.0;
/// Santa flies to a spot farther than this rather than walking.
const FLY_PAST: f32 = 12.0;
/// Close enough to the spot Santa flew for to come down and search.
const ARRIVE: f32 = 2.0;
/// Santa dives at a hider below once it drops this much per unit across.
const STOOP: f32 = 1.5;

/// What a brain may see of the room this tick.
pub(crate) struct Senses<'a> {
    pub me: AvatarState,
    pub now: Tick,
    pub phase: Phase,
    pub avatars: &'a [AvatarState],
    pub world: &'a World,
    pub nav: &'a NavGrid,
    pub tuning: Tuning,
    pub gifts: &'a [Gift],
}

impl Senses<'_> {
    /// How many times wider the world is than the room: a hider goes as
    /// much farther for a gift or a friend.
    fn spread(&self) -> f32 {
        let wide = self.world.bounds.max.x - self.world.bounds.min.x;
        (wide / (2.0 * crate::world::HALF_EXTENT)).max(1.0)
    }

    fn sees(&self, target: Body, dist: f32, half_angle: Option<f32>) -> bool {
        let to = target.pos - self.me.body.pos;
        let d = to.length();
        d < dist
            && half_angle.is_none_or(|h| facing(self.me.body.yaw).dot(to) >= d * h.cos())
            && in_sight(self.me.body, target, self.world)
    }

    /// Whether a hider at `body` is low enough for the sleigh to reach.
    fn under_sleigh(&self, body: Body) -> bool {
        body.y < self.tuning.sleigh_top + CATCH_HEIGHT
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
    /// How far, in radians, a searching seeker glances either side of
    /// where it walks.
    scan: f32,
    /// How far off Santa's sense of where each hider is may be, and the
    /// ticks between fresh guesses.
    hunch_blur: f32,
    hunch_every: u32,
    /// Ticks between Santa's flights up to look over the room.
    lookout_every: u32,
    /// A hider flees out of sight rather than just away, picks cover few
    /// places can see, slips off from a seeker heading its way, and leaves
    /// a guarded teammate frozen.
    sly: bool,
    /// Cells a hider weighs when choosing cover.
    hide_picks: u32,
    /// The chance a seeker with nowhere better to go checks the tree while
    /// anything is frozen under it, for rescuers.
    guard: f32,
    /// The chance a hider with nothing better to do sets off for a glowing
    /// gift, when it thinks of it.
    errand: f32,
    /// How much nearer than it is a hider carrying a gift looks to a
    /// seeker choosing whom to chase: 1 is no nearer.
    greed: f32,
    /// The chance a seeker with nowhere better to go checks a Gingerbread
    /// House's door for deliveries.
    doorkeep: f32,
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
            scan: 0.0,
            hunch_blur: 6.0,
            hunch_every: 6 * TICK_HZ,
            lookout_every: 10 * TICK_HZ,
            sly: false,
            hide_picks: 40,
            guard: 0.35,
            errand: 0.5,
            greed: 0.6,
            doorkeep: 0.0,
        };
        match level {
            Difficulty::Easy => Skill {
                view_dist: 11.0,
                fov_half: 25f32.to_radians(),
                flee_dist: 4.0,
                react: 12,
                hunch_blur: 10.0,
                hunch_every: 10 * TICK_HZ,
                lookout_every: 15 * TICK_HZ,
                hide_picks: 4,
                guard: 0.15,
                errand: 0.2,
                greed: 1.0,
                ..medium
            },
            Difficulty::Medium => medium,
            Difficulty::Hard => Skill {
                memory: 4 * TICK_HZ,
                lead: 0.7,
                scan: 0.6,
                hunch_blur: 4.0,
                hunch_every: 4 * TICK_HZ,
                lookout_every: 6 * TICK_HZ,
                sly: true,
                guard: 0.5,
                errand: 0.9,
                greed: 0.4,
                doorkeep: 0.25,
                ..medium
            },
        }
    }

    /// How far and how wide a seeker at `body` sees: aloft, all round and
    /// farther, since nothing on the floor stands between.
    fn sight(self, body: Body) -> (f32, Option<f32>) {
        if body.y >= ALOFT_SIGHT_Y {
            (self.view_dist * ALOFT_RANGE, None)
        } else {
            (self.view_dist, Some(self.fov_half))
        }
    }
}

#[derive(Debug)]
pub(crate) struct Brain {
    skill: Skill,
    mind: Mind,
    path: Vec<Vec2>,
    last_pos: Vec2,
    /// Whether the last input moved.
    pushing: bool,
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
    Seeker(Seek),
    Hider(Hide),
}

/// Santa between sightings knows roughly where the hiders are, and flies
/// up often to look over the whole room.
#[derive(Debug, Default)]
struct Seek {
    chasing: Option<PlayerId>,
    hunt: Option<Hunt>,
    /// Roughly where each active hider was at the last guess.
    hunches: Vec<Vec2>,
    next_hunch: Tick,
    next_lookout: Tick,
    /// Flying high for this spot, looking all round on the way.
    aloft: Option<Vec2>,
}

/// How far past the edge of its surface a seeker steps to drop to a hider.
const STEP_OFF: f32 = crate::physics::TEAM_REACH + 0.1;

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
    /// Off to pick up a glowing gift, or standing by it until it is.
    Fetch(GiftId),
    /// Carrying a gift to the door of `World::houses[_]`.
    Deliver(usize),
}

impl Brain {
    pub fn new(role: Role, level: Difficulty) -> Brain {
        Brain {
            skill: Skill::of(level),
            mind: match role {
                Role::Seeker => Mind::Seeker(Seek::default()),
                Role::Hider => Mind::Hider(Hide::Choosing),
            },
            path: Vec::new(),
            last_pos: Vec2::ZERO,
            pushing: false,
            stuck: 0,
            glimpse: None,
            seen: BTreeMap::new(),
        }
    }

    pub fn think(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        let pos = s.me.body.pos;
        if self.pushing && pos.distance(self.last_pos) < 0.02 {
            self.stuck += 1;
        } else {
            self.stuck = 0;
        }
        if self.stuck > STUCK_TICKS {
            self.path.clear();
            if let Mind::Seeker(seek) = &mut self.mind {
                seek.aloft = None;
            }
            self.stuck = 0;
        }
        self.last_pos = pos;
        let input = if s.me.status != Status::Active {
            still(s.me.body.yaw)
        } else if matches!(self.mind, Mind::Seeker(_)) {
            self.seek(s, rng)
        } else {
            self.hide(s, rng)
        };
        self.pushing = input.mv != Vec2::ZERO;
        input
    }

    fn seek(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        let me = s.me;
        let skill = self.skill;
        let Mind::Seeker(seek) = &mut self.mind else {
            unreachable!("seek is for seekers")
        };
        let Phase::Seeking { .. } = s.phase else {
            return still(me.body.yaw);
        };
        if s.now >= seek.next_hunch {
            seek.hunches = hunches(s, skill.hunch_blur, rng);
            seek.next_hunch = s.now.plus(skill.hunch_every);
        }
        let (view, fov) = skill.sight(me.body);
        let target = s
            .avatars
            .iter()
            .filter(|a| a.role == Role::Hider && a.status == Status::Active)
            .filter(|a| s.under_sleigh(a.body))
            .filter(|a| {
                let fov = fov.filter(|_| seek.chasing != Some(a.id));
                s.sees(a.body, view, fov)
            })
            .min_by(|a, b| {
                // A hider carrying a gift looks nearer than it is.
                let d = |x: &AvatarState| {
                    let carrying = s.gifts.iter().any(|g| g.carrier() == Some(x.id));
                    let greed = if carrying { skill.greed } else { 1.0 };
                    x.body.pos.distance(me.body.pos) * greed
                };
                d(a).total_cmp(&d(b))
            });
        // A hider newly in view is chased only once it has been
        // watched for `react` ticks running.
        let target = match target {
            Some(t) if seek.chasing != Some(t.id) && skill.react > 0 => {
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
            seek.hunt = None;
            seek.aloft = None;
            seek.chasing = Some(t.id);
            self.path.clear();
            spot(&mut self.seen, t, s.now);
            return pursue(s, t, self.seen.get(&t.id), skill.lead);
        }
        if let Some(id) = seek.chasing.take() {
            self.path.clear();
            // Out of sight is not out of mind: head where it was going,
            // then comb the cover around there.
            if skill.memory > 0
                && let Some(seen) = self.seen.get(&id)
            {
                let gone = seen.at.until(s.now) as f32 * DT;
                let near = seen.pos + seen.vel * ((gone + 1.0).min(2.5) * skill.lead);
                seek.hunt = Some(Hunt {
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
        if seek.hunt.is_some_and(|h| s.now >= h.until) {
            seek.hunt = None;
        }
        if let Some(goal) = seek.aloft {
            if me.body.pos.distance(goal) > ARRIVE {
                return fly(me.body, goal, LOOKOUT_Y);
            }
            // Over the spot and nobody in sight from up here: they are
            // under something. Come down and look.
            seek.aloft = None;
            seek.next_lookout = s.now.plus(skill.lookout_every);
            self.path = sweep(s, goal, rng).unwrap_or_default();
        }
        let lookout = s.now >= seek.next_lookout;
        if self.path.is_empty() || lookout {
            let jailed = s.avatars.iter().any(|a| a.status == Status::Frozen);
            let goal = match seek.hunt {
                Some(h) => Some(h.near),
                None if jailed && rng.chance(skill.guard) => {
                    let p = tree_slot(rng.below(HANG_COLUMNS));
                    Some(Vec2::new(p.x, p.z) * 1.6)
                }
                None if !s.world.houses.is_empty() && rng.chance(skill.doorkeep) => {
                    let h = s.world.houses[rng.below(s.world.houses.len())];
                    Some(h.door)
                }
                None => nearest_hunch(s, &seek.hunches)
                    .or_else(|| s.nav.random_reachable(rng).map(|c| s.nav.center(c))),
            };
            if let Some(goal) = goal {
                if lookout || goal.distance(me.body.pos) > FLY_PAST {
                    seek.aloft = Some(goal);
                    self.path.clear();
                    return fly(me.body, goal, LOOKOUT_Y);
                }
                self.path = sweep(s, goal, rng).unwrap_or_default();
            }
        }
        let walk = Input {
            climb: Some(-1.0),
            ..self.follow(me.body.pos, me.body.yaw)
        };
        if skill.scan > 0.0 {
            glance(walk, s.now, skill.scan)
        } else {
            walk
        }
    }

    fn hide(&mut self, s: &Senses, rng: &mut Rng) -> Input {
        let me = s.me;
        let skill = self.skill;
        let Mind::Hider(hide) = &mut self.mind else {
            unreachable!("hide is for hiders")
        };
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
                k.status == Status::Active && (s.sees(k.body, skill.flee_dist, None) || coming(k))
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
            .filter(|a| a.body.pos.distance(me.body.pos) < RESCUE_DIST * s.spread())
            .filter(|a| !guarded(a))
            .min_by(nearest);
        let carrying = s.gifts.iter().any(|g| g.carrier() == Some(me.id));
        match (*hide, threat) {
            (Hide::Fleeing { until }, _) if s.now < until && !self.path.is_empty() => {}
            (_, Some(k)) => {
                self.path = flee(s, k.body, skill.sly, rng).unwrap_or_default();
                *hide = Hide::Fleeing {
                    until: s.now.plus(20),
                };
            }
            (Hide::Deliver(_), None) if !carrying => *hide = Hide::Choosing,
            (Hide::Deliver(_), None) if !self.path.is_empty() => {}
            (_, None) if carrying => match deliver(s) {
                Some((house, path)) => {
                    self.path = path;
                    *hide = Hide::Deliver(house);
                }
                None => *hide = Hide::Covered,
            },
            (_, None) => match *hide {
                Hide::Rescue(was) if frozen.is_some_and(|f| f.id == was) => {}
                _ if let Some(f) = frozen => {
                    self.path = rescue(s, f.body.pos).unwrap_or_default();
                    *hide = Hide::Rescue(f.id);
                }
                Hide::Rescue(_) => *hide = Hide::Choosing,
                Hide::Fetch(id) => match free_gift(s, id) {
                    Some(at) if can_pick_up(me.body, at) => {
                        // Hold still by it until it is ours.
                        self.path.clear();
                        return still(me.body.yaw);
                    }
                    Some(at) if self.path.is_empty() => {
                        self.path = rescue(s, Vec2::new(at.x, at.z)).unwrap_or_default();
                        if self.path.is_empty() {
                            *hide = Hide::Choosing;
                        }
                    }
                    Some(_) => {}
                    None => *hide = Hide::Choosing,
                },
                Hide::Choosing | Hide::Deliver(_) => {
                    if let Some((id, path)) = errand(s, skill, rng) {
                        self.path = path;
                        *hide = Hide::Fetch(id);
                    } else {
                        let from = seeker.map_or(me.body.pos, |k| k.body.pos);
                        self.path = cover(s, from, skill, rng).unwrap_or_default();
                        *hide = Hide::Covered;
                    }
                }
                Hide::Fleeing { .. } => *hide = Hide::Covered,
                Hide::Covered => {
                    let thinks =
                        matches!(s.phase, Phase::Seeking { .. }) && rng.chance(ERRAND_THOUGHT);
                    if thinks && let Some((id, path)) = errand(s, skill, rng) {
                        self.path = path;
                        *hide = Hide::Fetch(id);
                    }
                }
            },
        }
        self.follow(me.body.pos, me.body.yaw)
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
        climb: None,
    }
}

fn toward(from: Vec2, to: Vec2) -> Input {
    Input {
        tick: Tick(0),
        mv: Vec2::new(1.0, 0.0),
        yaw: yaw_toward(to - from),
        jump: false,
        climb: None,
    }
}

/// Straight for `goal` over whatever stands on the floor, climbing to `y`.
fn fly(me: Body, goal: Vec2, y: f32) -> Input {
    Input {
        jump: me.y < y,
        ..toward(me.pos, goal)
    }
}

/// Roughly where each active hider is: its spot, off by up to `blur` in a
/// random direction.
fn hunches(s: &Senses, blur: f32, rng: &mut Rng) -> Vec<Vec2> {
    s.avatars
        .iter()
        .filter(|a| a.role == Role::Hider && a.status == Status::Active)
        .filter(|a| s.under_sleigh(a.body))
        .map(|a| {
            let (r, turn) = (blur * rng.range(0.0, 1.0).sqrt(), rng.range(0.0, 1.0));
            a.body.pos + facing(turn * std::f32::consts::TAU) * r
        })
        .collect()
}

/// The hunch to search next: the nearest one no other seeker is nearer
/// to, so Santas spread out.
fn nearest_hunch(s: &Senses, hunches: &[Vec2]) -> Option<Vec2> {
    let me = s.me;
    let cost = |h: Vec2| {
        let mine = h.distance(me.body.pos);
        let taken = s
            .avatars
            .iter()
            .any(|a| a.id != me.id && a.role == Role::Seeker && a.body.pos.distance(h) < mine);
        mine + if taken { 40.0 } else { 0.0 }
    };
    hunches
        .iter()
        .copied()
        .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
}

/// After the hider `t`: across to it, led by `lead` of its run, up to its
/// height, or diving at it once steep below, and hopping whatever stands
/// in the way.
fn pursue(s: &Senses, t: &AvatarState, seen: Option<&Sighting>, lead: f32) -> Input {
    let me = s.me.body;
    let below = me.y - t.body.y;
    if below >= CATCH_HEIGHT
        && let Some(top) = standing_on(s.world, me)
    {
        // Walking at a hider at the foot of a counter paces its lip
        // forever; step off beside the hider instead, then drop.
        return toward(me.pos, top.shape.clear(t.body.pos, STEP_OFF));
    }
    let across = me.pos.distance(t.body.pos);
    let walk = toward(me.pos, intercept(s, t, seen, lead));
    let way = facing(walk.yaw);
    let climb = me.y < t.body.y - 0.2 || in_the_way(s.world, me, way, across - RADIUS);
    let dive = !climb && below > 0.5 && below > across * STOOP;
    // Within reach across, drop straight: edging in could land us back on
    // the lip of whatever the hider stands against.
    let close = dive && across < STEP_OFF;
    Input {
        jump: climb,
        climb: dive.then_some(-1.0),
        mv: if close { Vec2::ZERO } else { walk.mv },
        ..walk
    }
}

/// Whether a step or so along `way` from `body`, short of `before`, meets
/// a solid at its height, or a pad that would throw it.
fn in_the_way(world: &World, body: Body, way: Vec2, before: f32) -> bool {
    [0.4, 0.8, 1.2, 1.6, crate::physics::TEAM_REACH]
        .iter()
        .filter(|&&d| d < before)
        .any(|&d| {
            let p = body.pos + way * d;
            world
                .solids_near(p)
                .any(|o| blocks(o, body.y) && o.shape.distance(p) < RADIUS)
                || world
                    .pads
                    .iter()
                    .any(|d| (d.y - body.y).abs() <= STEP_UP && d.center.distance(p) < d.radius)
        })
}

/// The solid whose top `body` stands on, if not the ground.
fn standing_on(world: &World, body: Body) -> Option<&Solid> {
    world
        .solids_near(body.pos)
        .filter(|o| (o.height - body.y).abs() <= STEP_UP && crate::physics::under_sleigh(o, body))
        .max_by(|a, b| a.height.total_cmp(&b.height))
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
    let pace = s.tuning.speed(s.me.role, false);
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

/// How far around a hider's likely spot a seeker combs.
const SWEEP: f32 = 8.0;

/// A path to a covered cell near `near`, where a hider may have ducked.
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

/// A path to a frozen teammate at `at`, ending on it.
/// Where gift `id` lies, if it is loose and nobody else is picking it up.
fn free_gift(s: &Senses, id: GiftId) -> Option<crate::geom::Vec3> {
    let g = s.gifts.iter().find(|g| g.id == id)?;
    match g.state {
        GiftState::Loose { at, picker } if picker.is_none_or(|p| p.by == s.me.id) => Some(at),
        GiftState::Loose { .. } | GiftState::Carried { .. } | GiftState::Unwrapping { .. } => None,
    }
}

/// A glowing gift worth fetching, if the hider feels like it (`skill`),
/// and the way there: the nearest free one in reach. A sly hider leaves
/// one a seeker stands near.
fn errand(s: &Senses, skill: Skill, rng: &mut Rng) -> Option<(GiftId, Vec<Vec2>)> {
    if !matches!(s.phase, Phase::Seeking { .. }) || !rng.chance(skill.errand) {
        return None;
    }
    let me = s.me.body.pos;
    let watched = |at: Vec2| {
        skill.sly
            && s.avatars
                .iter()
                .any(|k| k.role == Role::Seeker && k.body.pos.distance(at) < skill.flee_dist * 2.0)
    };
    let (id, at) = s
        .gifts
        .iter()
        .filter_map(|g| free_gift(s, g.id).map(|at| (g.id, Vec2::new(at.x, at.z))))
        .filter(|&(_, at)| at.distance(me) < ERRAND_DIST * s.spread() && !watched(at))
        .min_by(|a, b| a.1.distance(me).total_cmp(&b.1.distance(me)))?;
    let path = rescue(s, at)?;
    Some((id, path))
}

/// The nearest Gingerbread House's index and the way to its door.
fn deliver(s: &Senses) -> Option<(usize, Vec<Vec2>)> {
    let me = s.me.body.pos;
    let (i, h) = s
        .world
        .houses
        .iter()
        .enumerate()
        .min_by(|a, b| a.1.door.distance(me).total_cmp(&b.1.door.distance(me)))?;
    Some((i, rescue(s, h.door)?))
}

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
    use crate::physics::JUMP_APEX;
    use crate::rules::{SEEKER_SPEED, can_catch};
    use crate::world::PAD_RADIUS;

    fn avatar(id: u32, role: Role, pos: Vec2) -> AvatarState {
        AvatarState {
            id: PlayerId(id),
            body: Body {
                pos,
                ..Body::default()
            },
            role,
            status: Status::Active,
            costume: crate::costume::Costume::Gingerbread,
            score: crate::score::Score::default(),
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
            gifts: &[],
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
                Mind::Seeker(Seek {
                    chasing: Some(_),
                    ..
                })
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
                physics::Stride::fly(CHASE_SPEED),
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
            if let Mind::Seeker(seek) = &mut brain.mind {
                seek.next_lookout = Tick(1000);
            }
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
                    Mind::Seeker(Seek {
                        chasing: Some(_),
                        ..
                    })
                ) {
                    return true;
                }
                let before = seeker.body.pos;
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::fly(SEEKER_SPEED),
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
                    gifts: &[],
                };
                let input = brain.think(&senses, &mut rng).clamped();
                seeker.body = physics::step(
                    seeker.body,
                    &input,
                    physics::Stride::fly(SEEKER_SPEED),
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
    fn a_bot_seeker_flies_up_to_a_hider_on_a_counter() {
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
                gifts: &[],
            };
            let input = brain.think(&senses, &mut rng).clamped();
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::fly(SEEKER_SPEED),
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

    #[test]
    fn a_bot_seeker_leaves_a_hider_above_its_sleigh_for_one_it_can_reach() {
        // An angel hovers in plain sight over the sleigh's top.
        let world = World::open();
        let nav = NavGrid::new(&world);
        let tuning = Tuning {
            sleigh_top: 10.0,
            ..Tuning::default()
        };
        let mut rng = Rng::new(4);
        let mut brain = Brain::new(Role::Seeker, Difficulty::Hard);
        let mut seeker = avatar(1, Role::Seeker, Vec2::ZERO);
        let mut high = avatar(2, Role::Hider, Vec2::new(0.0, 4.0));
        high.body.y = 12.0;
        let low = avatar(3, Role::Hider, Vec2::new(0.0, -9.0));
        seeker.body.yaw = yaw_toward(high.body.pos);
        let phase = Phase::Seeking {
            until: Tick(10_000),
        };
        let caught = (0..600).find_map(|t| {
            let avatars = [seeker, high, low];
            let senses = Senses {
                me: seeker,
                now: Tick(t),
                phase,
                avatars: &avatars,
                world: &world,
                nav: &nav,
                tuning,
                gifts: &[],
            };
            let input = brain.think(&senses, &mut rng).clamped();
            let sleigh = physics::Stride::wings(SEEKER_SPEED, tuning.sleigh());
            seeker.body = physics::step(seeker.body, &input, sleigh, &world);
            assert!(seeker.body.y <= tuning.sleigh_top, "capped");
            [high, low]
                .into_iter()
                .find(|h| can_catch(seeker.body, h.body, &world, tuning))
                .map(|h| h.id)
        });
        assert_eq!(caught, Some(low.id));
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
                gifts: &[],
            };
            let input = brain.think(&senses, &mut rng).clamped();
            let before = seeker.body.vy;
            seeker.body = physics::step(
                seeker.body,
                &input,
                physics::Stride::fly(SEEKER_SPEED),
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
    fn a_bot_seeker_flies_onto_a_long_counter_for_a_hider_at_its_far_end() {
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
            gifts: &[],
        };
        assert_eq!(brain.think(&senses, &mut Rng::new(1)).mv, Vec2::ZERO);
    }
}
