//! The two joysticks a touch screen plays with. Each slides along one axis:
//! how far the thumb sits from the middle says how hard it pushes. The left
//! one walks a hider forward or back, or climbs or dives Santa's sleigh,
//! and its middle holds Santa level. The right one turns, faster toward
//! either edge.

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
    }
}
