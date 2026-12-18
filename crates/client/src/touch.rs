//! The joysticks a touch screen plays with. A `Rocker` slides along one
//! axis: Santa's climbs or dives his sleigh, its middle holding him level,
//! and an angel's does the same for its wings; Santa's other one turns. A
//! `Stick` walks a hider any way it points. Either pushes by how far the
//! thumb sits from the middle.

/// Thumbs this close to the middle, as a fraction of the way to the edge,
/// push nothing, so the pad has a place to rest.
const DEAD: f64 = 0.2;
/// Thumbs this far out push all the way.
const FULL: f64 = 0.85;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Rocker {
    /// Up is forward (Santa climbs), down is back (Santa dives).
    Vertical,
    /// Left turns left, right turns right.
    Horizontal,
}

impl Rocker {
    /// How hard a finger at `(x, y)` pushes a pad whose box is `left`,
    /// `top`, `width`, `height`, all in CSS pixels: 1 up or right, -1 down
    /// or left, 0 in the middle. A finger slid off the pad pushes all the
    /// way toward the side it is on.
    pub fn tilt(self, x: f64, y: f64, pad: [f64; 4]) -> f32 {
        let off = self.offset(x, y, pad);
        let push = ((off.abs() - DEAD) / (FULL - DEAD)).clamp(0.0, 1.0);
        (push * off.signum()) as f32
    }

    /// Where the stick's knob sits under a finger at `(x, y)`: the thumb's
    /// place along the axis, from -1 at the bottom or left edge to 1 at
    /// the top or right, held at the edge when the finger slides off.
    pub fn knob(self, x: f64, y: f64, pad: [f64; 4]) -> f32 {
        self.offset(x, y, pad).clamp(-1.0, 1.0) as f32
    }

    fn offset(self, x: f64, y: f64, [left, top, width, height]: [f64; 4]) -> f64 {
        let off = match self {
            Rocker::Vertical => (top + height / 2.0 - y) / (height / 2.0),
            Rocker::Horizontal => (x - left - width / 2.0) / (width / 2.0),
        };
        if off.is_finite() { off } else { 0.0 }
    }
}

/// The round joystick a hider walks with: it pushes the way the thumb
/// sits from its middle, harder farther out, in any direction.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Stick;

impl Stick {
    /// How a finger at `(x, y)` pushes a pad whose box is `left`, `top`,
    /// `width`, `height`, in CSS pixels: `.x` up, `.y` right, no longer
    /// than 1, and nothing near the middle. A finger slid off the pad
    /// pushes all the way toward it.
    pub fn tilt(x: f64, y: f64, pad: [f64; 4]) -> game::Vec2 {
        let (up, right) = Stick::offset(x, y, pad);
        let r = up.hypot(right);
        if r <= DEAD {
            return game::Vec2::ZERO;
        }
        let push = ((r - DEAD) / (FULL - DEAD)).min(1.0);
        game::Vec2::new((up / r * push) as f32, (right / r * push) as f32)
    }

    /// Where the knob sits under a finger at `(x, y)`: `(right, up)`, each
    /// from -1 to 1, held on the rim when the finger slides off.
    pub fn knob(x: f64, y: f64, pad: [f64; 4]) -> (f32, f32) {
        let (up, right) = Stick::offset(x, y, pad);
        let r = up.hypot(right).max(1.0);
        ((right / r) as f32, (up / r) as f32)
    }

    fn offset(x: f64, y: f64, [left, top, width, height]: [f64; 4]) -> (f64, f64) {
        let up = (top + height / 2.0 - y) / (height / 2.0);
        let right = (x - left - width / 2.0) / (width / 2.0);
        if up.is_finite() && right.is_finite() {
            (up, right)
        } else {
            (0.0, 0.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: [f64; 4] = [20.0, 600.0, 140.0, 140.0];

    #[test]
    fn the_left_pad_pushes_up_by_how_far_above_the_middle_the_thumb_is() {
        let v = Rocker::Vertical;
        assert_eq!(v.tilt(90.0, 605.0, PAD), 1.0, "near the top");
        assert_eq!(v.tilt(30.0, 670.0, PAD), 0.0, "the middle rests");
        assert_eq!(v.tilt(30.0, 660.0, PAD), 0.0, "and a little either side");
        let small = v.tilt(90.0, 640.0, PAD);
        assert!(0.2 < small && small < 0.6, "between: {small}");
        assert_eq!(v.tilt(150.0, 735.0, PAD), -1.0, "near the bottom");
        assert_eq!(v.tilt(90.0, 900.0, PAD), -1.0, "slid off below");
        assert!(v.tilt(90.0, 700.0, PAD) > v.tilt(90.0, 710.0, PAD));
    }

    #[test]
    fn the_right_pad_turns_harder_toward_either_edge() {
        let h = Rocker::Horizontal;
        assert_eq!(h.tilt(25.0, 700.0, PAD), -1.0, "hard left");
        assert_eq!(h.tilt(95.0, 610.0, PAD), 0.0, "straight on");
        let small = h.tilt(60.0, 730.0, PAD);
        assert!(-0.6 < small && small < -0.2, "a gentle left: {small}");
        assert_eq!(h.tilt(155.0, 700.0, PAD), 1.0, "hard right");
        assert_eq!(h.tilt(-50.0, 700.0, PAD), -1.0, "slid off the side");
    }

    #[test]
    fn the_knob_follows_the_thumb_without_a_dead_middle_and_stops_at_the_rim() {
        let v = Rocker::Vertical;
        assert_eq!(v.knob(90.0, 670.0, PAD), 0.0, "centered");
        let near = v.knob(90.0, 660.0, PAD);
        assert!(
            0.1 < near && near < 0.2,
            "moves inside the dead zone: {near}"
        );
        assert_eq!(v.knob(90.0, 900.0, PAD), -1.0, "slid off below");
        let h = Rocker::Horizontal;
        assert_eq!(h.knob(400.0, 0.0, PAD), 1.0, "slid off the right");
        assert_eq!(h.knob(20.0, 0.0, [20.0, 600.0, 0.0, 0.0]), 0.0, "no size");
    }

    #[test]
    fn a_pad_with_no_size_pushes_nothing() {
        let flat = [20.0, 600.0, 0.0, 0.0];
        assert_eq!(Rocker::Vertical.tilt(20.0, 600.0, flat), 0.0);
        assert_eq!(Rocker::Horizontal.tilt(30.0, 600.0, flat), 0.0);
        assert_eq!(Stick::tilt(30.0, 600.0, flat), game::Vec2::ZERO);
        assert_eq!(Stick::knob(30.0, 600.0, flat), (0.0, 0.0));
    }

    #[test]
    fn the_stick_pushes_whichever_way_the_thumb_sits_and_rests_in_the_middle() {
        // PAD's middle is (90, 670) and its radius 70.
        let near = |a: game::Vec2, b: game::Vec2| (a - b).length() < 1e-5;
        assert_eq!(Stick::tilt(90.0, 670.0, PAD), game::Vec2::ZERO, "rest");
        assert_eq!(Stick::tilt(95.0, 665.0, PAD), game::Vec2::ZERO, "dead");
        assert!(
            near(Stick::tilt(90.0, 605.0, PAD), game::Vec2::new(1.0, 0.0)),
            "up"
        );
        assert!(
            near(Stick::tilt(155.0, 670.0, PAD), game::Vec2::new(0.0, 1.0)),
            "right"
        );
        assert!(
            near(Stick::tilt(90.0, 900.0, PAD), game::Vec2::new(-1.0, 0.0)),
            "off below"
        );
        let diag = Stick::tilt(140.0, 620.0, PAD);
        assert!((diag.x - diag.y).abs() < 1e-5 && diag.x > 0.5, "{diag:?}");
        assert!(diag.length() <= 1.0 + 1e-5, "never past full: {diag:?}");
        let gentle = Stick::tilt(90.0, 640.0, PAD).x;
        assert!(0.2 < gentle && gentle < 0.6, "between: {gentle}");
    }

    #[test]
    fn the_sticks_knob_follows_the_thumb_and_stops_at_the_rim() {
        assert_eq!(Stick::knob(90.0, 670.0, PAD), (0.0, 0.0));
        let (dx, dy) = Stick::knob(125.0, 670.0, PAD);
        assert!((dx - 0.5).abs() < 1e-5 && dy == 0.0);
        let (dx, dy) = Stick::knob(90.0 + 700.0, 670.0 - 700.0, PAD);
        assert!((dx.hypot(dy) - 1.0).abs() < 1e-5, "on the rim: {dx} {dy}");
    }
}
