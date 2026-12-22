//! The whole screen as one touch control. The first finger to slide steers:
//! the screen acts as a stick whose middle is where the finger landed, and
//! the middle trails a finger that slides on past the rim, so turning back
//! answers at once. A quick touch is a tap, and so is any second finger
//! while the first one steers.
//!
//! What a slide or a tap does depends on who is played: see `input`.

use game::Vec2;

/// How far, in CSS pixels, a finger slides from the middle to the rim.
pub const REACH: f64 = 64.0;
/// A finger that has moved less than this is still a tap.
const SLOP: f64 = 10.0;
/// And one held longer than this is not.
const TAP_MS: f64 = 300.0;
/// Slides this close to the middle, as a fraction of the way to the rim,
/// push nothing.
const DEAD: f32 = 0.2;
/// Slides this far out push all the way.
const FULL: f32 = 0.85;
/// How far up or down a slide must be to climb or dive the sleigh, so a
/// sideways one only turns it.
const CLIMB: f32 = 0.3;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Finger {
    Down,
    Move,
    Up,
    /// The browser took the finger away: it lifts, but never taps.
    Cancel,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Half {
    Top,
    Bottom,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Tap {
    /// The only finger came and went.
    Quick(Half),
    /// A second finger went down, and holds until `Lift`.
    Press(Half),
    Lift,
}

/// One finger's news: which, what, where in CSS pixels, and when.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Touch {
    pub id: i32,
    pub finger: Finger,
    pub x: f64,
    pub y: f64,
    /// The screen's height, which halves a tap.
    pub height: f64,
    pub now_ms: f64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
struct Thumb {
    id: i32,
    middle: (f64, f64),
    at: (f64, f64),
    down_ms: f64,
    slid: bool,
}

/// The steering finger as drawn: its middle in CSS pixels and how far it
/// has slid.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Ring {
    pub middle: (f64, f64),
    pub slide: Vec2,
}

#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Surface {
    thumb: Option<Thumb>,
    tapper: Option<i32>,
}

impl Surface {
    /// Takes in one finger's news, and says if it was a tap.
    pub fn touch(&mut self, t: Touch) -> Option<Tap> {
        let half = if t.y < t.height / 2.0 {
            Half::Top
        } else {
            Half::Bottom
        };
        if t.finger == Finger::Down {
            if self.thumb.is_none() {
                self.thumb = Some(Thumb {
                    id: t.id,
                    middle: (t.x, t.y),
                    at: (t.x, t.y),
                    down_ms: t.now_ms,
                    slid: false,
                });
            } else if self.tapper.is_none() {
                self.tapper = Some(t.id);
                return Some(Tap::Press(half));
            }
            return None;
        }
        let lifted = t.finger != Finger::Move;
        if self.tapper == Some(t.id) {
            if lifted {
                self.tapper = None;
                return Some(Tap::Lift);
            }
            return None;
        }
        let thumb = self.thumb.as_mut().filter(|h| h.id == t.id)?;
        thumb.slide_to(t.x, t.y);
        if !lifted {
            return None;
        }
        let tapped = t.finger == Finger::Up && !thumb.slid && t.now_ms - thumb.down_ms <= TAP_MS;
        self.thumb = None;
        tapped.then_some(Tap::Quick(half))
    }

    /// How far the steering finger has slid, no longer than 1: `.x` up and
    /// `.y` right. None until one slides.
    pub fn slide(&self) -> Option<Vec2> {
        self.ring().map(|r| r.slide)
    }

    pub fn ring(&self) -> Option<Ring> {
        self.thumb.filter(|t| t.slid).map(|t| Ring {
            middle: t.middle,
            slide: Vec2::new(
                ((t.middle.1 - t.at.1) / REACH) as f32,
                ((t.at.0 - t.middle.0) / REACH) as f32,
            ),
        })
    }
}

impl Thumb {
    fn slide_to(&mut self, x: f64, y: f64) {
        self.at = (x, y);
        let (dx, dy) = (x - self.middle.0, y - self.middle.1);
        let far = dx.hypot(dy);
        self.slid |= far > SLOP;
        if far > REACH {
            let k = 1.0 - REACH / far;
            self.middle.0 += dx * k;
            self.middle.1 += dy * k;
        }
    }
}

fn eased(off: f32) -> f32 {
    ((off.abs() - DEAD) / (FULL - DEAD)).clamp(0.0, 1.0) * off.signum()
}

/// How a slide walks a hider: the way it points, harder farther out.
pub fn walk(slide: Vec2) -> Vec2 {
    let r = slide.length();
    if r <= DEAD {
        Vec2::ZERO
    } else {
        slide * (eased(r) / r)
    }
}

/// How a slide turns Santa's sleigh, 1 hard right.
pub fn turn(slide: Vec2) -> f32 {
    eased(slide.y)
}

/// How a slide climbs Santa's sleigh: always at the one speed, up, down,
/// or level.
pub fn climb(slide: Vec2) -> f32 {
    if slide.x.abs() < CLIMB {
        0.0
    } else {
        slide.x.signum()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Finger `id`'s news on a screen 800 high.
    pub(crate) fn touch(id: i32, finger: Finger, x: f64, y: f64, now_ms: f64) -> Touch {
        Touch {
            id,
            finger,
            x,
            y,
            height: 800.0,
            now_ms,
        }
    }

    #[test]
    fn a_slide_steers_from_wherever_the_finger_landed() {
        for (x, y) in [(20.0, 30.0), (300.0, 700.0)] {
            let mut s = Surface::default();
            assert_eq!(s.touch(touch(1, Finger::Down, x, y, 0.0)), None);
            assert_eq!(s.slide(), None, "not until it slides");
            s.touch(touch(1, Finger::Move, x, y - REACH / 2.0, 50.0));
            assert_eq!(s.slide(), Some(Vec2::new(0.5, 0.0)), "half way up");
            s.touch(touch(1, Finger::Move, x + REACH, y, 90.0));
            assert_eq!(s.slide(), Some(Vec2::new(0.0, 1.0)), "right");
            assert_eq!(s.touch(touch(1, Finger::Up, x + REACH, y, 100.0)), None);
            assert_eq!(s.slide(), None, "let go");
        }
    }

    #[test]
    fn the_middle_trails_a_long_slide_so_turning_back_answers_at_once() {
        let mut s = Surface::default();
        s.touch(touch(1, Finger::Down, 100.0, 700.0, 0.0));
        s.touch(touch(1, Finger::Move, 100.0, 200.0, 100.0));
        assert_eq!(s.slide(), Some(Vec2::new(1.0, 0.0)), "no farther than 1");
        s.touch(touch(1, Finger::Move, 100.0, 200.0 + 2.0 * REACH, 200.0));
        assert_eq!(s.slide(), Some(Vec2::new(-1.0, 0.0)), "and straight down");
    }

    #[test]
    fn a_quick_touch_is_a_tap_on_its_half_but_a_slide_a_hold_or_a_cancel_is_not() {
        let end = |y: f64, moved: f64, finger, ms| {
            let mut s = Surface::default();
            s.touch(touch(1, Finger::Down, 100.0, y, 0.0));
            s.touch(touch(1, finger, 100.0 + moved, y, ms))
        };
        assert_eq!(
            end(399.0, 4.0, Finger::Up, 90.0),
            Some(Tap::Quick(Half::Top))
        );
        assert_eq!(
            end(401.0, 0.0, Finger::Up, 90.0),
            Some(Tap::Quick(Half::Bottom))
        );
        assert_eq!(end(100.0, 30.0, Finger::Up, 90.0), None, "slid");
        assert_eq!(end(100.0, 0.0, Finger::Up, 900.0), None, "held");
        assert_eq!(end(100.0, 0.0, Finger::Cancel, 90.0), None, "taken away");
    }

    #[test]
    fn a_second_finger_taps_while_the_first_keeps_steering() {
        let mut s = Surface::default();
        s.touch(touch(1, Finger::Down, 100.0, 700.0, 0.0));
        s.touch(touch(1, Finger::Move, 100.0, 700.0 - REACH, 50.0));
        let ahead = s.slide();
        let press = s.touch(touch(2, Finger::Down, 300.0, 100.0, 60.0));
        assert_eq!(press, Some(Tap::Press(Half::Top)));
        assert_eq!(s.touch(touch(3, Finger::Down, 9.0, 9.0, 61.0)), None);
        s.touch(touch(2, Finger::Move, 350.0, 500.0, 70.0));
        assert_eq!(s.slide(), ahead, "only the first steers");
        let lift = s.touch(touch(2, Finger::Up, 350.0, 500.0, 80.0));
        assert_eq!(lift, Some(Tap::Lift));
        assert_eq!(s.slide(), ahead);
    }

    #[test]
    fn the_sleigh_climbs_and_dives_at_one_speed_and_turns_in_proportion() {
        assert_eq!(climb(Vec2::new(0.4, 0.0)), 1.0);
        assert_eq!(climb(Vec2::new(1.0, 0.0)), 1.0, "no faster farther out");
        assert_eq!(climb(Vec2::new(-0.4, 0.9)), -1.0, "while turning too");
        assert_eq!(climb(Vec2::new(0.2, 0.9)), 0.0, "a sideways slide is level");
        assert_eq!(
            turn(Vec2::new(1.0, 0.1)),
            0.0,
            "an upright one goes straight"
        );
        assert_eq!(turn(Vec2::new(0.0, -1.0)), -1.0, "hard left");
        let gentle = turn(Vec2::new(0.0, 0.5));
        assert!(0.3 < gentle && gentle < 0.6, "{gentle}");
    }

    #[test]
    fn a_walk_goes_the_way_the_slide_points_and_rests_near_the_middle() {
        assert_eq!(walk(Vec2::new(0.1, 0.1)), Vec2::ZERO);
        assert_eq!(walk(Vec2::new(1.0, 0.0)), Vec2::new(1.0, 0.0));
        let diag = walk(Vec2::new(0.6, -0.6));
        assert!((diag.x + diag.y).abs() < 1e-5 && diag.x > 0.5, "{diag:?}");
        assert!(diag.length() <= 1.0 + 1e-5);
        let gentle = walk(Vec2::new(0.4, 0.0)).x;
        assert!(0.2 < gentle && gentle < 0.6, "{gentle}");
    }
}
