//! The two big pads a touch screen plays with. Each is a rocker: the left
//! one presses W or S by which half the thumb is on, the right one A or D.
//! So a hider walks forward and back and Santa climbs and dives, by the
//! same rules as the keys (`input`), and both turn with the right pad.

use crate::input::Dir;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Rocker {
    /// Upper half forward (Santa climbs), lower half back (Santa dives).
    Vertical,
    /// Left half turns left, right half turns right.
    Horizontal,
}

impl Rocker {
    /// The key a finger at `(x, y)` presses on a pad whose box is `left`,
    /// `top`, `width`, `height`, all in CSS pixels. A finger slid off the
    /// pad still presses the side it is on.
    pub fn press(self, x: f64, y: f64, [left, top, width, height]: [f64; 4]) -> Dir {
        match self {
            Rocker::Vertical if y < top + height / 2.0 => Dir::Forward,
            Rocker::Vertical => Dir::Back,
            Rocker::Horizontal if x < left + width / 2.0 => Dir::Left,
            Rocker::Horizontal => Dir::Right,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAD: [f64; 4] = [20.0, 600.0, 140.0, 140.0];

    #[test]
    fn the_left_pad_presses_forward_on_its_top_half_and_back_on_its_bottom() {
        let v = Rocker::Vertical;
        assert_eq!(v.press(90.0, 610.0, PAD), Dir::Forward);
        assert_eq!(v.press(30.0, 669.0, PAD), Dir::Forward);
        assert_eq!(v.press(150.0, 671.0, PAD), Dir::Back);
        assert_eq!(v.press(90.0, 900.0, PAD), Dir::Back, "slid off below");
    }

    #[test]
    fn the_right_pad_turns_by_which_half_the_thumb_is_on() {
        let h = Rocker::Horizontal;
        assert_eq!(h.press(40.0, 700.0, PAD), Dir::Left);
        assert_eq!(h.press(89.0, 610.0, PAD), Dir::Left);
        assert_eq!(h.press(91.0, 730.0, PAD), Dir::Right);
        assert_eq!(h.press(-50.0, 700.0, PAD), Dir::Left, "slid off the side");
    }
}
