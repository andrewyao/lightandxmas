//! Each player's walk cycle, read off how their avatar actually moves, so
//! the figure's limbs keep pace with its feet.

use std::collections::{BTreeMap, BTreeSet};

use game::{AvatarView, PlayerId, Status, Vec2};
use lightrender::figure::{Character, Pose, cycles_per_metre};

use crate::costume::Costume;

/// Frames further apart than this (a backgrounded tab) re-anchor the gait
/// instead of reading a speed off the gap.
const MAX_GAP_MS: f64 = 100.0;
/// Further than this between frames is a respawn, not a step.
const TELEPORT: f32 = 1.5;
/// Speed smoothing, applied twice. Your own avatar moves in 50 ms jumps, so
/// this spans a couple of them, and the second pass irons out the ripple
/// the first leaves.
const SMOOTH_MS: f64 = 100.0;
/// How quickly a figure tucks on take-off and unfolds on landing.
const AIR_MS: f64 = 70.0;

#[derive(Copy, Clone, Debug)]
struct Gait {
    yaw: f32,
    turn: f32,
    bank: f32,
    pos: Vec2,
    at_ms: f64,
    /// Metres per second, smoothed once.
    rough: f32,
    /// Metres per second, smoothed twice.
    speed: f32,
    /// Through the stride, in [0, 1).
    phase: f32,
    /// Eases toward 1 while airborne and 0 on the ground.
    air: f32,
    /// Seconds since the gait began: breathing and the airborne loop.
    clock: f32,
}

impl Gait {
    fn at(pos: Vec2, at_ms: f64) -> Gait {
        Gait {
            yaw: 0.,
            turn: 0.,
            bank: 0.,
            pos,
            at_ms,
            rough: 0.0,
            speed: 0.0,
            phase: 0.0,
            air: 0.0,
            clock: 0.0,
        }
    }

    /// Moves on to `pos`, the stride kept by `character` drawn at `scale`.
    fn step(
        &mut self,
        (character, scale): (Character, f32),
        pos: Vec2,
        airborne: bool,
        now_ms: f64,
    ) {
        let dt_ms = now_ms - self.at_ms;
        if dt_ms > 0.0 {
            let k = 1.0 - (-dt_ms.min(MAX_GAP_MS) / AIR_MS).exp() as f32;
            self.air += (f32::from(u8::from(airborne)) - self.air) * k;
            self.clock += (dt_ms.min(MAX_GAP_MS) / 1000.0) as f32;
        }
        let moved = pos.distance(self.pos);
        if dt_ms <= 0.0 && moved == 0.0 {
            return;
        }
        if moved > TELEPORT {
            self.rough = 0.0;
            self.speed = 0.0;
        } else if dt_ms > 0.0 && dt_ms <= MAX_GAP_MS {
            let sample = moved / (dt_ms / 1000.0) as f32;
            let k = 1.0 - (-dt_ms / SMOOTH_MS).exp() as f32;
            self.rough += (sample - self.rough) * k;
            self.speed += (self.rough - self.speed) * k;
            let metres = (dt_ms / 1000.0) as f32 * self.speed;
            let advance = metres * cycles_per_metre(character, self.speed / scale) / scale;
            self.phase = (self.phase + advance).rem_euclid(1.0);
        }
        self.pos = pos;
        self.at_ms = now_ms;
    }
}

/// Walk cycles of every active player, kept across frames, and the time
/// of the frame they were last posed for, which the rest of the scene
/// animates to.
#[derive(Clone, Debug, Default)]
pub struct Gaits {
    walks: BTreeMap<PlayerId, Gait>,
    at_ms: f64,
}

impl Gaits {
    /// Folds in this frame's `avatars`. Players no longer active are
    /// forgotten, so a frozen hider stands still.
    pub fn update(&mut self, avatars: &[AvatarView], now_ms: f64) {
        self.advance(avatars, now_ms, None);
    }

    pub fn update_world(&mut self, avatars: &[AvatarView], now_ms: f64, world: &game::World) {
        self.advance(avatars, now_ms, Some(world));
    }

    pub fn bank(&self, id: PlayerId) -> f32 {
        self.walks.get(&id).map_or(0., |g| g.bank)
    }

    fn advance(&mut self, avatars: &[AvatarView], now_ms: f64, world: Option<&game::World>) {
        let active = |a: &&AvatarView| a.status == Status::Active;
        let kept: BTreeSet<PlayerId> = avatars.iter().filter(active).map(|a| a.id).collect();
        self.at_ms = now_ms;
        self.walks.retain(|id, _| kept.contains(id));
        for a in avatars.iter().filter(active) {
            let b = a.body;
            let costume = Costume::of(a);
            let airborne = if matches!(
                costume,
                Costume::Santa | Costume::Hider(game::Costume::Angel)
            ) {
                world.map_or(b.y > 0., |w| {
                    b.y > game::physics::ground(b.pos, b.y, w) + 0.015
                })
            } else {
                b.vy != 0.
            };
            let g = self.walks.entry(a.id).or_insert_with(|| Gait {
                yaw: b.yaw,
                air: u8::from(airborne) as f32,
                ..Gait::at(b.pos, now_ms)
            });
            let dt = now_ms - g.at_ms;
            if costume != Costume::Santa || dt > MAX_GAP_MS || b.pos.distance(g.pos) > TELEPORT {
                g.turn = 0.;
                g.bank = 0.;
            } else if dt > 0. {
                // Smooth before limiting so 50 ms simulation steps don't pulse.
                let delta = b.yaw - g.yaw;
                let rate = delta.sin().atan2(delta.cos()) * 1000. / dt as f32;
                let k = 1. - (-dt / 85.).exp() as f32;
                g.turn += (rate - g.turn) * k;
                // +X is the rider's left, so positive yaw needs negative roll.
                let target = -(g.turn / 2.6).clamp(-1., 1.) * 15_f32.to_radians();
                g.bank += (target - g.bank) * k;
            }
            g.yaw = b.yaw;
            g.step(costume.stride(a.id), b.pos, airborne, now_ms);
            // Slow the wing cycle continuously through a glide.
            if costume == Costume::Hider(game::Costume::Angel) && b.vy < 0. {
                g.clock -= dt.clamp(0., MAX_GAP_MS) as f32 * 0.0004;
            }
        }
    }

    /// The frame time of the last `update`.
    pub fn at_ms(&self) -> f64 {
        self.at_ms
    }

    /// How `id`'s figure stands this frame. Unknown players stand at rest.
    pub fn pose(&self, id: PlayerId) -> Pose {
        self.walks.get(&id).map_or_else(Pose::default, |g| Pose {
            phase: g.phase,
            speed: g.speed,
            air: g.air,
            clock: g.clock,
            ..Pose::default()
        })
    }
}

/// Fixed poses, for stills. The next `update` for a player re-anchors it
/// where it then stands.
impl FromIterator<(PlayerId, Pose)> for Gaits {
    fn from_iter<I: IntoIterator<Item = (PlayerId, Pose)>>(poses: I) -> Gaits {
        let walks = poses
            .into_iter()
            .map(|(id, pose)| {
                let speed = pose.speed.max(0.0);
                let gait = Gait {
                    rough: speed,
                    speed,
                    phase: pose.phase.rem_euclid(1.0),
                    air: pose.air.clamp(0.0, 1.0),
                    clock: pose.clock,
                    ..Gait::at(Vec2::ZERO, f64::NEG_INFINITY)
                };
                (id, gait)
            })
            .collect();
        Gaits { walks, at_ms: 0.0 }
    }
}

#[cfg(test)]
mod tests {
    use game::rules::HIDER_SPEED;
    use game::{Body, Control, Role};

    use super::*;
    use crate::draw::character;

    fn avatar(id: u32, x: f32) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role: Role::Hider,
            status: Status::Active,
            control: Control::Human,
            costume: game::Costume::of(PlayerId(id)),
        }
    }

    const FRAME_MS: f64 = 1000.0 / 60.0;
    const TICK_MS: f64 = 50.0;

    /// Your own avatar at full speed as the browser sees it: a 0.2 m step
    /// every 50 ms tick, sampled at 60 frames a second. Returns each
    /// frame's pose after the first half second.
    fn run_at_full_speed(gaits: &mut Gaits, frames: usize) -> Vec<Pose> {
        let step = HIDER_SPEED * (TICK_MS / 1000.0) as f32;
        let mut poses = Vec::new();
        for f in 0..frames {
            let now = f as f64 * FRAME_MS;
            let x = (now / TICK_MS).floor() as f32 * step;
            gaits.update(&[avatar(1, x)], now);
            if now > 500.0 {
                poses.push(gaits.pose(PlayerId(1)));
            }
        }
        poses
    }

    #[test]
    fn running_in_tick_sized_jumps_gives_a_steady_full_speed() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let poses = run_at_full_speed(&mut gaits, 120);
        let speeds = poses.iter().map(|p| p.speed);
        let low = speeds.clone().fold(f32::INFINITY, f32::min);
        let high = speeds.fold(0.0, f32::max);
        assert!(
            low > 0.92 * HIDER_SPEED && high <= 1.02 * HIDER_SPEED,
            "speed {low}..{high}"
        );
    }

    #[test]
    fn the_phase_advances_every_frame_not_only_on_ticks() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let poses = run_at_full_speed(&mut gaits, 120);
        let advances: Vec<f32> = poses
            .windows(2)
            .map(|w| (w[1].phase - w[0].phase).rem_euclid(1.0))
            .collect();
        let mean = advances.iter().sum::<f32>() / advances.len() as f32;
        // Feet don't skate: per second, the cycle covers the ground moved.
        let per_second = mean as f64 / FRAME_MS * 1000.0;
        let speed = poses.last().expect("ran").speed;
        let expected = f64::from(speed * cycles_per_metre(character(PlayerId(1)), speed));
        assert!(
            (per_second / expected - 1.0).abs() < 0.1,
            "{per_second} vs {expected}"
        );
        for a in advances {
            assert!(
                a > 0.6 * mean && a < 1.4 * mean,
                "{a} against a mean of {mean}"
            );
        }
        assert!(poses.iter().all(|p| (0.0..1.0).contains(&p.phase)));
    }

    #[test]
    fn a_player_who_stops_comes_to_rest() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        run_at_full_speed(&mut gaits, 60);
        let x = (60.0 * FRAME_MS / TICK_MS).floor() as f32 * 0.2;
        for f in 60..120 {
            gaits.update(&[avatar(1, x)], f as f64 * FRAME_MS);
        }
        assert!(
            gaits.pose(PlayerId(1)).speed < 0.05,
            "{:?}",
            gaits.pose(PlayerId(1))
        );
    }

    #[test]
    fn a_respawn_across_the_map_is_not_a_sprint() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], 0.0);
        gaits.update(&[avatar(1, 30.0)], FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
        gaits.update(&[avatar(1, 30.0)], 2.0 * FRAME_MS);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    #[test]
    fn a_long_pause_between_frames_is_not_a_sprint() {
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0)], 0.0);
        gaits.update(&[avatar(1, 1.2)], 3000.0);
        assert_eq!(gaits.pose(PlayerId(1)).speed, 0.0);
    }

    #[test]
    fn players_who_leave_or_are_frozen_are_forgotten() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        gaits.update(&[avatar(1, 0.0), avatar(2, 0.0)], 0.0);
        gaits.update(&[avatar(1, 0.05), avatar(2, 0.05)], FRAME_MS);
        let mut frozen = avatar(2, 0.1);
        frozen.status = Status::Frozen;
        gaits.update(&[avatar(1, 0.1), frozen], 2.0 * FRAME_MS);
        assert!(gaits.pose(PlayerId(1)).speed > 0.0);
        assert_eq!(gaits.pose(PlayerId(2)), Pose::default());
        assert_eq!(
            gaits.walks.keys().copied().collect::<Vec<_>>(),
            [PlayerId(1)]
        );
        gaits.update(&[], 3.0 * FRAME_MS);
        assert!(gaits.walks.is_empty());
    }

    #[test]
    fn unknown_players_stand_at_rest() {
        assert_eq!(Gaits::default().pose(PlayerId(9)), Pose::default());
    }

    #[test]
    fn a_figure_tucks_while_airborne_and_unfolds_on_landing() {
        art::installed();
        art::installed();
        let mut gaits = Gaits::default();
        let mut a = avatar(1, 0.0);
        gaits.update(&[a], 0.0);
        assert_eq!(gaits.pose(PlayerId(1)).air, 0.0);
        a.body.vy = 5.0;
        for f in 1..=12 {
            gaits.update(&[a], f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air > 0.9, "tucked in the air");
        a.body.vy = 0.0;
        for f in 13..=24 {
            gaits.update(&[a], f as f64 * FRAME_MS);
        }
        assert!(gaits.pose(PlayerId(1)).air < 0.1, "unfolded on landing");
    }

    #[test]
    fn fixed_poses_hold_until_the_player_moves() {
        art::installed();
        art::installed();
        let pose = Pose {
            phase: 0.3,
            speed: 2.0,
            clock: 1.5,
            ..Pose::default()
        };
        let mut gaits: Gaits = [(PlayerId(3), pose)].into_iter().collect();
        assert_eq!(gaits.pose(PlayerId(3)), pose);
        gaits.update(&[avatar(3, 40.0)], 1000.0);
        gaits.update(&[avatar(3, 40.05)], 1000.0 + FRAME_MS);
        assert!(
            gaits.pose(PlayerId(3)).speed < 2.0,
            "re-anchored, not a sprint"
        );
    }

    #[test]
    fn banking_wraps_reverses_and_levels() {
        art::installed();
        let mut a = avatar(1, 0.);
        a.role = Role::Seeker;
        let mut g = Gaits::default();
        for i in 0..=60 {
            let steps = if i <= 20 { i } else { (40 - i).max(0) };
            let yaw = 3.1 + steps as f32 * 0.13;
            a.body.yaw = yaw.sin().atan2(yaw.cos());
            g.update(&[a], i as f64 * 50.);
            let bank = g.bank(a.id).to_degrees();
            assert!(bank.abs() <= 15.01);
            match i {
                1 | 20 => assert!(bank < 0.),
                40 => assert!(bank > 14.),
                60 => assert!(bank.abs() < 0.1),
                _ => {}
            }
        }
    }

    #[test]
    fn angel_spreads_at_zero_vertical_speed_and_folds_on_landing() {
        art::installed();
        let mut a = avatar(1, 0.);
        a.costume = game::Costume::Angel;
        let mut g = Gaits::default();
        let world = game::World::open();
        for i in 0..=20 {
            a.body.y = if i <= 10 { i.min(4) as f32 } else { 0. };
            g.update_world(&[a], i as f64 * 50., &world);
            if i == 10 {
                assert!(g.pose(a.id).air > 0.99);
            }
        }
        assert!(g.pose(a.id).air < 0.01);
    }
}
