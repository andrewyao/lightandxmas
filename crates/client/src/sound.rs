//! What the player hears: cues read from events and from frame-to-frame
//! changes in your own avatar, and each cue's sound as a table of tones the
//! wasm shell synthesizes.

use game::{Body, Event, Phase, PlayerId, Role, Status, Vec2, ViewState};
use lightaudio::tone;
pub use lightaudio::{Tone, Wave};

use crate::ui::Camera;

/// Something to hear. `near` is 1 at the listener and falls with distance.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Cue {
    Jump,
    Spring,
    Land,
    SoftLand,
    /// Someone else is caught.
    Capture {
        near: f32,
    },
    /// You are caught.
    Caught,
    Thaw {
        near: f32,
    },
    RoundStart,
    /// The round is over, for everyone in it.
    Win,
    /// You picked up a gift.
    PickedUp,
    /// A gift reached a Gingerbread House.
    Delivered {
        near: f32,
    },
    /// A new friend came out of a Gingerbread House.
    Freed {
        near: f32,
    },
}

use Wave::{Noise, Sine, Square, Triangle};

const JUMP: &[Tone] = &[
    tone(Square, 220.0, 440.0, 0.0, 0.12, 0.10).lowpass(1800.0),
    tone(Sine, 440.0, 880.0, 0.0, 0.10, 0.08),
];
/// A short latch click, rising coil resonance and the brass plate ringing out.
const SPRING: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.034, 0.13).lowpass(3100.0),
    tone(Triangle, 145.0, 620.0, 0.008, 0.18, 0.13).lowpass(1450.0),
    tone(Sine, 1865.0, 1840.0, 0.025, 0.26, 0.06),
    tone(Sine, 2710.0, 2680.0, 0.033, 0.19, 0.035),
];
const SOFT_LAND: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.14, 0.16).lowpass(620.0),
    tone(Sine, 87.0, 52.0, 0.0, 0.115, 0.105),
];
const LAND: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.08, 0.25).lowpass(400.0),
    tone(Sine, 110.0, 60.0, 0.0, 0.09, 0.20),
];
/// One shake of sleigh bells at `t`: a hiss and two high rings.
const fn shake(t: f32, gain: f32) -> [Tone; 3] {
    [
        tone(Noise, 0.0, 0.0, t, 0.05, gain * 0.6).lowpass(9000.0),
        tone(Sine, 2637.0, 2600.0, t, 0.09, gain * 0.5),
        tone(Sine, 3520.0, 3480.0, t + 0.01, 0.07, gain * 0.4),
    ]
}

/// "Ho" at `t`: a low buzzy voice, falling.
const fn ho(t: f32, gain: f32) -> [Tone; 2] {
    [
        tone(Square, 150.0, 118.0, t, 0.2, gain).lowpass(650.0),
        tone(Sine, 300.0, 236.0, t, 0.2, gain * 0.5),
    ]
}

/// `a` then `b`, as one array of `N = A + B` tones.
const fn cat<const A: usize, const B: usize, const N: usize>(
    a: [Tone; A],
    b: [Tone; B],
) -> [Tone; N] {
    let mut out = [a[0]; N];
    let mut i = 0;
    while i < A {
        out[i] = a[i];
        i += 1;
    }
    while i < N {
        out[i] = b[i - A];
        i += 1;
    }
    out
}

const JINGLE: [Tone; 12] = cat::<6, 6, 12>(
    cat::<3, 3, 6>(shake(0.0, 0.16), shake(0.08, 0.12)),
    cat::<3, 3, 6>(shake(0.16, 0.16), shake(0.24, 0.1)),
);

/// "Ho ho ho", starting at `t`.
const fn ho_ho_ho(t: f32) -> [Tone; 6] {
    cat::<4, 2, 6>(
        cat::<2, 2, 4>(ho(t, 0.2), ho(t + 0.28, 0.2)),
        ho(t + 0.56, 0.24),
    )
}

/// Santa tags someone: bells and a ho ho ho.
const CAPTURE: &[Tone] = &cat::<12, 6, 18>(JINGLE, ho_ho_ho(0.0));
/// You are frozen: an icy sweep down through a shimmer.
const CAUGHT: &[Tone] = &[
    tone(Sine, 2093.0, 523.0, 0.0, 0.5, 0.16),
    tone(Noise, 0.0, 0.0, 0.0, 0.45, 0.08).lowpass(6000.0),
    tone(Triangle, 392.0, 330.0, 0.35, 0.5, 0.18).lowpass(1500.0),
];
/// Someone is thawed: a glockenspiel run up.
const THAW: &[Tone] = &[
    tone(Sine, 1047.0, 1047.0, 0.0, 0.3, 0.14),
    tone(Sine, 1319.0, 1319.0, 0.07, 0.3, 0.14),
    tone(Sine, 1568.0, 1568.0, 0.14, 0.3, 0.14),
    tone(Sine, 2093.0, 2093.0, 0.21, 0.5, 0.14),
];
/// Santa sets out: bells, then a ho ho ho.
const ROUND_START: &[Tone] = &cat::<12, 6, 18>(JINGLE, ho_ho_ho(0.4));
/// Jin-gle bells, jin-gle bells, on bells.
const WIN: &[Tone] = &[
    tone(Sine, 988.0, 988.0, 0.0, 0.2, 0.18),
    tone(Sine, 988.0, 988.0, 0.2, 0.2, 0.18),
    tone(Sine, 988.0, 988.0, 0.4, 0.4, 0.18),
    tone(Sine, 988.0, 988.0, 0.8, 0.2, 0.18),
    tone(Sine, 988.0, 988.0, 1.0, 0.2, 0.18),
    tone(Sine, 988.0, 988.0, 1.2, 0.4, 0.18),
    tone(Sine, 988.0, 988.0, 1.6, 0.2, 0.18),
    tone(Sine, 1175.0, 1175.0, 1.8, 0.2, 0.18),
    tone(Sine, 784.0, 784.0, 2.0, 0.3, 0.18),
    tone(Sine, 880.0, 880.0, 2.3, 0.1, 0.18),
    tone(Sine, 988.0, 988.0, 2.4, 0.8, 0.2),
    tone(Triangle, 196.0, 196.0, 2.4, 0.9, 0.18),
];

/// You pick up a gift: a quick sparkle up.
const PICKED_UP: &[Tone] = &[
    tone(Sine, 784.0, 784.0, 0.0, 0.12, 0.14),
    tone(Sine, 1175.0, 1175.0, 0.06, 0.12, 0.14),
    tone(Sine, 1568.0, 1568.0, 0.12, 0.25, 0.14),
    tone(Noise, 0.0, 0.0, 0.12, 0.15, 0.04).lowpass(9000.0),
];
/// A gift reaches a house: bells and a bright chord.
const DELIVERED: &[Tone] = &cat::<12, 3, 15>(
    JINGLE,
    [
        tone(Triangle, 523.0, 523.0, 0.3, 0.6, 0.14),
        tone(Sine, 659.0, 659.0, 0.3, 0.6, 0.12),
        tone(Sine, 784.0, 784.0, 0.3, 0.7, 0.12),
    ],
);
/// The wrapping bursts and a friend hops out: a pop and a rising whistle.
const FREED: &[Tone] = &[
    tone(Noise, 0.0, 0.0, 0.0, 0.06, 0.3).lowpass(3000.0),
    tone(Sine, 180.0, 90.0, 0.0, 0.08, 0.2),
    tone(Sine, 600.0, 1800.0, 0.06, 0.3, 0.12),
];

impl Cue {
    pub fn patch(self) -> &'static [Tone] {
        match self {
            Cue::Jump => JUMP,
            Cue::Land => LAND,
            Cue::Spring => SPRING,
            Cue::SoftLand => SOFT_LAND,
            Cue::Capture { .. } => CAPTURE,
            Cue::Caught => CAUGHT,
            Cue::Thaw { .. } => THAW,
            Cue::RoundStart => ROUND_START,
            Cue::Win => WIN,
            Cue::PickedUp => PICKED_UP,
            Cue::Delivered { .. } => DELIVERED,
            Cue::Freed { .. } => FREED,
        }
    }

    /// Scales every tone of the patch.
    pub fn level(self) -> f32 {
        match self {
            Cue::Capture { near }
            | Cue::Thaw { near }
            | Cue::Delivered { near }
            | Cue::Freed { near } => near,
            _ => 1.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Cue::Jump => "jump",
            Cue::Land => "land",
            Cue::Spring => "spring",
            Cue::SoftLand => "soft-land",
            Cue::Capture { .. } => "capture",
            Cue::Caught => "caught",
            Cue::Thaw { .. } => "thaw",
            Cue::RoundStart => "round-start",
            Cue::Win => "win",
            Cue::PickedUp => "picked-up",
            Cue::Delivered { .. } => "delivered",
            Cue::Freed { .. } => "freed",
        }
    }
}

/// Beyond this many metres a sound is not heard.
pub const EARSHOT: f32 = 60.0;
/// The distance at which a sound is half as loud as at the listener.
const HALF_AT: f32 = 8.0;

/// How loud a sound `d` metres away is, or `None` out of earshot.
pub fn near(d: f32) -> Option<f32> {
    (d < EARSHOT).then(|| 1.0 / (1.0 + d.max(0.0) / HALF_AT))
}

/// Where you hear from: your avatar, or the one the camera watches.
pub fn listener(view: &ViewState<'_>, camera: Camera) -> Option<Vec2> {
    match camera {
        Camera::Follow => view.me.map(|m| m.body.pos),
        Camera::Spectate(id) => position(view, id),
    }
}

fn position(view: &ViewState<'_>, id: PlayerId) -> Option<Vec2> {
    view.me
        .iter()
        .chain(&view.others)
        .find(|a| a.id == id)
        .map(|a| a.body.pos)
}

/// How loud something happening at `id` is at `at`.
fn near_to(view: &ViewState<'_>, at: Option<Vec2>, id: PlayerId) -> Option<f32> {
    near(at?.distance(position(view, id)?))
}

/// The cue for a room event, heard at `at`.
pub fn event(view: &ViewState<'_>, at: Option<Vec2>, e: &Event) -> Option<Cue> {
    let you = view.you;
    match *e {
        Event::RoundStart => Some(Cue::RoundStart),
        Event::RoundEnd => view.me.map(|_| Cue::Win),
        Event::Caught { hider, .. } if hider == you => Some(Cue::Caught),
        Event::Caught { by, .. } if by == you => Some(Cue::Capture { near: 1.0 }),
        Event::Caught { hider, .. } => near_to(view, at, hider).map(|near| Cue::Capture { near }),
        Event::Thawed { hider, by } if hider == you || by == you => Some(Cue::Thaw { near: 1.0 }),
        Event::Thawed { hider, .. } => near_to(view, at, hider).map(|near| Cue::Thaw { near }),
        Event::Delivered { by, .. } if by == you => Some(Cue::Delivered { near: 1.0 }),
        Event::Delivered { by, .. } => near_to(view, at, by).map(|near| Cue::Delivered { near }),
        Event::Freed { house, .. } => {
            let door = view.world?.houses.get(usize::from(house))?.door;
            near(at?.distance(door)).map(|near| Cue::Freed { near })
        }
        Event::Roster | Event::Refused(_) | Event::Replaced | Event::Paused(_) => None,
    }
}

/// Upward speed that means a jump (or a pad) just launched you.
const LAUNCH_VY: f32 = 2.0;
/// Downward speed that a landing must stop to thud; stepping off a curb
/// falls slower.
const THUD_VY: f32 = -4.5;

#[derive(Copy, Clone, Debug)]
struct Sample {
    id: PlayerId,
    role: Role,
    status: Status,
    phase: std::mem::Discriminant<Phase>,
    body: Body,
    carrying: bool,
}

/// Check only on impact. Cushions and the circular skirt are axis aligned.
fn on_fabric(world: &game::World, body: Body) -> bool {
    world.setting == game::Setting::Indoors
        && world.props.iter().any(|p| {
            if p.material != game::Material::Fabric
                || (p.center.y + p.size.y * 0.5 - body.y).abs() > 0.08
            {
                return false;
            }
            let delta = body.pos - Vec2::new(p.center.x, p.center.z);
            match p.shape {
                game::Shape::Cylinder => delta.length() <= p.size.x * 0.5,
                game::Shape::Rounded | game::Shape::Box => {
                    delta.x.abs() <= p.size.x * 0.5 && delta.y.abs() <= p.size.z * 0.5
                }
                _ => false,
            }
        })
}

/// What changed in your own avatar from one draw to the next.
#[derive(Clone, Debug, Default)]
pub struct Ears {
    last: Option<Sample>,
}

impl Ears {
    /// Cues from your avatar since the last call. Only your own avatar is
    /// heard this way; a change of avatar, role, status, or phase starts
    /// over silently.
    pub fn hear(&mut self, view: &ViewState<'_>) -> Vec<Cue> {
        let Some(me) = view.me else {
            *self = Ears::default();
            return Vec::new();
        };
        let now = Sample {
            id: me.id,
            role: me.role,
            status: me.status,
            phase: std::mem::discriminant(&view.phase),
            body: me.body,
            carrying: view.carrying().is_some(),
        };
        let last = self.last.replace(now);
        let Some(last) = last.filter(|l| {
            (l.id, l.role, l.status, l.phase) == (now.id, now.role, now.status, now.phase)
        }) else {
            *self = Ears { last: Some(now) };
            return Vec::new();
        };
        let mut cues = Vec::new();
        if last.body.vy <= LAUNCH_VY && now.body.vy > LAUNCH_VY {
            let spring = me.role == Role::Hider
                && !game::rules::stride(me.costume, view.tuning, now.carrying).flies()
                && view.world.is_some_and(|w| {
                    w.pads.iter().any(|p| {
                        (last.body.y - p.y).abs() < 0.25
                            && (p.center.distance(last.body.pos) < p.radius
                                || p.center.distance(now.body.pos) < p.radius)
                    })
                });
            cues.push(if spring { Cue::Spring } else { Cue::Jump });
        } else if last.body.vy < THUD_VY && now.body.vy > THUD_VY / 2.0 {
            cues.push(if view.world.is_some_and(|w| on_fabric(w, now.body)) {
                Cue::SoftLand
            } else {
                Cue::Land
            });
        }
        if !last.carrying && now.carrying {
            cues.push(Cue::PickedUp);
        }
        cues
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use game::physics::{GRAVITY, JUMP_APEX, launch_speed};
    use game::{AvatarView, Control, LobbyConfig, Tick};

    use super::*;

    pub(crate) const SEEKING: Phase = Phase::Seeking { until: Tick(9999) };

    pub(crate) fn avatar(id: u32, role: Role, x: f32) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role,
            status: Status::Active,
            control: Control::Human,
            costume: game::Costume::of(PlayerId(id)),
        }
    }

    pub(crate) fn view(
        phase: Phase,
        me: Option<AvatarView>,
        others: Vec<AvatarView>,
    ) -> ViewState<'static> {
        ViewState {
            you: PlayerId(1),
            host: Some(PlayerId(1)),
            config: LobbyConfig::default(),
            roster: &[],
            phase,
            world: None,
            me,
            others,
            hiders_left: 1,
            seconds_left: 100.0,
            tuning: game::rules::Tuning::default(),
            paused: false,
            gifts: &[],
            tick: Tick(0),
            standings: Vec::new(),
        }
    }

    fn me_at(y: f32, vy: f32) -> ViewState<'static> {
        let mut me = avatar(1, Role::Hider, 0.0);
        me.body.y = y;
        me.body.vy = vy;
        view(SEEKING, Some(me), Vec::new())
    }

    /// A jump's vertical motion as physics runs it, one 50 ms step at a
    /// time, drawn three times a step.
    fn jump_heights() -> Vec<(f32, f32)> {
        let dt = 0.05;
        let (mut y, mut vy) = (0.0f32, launch_speed(JUMP_APEX));
        let mut out = vec![(0.0, 0.0); 3];
        loop {
            y += vy * dt - 0.5 * GRAVITY * dt * dt;
            vy -= GRAVITY * dt;
            if y <= 0.0 {
                break;
            }
            out.extend([(y, vy); 3]);
        }
        out.extend([(0.0, 0.0); 6]);
        out
    }

    fn hear_all(ears: &mut Ears, frames: impl IntoIterator<Item = ViewState<'static>>) -> Vec<Cue> {
        let mut out = Vec::new();
        for v in frames {
            out.extend(ears.hear(&v));
        }
        out
    }

    #[test]
    fn picking_up_a_gift_chimes_and_a_delivery_rings_near_or_far() {
        use game::{Gift, GiftId, GiftState};
        let me = avatar(1, Role::Hider, 0.0);
        let empty = view(SEEKING, Some(me), Vec::new());
        let mut ears = Ears::default();
        assert!(ears.hear(&empty).is_empty());
        let carried = [Gift {
            id: GiftId(0),
            state: GiftState::Carried { by: PlayerId(1) },
        }];
        let holding = ViewState {
            gifts: &carried,
            ..view(SEEKING, Some(me), Vec::new())
        };
        assert_eq!(ears.hear(&holding), [Cue::PickedUp]);
        assert!(ears.hear(&holding).is_empty(), "once");

        let other = avatar(2, Role::Hider, 30.0);
        let v = view(SEEKING, Some(me), vec![other]);
        let at = Some(Vec2::ZERO);
        let mine = Event::Delivered {
            gift: GiftId(0),
            by: PlayerId(1),
            house: 0,
        };
        assert_eq!(event(&v, at, &mine), Some(Cue::Delivered { near: 1.0 }));
        let theirs = Event::Delivered {
            gift: GiftId(0),
            by: PlayerId(2),
            house: 0,
        };
        let Some(Cue::Delivered { near }) = event(&v, at, &theirs) else {
            panic!("a delivery across the room is heard");
        };
        assert!(near < 0.5, "{near}");
    }

    #[test]
    fn a_jump_is_heard_once_on_takeoff_and_once_on_landing() {
        let mut ears = Ears::default();
        let frames = jump_heights().into_iter().map(|(y, vy)| me_at(y, vy));
        assert_eq!(hear_all(&mut ears, frames), vec![Cue::Jump, Cue::Land]);
        let twice = jump_heights().into_iter().chain(jump_heights());
        let frames = twice.map(|(y, vy)| me_at(y, vy));
        assert_eq!(
            hear_all(&mut Ears::default(), frames),
            vec![Cue::Jump, Cue::Land, Cue::Jump, Cue::Land]
        );
    }

    #[test]
    fn the_pad_rings_once_and_the_skirt_softens_the_landing() {
        let world = game::World::generate(11);
        let pad = world.pads[0];
        let mut ears = Ears::default();
        let mut sample = |pos, y, vy| {
            let mut me = avatar(1, Role::Hider, 0.0);
            me.costume = game::Costume::Gingerbread;
            me.body = Body {
                pos,
                y,
                vy,
                ..Body::default()
            };
            ears.hear(&ViewState {
                world: Some(&world),
                ..view(SEEKING, Some(me), Vec::new())
            })
        };
        assert!(sample(pad.center, pad.y, 0.0).is_empty());
        assert_eq!(
            sample(pad.center, pad.y + 0.6, pad.boost - 1.2),
            [Cue::Spring]
        );
        assert!(sample(pad.center, pad.y + 1.2, pad.boost - 2.4).is_empty());
        let skirt = Vec2::new(4.0, 0.0);
        assert!(sample(skirt, 0.4, -8.0).is_empty());
        assert_eq!(sample(skirt, 0.0, 0.0), [Cue::SoftLand]);
    }

    #[test]
    fn stepping_off_a_curb_does_not_thud() {
        let curb = 0.25f32;
        let dt = 0.05;
        let (mut y, mut vy) = (curb, 0.0f32);
        let mut frames = vec![me_at(curb, 0.0)];
        while y > 0.0 {
            y += vy * dt - 0.5 * GRAVITY * dt * dt;
            vy -= GRAVITY * dt;
            frames.push(me_at(y.max(0.0), if y > 0.0 { vy } else { 0.0 }));
        }
        assert_eq!(hear_all(&mut Ears::default(), frames), vec![]);
    }

    #[test]
    fn a_spectator_hears_no_one_elses_jumps() {
        let mut flier = avatar(3, Role::Hider, 0.0);
        let frames = jump_heights().into_iter().map(|(y, vy)| {
            flier.body.y = y;
            flier.body.vy = vy;
            view(SEEKING, None, vec![flier])
        });
        assert_eq!(hear_all(&mut Ears::default(), frames), vec![]);
    }

    #[test]
    fn a_new_avatar_or_phase_mid_air_is_not_a_jump() {
        let mut ears = Ears::default();
        ears.hear(&me_at(0.0, 0.0));
        let mut other = avatar(7, Role::Hider, 0.0);
        other.body.vy = 6.0;
        let v = view(SEEKING, Some(other), Vec::new());
        assert_eq!(ears.hear(&v), vec![]);
        let mut ears = Ears::default();
        ears.hear(&me_at(0.0, 0.0));
        let mut v = me_at(0.5, 6.0);
        v.phase = Phase::Hiding { until: Tick(5) };
        assert_eq!(ears.hear(&v), vec![]);
    }

    fn level(c: Option<Cue>) -> f32 {
        c.map_or(0.0, Cue::level)
    }

    #[test]
    fn a_far_catch_is_quieter_than_a_near_one_and_your_own_is_loudest() {
        let me = avatar(1, Role::Hider, 0.0);
        let others = vec![
            avatar(2, Role::Seeker, 3.0),
            avatar(3, Role::Hider, 4.0),
            avatar(4, Role::Hider, 40.0),
        ];
        let v = view(SEEKING, Some(me), others);
        let at = listener(&v, Camera::Follow);
        let caught = |hider, by| {
            event(
                &v,
                at,
                &Event::Caught {
                    hider: PlayerId(hider),
                    by: PlayerId(by),
                },
            )
        };
        let (close, far) = (level(caught(3, 2)), level(caught(4, 2)));
        assert!(1.0 > close && close > far && far > 0.0, "{close} {far}");
        let beyond = vec![
            avatar(2, Role::Seeker, 0.0),
            avatar(3, Role::Hider, EARSHOT + 1.0),
        ];
        let v = view(SEEKING, Some(me), beyond);
        let at = listener(&v, Camera::Follow);
        let e = Event::Caught {
            hider: PlayerId(3),
            by: PlayerId(2),
        };
        assert_eq!(event(&v, at, &e), None);
    }

    #[test]
    fn a_spectator_hears_from_the_avatar_it_watches() {
        let others = vec![avatar(2, Role::Seeker, 50.0), avatar(3, Role::Hider, 51.0)];
        let v = view(SEEKING, None, others);
        let watching = listener(&v, Camera::Spectate(PlayerId(3)));
        let e = Event::Caught {
            hider: PlayerId(3),
            by: PlayerId(2),
        };
        assert_eq!(event(&v, watching, &e), Some(Cue::Capture { near: 1.0 }));
    }

    #[test]
    fn catches_and_thaws_name_who_they_happened_to() {
        let v = view(SEEKING, Some(avatar(1, Role::Hider, 0.0)), Vec::new());
        let at = listener(&v, Camera::Follow);
        let (you, them) = (PlayerId(1), PlayerId(2));
        let hear = |e| event(&v, at, &e);
        assert_eq!(
            hear(Event::Caught {
                hider: you,
                by: them
            }),
            Some(Cue::Caught)
        );
        assert_eq!(
            hear(Event::Caught {
                hider: them,
                by: you
            }),
            Some(Cue::Capture { near: 1.0 })
        );
        assert_eq!(
            hear(Event::Thawed {
                hider: you,
                by: them
            }),
            Some(Cue::Thaw { near: 1.0 })
        );
    }

    #[test]
    fn the_round_end_jingles_for_everyone_who_played() {
        let results = Phase::Results { until: Tick(9) };
        let end = Event::RoundEnd;
        let hider = view(results, Some(avatar(1, Role::Hider, 0.0)), Vec::new());
        assert_eq!(event(&hider, None, &end), Some(Cue::Win));
        let santa = view(results, Some(avatar(1, Role::Seeker, 0.0)), Vec::new());
        assert_eq!(event(&santa, None, &end), Some(Cue::Win));
        let watcher = view(results, None, Vec::new());
        assert_eq!(event(&watcher, None, &end), None);
    }

    #[test]
    fn every_patch_makes_a_sound() {
        let all = [
            Cue::Jump,
            Cue::Land,
            Cue::Spring,
            Cue::SoftLand,
            Cue::Capture { near: 1.0 },
            Cue::Caught,
            Cue::Thaw { near: 1.0 },
            Cue::RoundStart,
            Cue::Win,
        ];
        for c in all {
            assert!(!c.patch().is_empty(), "{}", c.name());
            for t in c.patch() {
                assert!(
                    t.gain > 0.0 && t.gain <= 0.5 && t.dur_s > t.attack_s,
                    "{}",
                    c.name()
                );
                assert!(t.wave == Wave::Noise || t.from_hz > 0.0 && t.to_hz > 0.0);
            }
        }
    }
}
