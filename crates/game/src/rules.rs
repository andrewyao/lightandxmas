//! The game's numbers, and who may move and catch.

use crate::costume::{Build, Costume};
use crate::geom::finite;
use crate::geom::{Vec2, Vec3, facing};
use crate::model::{AvatarState, Body, Difficulty, Input, Phase, Role, Status};
use crate::physics::{self, Flight, JUMP_APEX, Stride};
use crate::rng::Rng;
use crate::world::{House, World, tree_slot};
use serde::{Deserialize, Serialize};

pub const TICK_HZ: u32 = 20;
/// Seconds per tick. Every step in the game is exactly this long.
pub const DT: f32 = 1.0 / TICK_HZ as f32;

/// Santa's speed, the same whatever the lobby's ease.
pub const SEEKER_SPEED: f32 = 5.6;
/// A reference walking pace, for tests of movement and animation. Rounds
/// read `Tuning::hider_speed`, set by `hider_speed`.
pub const HIDER_SPEED: f32 = 4.0;

/// How fast the fastest hider build runs, as a share of Santa's speed, at
/// each difficulty. Below 1 always, so nobody outruns Santa.
pub fn fastest_share(difficulty: Difficulty) -> f32 {
    match difficulty {
        Difficulty::Easy => 0.95,
        Difficulty::Medium => 0.85,
        Difficulty::Hard => 0.75,
    }
}

/// A plain hider's speed at `difficulty`: the fastest build
/// (`SPEEDY_SPEED`) runs at `fastest_share` of Santa's.
pub fn hider_speed(difficulty: Difficulty) -> f32 {
    SEEKER_SPEED * fastest_share(difficulty) / SPEEDY_SPEED
}

/// Horizontal centre-to-centre distance, strictly less than, Santa catches
/// at with ease 50. Rules read `Tuning::catch_dist`.
pub const CATCH_DIST: f32 = 2.0;
/// The hider must be within this many radians of the seeker's yaw.
pub const CATCH_HALF_ANGLE: f32 = std::f32::consts::PI / 6.0;
/// Vertical distance between feet, strictly less than, for a catch.
pub const CATCH_HEIGHT: f32 = 1.0;
/// Sight lines run at chest height above the feet. Solids lower than this
/// do not block someone standing on the ground.
pub const EYE_Y: f32 = 0.6;

/// A disconnected human keeps their avatar this long.
pub const GRACE_TICKS: u32 = 10 * TICK_HZ;
pub const RESULTS_TICKS: u32 = 10 * TICK_HZ;

/// From Start to the round: humans may still join.
pub const COUNTDOWN_SECS: u32 = 5;

pub const MAX_HUMANS: u8 = 8;
pub const MAX_BOTS: u8 = 32;
/// The host is always there, so the bots never number more than
/// `MAX_BOTS`.
pub const MAX_PLAYERS: u8 = MAX_BOTS + 1;
pub const MIN_PLAYERS: u8 = 2;
pub const MAX_NAME: usize = 24;

/// How many humans a room of `players` takes.
pub fn capacity(players: u8) -> u8 {
    players.min(MAX_HUMANS)
}

/// One Santa for every this many players.
pub fn players_per_santa(difficulty: Difficulty) -> u8 {
    match difficulty {
        Difficulty::Easy => 3,
        Difficulty::Medium => 4,
        Difficulty::Hard => 5,
    }
}

/// How many of `players` play Santa at `difficulty`: one per
/// `players_per_santa`, rounded down, but at least one and never everyone.
pub fn santas(players: u8, difficulty: Difficulty) -> u8 {
    let most = players.saturating_sub(1).max(1);
    (players / players_per_santa(difficulty)).clamp(1, most)
}

/// The lobby's ease runs from 0 (easy for Santa) to `MAX_EASE` (easy for
/// the hiders).
pub const MAX_EASE: u8 = 100;
/// How far, in ease, each knob strays at random from the ease, at most. It
/// shrinks near the ends so 0 and `MAX_EASE` stay exact.
pub const EASE_JITTER: u8 = 8;

/// One number the lobby's ease tilts. Each runs from its Santa end, at
/// ease 0, to its hiders' end, at `MAX_EASE`. Santa's speed never moves,
/// and the difficulty, not the ease, sets the hiders'.
/// WIRE STABILITY: append-only, and `KNOBS` grows with it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Knob {
    /// Retired: hider speed now comes from the difficulty
    /// (`hider_speed`). Kept so later knobs keep their place on the wire.
    HiderSpeed,
    /// How high every hider jumps, and how fast an angel climbs.
    HiderJump,
    /// How much of its speed a hider keeps carrying a gift.
    GiftWeight,
    /// How long a delivered gift unwraps, in seconds.
    Unwrap,
    /// How many Gingerbread Houses stand: 1 up to one more than the Santas.
    Houses,
    /// How far Santa's catch reaches.
    Reach,
    /// How long, in seconds, a frozen hider hangs before it thaws on its
    /// own, if no teammate thaws it first.
    Thaw,
    /// How high Santa's sleigh flies.
    SleighTop,
}

pub const KNOBS: usize = 8;

impl Knob {
    pub const ALL: [Knob; KNOBS] = [
        Knob::HiderSpeed,
        Knob::HiderJump,
        Knob::GiftWeight,
        Knob::Unwrap,
        Knob::Houses,
        Knob::Reach,
        Knob::Thaw,
        Knob::SleighTop,
    ];

    /// Its number at the Santa end and at the hiders' end, in a round with
    /// `santas` Santas. Retune the game here.
    pub fn ends(self, santas: u8) -> (f32, f32) {
        match self {
            Knob::HiderSpeed => (3.2, 4.8),
            Knob::HiderJump => (0.75, 1.25),
            Knob::GiftWeight => (0.5, 1.0),
            Knob::Unwrap => (15.0, 2.0),
            Knob::Houses => (1.0, f32::from(santas.max(1)) + 1.0),
            Knob::Reach => (2.5, 1.5),
            Knob::Thaw => (60.0, 10.0),
            // Over the treetop, looking down on the whole room, or a hop
            // off the floor, under the sofa's seat.
            Knob::SleighTop => (34.0, 2.5),
        }
    }

    /// Its number at `ease`, in a round with `santas` Santas. Houses come
    /// whole.
    pub fn at(self, ease: u8, santas: u8) -> f32 {
        let (lo, hi) = self.ends(santas);
        let t = f32::from(ease.min(MAX_EASE)) / f32::from(MAX_EASE);
        let v = lo + (hi - lo) * t;
        match self {
            Knob::Houses => v.round(),
            _ => v,
        }
    }
}

/// `ease` strayed at random by up to `EASE_JITTER`, never past either end,
/// and not at all at an end.
pub fn jittered(ease: u8, rng: &mut Rng) -> u8 {
    let ease = ease.min(MAX_EASE);
    let reach = EASE_JITTER.min(ease).min(MAX_EASE - ease);
    let span = usize::from(reach) * 2 + 1;
    let off = u8::try_from(rng.below(span)).unwrap_or(reach);
    (ease + off).saturating_sub(reach)
}

/// The numbers of one round, drawn from the lobby's ease at Start. The room, the bots, and prediction all read these, never the
/// constants.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    #[serde(deserialize_with = "finite")]
    pub seeker_speed: f32,
    #[serde(deserialize_with = "finite")]
    pub hider_speed: f32,
    /// Each walking build's jump height, times this.
    #[serde(deserialize_with = "finite")]
    pub jump: f32,
    /// A carrier's speed, times this.
    #[serde(deserialize_with = "finite")]
    pub carry: f32,
    /// Horizontal centre-to-centre distance a seeker catches at, strictly
    /// less than.
    #[serde(deserialize_with = "finite")]
    pub catch_dist: f32,
    pub unwrap_secs: u8,
    pub houses: u8,
    /// Seconds a frozen hider hangs before it thaws on its own.
    pub thaw_secs: u8,
    /// The highest Santa's sleigh flies.
    #[serde(deserialize_with = "finite")]
    pub sleigh_top: f32,
}

impl Tuning {
    /// Every knob at its own ease, by `Knob` order, with hiders running at
    /// `difficulty`'s speed.
    pub fn at(eases: [u8; KNOBS], santas: u8, difficulty: Difficulty) -> Tuning {
        let v = |k: Knob| k.at(eases[k as usize], santas);
        Tuning {
            seeker_speed: SEEKER_SPEED,
            hider_speed: hider_speed(difficulty),
            jump: v(Knob::HiderJump),
            carry: v(Knob::GiftWeight),
            catch_dist: v(Knob::Reach),
            unwrap_secs: v(Knob::Unwrap).round() as u8,
            houses: v(Knob::Houses) as u8,
            thaw_secs: v(Knob::Thaw).round() as u8,
            sleigh_top: v(Knob::SleighTop),
        }
    }

    /// A round's numbers: every knob near `ease`, hiders at `difficulty`'s
    /// speed.
    pub fn draw(ease: u8, santas: u8, difficulty: Difficulty, rng: &mut Rng) -> Tuning {
        let eases = Knob::ALL.map(|_| jittered(ease, rng));
        Tuning::at(eases, santas, difficulty)
    }

    /// How Santa's sleigh climbs, glides, and dives, and how high it goes.
    pub fn sleigh(self) -> Flight {
        Flight {
            top: self.sleigh_top,
            ..Flight::SLEIGH
        }
    }

    /// How fast `role` runs, carrying a gift or not.
    pub fn speed(self, role: Role, carrying: bool) -> f32 {
        let base = match role {
            Role::Seeker => self.seeker_speed,
            Role::Hider => self.hider_speed,
        };
        if carrying { base * self.carry } else { base }
    }
}

impl Default for Tuning {
    /// Every knob at even ease, with one Santa, at the default difficulty.
    fn default() -> Tuning {
        Tuning::at([MAX_EASE / 2; KNOBS], 1, Difficulty::default())
    }
}

pub fn secs(s: u32) -> u32 {
    s * TICK_HZ
}

/// What each build does to the hider speed, and how high it jumps.
/// Retune the characters here.
pub const SPEEDY_SPEED: f32 = 1.3;
pub const SPEEDY_JUMP: f32 = 1.1;
pub const BOUNCY_SPEED: f32 = 0.8;
pub const BOUNCY_JUMP: f32 = 3.8;
pub const PLAIN_JUMP: f32 = 2.0 * JUMP_APEX;
/// An angel runs and flies at this share of Santa's speed, whatever the
/// difficulty, so Santa barely gains on one in the air.
pub const WINGED_SPEED: f32 = 0.95;
/// And rises, glides, and dives at this share of Santa's, whatever the
/// jump knob.
pub const WINGED_LIFT: f32 = 0.95;

/// How a hider in `costume` moves under `t`, slowed if `carrying` a gift.
pub fn stride(costume: Costume, t: Tuning, carrying: bool) -> Stride {
    let speed = t.speed(Role::Hider, carrying);
    let jump = t.jump;
    match costume.build() {
        Build::Plain => Stride::hop(speed, PLAIN_JUMP * jump),
        Build::Speedy => Stride::hop(speed * SPEEDY_SPEED, SPEEDY_JUMP * jump),
        Build::Bouncy => Stride::hop(speed * BOUNCY_SPEED, BOUNCY_JUMP * jump),
        Build::Winged => Stride::wings(
            t.speed(Role::Seeker, carrying) * WINGED_SPEED,
            Flight::SLEIGH.scaled(WINGED_LIFT),
        ),
    }
}

/// How `a` moves in `phase` under `tuning`, slowed if `carrying` a gift,
/// or `None` while it is held still: frozen, or a seeker while the hiders
/// hide. Santa flies his sleigh; a hider moves as its costume does.
pub fn mobility(phase: Phase, a: &AvatarState, tuning: Tuning, carrying: bool) -> Option<Stride> {
    let moving = a.status == Status::Active
        && matches!(
            (phase, a.role),
            (Phase::Hiding { .. }, Role::Hider) | (Phase::Seeking { .. }, _)
        );
    moving.then(|| match a.role {
        Role::Seeker => Stride::sleigh(tuning.speed(Role::Seeker, carrying), tuning.sleigh()),
        Role::Hider => stride(a.costume, tuning, carrying),
    })
}

/// `a`'s body one step on under `input`: moving as `mobility` allows,
/// held in place while frozen on the tree, or else only falling.
pub fn advance(
    phase: Phase,
    a: &AvatarState,
    tuning: Tuning,
    carrying: bool,
    input: &Input,
    world: &World,
) -> Body {
    match mobility(phase, a, tuning, carrying) {
        Some(stride) => physics::step(a.body, input, stride, world),
        None if a.status == Status::Frozen => a.body,
        None => physics::fall(a.body, world),
    }
}

/// Where `body` sees from: chest height above its feet.
pub fn eye(body: Body) -> Vec3 {
    Vec3::new(body.pos.x, body.y + EYE_Y, body.pos.y)
}

/// Nothing solid between the two avatars' eyes.
pub fn in_sight(a: Body, b: Body, world: &World) -> bool {
    world.ray_hit(eye(a), eye(b)).is_none()
}

/// How close a hider must come to a frozen one to thaw it.
pub const THAW_DIST: f32 = 1.2;
/// How long a thawed hider is safe from being tagged again.
pub const THAW_GRACE_SECS: u32 = 3;

/// The first slot on the tree that no frozen hider in `frozen` hangs in.
pub fn free_slot(frozen: &[Body]) -> Vec3 {
    (0..)
        .map(tree_slot)
        .find(|p| {
            frozen
                .iter()
                .all(|f| f.pos.distance(Vec2::new(p.x, p.z)) > 0.1 || (f.y - p.y).abs() > 0.1)
        })
        .expect("an endless run of slots has one free")
}

/// Hanging still in `slot` on the tree, facing out.
pub fn hung_on_tree(slot: Vec3) -> Body {
    Body {
        pos: Vec2::new(slot.x, slot.z),
        yaw: slot.x.atan2(slot.z),
        y: slot.y,
        vy: 0.0,
    }
}

/// How long a hider stands by a glowing gift to pick it up.
pub const PICKUP_SECS: u32 = 2;
/// How close, across, a hider stands to a gift to pick it up.
pub const PICKUP_DIST: f32 = 1.0;
/// How close, across, a carrier comes to a Gingerbread House's door point
/// to deliver.
pub const DELIVER_DIST: f32 = 1.2;

/// Whether a hider at `body` is close enough, across and up, to pick up a
/// gift lying at `at`.
pub fn can_pick_up(body: Body, at: Vec3) -> bool {
    body.pos.distance(Vec2::new(at.x, at.z)) < PICKUP_DIST && (body.y - at.y).abs() < CATCH_HEIGHT
}

/// Whether a carrier at `body` stands at `house`'s door, on the floor.
pub fn at_door(body: Body, house: &House) -> bool {
    body.pos.distance(house.door) < DELIVER_DIST && body.y < CATCH_HEIGHT
}

/// Whether `rescuer` stands close enough, across and up, to thaw `frozen`.
pub fn can_thaw(rescuer: Body, frozen: Body) -> bool {
    rescuer.pos.distance(frozen.pos) < THAW_DIST && (rescuer.y - frozen.y).abs() < CATCH_HEIGHT
}

/// Within `tuning`'s reach across, close enough up, facing the hider, and
/// in sight.
pub fn can_catch(seeker: Body, hider: Body, world: &World, tuning: Tuning) -> bool {
    let to = hider.pos - seeker.pos;
    let dist = to.length();
    dist < tuning.catch_dist
        && (hider.y - seeker.y).abs() < CATCH_HEIGHT
        && (dist == 0.0 || facing(seeker.yaw).dot(to) >= dist * CATCH_HALF_ANGLE.cos())
        && in_sight(seeker, hider, world)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec2;
    use crate::model::Tick;

    use crate::model::PlayerId;

    fn avatar(role: Role, status: Status, costume: Costume) -> AvatarState {
        AvatarState {
            id: PlayerId(1),
            body: Body::default(),
            role,
            status,
            costume,
            score: crate::score::Score::default(),
        }
    }

    fn plain(role: Role, status: Status) -> AvatarState {
        avatar(role, status, Costume::Gingerbread)
    }

    #[test]
    fn only_an_active_avatar_moves_the_seeker_waits_out_the_hide_and_flies() {
        let seek = Phase::Seeking { until: Tick(9) };
        let hide = Phase::Hiding { until: Tick(9) };
        let t = Tuning::default();
        let (hider, seeker) = (Role::Hider, Role::Seeker);
        let (active, frozen) = (Status::Active, Status::Frozen);
        let walk = Some(Stride::hop(t.hider_speed, PLAIN_JUMP));
        assert_eq!(mobility(seek, &plain(hider, active), t, false), walk);
        assert_eq!(mobility(seek, &plain(hider, frozen), t, false), None);
        assert_eq!(
            mobility(seek, &plain(seeker, active), t, false),
            Some(Stride::sleigh(SEEKER_SPEED, t.sleigh()))
        );
        let angel_santa = avatar(seeker, active, Costume::Angel);
        assert_eq!(
            mobility(seek, &angel_santa, t, false),
            Some(Stride::sleigh(SEEKER_SPEED, t.sleigh())),
            "a seeker is Santa whatever it wears"
        );
        assert_eq!(mobility(hide, &plain(hider, active), t, false), walk);
        assert_eq!(mobility(hide, &plain(seeker, active), t, false), None);
        assert_eq!(
            mobility(Phase::Lobby, &plain(hider, active), t, false),
            None
        );
    }

    /// Where `costume` ends after `ticks` of running ahead from the
    /// origin, and the highest its feet got jumping from standing.
    fn run_and_jump(costume: Costume, ticks: usize) -> (f32, f32) {
        let world = World::open();
        let seek = Phase::Seeking { until: Tick(999) };
        let t = Tuning::default();
        let mut a = avatar(Role::Hider, Status::Active, costume);
        let run = Input {
            mv: Vec2::new(1.0, 0.0),
            ..Input::default()
        };
        for _ in 0..ticks {
            a.body = advance(seek, &a, t, false, &run, &world);
        }
        let ran = a.body.pos.length();
        let mut a = avatar(Role::Hider, Status::Active, costume);
        let jump = Input {
            jump: true,
            ..Input::default()
        };
        let mut top: f32 = 0.0;
        for i in 0..40 {
            let input = if i == 0 { jump } else { Input::default() };
            a.body = advance(seek, &a, t, false, &input, &world);
            top = top.max(a.body.y);
        }
        (ran, top)
    }

    #[test]
    fn speedy_costumes_outrun_plain_ones_which_outrun_bouncy_ones_who_jump_highest() {
        let (speedy, speedy_jump) = run_and_jump(Costume::Snowman, 20);
        let (plain, plain_jump) = run_and_jump(Costume::Gingerbread, 20);
        let (bouncy, bouncy_jump) = run_and_jump(Costume::MarchingBand, 20);
        let pace = Tuning::default().hider_speed;
        assert!((plain - pace).abs() < 1e-3, "{plain}");
        assert!((speedy - pace * SPEEDY_SPEED).abs() < 1e-3, "{speedy}");
        assert!((bouncy - pace * BOUNCY_SPEED).abs() < 1e-3, "{bouncy}");
        assert!((speedy_jump - SPEEDY_JUMP).abs() < 0.05, "{speedy_jump}");
        assert!((plain_jump - PLAIN_JUMP).abs() < 0.05, "{plain_jump}");
        assert!((bouncy_jump - BOUNCY_JUMP).abs() < 0.05, "{bouncy_jump}");
        for c in [Costume::Elf, Costume::PolarBear] {
            assert_eq!(run_and_jump(c, 20), (speedy, speedy_jump), "{c:?}");
        }
        assert_eq!(run_and_jump(Costume::CandyCane, 20), (bouncy, bouncy_jump));
    }

    #[test]
    fn an_angel_runs_nearly_at_santas_speed_and_flies_a_little_slower_up() {
        let (ran, _) = run_and_jump(Costume::Angel, 20);
        assert!((ran - SEEKER_SPEED * WINGED_SPEED).abs() < 1e-3, "{ran}");
        let world = World::open();
        let seek = Phase::Seeking { until: Tick(999) };
        let t = Tuning::default();
        let climb = Input {
            jump: true,
            ..Input::default()
        };
        let mut angel = avatar(Role::Hider, Status::Active, Costume::Angel);
        let mut santa = plain(Role::Seeker, Status::Active);
        for _ in 0..20 {
            angel.body = advance(seek, &angel, t, false, &climb, &world);
            santa.body = advance(seek, &santa, t, false, &climb, &world);
        }
        assert!(
            (angel.body.y - physics::RISE * WINGED_LIFT).abs() < 0.05,
            "a second of climbing: {}",
            angel.body.y
        );
        assert!((angel.body.y / santa.body.y - WINGED_LIFT).abs() < 0.01);
        for _ in 0..20 {
            angel.body = advance(seek, &angel, t, false, &Input::default(), &world);
        }
        assert!(angel.body.y > 0.0, "glides down slowly, not falls");
    }

    #[test]
    fn an_angel_in_the_air_keeps_nearly_santas_pace_at_every_difficulty() {
        let world = World::open();
        let seek = Phase::Seeking { until: Tick(999) };
        let fly = Input {
            mv: Vec2::new(1.0, 0.0),
            jump: true,
            ..Input::default()
        };
        for d in Difficulty::ALL {
            for ease in [0, 50, MAX_EASE] {
                let t = Tuning::at([ease; KNOBS], 1, d);
                let mut angel = avatar(Role::Hider, Status::Active, Costume::Angel);
                let mut santa = plain(Role::Seeker, Status::Active);
                // Short of the lowest sleigh ceiling, so neither stops.
                for _ in 0..5 {
                    angel.body = advance(seek, &angel, t, false, &fly, &world);
                    santa.body = advance(seek, &santa, t, false, &fly, &world);
                }
                let across = angel.body.pos.length() / santa.body.pos.length();
                let up = angel.body.y / santa.body.y;
                assert!(
                    (0.9..1.0).contains(&across),
                    "{d:?} {ease}: across {across}"
                );
                assert!((0.9..1.0).contains(&up), "{d:?} {ease}: up {up}");
            }
        }
    }

    #[test]
    fn a_hider_thaws_a_frozen_one_only_close_across_and_up() {
        let at = |x: f32, y: f32| Body {
            pos: Vec2::new(x, 0.0),
            y,
            ..Body::default()
        };
        assert!(can_thaw(at(0.0, 0.0), at(THAW_DIST - 0.05, 0.0)));
        assert!(!can_thaw(at(0.0, 0.0), at(THAW_DIST + 0.05, 0.0)));
        assert!(!can_thaw(at(0.0, 0.0), at(0.5, CATCH_HEIGHT + 0.1)));
    }

    #[test]
    fn every_knob_sits_at_its_santa_end_at_zero_ease_and_its_hiders_end_at_full() {
        let santas = 3;
        let zero = Tuning::at([0; KNOBS], santas, Difficulty::Medium);
        let full = Tuning::at([MAX_EASE; KNOBS], santas, Difficulty::Medium);
        for (t, end) in [(zero, 0), (full, 1)] {
            let pick = |k: Knob| {
                let (lo, hi) = k.ends(santas);
                if end == 0 { lo } else { hi }
            };
            assert_eq!(t.jump, pick(Knob::HiderJump));
            assert_eq!(t.carry, pick(Knob::GiftWeight));
            assert_eq!(f32::from(t.unwrap_secs), pick(Knob::Unwrap));
            assert_eq!(f32::from(t.houses), pick(Knob::Houses));
            assert_eq!(t.catch_dist, pick(Knob::Reach));
            assert_eq!(f32::from(t.thaw_secs), pick(Knob::Thaw));
            assert_eq!(t.sleigh_top, pick(Knob::SleighTop));
            assert_eq!(t.seeker_speed, SEEKER_SPEED, "Santa's speed never moves");
        }
        assert_eq!((zero.houses, full.houses), (1, santas + 1));
        assert!(zero.jump < full.jump);
        assert!(zero.carry < full.carry && zero.unwrap_secs > full.unwrap_secs);
        assert!(zero.catch_dist > full.catch_dist);
        assert!(zero.thaw_secs > full.thaw_secs);
        assert!(zero.sleigh_top > full.sleigh_top);
    }

    #[test]
    fn a_drawn_round_is_exact_at_either_end_and_strays_only_a_little_between() {
        for seed in 0..50 {
            let mut rng = Rng::new(seed);
            for ease in [0, MAX_EASE] {
                let drawn = Tuning::draw(ease, 2, Difficulty::Hard, &mut rng);
                assert_eq!(
                    drawn,
                    Tuning::at([ease; KNOBS], 2, Difficulty::Hard),
                    "seed {seed} ease {ease}"
                );
            }
            for ease in [3, 40, 97] {
                let e = jittered(ease, &mut rng);
                assert!(e.abs_diff(ease) <= EASE_JITTER, "{ease} strayed to {e}");
                assert!(e <= MAX_EASE);
            }
        }
        let strays = (0..50)
            .map(|seed| jittered(40, &mut Rng::new(seed)))
            .collect::<std::collections::BTreeSet<_>>();
        assert!(strays.len() > 1, "the knobs stray at random");
    }

    #[test]
    fn a_carrier_runs_at_the_gift_weights_share_and_santa_never_slows() {
        let seek = Phase::Seeking { until: Tick(9) };
        let t = Tuning::at([0; KNOBS], 1, Difficulty::Medium);
        let hider = plain(Role::Hider, Status::Active);
        let speed = |carrying| mobility(seek, &hider, t, carrying).map(|s| s.speed);
        assert_eq!(speed(true), Some(t.hider_speed * t.carry));
        assert_eq!(speed(false), Some(t.hider_speed));
        assert!(t.carry < 1.0);
        let santa = plain(Role::Seeker, Status::Active);
        for e in [0, 50, MAX_EASE] {
            let t = Tuning::at([e; KNOBS], 1, Difficulty::Medium);
            let sleigh = mobility(seek, &santa, t, false).expect("Santa flies");
            assert_eq!(sleigh.speed, SEEKER_SPEED);
            assert_eq!(sleigh.flight.map(|f| f.top), Some(t.sleigh_top));
        }
    }

    #[test]
    fn the_jump_knob_scales_every_builds_jump_twice_the_old_heights() {
        let t = Tuning::at([MAX_EASE; KNOBS], 1, Difficulty::Medium);
        let jump = |c| stride(c, t, false).jump_apex;
        assert_eq!(jump(Costume::Gingerbread), PLAIN_JUMP * t.jump);
        assert_eq!(
            (PLAIN_JUMP, SPEEDY_JUMP, BOUNCY_JUMP),
            (2.0 * JUMP_APEX, 2.0 * 0.55, 2.0 * 1.9),
            "every build jumps twice as high as before"
        );
        assert_eq!(jump(Costume::MarchingBand), BOUNCY_JUMP * t.jump);
        assert_eq!(jump(Costume::Snowman), SPEEDY_JUMP * t.jump);
    }

    #[test]
    fn even_ease_keeps_the_medium_hider_speed_and_middle_reach() {
        let even = Tuning::default();
        assert_eq!(even.hider_speed, hider_speed(Difficulty::Medium));
        assert_eq!(even.jump, 1.0);
        assert!((even.catch_dist - CATCH_DIST).abs() < 1e-6);
    }

    #[test]
    fn no_hider_ever_outruns_santa_at_any_difficulty_or_ease() {
        for d in Difficulty::ALL {
            for ease in [0, 50, MAX_EASE] {
                let t = Tuning::at([ease; KNOBS], 1, d);
                for c in Costume::WARDROBE {
                    for carrying in [false, true] {
                        let s = stride(c, t, carrying).speed;
                        assert!(s < SEEKER_SPEED, "{d:?} {ease} {c:?}: {s}");
                    }
                }
            }
        }
    }

    #[test]
    fn harder_difficulty_slows_the_hiders() {
        let speed = |d| Tuning::at([50; KNOBS], 1, d).hider_speed;
        assert!(speed(Difficulty::Easy) > speed(Difficulty::Medium));
        assert!(speed(Difficulty::Medium) > speed(Difficulty::Hard));
        let ease = |e| Tuning::at([e; KNOBS], 1, Difficulty::Medium).hider_speed;
        assert_eq!(ease(0), ease(MAX_EASE), "the ease no longer sets speed");
    }

    #[test]
    fn one_santa_per_three_four_or_five_players_by_difficulty() {
        use Difficulty::{Easy, Hard, Medium};
        assert_eq!(santas(10, Easy), 3);
        assert_eq!(santas(3, Easy), 1);
        assert_eq!(santas(10, Medium), 2);
        assert_eq!(santas(10, Hard), 2);
        assert_eq!(santas(9, Hard), 1);
        assert_eq!(santas(MAX_PLAYERS, Easy), 11);
        for d in Difficulty::ALL {
            assert_eq!(santas(2, d), 1, "{d:?}: two players, one Santa");
            for n in MIN_PLAYERS..=MAX_PLAYERS {
                let k = santas(n, d);
                assert!((1..n).contains(&k), "{d:?} {n}: {k}, someone hides");
            }
        }
    }
}
