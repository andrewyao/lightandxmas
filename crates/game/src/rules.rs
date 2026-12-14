//! The game's numbers, and who may move and catch.

use crate::costume::{Build, Costume};
use crate::geom::{Vec2, Vec3, facing};
use crate::model::{AvatarState, Body, Difficulty, Input, Phase, Role, Status};
use crate::physics::{self, Flight, JUMP_APEX, Stride};
use crate::world::{House, World, tree_slot};

pub const TICK_HZ: u32 = 20;
/// Seconds per tick. Every step in the game is exactly this long.
pub const DT: f32 = 1.0 / TICK_HZ as f32;

/// Speeds at even balance. Rules read `Tuning`.
pub const HIDER_SPEED: f32 = 4.0;
pub const SEEKER_SPEED: f32 = HIDER_SPEED * 1.4;

/// Horizontal centre-to-centre distance, strictly less than, at even
/// balance. Rules read `Tuning::catch_dist`.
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

/// Gingerbread Houses in a round with `santas` Santas: one more.
pub fn houses(santas: u8) -> usize {
    usize::from(santas) + 1
}

/// The lobby's balance runs from -`MAX_BALANCE` (favour the hiders) to
/// `MAX_BALANCE` (favour the seekers) in steps of `BALANCE_STEP`.
pub const MAX_BALANCE: i8 = 100;
pub const BALANCE_STEP: i8 = 5;

/// What full balance does to each seeker number, as a share of it: at
/// balance `b` the number is multiplied by `1 + swing * b / MAX_BALANCE`.
/// Hider numbers do not move. Retune the game here.
pub const SEEKER_SPEED_SWING: f32 = 0.15;
pub const CATCH_DIST_SWING: f32 = 0.25;

/// The speeds and catch reach of one round, from the lobby's balance. The
/// room, the bots, and prediction all read these, never the constants.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Tuning {
    pub seeker_speed: f32,
    pub hider_speed: f32,
    /// Horizontal centre-to-centre distance a seeker catches at, strictly
    /// less than.
    pub catch_dist: f32,
}

impl Tuning {
    pub fn new(balance: i8) -> Tuning {
        let b = f32::from(balance.clamp(-MAX_BALANCE, MAX_BALANCE)) / f32::from(MAX_BALANCE);
        let swung = |base: f32, swing: f32| base * (1.0 + swing * b);
        Tuning {
            seeker_speed: swung(SEEKER_SPEED, SEEKER_SPEED_SWING),
            hider_speed: HIDER_SPEED,
            catch_dist: swung(CATCH_DIST, CATCH_DIST_SWING),
        }
    }

    pub fn speed(self, role: Role) -> f32 {
        match role {
            Role::Seeker => self.seeker_speed,
            Role::Hider => self.hider_speed,
        }
    }
}

impl Default for Tuning {
    fn default() -> Tuning {
        Tuning::new(0)
    }
}

/// Whether the lobby may set `balance`.
pub fn valid_balance(balance: i8) -> bool {
    (-MAX_BALANCE..=MAX_BALANCE).contains(&balance) && balance % BALANCE_STEP == 0
}

pub fn secs(s: u32) -> u32 {
    s * TICK_HZ
}

/// What each build does to the hider speed, and how high it jumps.
/// Retune the characters here.
pub const SPEEDY_SPEED: f32 = 1.3;
pub const SPEEDY_JUMP: f32 = 0.55;
pub const BOUNCY_SPEED: f32 = 0.8;
pub const BOUNCY_JUMP: f32 = 1.9;
/// An angel rises, glides, and dives at this share of Santa's speeds.
pub const WINGED_LIFT: f32 = 0.6;

/// How a hider in `costume` moves when hiders run at `speed`.
pub fn stride(costume: Costume, speed: f32) -> Stride {
    match costume.build() {
        Build::Plain => Stride::hop(speed, JUMP_APEX),
        Build::Speedy => Stride::hop(speed * SPEEDY_SPEED, SPEEDY_JUMP),
        Build::Bouncy => Stride::hop(speed * BOUNCY_SPEED, BOUNCY_JUMP),
        Build::Winged => Stride::wings(speed, Flight::SLEIGH.scaled(WINGED_LIFT)),
    }
}

/// How `a` moves in `phase` under `tuning`, or `None` while it is held
/// still: frozen, or a seeker while the hiders hide. Santa flies his
/// sleigh; a hider moves as its costume does.
pub fn mobility(phase: Phase, a: &AvatarState, tuning: Tuning) -> Option<Stride> {
    let moving = a.status == Status::Active
        && matches!(
            (phase, a.role),
            (Phase::Hiding { .. }, Role::Hider) | (Phase::Seeking { .. }, _)
        );
    let speed = tuning.speed(a.role);
    moving.then(|| match a.role {
        Role::Seeker => Stride::fly(speed),
        Role::Hider => stride(a.costume, speed),
    })
}

/// `a`'s body one step on under `input`: moving as `mobility` allows,
/// held in place while frozen on the tree, or else only falling.
pub fn advance(
    phase: Phase,
    a: &AvatarState,
    tuning: Tuning,
    input: &Input,
    world: &World,
) -> Body {
    match mobility(phase, a, tuning) {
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
/// How long a delivered gift unwraps before a new friend comes out.
pub const UNWRAP_SECS: u32 = 5;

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
        let walk = Some(Stride::walk(HIDER_SPEED));
        assert_eq!(mobility(seek, &plain(hider, active), t), walk);
        assert_eq!(mobility(seek, &plain(hider, frozen), t), None);
        assert_eq!(
            mobility(seek, &plain(seeker, active), t),
            Some(Stride::fly(SEEKER_SPEED))
        );
        let angel_santa = avatar(seeker, active, Costume::Angel);
        assert_eq!(
            mobility(seek, &angel_santa, t),
            Some(Stride::fly(SEEKER_SPEED)),
            "a seeker is Santa whatever it wears"
        );
        assert_eq!(mobility(hide, &plain(hider, active), t), walk);
        assert_eq!(mobility(hide, &plain(seeker, active), t), None);
        assert_eq!(mobility(Phase::Lobby, &plain(hider, active), t), None);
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
            a.body = advance(seek, &a, t, &run, &world);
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
            a.body = advance(seek, &a, t, &input, &world);
            top = top.max(a.body.y);
        }
        (ran, top)
    }

    #[test]
    fn speedy_costumes_outrun_plain_ones_which_outrun_bouncy_ones_who_jump_highest() {
        let (speedy, speedy_jump) = run_and_jump(Costume::Snowman, 20);
        let (plain, plain_jump) = run_and_jump(Costume::Gingerbread, 20);
        let (bouncy, bouncy_jump) = run_and_jump(Costume::MarchingBand, 20);
        assert!((plain - HIDER_SPEED).abs() < 1e-3, "{plain}");
        assert!(
            (speedy - HIDER_SPEED * SPEEDY_SPEED).abs() < 1e-3,
            "{speedy}"
        );
        assert!(
            (bouncy - HIDER_SPEED * BOUNCY_SPEED).abs() < 1e-3,
            "{bouncy}"
        );
        assert!((speedy_jump - SPEEDY_JUMP).abs() < 0.05, "{speedy_jump}");
        assert!((plain_jump - JUMP_APEX).abs() < 0.05, "{plain_jump}");
        assert!((bouncy_jump - BOUNCY_JUMP).abs() < 0.05, "{bouncy_jump}");
        for c in [Costume::Elf, Costume::PolarBear] {
            assert_eq!(run_and_jump(c, 20), (speedy, speedy_jump), "{c:?}");
        }
        assert_eq!(run_and_jump(Costume::CandyCane, 20), (bouncy, bouncy_jump));
    }

    #[test]
    fn an_angel_runs_at_the_plain_speed_and_flies_slower_up_than_santa() {
        let (ran, _) = run_and_jump(Costume::Angel, 20);
        assert!((ran - HIDER_SPEED).abs() < 1e-3, "{ran}");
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
            angel.body = advance(seek, &angel, t, &climb, &world);
            santa.body = advance(seek, &santa, t, &climb, &world);
        }
        assert!(
            (angel.body.y - physics::RISE * WINGED_LIFT).abs() < 0.05,
            "a second of climbing: {}",
            angel.body.y
        );
        assert!((angel.body.y / santa.body.y - WINGED_LIFT).abs() < 0.01);
        for _ in 0..20 {
            angel.body = advance(seek, &angel, t, &Input::default(), &world);
        }
        assert!(angel.body.y > 0.0, "glides down slowly, not falls");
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
    fn balance_swings_seeker_speed_and_reach_and_leaves_hiders_alone() {
        let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
        let even = Tuning::new(0);
        assert_eq!(even, Tuning::default());
        assert_eq!(
            (even.seeker_speed, even.hider_speed, even.catch_dist),
            (SEEKER_SPEED, HIDER_SPEED, CATCH_DIST)
        );
        let seekers = Tuning::new(100);
        assert!(close(seekers.seeker_speed, SEEKER_SPEED * 1.15));
        assert!(close(seekers.catch_dist, CATCH_DIST * 1.25));
        let hiders = Tuning::new(-100);
        assert!(close(hiders.seeker_speed, SEEKER_SPEED * 0.85));
        assert!(close(hiders.catch_dist, CATCH_DIST * 0.75));
        let half = Tuning::new(50);
        assert!(close(half.catch_dist, CATCH_DIST * 1.125), "linear");
        for t in [seekers, hiders, half] {
            assert_eq!(t.hider_speed, HIDER_SPEED);
        }

        let seek = Phase::Seeking { until: Tick(9) };
        let stride = |role, t| mobility(seek, &plain(role, Status::Active), t);
        assert_eq!(
            stride(Role::Seeker, seekers),
            Some(Stride::fly(seekers.seeker_speed))
        );
        assert_eq!(
            stride(Role::Hider, seekers),
            Some(Stride::walk(HIDER_SPEED))
        );

        let reach = |t: Tuning| {
            let world = World::open();
            let at = |x: f32| Body {
                pos: Vec2::new(0.0, x),
                ..Body::default()
            };
            can_catch(at(0.0), at(2.2), &world, t)
        };
        assert!(reach(seekers), "a seeker-favoured catch reaches farther");
        assert!(!reach(even));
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

    #[test]
    fn the_lobby_may_only_set_balance_in_steps_of_five_up_to_a_hundred() {
        for ok in [-100, -5, 0, 5, 30, 100] {
            assert!(valid_balance(ok), "{ok}");
        }
        for bad in [-127, -105, -101, 1, 7, 101, 105, 127] {
            assert!(!valid_balance(bad), "{bad}");
        }
    }
}
