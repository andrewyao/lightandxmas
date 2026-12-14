//! The game's numbers, and who may move and catch.

use crate::geom::{Vec2, Vec3, facing};
use crate::model::{Body, Difficulty, Input, Phase, Role, Status};
use crate::physics::{self, Stride};
use crate::world::{World, tree_slot};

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

/// The speed an avatar moves at in `phase` under `tuning`, or `None`
/// while it is held still: frozen, or a seeker while the hiders hide.
pub fn mobility(phase: Phase, role: Role, status: Status, tuning: Tuning) -> Option<Stride> {
    let moving = status == Status::Active
        && matches!(
            (phase, role),
            (Phase::Hiding { .. }, Role::Hider) | (Phase::Seeking { .. }, _)
        );
    let speed = tuning.speed(role);
    moving.then_some(match role {
        Role::Seeker => Stride::fly(speed),
        Role::Hider => Stride::walk(speed),
    })
}

/// `body` one step on under `input`: moving as `mobility` allows, held in
/// place while frozen on the tree, or else only falling.
pub fn advance(
    phase: Phase,
    role: Role,
    status: Status,
    tuning: Tuning,
    body: Body,
    input: &Input,
    world: &World,
) -> Body {
    match mobility(phase, role, status, tuning) {
        Some(stride) => physics::step(body, input, stride, world),
        None if status == Status::Frozen => body,
        None => physics::fall(body, world),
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

    #[test]
    fn only_an_active_avatar_moves_the_seeker_waits_out_the_hide_and_flies() {
        let seek = Phase::Seeking { until: Tick(9) };
        let hide = Phase::Hiding { until: Tick(9) };
        let t = Tuning::default();
        assert_eq!(
            mobility(seek, Role::Hider, Status::Active, t),
            Some(Stride::walk(HIDER_SPEED))
        );
        assert_eq!(mobility(seek, Role::Hider, Status::Frozen, t), None);
        assert_eq!(
            mobility(seek, Role::Seeker, Status::Active, t),
            Some(Stride::fly(SEEKER_SPEED))
        );
        assert_eq!(
            mobility(hide, Role::Hider, Status::Active, t),
            Some(Stride::walk(HIDER_SPEED))
        );
        assert_eq!(mobility(hide, Role::Seeker, Status::Active, t), None);
        assert_eq!(mobility(Phase::Lobby, Role::Hider, Status::Active, t), None);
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
        let stride = |role, t| mobility(seek, role, Status::Active, t);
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
