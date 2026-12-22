//! What the player wants each tick: W/S and Up/Down make `mv`, the mouse
//! and A/D or Left/Right turn `yaw`, Space jumps, and a fixed 50 ms clock
//! says how many ticks are due.
//!
//! Santa is simpler, for children: the sleigh always flies forward, A/D or
//! Left/Right steer, Space, W, or Up climb, and S or Down drop fast.
//!
//! An angel walks like any hider, holding Space to fly up and C or Shift
//! to swoop down; let go of both and it glides.
//!
//! On a touch screen the whole screen is the one control (`touch`). Sliding
//! up or down climbs or dives Santa at a steady speed, sliding sideways
//! turns him, and lifting off holds him level. A hider runs the way the
//! finger slides, turning toward that side, or backs up when it slides
//! straight back, and a tap jumps. An angel walks the same, but a tap on the
//! top half of the screen flies up and one on the bottom half swoops down.
//!
//! `mv.x` is forward and `mv.y` strafe-right, as `game::Input` reads them.

use std::f32::consts::{PI, TAU};

use game::Vec2;

use crate::touch::{self, Half, Ring, Surface, Tap, Touch};

pub const TICK_MS: f64 = 50.0;
/// Ticks owed past this are dropped. A tab that slept should not replay
/// seconds of held keys at once.
const MAX_CATCH_UP: u32 = 4;
/// Radians of turn per CSS pixel of mouse travel.
const TURN_PER_PX: f32 = 0.004;
/// Radians per second A/D or Left/Right turn.
const KEY_TURN_RATE: f32 = 2.6;
/// Radians per second Santa turns at a full slide: gentler
/// than the keys, so a thumb nudges the sleigh rather than swinging it.
const SLIDE_TURN_RATE: f32 = 1.7;
/// How long an angel flies up or down for one tap.
const FLAP_MS: f64 = 400.0;
/// A slide pulled within this many radians of straight back backs
/// up rather than turning round.
const BACK_CONE: f32 = PI / 6.0;
/// Longer frame gaps (a backgrounded tab) turn no further than this.
const MAX_SPIN_MS: f64 = 100.0;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Dir {
    Forward,
    Back,
    Left,
    Right,
}

impl Dir {
    /// From `KeyboardEvent.code`, which names the physical key, so WASD
    /// works on any layout.
    pub fn of_code(code: &str) -> Option<Dir> {
        Some(match code {
            "KeyW" | "ArrowUp" => Dir::Forward,
            "KeyS" | "ArrowDown" => Dir::Back,
            "KeyA" | "ArrowLeft" => Dir::Left,
            "KeyD" | "ArrowRight" => Dir::Right,
            _ => return None,
        })
    }
}

/// A test or debug hook steering in place of the keyboard and mouse.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Script {
    pub mv: Vec2,
    pub yaw: f32,
    pub jump: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Controls {
    held: [bool; 4],
    yaw: f32,
    look: f32,
    jump_held: bool,
    /// A press not yet sent, so a tap shorter than a tick still jumps.
    jump_queued: bool,
    /// When `spin` last ran.
    spun_ms: Option<f64>,
    script: Option<Script>,
    /// Steering Santa's sleigh: see the module docs.
    santa: bool,
    /// Flying an angel: see the module docs.
    wings: bool,
    dive_held: bool,
    surface: Surface,
    /// Santa was last steered by touch, so he holds level with no finger
    /// down, where the keys would let him glide.
    level: bool,
    /// An angel's tap: 1 up or -1 down, until when.
    flap: Option<(f32, f64)>,
}

impl Controls {
    /// Whether the keys steer Santa's sleigh rather than walk.
    pub fn set_santa(&mut self, santa: bool) {
        self.santa = santa;
    }

    /// Whether the player flies on wings, so the dive key drops.
    pub fn set_wings(&mut self, wings: bool) {
        self.wings = wings;
    }

    /// The dive key, C or Shift, went down or up.
    pub fn dive(&mut self, down: bool) {
        self.dive_held = down;
    }

    /// Whether `code`, a `KeyboardEvent.code`, is the dive key.
    pub fn is_dive(code: &str) -> bool {
        matches!(code, "KeyC" | "ShiftLeft" | "ShiftRight")
    }

    pub fn key(&mut self, dir: Dir, down: bool) {
        self.level = false;
        self.held[dir as usize] = down;
    }

    /// Takes in a finger's news on the game's screen.
    pub fn touch(&mut self, t: Touch) {
        let tap = self.surface.touch(t);
        self.level = self.santa;
        if self.santa {
            return;
        }
        match tap {
            Some(Tap::Quick(half)) if self.wings => {
                self.flap = Some((flap(half), t.now_ms + FLAP_MS));
            }
            Some(Tap::Press(half)) if self.wings => {
                self.flap = Some((flap(half), f64::INFINITY));
            }
            Some(Tap::Lift) if self.wings => {
                // At least as long as a tap would have been.
                self.flap = self.flap.map(|(way, _)| (way, t.now_ms + FLAP_MS));
            }
            Some(Tap::Quick(_)) => self.jump_queued = true,
            Some(Tap::Press(_)) => self.jump(true),
            Some(Tap::Lift) => self.jump(false),
            None => {}
        }
    }

    /// The steering finger, to draw.
    pub fn ring(&self) -> Option<Ring> {
        self.surface.ring()
    }

    /// How hard a sliding finger runs and turns right, from -1 to 1:
    /// ahead by how far it is pushed, back when pulled straight back, and
    /// turning by how far round from ahead it points.
    fn walking(&self) -> Option<(f32, f32)> {
        let w = touch::walk(self.surface.slide().filter(|_| !self.santa)?);
        let push = w.length();
        if push == 0.0 {
            return Some((0.0, 0.0));
        }
        let angle = w.y.atan2(w.x);
        if angle.abs() > PI - BACK_CONE {
            return Some((-push, 0.0));
        }
        Some((push, (angle / (PI / 2.0)).clamp(-1.0, 1.0)))
    }

    /// Lets go of every key and finger, for when the window loses focus
    /// mid-press.
    pub fn release_keys(&mut self) {
        self.held = [false; 4];
        self.surface = Surface::default();
        self.level = false;
        self.flap = None;
        self.jump_held = false;
        self.jump_queued = false;
        self.dive_held = false;
    }

    /// The jump key or button went down or up.
    pub fn jump(&mut self, down: bool) {
        self.jump_queued |= down && !self.jump_held;
        self.jump_held = down;
    }

    /// Whether this tick jumps: the key is held, or was pressed since the
    /// last tick. Consumes the press.
    pub fn take_jump(&mut self) -> bool {
        if let Some(s) = self.script {
            return s.jump;
        }
        let climb = self.santa && self.held[Dir::Forward as usize];
        let jump = self.jump_held || self.jump_queued || climb;
        self.jump_queued = false;
        jump
    }

    /// How Santa's sleigh or an angel climbs this tick, as
    /// `game::Input::climb`. Santa: S or Down dives, a sliding finger climbs,
    /// dives, or holds level, and otherwise the sleigh glides. An angel: the
    /// dive key drops, a tap flies up or down, and otherwise it glides, or
    /// climbs on jump.
    pub fn climb(&self) -> Option<f32> {
        if self.script.is_some() {
            None
        } else if self.wings && !self.santa {
            if self.dive_held {
                Some(-1.0)
            } else {
                let now = self.spun_ms.unwrap_or(0.0);
                self.flap.filter(|&(_, until)| now < until).map(|f| f.0)
            }
        } else if !self.santa {
            None
        } else if self.held[Dir::Back as usize] {
            Some(-1.0)
        } else if let Some(slide) = self.surface.slide() {
            Some(touch::climb(slide))
        } else {
            self.level.then_some(0.0)
        }
    }

    /// Turns by the held A/D or Left/Right keys, or a sliding finger, for the
    /// time since the last call. Call it every frame so the view swings
    /// smoothly.
    pub fn spin(&mut self, now_ms: f64) {
        let dt_ms = self
            .spun_ms
            .map_or(0.0, |last| (now_ms - last).clamp(0.0, MAX_SPIN_MS));
        self.spun_ms = Some(now_ms);
        if self.script.is_some() {
            return;
        }
        let right = match (self.walking(), self.surface.slide()) {
            (Some((_, turn)), _) => turn,
            (None, Some(slide)) => touch::turn(slide) * (SLIDE_TURN_RATE / KEY_TURN_RATE),
            (None, None) => self.axis(Dir::Right, Dir::Left),
        };
        if right != 0.0 {
            self.set_yaw(self.yaw - right * KEY_TURN_RATE * (dt_ms / 1000.0) as f32);
        }
    }

    fn axis(&self, pos: Dir, neg: Dir) -> f32 {
        f32::from(u8::from(self.held[pos as usize])) - f32::from(u8::from(self.held[neg as usize]))
    }

    /// Mouse travel to the right turns right, and up looks up.
    pub fn turn(&mut self, dx_px: f64, dy_px: f64) {
        self.set_yaw(self.yaw - dx_px as f32 * TURN_PER_PX);
        self.look = (self.look - dy_px as f32 * TURN_PER_PX)
            .clamp(lightrender::camera::LOOK_DOWN, lightrender::camera::LOOK_UP);
    }

    /// How far up (positive) or down the player looks, for the follow camera.
    pub fn look(&self) -> f32 {
        self.look
    }

    pub fn set_yaw(&mut self, yaw: f32) {
        self.yaw = if (-PI..=PI).contains(&yaw) {
            yaw
        } else {
            (yaw + PI).rem_euclid(TAU) - PI
        };
    }

    pub fn script(&mut self, script: Option<Script>) {
        if let Some(s) = script {
            self.set_yaw(s.yaw);
        }
        self.script = script;
    }

    pub fn scripted(&self) -> bool {
        self.script.is_some()
    }

    /// This tick's `(mv, yaw)`: a script's, else the keys'. The keys only
    /// move forward and back, and Santa always forward; A/D turn, by `spin`.
    pub fn intent(&self) -> (Vec2, f32) {
        if let Some(s) = self.script {
            return (s.mv, s.yaw);
        }
        let ahead = if self.santa {
            1.0
        } else if let Some((ahead, _)) = self.walking() {
            ahead
        } else {
            self.axis(Dir::Forward, Dir::Back)
        };
        (Vec2::new(ahead, 0.0), self.yaw)
    }
}

fn flap(half: Half) -> f32 {
    match half {
        Half::Top => 1.0,
        Half::Bottom => -1.0,
    }
}

/// A fixed-step clock. Call `due` as often as you like; across calls it
/// returns one tick per 50 ms elapsed.
#[derive(Clone, Debug, Default)]
pub struct Ticker {
    next_ms: Option<f64>,
}

impl Ticker {
    pub fn due(&mut self, now_ms: f64) -> u32 {
        let next = *self.next_ms.get_or_insert(now_ms);
        if now_ms < next {
            return 0;
        }
        let owed = ((now_ms - next) / TICK_MS) as u32 + 1;
        let n = owed.min(MAX_CATCH_UP);
        self.next_ms = Some(if owed > MAX_CATCH_UP {
            now_ms + TICK_MS
        } else {
            next + f64::from(n) * TICK_MS
        });
        n
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_1_SQRT_2;

    use game::geom::{facing, right};

    use super::*;
    use crate::touch::tests::touch;
    use crate::touch::{Finger, REACH};

    /// Finger 1 lands mid-screen and slides `up` and `right` of the way to
    /// the rim.
    fn slide(c: &mut Controls, up: f64, right: f64) {
        c.touch(touch(1, Finger::Down, 200.0, 400.0, 0.0));
        let (x, y) = (200.0 + right * REACH, 400.0 - up * REACH);
        c.touch(touch(1, Finger::Move, x, y, 0.0));
    }

    fn tap(c: &mut Controls, y: f64, now_ms: f64) {
        c.touch(touch(1, Finger::Down, 200.0, y, now_ms));
        c.touch(touch(1, Finger::Up, 200.0, y, now_ms + 50.0));
    }

    fn held(dirs: &[Dir]) -> Vec2 {
        let mut c = Controls::default();
        for d in dirs {
            c.key(*d, true);
        }
        c.intent().0
    }

    #[test]
    fn w_and_s_move_forward_and_back_and_a_and_d_do_not_strafe() {
        assert_eq!(held(&[Dir::Forward]), Vec2::new(1.0, 0.0));
        assert_eq!(held(&[Dir::Back]), Vec2::new(-1.0, 0.0));
        assert_eq!(held(&[Dir::Right]), Vec2::ZERO);
        assert_eq!(held(&[Dir::Left, Dir::Forward]), Vec2::new(1.0, 0.0));
        assert_eq!(held(&[Dir::Forward, Dir::Back]), Vec2::ZERO);
        assert_eq!(Dir::of_code("KeyD"), Some(Dir::Right));
        assert_eq!(Dir::of_code("ArrowUp"), Some(Dir::Forward));
        assert_eq!(Dir::of_code("KeyQ"), None);
    }

    #[test]
    fn santa_always_flies_forward_w_climbs_s_dives_and_a_d_still_steer() {
        let mut c = Controls::default();
        c.set_santa(true);
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0), "no key needed to fly");
        assert!(!c.take_jump() && c.climb().is_none(), "glides");
        c.key(Dir::Forward, true);
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0));
        assert!(c.take_jump(), "W climbs like Space");
        c.key(Dir::Forward, false);
        c.key(Dir::Back, true);
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0), "S does not reverse");
        assert_eq!(c.climb(), Some(-1.0), "S drops fast");
        assert!(!c.take_jump());
        c.key(Dir::Back, false);
        c.key(Dir::Right, true);
        c.spin(0.0);
        c.spin(500.0);
        assert!(c.intent().1 < 0.0, "D steers right");

        c.set_santa(false);
        c.release_keys();
        assert_eq!(c.intent().0, Vec2::ZERO, "a hider stands until W");
        c.key(Dir::Back, true);
        assert_eq!(c.climb(), None);
        assert_eq!(c.intent().0, Vec2::new(-1.0, 0.0));
    }

    #[test]
    fn sliding_climbs_and_dives_santa_at_one_speed_and_lifting_off_holds_level() {
        for (up, climb) in [
            (0.4, 1.0),
            (1.0, 1.0),
            (0.0, 0.0),
            (-0.4, -1.0),
            (-1.0, -1.0),
        ] {
            let mut c = Controls::default();
            c.set_santa(true);
            slide(&mut c, up, 0.5);
            assert_eq!(c.climb(), Some(climb), "slid {up}");
            assert_eq!(c.intent().0, Vec2::new(1.0, 0.0), "at a steady speed");
            assert!(!c.take_jump());
            c.touch(touch(1, Finger::Up, 200.0, 400.0, 900.0));
            assert_eq!(c.climb(), Some(0.0), "level");
        }
        let mut c = Controls::default();
        c.set_santa(true);
        tap(&mut c, 100.0, 0.0);
        assert!(!c.take_jump(), "a tap does nothing");
        assert_eq!(c.climb(), Some(0.0));
        c.release_keys();
        assert_eq!(c.climb(), None, "focus lost, the sleigh glides");
    }

    #[test]
    fn an_angel_flies_up_on_a_tap_on_the_top_half_and_down_on_the_bottom() {
        let mut c = Controls::default();
        c.set_wings(true);
        for (y, way) in [(100.0, 1.0), (700.0, -1.0)] {
            c.spin(1000.0);
            tap(&mut c, y, 1000.0);
            assert_eq!(c.climb(), Some(way));
            assert!(!c.take_jump(), "with no jump to climb by");
            assert_eq!(c.intent().0, Vec2::ZERO, "without walking");
            c.spin(1050.0 + FLAP_MS);
            assert_eq!(c.climb(), None, "then glides");
        }
        slide(&mut c, 1.0, 0.0);
        assert_eq!(c.climb(), None, "a slide only walks");
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0));
        c.touch(touch(2, Finger::Down, 300.0, 100.0, 3000.0));
        c.spin(9000.0);
        assert_eq!(c.climb(), Some(1.0), "a second finger held keeps rising");
        assert_eq!(c.intent().0, Vec2::new(1.0, 0.0), "still walking");
        c.touch(touch(2, Finger::Up, 300.0, 100.0, 9000.0));
        c.spin(9000.0 + FLAP_MS);
        assert_eq!(c.climb(), None);
    }

    #[test]
    fn a_hider_jumps_on_a_tap_anywhere_even_while_running() {
        for y in [100.0, 700.0] {
            let mut c = Controls::default();
            tap(&mut c, y, 0.0);
            assert!(c.take_jump());
            assert!(!c.take_jump(), "once");
            assert_eq!(c.climb(), None);
            slide(&mut c, 1.0, 0.0);
            assert!(!c.take_jump(), "a slide does not jump");
            c.touch(touch(2, Finger::Down, 300.0, y, 10.0));
            c.touch(touch(2, Finger::Up, 300.0, y, 20.0));
            assert!(c.take_jump(), "a second finger does");
            assert_eq!(c.intent().0, Vec2::new(1.0, 0.0), "still running");
        }
    }

    /// Where a hider faces and how hard it runs after half a second of a
    /// finger slid `up` and `right`.
    fn walked(up: f64, right: f64) -> (f32, f32) {
        let mut c = Controls::default();
        c.spin(0.0);
        slide(&mut c, up, right);
        for i in 1..=10 {
            c.spin(f64::from(i) * 50.0);
        }
        let (mv, yaw) = c.intent();
        assert_eq!(mv.y, 0.0, "never strafes");
        (mv.x, yaw)
    }

    #[test]
    fn a_slide_runs_the_way_it_points_turning_toward_that_side() {
        assert_eq!(walked(1.0, 0.0), (1.0, 0.0), "straight ahead");
        let (slow, _) = walked(0.4, 0.0);
        assert!(0.2 < slow && slow < 0.5, "a slow walk: {slow}");
        let (run, yaw) = walked(0.0, 1.0);
        assert!((run - 1.0).abs() < 1e-6, "runs while turning");
        assert!(
            (yaw + KEY_TURN_RATE * 0.5).abs() < 1e-4,
            "turns right at full rate: {yaw}"
        );
        let (_, half) = walked(FRAC_1_SQRT_2, -FRAC_1_SQRT_2);
        assert!(
            (half - KEY_TURN_RATE * 0.25).abs() < 1e-3,
            "half left: {half}"
        );
        assert_eq!(walked(-1.0, 0.0), (-1.0, 0.0), "backs up");
        let (back, yaw) = walked(-0.9, 0.3);
        assert!(
            back < 0.0 && yaw == 0.0,
            "near straight back still backs up"
        );
    }

    #[test]
    fn letting_go_stops_a_hider() {
        let mut c = Controls::default();
        slide(&mut c, 1.0, 0.0);
        c.touch(touch(1, Finger::Up, 200.0, 300.0, 500.0));
        assert_eq!(c.intent().0, Vec2::ZERO);
        slide(&mut c, 1.0, 0.0);
        c.release_keys();
        assert_eq!(c.intent().0, Vec2::ZERO, "so does losing focus");
    }

    #[test]
    fn santa_turns_with_a_sideways_slide_gentler_than_on_the_keys() {
        let turned = |right: f64| {
            let mut c = Controls::default();
            c.set_santa(true);
            c.spin(0.0);
            slide(&mut c, 0.0, right);
            for i in 1..=10 {
                c.spin(f64::from(i) * 50.0);
            }
            c.intent().1
        };
        assert!((turned(-1.0) - SLIDE_TURN_RATE * 0.5).abs() < 1e-4, "left");
        assert!((turned(1.0) + SLIDE_TURN_RATE * 0.5).abs() < 1e-4, "right");
        let gentle = turned(-0.5);
        assert!(0.0 < gentle && gentle < turned(-1.0) * 0.7, "{gentle}");
        assert!(turned(-1.0) < KEY_TURN_RATE * 0.5 * 0.8);
    }

    #[test]
    fn released_keys_stop_the_avatar() {
        let mut c = Controls::default();
        c.key(Dir::Forward, true);
        c.release_keys();
        assert_eq!(c.intent().0, Vec2::ZERO);
    }

    #[test]
    fn a_and_d_turn_like_the_mouse_at_a_steady_rate() {
        // Half a second of 16 ms frames, then one long gap.
        let turned = |dir: Dir, gap: f64| {
            let mut c = Controls::default();
            c.spin(0.0);
            c.key(dir, true);
            let mut now = 0.0;
            for _ in 0..31 {
                now += 500.0 / 31.0;
                c.spin(now);
            }
            c.spin(now + gap);
            c.intent().1
        };
        let yaw = turned(Dir::Right, 0.0);
        assert!(
            facing(yaw).dot(right(0.0)) > 0.1,
            "D turns the same way as the mouse moving right"
        );
        assert!((yaw + KEY_TURN_RATE * 0.5).abs() < 1e-4, "{yaw}");
        assert!((turned(Dir::Left, 0.0) - KEY_TURN_RATE * 0.5).abs() < 1e-4);
        assert!(
            (turned(Dir::Left, 5000.0) - KEY_TURN_RATE * 0.6).abs() < 1e-4,
            "a long gap turns no further than MAX_SPIN_MS"
        );

        let mut c = Controls::default();
        c.spin(0.0);
        c.spin(50.0);
        assert_eq!(c.intent().1, 0.0, "no key, no turn");
    }

    #[test]
    fn mouse_right_turns_toward_strafe_right() {
        for start in [0.0, 1.0, -2.5, 3.1] {
            let mut c = Controls::default();
            c.set_yaw(start);
            let before = c.intent().1;
            c.turn(40.0, 0.0);
            let after = c.intent().1;
            assert!(
                facing(after).dot(right(before)) > 0.1,
                "from {start}: {before} -> {after}"
            );
            assert!((-PI..=PI).contains(&after));
        }
    }

    #[test]
    fn mouse_up_looks_up_within_the_camera_limits() {
        let mut c = Controls::default();
        c.turn(0.0, -50.0);
        assert!(c.look() > 0.1);
        c.turn(0.0, -1e6);
        assert_eq!(c.look(), lightrender::camera::LOOK_UP);
        c.turn(0.0, 1e6);
        assert_eq!(c.look(), lightrender::camera::LOOK_DOWN);
    }

    #[test]
    fn a_tap_between_ticks_jumps_once() {
        let mut c = Controls::default();
        c.jump(true);
        c.jump(false);
        assert!(c.take_jump(), "the tap is sent");
        assert!(!c.take_jump(), "and only once");
    }

    #[test]
    fn holding_jump_keeps_asking_and_key_repeat_adds_nothing() {
        let mut c = Controls::default();
        c.jump(true);
        assert!(c.take_jump());
        c.jump(true);
        assert!(c.take_jump(), "still held");
        c.jump(false);
        assert!(!c.take_jump(), "released");
        c.jump(true);
        c.release_keys();
        assert!(!c.take_jump(), "focus lost drops the press");
    }

    #[test]
    fn an_angel_walks_on_w_and_s_and_dives_on_c_but_a_walker_does_not() {
        let mut c = Controls::default();
        c.set_wings(true);
        c.key(Dir::Back, true);
        assert_eq!(c.intent().0, Vec2::new(-1.0, 0.0), "S walks back");
        assert_eq!(c.climb(), None, "and glides");
        assert!(Controls::is_dive("KeyC"));
        c.dive(true);
        assert_eq!(c.climb(), Some(-1.0));
        c.release_keys();
        assert_eq!(c.climb(), None);
        c.set_wings(false);
        c.dive(true);
        assert_eq!(c.climb(), None, "a walker cannot dive");
    }

    #[test]
    fn a_script_overrides_the_keyboard_until_released() {
        let mut c = Controls::default();
        c.key(Dir::Forward, true);
        let mv = Vec2::new(0.0, -1.0);
        c.script(Some(Script {
            mv,
            yaw: 1.0,
            jump: false,
        }));
        assert_eq!(c.intent(), (mv, 1.0));
        c.script(None);
        assert_eq!(c.intent(), (Vec2::new(1.0, 0.0), 1.0), "keeps the yaw");
    }

    #[test]
    fn the_ticker_emits_one_tick_per_50_ms_however_often_it_is_asked() {
        let mut t = Ticker::default();
        let mut ticks = 0;
        let mut now = 1000.0;
        while now < 2000.0 {
            ticks += t.due(now);
            ticks += t.due(now);
            now += 16.7;
        }
        assert_eq!(ticks, 20);
    }

    #[test]
    fn the_ticker_drops_ticks_owed_after_a_long_sleep() {
        let mut t = Ticker::default();
        assert_eq!(t.due(0.0), 1);
        assert_eq!(t.due(5000.0), MAX_CATCH_UP);
        assert_eq!(t.due(5010.0), 0);
        assert_eq!(t.due(5050.0), 1);
    }
}
