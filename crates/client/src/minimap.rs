//! The HUD's minimap: who can catch you nearby, the teammates you could
//! thaw, and the walls around you, turned with the camera. A seeker also
//! gets hints at where the hiders are, sharper as the round runs out.
//! A hider sees the glowing gifts near it, Santa the ones being carried,
//! and everyone the Gingerbread Houses' doors.
//!
//! Most of it is in local metres: you stand at the origin, the camera looks
//! up the screen (-y), and strafe-right is +x. Values are rounded to 0.1 m so
//! the chrome only redraws when something visibly moves. The walls, most of
//! what is drawn, stay in world metres under one transform, so walking and
//! turning move them without redrawing them.

use std::fmt::Write;

use game::geom::{facing, right};
use game::{Aabb2, AvatarView, Footprint, Phase, Role, Status, Vec2, ViewState};
use serde::Serialize;

/// How far the map reaches, in metres: close enough that walls and
/// threats read clearly.
pub const RANGE: f32 = 30.0;

/// The disc's radius in SVG units, whatever the range.
const DISC: f32 = 35.0;
/// A threat this near pulses.
pub const CLOSE: f32 = 12.0;
/// Walls are picked around the cell of this side you stand in, so the set
/// changes only as you cross from one cell to the next.
const CELL: f32 = 8.0;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Minimap {
    /// How far the map reaches, in metres.
    pub range: f32,
    pub blips: Vec<Blip>,
    /// The walls near you, in world metres.
    pub walls: Vec<Wall>,
    /// World metres to the disc's units, as SVG's `matrix(a b c d e f)`:
    /// it follows you and turns with the camera.
    pub frame: [f32; 6],
    /// The world's bounds, cut to a square just wider than the map.
    pub land: [[f32; 2]; 4],
    /// Degrees clockwise from screen-up to world north, the +Z axis.
    pub north: f32,
    /// A seeker's hints at the hiders still free; empty for a hider.
    pub hints: Vec<Hint>,
}

/// Where a free hider is, as far as a seeker may know it.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub enum Hint {
    /// Roughly this way, in degrees clockwise from screen-up. `strength`
    /// runs from 0, a faint guess, to 1, nearly true.
    Arrow { bearing: f32, strength: f32 },
    /// Exactly here, in local metres, pulled in to the rim when out of range.
    Dot { x: f32, y: f32 },
}

/// In the round's last seconds a seeker sees every free hider exactly.
pub const EXACT_SECS: f32 = 30.0;
/// The share of the seeking time before that with no hint at all.
const QUIET: f32 = 0.2;
/// How far off a faint arrow may point, in degrees.
const MAX_ERROR: f32 = 75.0;

/// How much a seeker knows, `seconds_left` into a seek of `seek_secs`.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Sense {
    Nothing,
    /// The arrows' strength, in (0, 1].
    Rough(f32),
    Exact,
}

fn sense(seek_secs: f32, seconds_left: f32) -> Sense {
    if seconds_left <= EXACT_SECS {
        return Sense::Exact;
    }
    let span = seek_secs - EXACT_SECS;
    if span <= 0.0 {
        return Sense::Exact;
    }
    let ran = (1.0 - (seconds_left - EXACT_SECS) / span).clamp(0.0, 1.0);
    if ran <= QUIET {
        Sense::Nothing
    } else {
        Sense::Rough((ran - QUIET) / (1.0 - QUIET))
    }
}

/// A steady number in [-1, 1] for this hider in this round, so its arrow's
/// error holds still rather than flickering, and differs between hiders.
fn wobble(seed: u64, id: u32) -> f32 {
    let mut h = seed ^ (u64::from(id).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Blip {
    pub x: f32,
    pub y: f32,
    pub kind: BlipKind,
    pub close: bool,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
pub enum BlipKind {
    /// A seeker who can catch you.
    Threat,
    /// Your own side: a hider to thaw or be thawed by, a fellow seeker.
    Ally,
    /// A glowing gift: lying loose, to a hider; carried, to Santa.
    Gift,
    /// A Gingerbread House's door, pulled in to the rim when out of range.
    House,
}

#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub enum Wall {
    Rect([[f32; 2]; 4]),
    Disc { x: f32, y: f32, r: f32 },
}

/// The centre of the `CELL` you stand in.
fn cell_of(p: Vec2) -> Vec2 {
    let snap = |v: f32| (v / CELL).round() * CELL;
    Vec2::new(snap(p.x), snap(p.y))
}

fn round(v: f32) -> f32 {
    (v * 10.0).round() / 10.0
}

/// Degrees clockwise from screen-up, in [0, 360).
fn bearing(p: [f32; 2]) -> f32 {
    p[0].atan2(-p[1]).to_degrees().rem_euclid(360.0).round() % 360.0
}

/// Whether `o` can catch `me`: a seeker, to a hider. A seeker learns where
/// the hiders are only through the map's `hints`.
pub fn threatens(me: &AvatarView, o: &AvatarView) -> bool {
    me.role == Role::Hider && o.role == Role::Seeker
}

/// The minimap for your avatar seen along the camera's `yaw`. None while
/// spectating, before a round, or while a seeker waits blind.
pub fn build(view: &ViewState<'_>, yaw: f32) -> Option<Minimap> {
    let me = view.me?;
    let world = view.world?;
    if view.blind() || !matches!(view.phase, Phase::Hiding { .. } | Phase::Seeking { .. }) {
        return None;
    }
    let (ahead, side) = (facing(yaw), right(yaw));
    let local = |p: Vec2| {
        let d = p - me.body.pos;
        [round(d.dot(side)), round(-d.dot(ahead))]
    };
    let reach = RANGE;

    let at_rim = |p: Vec2| {
        let [x, y] = local(p);
        let d = (x * x + y * y).sqrt();
        let edge = reach * (DISC - 3.0) / DISC;
        let k = if d > edge { edge / d } else { 1.0 };
        [round(x * k), round(y * k)]
    };
    let houses = world.houses.iter().map(|h| {
        let [x, y] = at_rim(h.door);
        Blip {
            x,
            y,
            kind: BlipKind::House,
            close: false,
        }
    });
    let everyone = || view.me.iter().chain(&view.others);
    let gifts = view.gifts.iter().filter_map(|g| {
        let at = match (me.role, g.state) {
            (Role::Hider, game::GiftState::Loose { at, .. }) => Vec2::new(at.x, at.z),
            (Role::Seeker, game::GiftState::Carried { by }) => {
                everyone().find(|a| a.id == by)?.body.pos
            }
            _ => return None,
        };
        (at.distance(me.body.pos) <= reach).then(|| {
            let [x, y] = local(at);
            Blip {
                x,
                y,
                kind: BlipKind::Gift,
                close: false,
            }
        })
    });
    let blips = houses
        .chain(gifts)
        .chain(view.others.iter().filter_map(|o| {
            let dist = o.body.pos.distance(me.body.pos);
            if dist > reach {
                return None;
            }
            let kind = if threatens(&me, o) {
                BlipKind::Threat
            } else if o.role == me.role {
                BlipKind::Ally
            } else {
                return None;
            };
            let [x, y] = local(o.body.pos);
            Some(Blip {
                x,
                y,
                kind,
                close: kind == BlipKind::Threat && dist < CLOSE,
            })
        }))
        .collect();

    // Everything within `reach` of you is within `reach + CELL` of your
    // cell's centre, which is never more than CELL / sqrt(2) away.
    let cell = cell_of(me.body.pos);
    let world_m = |p: Vec2| [round(p.x), round(p.y)];
    let walls = world
        .solids
        .iter()
        .filter(|s| s.shape.distance(cell) <= reach + CELL)
        .map(|s| match s.shape {
            Footprint::Aabb(_) | Footprint::Segment { .. } => {
                let b = s.shape.bounds();
                Wall::Rect([
                    world_m(b.min),
                    world_m(Vec2::new(b.max.x, b.min.y)),
                    world_m(b.max),
                    world_m(Vec2::new(b.min.x, b.max.y)),
                ])
            }
            Footprint::Circle { center, radius } => {
                let [x, y] = world_m(center);
                Wall::Disc {
                    x,
                    y,
                    r: round(radius),
                }
            }
        })
        .collect();

    let hints = if me.role == Role::Seeker && matches!(view.phase, Phase::Seeking { .. }) {
        let sense = sense(f32::from(view.config.seek_secs), view.seconds_left);
        let seed = view.config.seed.unwrap_or(0);
        view.others
            .iter()
            .filter(|o| o.role == Role::Hider && o.status == Status::Active)
            .filter_map(|o| {
                let at = local(o.body.pos);
                match sense {
                    Sense::Nothing => None,
                    Sense::Rough(strength) => {
                        let off = wobble(seed, o.id.0) * MAX_ERROR * (1.0 - strength);
                        let bearing = (bearing(at) + off).rem_euclid(360.0).round() % 360.0;
                        Some(Hint::Arrow {
                            bearing,
                            strength: round(strength),
                        })
                    }
                    Sense::Exact => {
                        let d = (at[0] * at[0] + at[1] * at[1]).sqrt();
                        let edge = reach * (DISC - 2.0) / DISC;
                        let k = if d > edge { edge / d } else { 1.0 };
                        Some(Hint::Dot {
                            x: round(at[0] * k),
                            y: round(at[1] * k),
                        })
                    }
                }
            })
            .collect()
    } else {
        Vec::new()
    };

    let k = DISC / reach.max(1.0);
    let [a, c, b, d] = [k * side.x, k * side.y, -k * ahead.x, -k * ahead.y];
    let at = me.body.pos;
    let frame = [a, b, c, d, -(a * at.x + c * at.y), -(b * at.x + d * at.y)];

    let edge = Vec2::new(reach + 1.0, reach + 1.0);
    let (near, far) = (me.body.pos - edge, me.body.pos + edge);
    let corners = |b: Aabb2| {
        let (lo, hi) = (b.min.clamp(near, far), b.max.clamp(near, far));
        [
            local(lo),
            local(Vec2::new(hi.x, lo.y)),
            local(hi),
            local(Vec2::new(lo.x, hi.y)),
        ]
    };
    let land = corners(world.bounds);
    Some(Minimap {
        range: reach,
        blips,
        walls,
        frame,
        land,
        north: bearing([side.y, -ahead.y]),
        hints,
    })
}

/// What lies under everything else: the disc and its clip.
/// The minimap's house blip as a standalone icon, for text such as the goals.
pub const HOUSE_ICON: &str = r##"<svg class="house-icon" viewBox="-2.8 -3.2 5.6 5.6" aria-label="house"><polygon points="0,-2.6 2.2,-0.6 2.2,2 -2.2,2 -2.2,-0.6" fill="#b5652c" stroke="#fff4dc" stroke-width="0.5"/></svg>"##;

pub const BACKDROP: &str = r#"<defs><clipPath id="minimap-clip"><circle r="35"/></clipPath></defs><circle r="35" fill="rgba(14,18,24,0.78)"/>"#;

/// The disc's units per local metre.
fn scale(map: &Minimap) -> f32 {
    DISC / map.range.max(1.0)
}

fn points(c: &[[f32; 2]; 4], k: f32) -> String {
    let pts: Vec<String> = c
        .iter()
        .map(|&[x, y]| format!("{},{}", round(x * k), round(y * k)))
        .collect();
    pts.join(" ")
}

/// The land, inside the clip and under the walls.
pub fn ground(map: &Minimap) -> String {
    format!(
        r#"<polygon points="{}" fill="rgba(255,255,255,0.07)"/>"#,
        points(&map.land, scale(map))
    )
}

/// The walls in world metres, for a group transformed by `frame`.
pub fn walls(walls: &[Wall]) -> String {
    let mut s = String::new();
    for w in walls {
        match w {
            Wall::Rect(c) => {
                let _ = write!(
                    s,
                    r##"<polygon class="wall" points="{}" fill="#5b616b" fill-opacity="0.85"/>"##,
                    points(c, 1.0)
                );
            }
            Wall::Disc { x, y, r } => {
                let _ = write!(
                    s,
                    r##"<circle class="wall" cx="{x}" cy="{y}" r="{r}" fill="#5b616b" fill-opacity="0.85"/>"##
                );
            }
        }
    }
    s
}

/// The SVG transform that places `walls` on the disc.
pub fn frame(map: &Minimap) -> String {
    let [a, b, c, d, e, f] = map.frame;
    format!("matrix({a} {b} {c} {d} {e} {f})")
}

/// The ring of close range and everyone on the map, over the walls. Threat
/// pulses are SMIL animations on the outer `<svg>`'s clock, so replacing
/// these every move keeps them in step.
pub fn people(map: &Minimap) -> String {
    let k = scale(map);
    let mut s = format!(
        r#"<circle r="{}" fill="none" stroke="rgba(255,255,255,0.12)" stroke-width="0.3"/>"#,
        round(CLOSE * k)
    );
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::House) {
        let (x, y) = (round(b.x * k), round(b.y * k));
        let _ = write!(
            s,
            r##"<polygon class="house" points="{},{} {},{} {},{} {},{} {},{}" fill="#b5652c" stroke="#fff4dc" stroke-width="0.5"/>"##,
            x,
            y - 2.6,
            x + 2.2,
            y - 0.6,
            x + 2.2,
            y + 2.0,
            x - 2.2,
            y + 2.0,
            x - 2.2,
            y - 0.6
        );
    }
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::Gift) {
        let (x, y) = (round(b.x * k - 1.2), round(b.y * k - 1.2));
        let _ = write!(
            s,
            r##"<rect class="gift" x="{x}" y="{y}" width="2.4" height="2.4" rx="0.4" fill="#ffd34d" stroke="#fff8d6" stroke-width="0.3"/>"##
        );
    }
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::Ally) {
        let _ = write!(
            s,
            r##"<circle class="ally" cx="{}" cy="{}" r="1.4" fill="#cfe3ff" fill-opacity="0.8"/>"##,
            round(b.x * k),
            round(b.y * k)
        );
    }
    for b in map.blips.iter().filter(|b| b.kind == BlipKind::Threat) {
        let (x, y) = (round(b.x * k), round(b.y * k));
        if b.close {
            let _ = write!(
                s,
                r##"<circle class="threat close" cx="{x}" cy="{y}" r="2" fill="none" stroke="#ff3b2f" stroke-width="0.6"><animate attributeName="r" values="2;5;2" dur="0.9s" repeatCount="indefinite"/><animate attributeName="stroke-opacity" values="1;0;1" dur="0.9s" repeatCount="indefinite"/></circle>"##
            );
        }
        let _ = write!(
            s,
            r##"<circle class="threat" cx="{x}" cy="{y}" r="1.9" fill="#ff3b2f" stroke="#2a0805" stroke-width="0.4"/>"##
        );
    }
    for h in &map.hints {
        if let Hint::Dot { x, y } = *h {
            let (x, y) = (round(x * k), round(y * k));
            let _ = write!(
                s,
                r##"<circle class="hider" cx="{x}" cy="{y}" r="1.9" fill="#ff3b2f" stroke="#2a0805" stroke-width="0.4"/>"##
            );
        }
    }
    s
}

/// The rim, you, and north, outside the clip.
pub fn rim(map: &Minimap) -> String {
    let r = DISC;
    let mut s = format!(
        r##"<circle r="{}" fill="none" stroke="rgba(255,255,255,0.35)" stroke-width="0.5"/><polygon class="you" points="0,-3.2 2.3,2.6 0,1.3 -2.3,2.6" fill="#f3efe6"/>"##,
        r - 0.25
    );
    let n = map.north.to_radians();
    let (nx, ny) = (round(n.sin() * (r - 4.0)), round(-n.cos() * (r - 4.0)));
    let _ = write!(
        s,
        r##"<text class="north" x="{nx}" y="{ny}" font-size="5" font-weight="700" fill="#f3efe6" text-anchor="middle" dominant-baseline="central">N</text>"##
    );
    for h in &map.hints {
        if let Hint::Arrow { bearing, strength } = *h {
            // A wedge just inside the rim, pointing out: fainter and blunter
            // while the guess is rough.
            let tip = -(r - 1.0);
            let base = round(-(r - 4.5 - 2.0 * strength));
            let half = round(2.6 - 1.2 * strength);
            let opacity = round(0.35 + 0.6 * strength);
            let _ = write!(
                s,
                r##"<polygon class="hint" points="0,{tip} {half},{base} -{half},{base}" transform="rotate({bearing})" fill="#ffb347" fill-opacity="{opacity}"/>"##
            );
        }
    }
    s
}

/// The `viewBox` `svg` draws for: the map's disc and a sliver of margin.
pub const VIEW_BOX: &str = "-36 -36 72 72";

#[cfg(test)]
mod tests {
    use game::{AvatarView, Body, Control, LobbyConfig, PlayerId, Solid, Status, Tick, World};

    use super::*;

    const YAW: f32 = 0.7;

    fn avatar(id: u32, role: Role, status: Status, pos: Vec2) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos,
                yaw: 2.5,
                ..Body::default()
            },
            role,
            status,
            control: Control::Human,
            costume: game::Costume::of(PlayerId(id)),
        }
    }

    fn view(world: &World, me: AvatarView, others: Vec<AvatarView>) -> ViewState<'_> {
        ViewState {
            you: me.id,
            host: Some(me.id),
            config: LobbyConfig::default(),
            roster: &[],
            phase: Phase::Seeking { until: Tick(100) },
            world: Some(world),
            me: Some(me),
            others,
            hiders_left: 1,
            seconds_left: 10.0,
            tuning: game::rules::Tuning::default(),
            paused: false,
            gifts: &[],
            tick: game::Tick(0),
            standings: Vec::new(),
        }
    }

    const ME: Vec2 = Vec2::new(5.0, -3.0);

    fn at(dir: Vec2, d: f32) -> Vec2 {
        ME + dir * d
    }

    fn hider() -> AvatarView {
        avatar(1, Role::Hider, Status::Active, ME)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() <= 0.051
    }

    #[test]
    fn a_hider_sees_loose_gifts_santa_sees_carried_ones_and_everyone_sees_the_houses() {
        use game::{Gift, GiftId, GiftState};
        let mut world = World::open();
        world.houses.push(game::House {
            center: Vec2::new(5.0, 200.0),
            door: Vec2::new(5.0, 196.0),
            facing: 0.0,
        });
        let gifts = [
            Gift {
                id: GiftId(0),
                state: GiftState::Loose {
                    at: game::Vec3::new(ME.x + 3.0, 0.0, ME.y),
                    picker: None,
                },
            },
            Gift {
                id: GiftId(1),
                state: GiftState::Carried { by: PlayerId(2) },
            },
        ];
        let friend = avatar(2, Role::Hider, Status::Active, at(Vec2::new(0.0, 1.0), 5.0));
        let kinds = |me: AvatarView, others: Vec<AvatarView>| {
            let v = ViewState {
                gifts: &gifts,
                ..view(&world, me, others)
            };
            let map = build(&v, YAW).expect("a map");
            let count = |k| map.blips.iter().filter(|b| b.kind == k).count();
            let house = map
                .blips
                .iter()
                .find(|b| b.kind == BlipKind::House)
                .copied();
            (count(BlipKind::Gift), count(BlipKind::House), house)
        };
        let (gifts_seen, houses, house) = kinds(hider(), vec![friend]);
        assert_eq!((gifts_seen, houses), (1, 1), "the loose one, and the house");
        let house = house.expect("the house");
        let d = (house.x * house.x + house.y * house.y).sqrt();
        assert!(d < RANGE && d > RANGE * 0.8, "pulled in to the rim: {d}");
        let santa = avatar(1, Role::Seeker, Status::Active, ME);
        let (gifts_seen, _, _) = kinds(santa, vec![friend]);
        assert_eq!(gifts_seen, 1, "Santa sees only the carried one");
    }

    /// A world point in local metres, through the map's `frame`.
    fn local(map: &Minimap, [x, y]: [f32; 2]) -> [f32; 2] {
        let [a, b, c, d, e, f] = map.frame;
        let k = scale(map);
        [(a * x + c * y + e) / k, (b * x + d * y + f) / k]
    }

    /// The whole map as the HUD stacks it.
    fn svg(map: &Minimap) -> String {
        format!(
            r#"{BACKDROP}<g clip-path="url(#minimap-clip)">{}<g transform="{}">{}</g>{}</g>{}"#,
            ground(map),
            frame(map),
            walls(&map.walls),
            people(map),
            rim(map)
        )
    }

    #[test]
    fn a_frozen_hider_still_has_its_map() {
        let world = World::open();
        let seeker = vec![avatar(
            2,
            Role::Seeker,
            Status::Active,
            at(facing(YAW), 5.0),
        )];
        let frozen = avatar(1, Role::Hider, Status::Frozen, ME);
        assert!(build(&view(&world, frozen, seeker), YAW).is_some());
    }

    #[test]
    fn ahead_is_up_the_screen_and_right_is_plus_x() {
        let world = World::open();
        let others = vec![
            avatar(2, Role::Seeker, Status::Active, at(facing(YAW), 10.0)),
            avatar(3, Role::Seeker, Status::Active, at(right(YAW), 20.0)),
        ];
        let map = build(&view(&world, hider(), others), YAW).unwrap();
        let [ahead, side] = [map.blips[0], map.blips[1]];
        assert!(near(ahead.x, 0.0) && near(ahead.y, -10.0), "{ahead:?}");
        assert!(near(side.x, 20.0) && near(side.y, 0.0), "{side:?}");
        assert!(ahead.close && !side.close, "only the near one pulses");
        assert_eq!(ahead.kind, BlipKind::Threat);
    }

    #[test]
    fn north_turns_with_the_camera() {
        let world = World::open();
        let north = |yaw: f32| build(&view(&world, hider(), vec![]), yaw).unwrap().north;
        assert_eq!(north(0.0), 0.0, "facing +Z, north is straight up");
        assert_eq!(
            north(std::f32::consts::FRAC_PI_2),
            90.0,
            "facing +X, north is on the right"
        );
    }

    #[test]
    fn a_seeker_never_sees_hiders() {
        let world = World::open();
        let seeker = avatar(1, Role::Seeker, Status::Active, ME);
        let others = vec![
            avatar(2, Role::Hider, Status::Active, at(facing(YAW), 5.0)),
            avatar(3, Role::Hider, Status::Frozen, at(right(YAW), 5.0)),
        ];
        let map = build(&view(&world, seeker, others), YAW).unwrap();
        assert_eq!(map.blips, []);
    }

    /// A seeker's hints `left` seconds before the end of a 180 s seek.
    fn hints(others: Vec<AvatarView>, left: f32) -> Vec<Hint> {
        let world = World::open();
        let seeker = avatar(1, Role::Seeker, Status::Active, ME);
        let mut v = view(&world, seeker, others);
        v.seconds_left = left;
        build(&v, YAW).unwrap().hints
    }

    fn ahead_hider() -> Vec<AvatarView> {
        vec![avatar(
            2,
            Role::Hider,
            Status::Active,
            at(facing(YAW), 20.0),
        )]
    }

    #[test]
    fn a_seeker_gets_no_hint_early_on() {
        assert_eq!(hints(ahead_hider(), 179.0), []);
        assert_eq!(hints(ahead_hider(), 160.0), []);
    }

    #[test]
    fn the_arrows_sharpen_as_the_round_runs() {
        // Errors from screen-up, the hider's true bearing, for many hiders.
        let errors = |left: f32| -> Vec<(f32, f32)> {
            (2..40)
                .flat_map(|id| {
                    let h = avatar(id, Role::Hider, Status::Active, at(facing(YAW), 20.0));
                    hints(vec![h], left)
                })
                .map(|h| match h {
                    Hint::Arrow { bearing, strength } => {
                        let e = if bearing > 180.0 {
                            360.0 - bearing
                        } else {
                            bearing
                        };
                        (e, strength)
                    }
                    Hint::Dot { .. } => panic!("an arrow before the last 30 s"),
                })
                .collect()
        };
        let (early, late) = (errors(110.0), errors(35.0));
        assert_eq!(early.len(), 38);
        let worst = |v: &[(f32, f32)]| v.iter().map(|e| e.0).fold(0.0, f32::max);
        assert!(worst(&early) > 10.0, "early arrows are rough: {early:?}");
        assert!(worst(&early) <= MAX_ERROR + 0.5);
        assert!(worst(&late) < 5.0, "late arrows nearly true: {late:?}");
        assert!(early[0].1 < late[0].1, "and stronger");
        assert_eq!(errors(110.0), early, "an arrow holds still");
    }

    #[test]
    fn the_last_30_seconds_show_every_free_hider_exactly() {
        let others = vec![
            avatar(2, Role::Hider, Status::Active, at(facing(YAW), 10.0)),
            avatar(3, Role::Hider, Status::Active, at(right(YAW), RANGE * 3.0)),
            avatar(4, Role::Hider, Status::Frozen, at(right(YAW), 5.0)),
        ];
        let got = hints(others, EXACT_SECS);
        assert_eq!(got.len(), 2, "not the frozen one: {got:?}");
        let Hint::Dot { x, y } = got[0] else {
            panic!("{got:?}")
        };
        assert!(near(x, 0.0) && near(y, -10.0), "{x} {y}");
        let Hint::Dot { x, y } = got[1] else {
            panic!("{got:?}")
        };
        assert!(
            x > RANGE * 0.9 && x < RANGE && near(y, 0.0),
            "pinned to the rim: {x} {y}"
        );
    }

    #[test]
    fn a_hider_gets_no_hints() {
        let world = World::open();
        let map = build(&view(&world, hider(), ahead_hider()), YAW).unwrap();
        assert_eq!(map.hints, []);
    }

    #[test]
    fn far_threats_are_left_off() {
        let world = World::open();
        let others = vec![
            avatar(
                2,
                Role::Seeker,
                Status::Active,
                at(facing(YAW), RANGE + 1.0),
            ),
            avatar(3, Role::Seeker, Status::Active, at(right(YAW), 5.0)),
        ];
        let map = build(&view(&world, hider(), others), YAW).unwrap();
        assert_eq!(map.blips.len(), 1, "{:?}", map.blips);
        assert!(near(map.blips[0].x, 5.0));
    }

    #[test]
    fn hiders_are_allies_and_seekers_threats() {
        let world = World::open();
        let others = vec![
            avatar(2, Role::Hider, Status::Frozen, at(facing(YAW), 5.0)),
            avatar(3, Role::Seeker, Status::Active, at(right(YAW), 5.0)),
        ];
        let kinds: Vec<BlipKind> = build(&view(&world, hider(), others), YAW)
            .unwrap()
            .blips
            .iter()
            .map(|b| b.kind)
            .collect();
        assert_eq!(kinds, [BlipKind::Ally, BlipKind::Threat]);
    }

    #[test]
    fn walls_turn_into_local_metres() {
        let mut world = World::open();
        let ahead = facing(YAW) * 8.0;
        world.solids = vec![
            Solid::ground(
                Footprint::Circle {
                    center: ME + ahead,
                    radius: 1.5,
                },
                2.0,
            ),
            Solid::ground(
                Footprint::Circle {
                    center: at(facing(YAW), RANGE + 2.0 * CELL),
                    radius: 1.0,
                },
                2.0,
            ),
        ];
        let map = build(&view(&world, hider(), vec![]), YAW).unwrap();
        assert_eq!(map.walls.len(), 1, "the far pillar is off the map");
        let Wall::Disc { x, y, r } = map.walls[0] else {
            panic!("a disc");
        };
        let [x, y] = local(&map, [x, y]);
        assert!(near(x, 0.0) && near(y, -8.0) && r == 1.5, "{x} {y}");
    }

    #[test]
    fn walking_and_turning_move_the_walls_without_changing_them() {
        let world = World::generate(1);
        let walls = |pos: Vec2, yaw: f32| {
            let me = avatar(1, Role::Hider, Status::Active, pos);
            build(&view(&world, me, vec![]), yaw).unwrap()
        };
        let start = walls(Vec2::ZERO, YAW);
        assert!(!start.walls.is_empty());
        let mut last = start.frame;
        for (i, step) in [0.5, 1.5, 2.5, 3.5].into_iter().enumerate() {
            let map = walls(Vec2::new(step, -step / 2.0), YAW + i as f32);
            assert_eq!(map.walls, start.walls, "still in the first cell");
            assert_ne!(map.frame, last, "the frame moves");
            last = map.frame;
        }

        // Whatever cell you stand in, every wall in reach is drawn.
        let reach = RANGE;
        for step in 0..40 {
            let pos = Vec2::new(-20.0 + step as f32 * 1.1, 13.0 - step as f32 * 0.7);
            let map = walls(pos, YAW);
            let near = world
                .solids
                .iter()
                .filter(|s| s.shape.distance(pos) <= reach)
                .count();
            let drawn = world
                .solids
                .iter()
                .filter(|s| s.shape.distance(cell_of(pos)) <= reach + CELL)
                .count();
            assert_eq!(map.walls.len(), drawn);
            assert!(
                drawn >= near,
                "at {pos:?}: {drawn} drawn of {near} in reach"
            );
        }
    }

    #[test]
    fn the_backdrop_is_the_disc() {
        assert!(BACKDROP.contains(&format!(r#"r="{DISC}""#)));
    }

    #[test]
    fn no_map_for_spectators_or_a_blind_seeker() {
        let world = World::open();
        let mut v = view(&world, hider(), vec![]);
        v.me = None;
        assert_eq!(build(&v, YAW), None);
        let mut v = view(&world, avatar(1, Role::Seeker, Status::Active, ME), vec![]);
        v.phase = Phase::Hiding { until: Tick(9) };
        assert_eq!(build(&v, YAW), None);
    }

    #[test]
    fn a_threat_at_the_maps_reach_sits_by_the_rim() {
        let world = World::open();
        let edge = RANGE - 0.5;
        let others = vec![avatar(
            2,
            Role::Seeker,
            Status::Active,
            at(facing(YAW), edge),
        )];
        let map = build(&view(&world, hider(), others), YAW).unwrap();
        let y = -(edge / RANGE * DISC * 10.0).round() / 10.0;
        assert!(svg(&map).contains(&format!(r#"cx="0" cy="{y}""#)), "{y}");
    }

    #[test]
    fn the_svg_draws_each_part() {
        let map = Minimap {
            range: DISC,
            blips: vec![
                Blip {
                    x: 0.0,
                    y: -5.0,
                    kind: BlipKind::Threat,
                    close: true,
                },
                Blip {
                    x: 20.0,
                    y: 0.0,
                    kind: BlipKind::Threat,
                    close: false,
                },
                Blip {
                    x: -3.0,
                    y: 4.0,
                    kind: BlipKind::Ally,
                    close: false,
                },
            ],
            frame: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            walls: vec![
                Wall::Rect([[1.0, 1.0], [3.0, 1.0], [3.0, 2.0], [1.0, 2.0]]),
                Wall::Disc {
                    x: -6.0,
                    y: -6.0,
                    r: 1.5,
                },
            ],
            land: [[-36.0, -36.0], [36.0, -36.0], [36.0, 36.0], [-36.0, 36.0]],
            north: 90.0,
            hints: vec![
                Hint::Arrow {
                    bearing: 45.0,
                    strength: 0.5,
                },
                Hint::Dot { x: 2.0, y: 3.0 },
            ],
        };
        let s = svg(&map);
        assert_eq!(s.matches(r#"class="threat""#).count(), 2);
        assert_eq!(
            s.matches(r#"class="threat close""#).count(),
            1,
            "only the close one pulses"
        );
        assert_eq!(s.matches(r#"class="ally""#).count(), 1);
        assert_eq!(s.matches(r#"class="wall""#).count(), 2);
        assert_eq!(s.matches(r#"class="hint""#).count(), 1);
        assert!(s.contains(r#"transform="rotate(45)""#), "{s}");
        assert!(s.contains(r#"class="hider" cx="2" cy="3""#), "{s}");
        assert!(
            s.contains(r#"x="31" y="0""#),
            "N sits on the right rim: {s}"
        );
    }
}
