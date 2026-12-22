//! What each player wears for Christmas, as drawn: Santa in his reindeer
//! sleigh for every seeker, and for a hider the costume the game gave it
//! (`game::Costume`): a gingerbread man, a candy cane, a marching
//! ornament, a teddy bear, a stocking, an elf, a marching band drummer, a
//! snowman, a little polar bear, or an angel.
//!
//! Costumes made of shapes are built about their feet facing +Z, +X on
//! their left, and about 1 tall, then moved to the avatar.

use std::f32::consts::{PI, TAU};

use game::physics::{DEER_FORWARD, DEER_SIDE};
use game::{AvatarView, PlayerId, Role, Status};
use glam::{Mat4, Quat, Vec3};
use lightrender::figure::{self, Character, Figure, Joint, Outfit, Paint, Pose};
use lightrender::scene::{along, placed, rod};
use lightrender::{Instance, Material, Shape, Veil, Wedge, facing};

use crate::draw::{ICE, character};

/// What a player looks like: Santa, whatever the game dressed a seeker
/// in, or a hider's costume.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Costume {
    Santa,
    Hider(game::Costume),
}

impl Costume {
    /// The hiders drawn from shapes rather than a skinned figure.
    pub const SHAPED: [game::Costume; 9] = [
        game::Costume::Gingerbread,
        game::Costume::CandyCane,
        game::Costume::Ornament,
        game::Costume::TeddyBear,
        game::Costume::Stocking,
        game::Costume::MarchingBand,
        game::Costume::Snowman,
        game::Costume::PolarBear,
        game::Costume::Angel,
    ];

    pub fn of(a: &AvatarView) -> Costume {
        match a.role {
            Role::Seeker => Costume::Santa,
            Role::Hider => Costume::Hider(a.costume),
        }
    }

    /// The skinned body whose stride the gait keeps for it, and the size
    /// that body is drawn at: Santa's reindeer, or a person.
    pub fn stride(self, id: PlayerId) -> (Character, f32) {
        match self {
            Costume::Santa => (Character::Stag, REINDEER_SCALE),
            Costume::Hider(game::Costume::Elf) => (character(id), ELF_SCALE),
            Costume::Hider(_) => (character(id), 1.0),
        }
    }
}

const ELF_SCALE: f32 = 0.9;
const REINDEER_SCALE: f32 = 0.54;

const DARK: [f32; 3] = [0.06, 0.04, 0.04];
const WHITE: [f32; 3] = [0.97, 0.97, 0.95];
const GOLD: [f32; 3] = [0.92, 0.66, 0.22];
const RED: [f32; 3] = [0.86, 0.07, 0.09];
const GREEN: [f32; 3] = [0.1, 0.55, 0.22];
const COOKIE: [f32; 3] = [0.66, 0.36, 0.14];
const FUR: [f32; 3] = [0.58, 0.38, 0.2];
const MUZZLE: [f32; 3] = [0.88, 0.72, 0.52];
const BAUBLES: [[f32; 3]; 5] = [
    [0.85, 0.06, 0.1],
    [0.08, 0.55, 0.25],
    [0.15, 0.35, 0.9],
    [0.6, 0.2, 0.8],
    [0.95, 0.65, 0.12],
];
const SKIN: [f32; 3] = [0.96, 0.76, 0.62];
const NAVY: [f32; 3] = [0.08, 0.1, 0.25];
const SNOWBALL: [f32; 3] = [0.97, 0.99, 1.0];
const CARROT: [f32; 3] = [0.95, 0.45, 0.08];
const TWIG: [f32; 3] = [0.35, 0.22, 0.12];
const POLAR: [f32; 3] = [1.0, 1.0, 0.98];
const HAIR: [f32; 3] = [0.95, 0.78, 0.35];
const FEATHER: [f32; 3] = [0.98, 0.97, 0.93];
const SLEIGH: [f32; 3] = [0.72, 0.05, 0.07];
const REIN: [f32; 3] = [0.3, 0.16, 0.08];
const BLANKET: [f32; 3] = [0.07, 0.34, 0.15];
const SACK: [f32; 3] = [0.55, 0.38, 0.22];
const PRESENTS: [[f32; 3]; 3] = [[0.15, 0.45, 0.85], [0.1, 0.6, 0.3], [0.95, 0.8, 0.2]];
/// The ice a frozen hider stands in: its walls, its edges, and the frost
/// at its foot.
const SHELL: [f32; 4] = [0.65, 0.88, 1.0, 0.28];
const SHELL_EDGE: [f32; 3] = [0.8, 0.95, 1.0];
const FROST: [f32; 4] = [0.85, 0.95, 1.0, 0.55];
/// How far a frozen costume's colours turn to ice.
const CHILL: f32 = 0.6;

/// A player's costume as drawn: shapes, skinned figures, and see-through
/// ice and frost.
#[derive(Clone, Debug, Default)]
pub struct Dressed {
    pub instances: Vec<Instance>,
    pub figures: Vec<Figure>,
    pub veils: Vec<Veil>,
    pub wedges: Vec<Wedge>,
}

/// `a` in its costume at `feet`, moving as `pose` has it. A frozen hider
/// stands still in a block of ice.
pub fn dress(a: &AvatarView, feet: Vec3, pose: Pose) -> Dressed {
    dress_banked(a, feet, pose, 0.)
}

pub(crate) fn dress_banked(a: &AvatarView, feet: Vec3, pose: Pose, bank: f32) -> Dressed {
    let costume = Costume::of(a);
    let frozen = a.status == Status::Frozen;
    let pose = if frozen { Pose::default() } else { pose };
    let mut d = Dressed::default();
    match costume {
        Costume::Santa => santa(a.id, feet, a.body.yaw, pose, bank, &mut d),
        Costume::Hider(game::Costume::Elf) => elf(a.id, feet, a.body.yaw, pose, &mut d),
        Costume::Hider(c) => {
            let place = Mat4::from_translation(feet) * Mat4::from_rotation_y(a.body.yaw);
            d.instances.extend(placed(place, hider(c, a.id, pose)));
        }
    }
    if frozen {
        for i in &mut d.instances {
            i.color = chill(i.color);
        }
        for f in &mut d.figures {
            let p = &mut f.paint;
            for c in [
                &mut p.skin,
                &mut p.hair,
                &mut p.top,
                &mut p.bottom,
                &mut p.shoes,
            ] {
                *c = chill(*c);
            }
        }
        ice(feet, a.body.yaw, &mut d);
    }
    d
}

fn chill(c: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|k| c[k] + (ICE[k] - c[k]) * CHILL)
}

/// A six-sided block of ice around a hider at `feet`, its edges catching
/// the light, on a patch of frost.
fn ice(feet: Vec3, yaw: f32, d: &mut Dressed) {
    const SIDES: usize = 6;
    const RADIUS: f32 = 0.5;
    const TALL: f32 = 1.2;
    let corner = |k: usize, y: f32| {
        let a = yaw + TAU * k as f32 / SIDES as f32;
        feet + Vec3::new(a.sin() * RADIUS, y, a.cos() * RADIUS)
    };
    let top = feet + Vec3::Y * TALL;
    for k in 0..SIDES {
        let (a0, a1) = (corner(k, 0.0), corner(k + 1, 0.0));
        let (b0, b1) = (corner(k, TALL), corner(k + 1, TALL));
        d.veils.push(Veil {
            corners: [a0, a1, b1],
            color: SHELL,
        });
        d.veils.push(Veil {
            corners: [a0, b1, b0],
            color: SHELL,
        });
        d.veils.push(Veil {
            corners: [b0, b1, top],
            color: SHELL,
        });
        d.instances.push(along(
            Shape::Cylinder,
            a0,
            b0,
            0.02,
            SHELL_EDGE,
            Material::Glow,
        ));
        d.instances.push(along(
            Shape::Cylinder,
            b0,
            b1,
            0.02,
            SHELL_EDGE,
            Material::Glow,
        ));
    }
    d.wedges.push(Wedge {
        center: feet + Vec3::Y * 0.015,
        yaw: 0.0,
        half_angle: PI,
        radius: RADIUS * 1.3,
        color: FROST,
    });
}

/// How much `pose` is on the move, 0 standing to 1 at a walk or faster,
/// and where it is in its stride as a swing from -1 to 1.
fn motion(pose: Pose) -> (f32, f32) {
    ((pose.speed / 1.5).clamp(0.0, 1.0), (TAU * pose.phase).sin())
}

fn part(shape: Shape, at: Vec3, size: Vec3, color: [f32; 3]) -> Instance {
    Instance::new(shape, at, size, 0.0, color)
}

fn turned(shape: Shape, at: Vec3, size: Vec3, turn: Quat, color: [f32; 3]) -> Instance {
    Instance {
        model: Mat4::from_scale_rotation_translation(size, turn, at),
        ..part(shape, Vec3::ZERO, Vec3::ONE, color)
    }
}

/// A capsule `thick` across whose rounded ends are at `a` and `b`.
fn limb(a: Vec3, b: Vec3, thick: f32, color: [f32; 3]) -> Instance {
    let (mid, half) = ((a + b) / 2.0, (b - a) / 4.0);
    along(
        Shape::Capsule,
        mid - half,
        mid + half,
        thick,
        color,
        Material::Plain,
    )
}

fn ball(at: Vec3, size: f32, color: [f32; 3]) -> Instance {
    part(Shape::Sphere, at, Vec3::splat(size), color)
}

/// A pair of eyes `apart` across at `at`, looking ahead.
fn eyes(at: Vec3, apart: f32, size: f32, out: &mut Vec<Instance>) {
    for k in [-1.0, 1.0] {
        let eye = at + Vec3::X * (k * apart / 2.0);
        out.push(ball(eye, size, DARK));
        out.push(ball(
            eye + Vec3::new(0.2, 0.25, 0.45) * size,
            size * 0.35,
            WHITE,
        ));
    }
}

/// A costume made of shapes, about its feet facing +Z. The elf is a
/// skinned figure, so it has none.
pub fn hider(costume: game::Costume, id: PlayerId, pose: Pose) -> Vec<Instance> {
    use game::Costume as C;
    match costume {
        C::Gingerbread => gingerbread(pose),
        C::CandyCane => candy_cane(pose),
        C::Ornament => ornament(BAUBLES[id.0 as usize % BAUBLES.len()], pose),
        C::TeddyBear => teddy_bear(pose),
        C::Stocking => stocking(pose),
        C::MarchingBand => drummer(pose),
        C::Snowman => snowman(pose),
        C::PolarBear => polar_bear(pose),
        C::Angel => angel(pose),
        C::Elf => Vec::new(),
    }
}

/// A flat cookie man with icing at his wrists and ankles, two gumdrop
/// buttons, and a smile. He waddles, rocking from foot to foot.
fn gingerbread(pose: Pose) -> Vec<Instance> {
    let (m, s) = motion(pose);
    let face = 0.065;
    let mut out = Vec::new();
    for k in [-1.0f32, 1.0] {
        let foot = Vec3::new(0.16 * k, 0.0, 0.06 * m * s * k);
        out.push(limb(Vec3::new(0.09 * k, 0.4, 0.0), foot, 0.16, COOKIE));
        let hand = Vec3::new(0.37 * k, 0.42 + 0.05 * m * s * k, 0.0);
        out.push(limb(Vec3::new(0.12 * k, 0.6, 0.0), hand, 0.15, COOKIE));
        for (from, to, t) in [
            (Vec3::new(0.09 * k, 0.4, 0.0), foot, 0.78),
            (Vec3::new(0.12 * k, 0.6, 0.0), hand, 0.75),
        ] {
            // Wrap the icing around each limb so it reads from the chase camera.
            let at = from.lerp(to, t);
            let band = (to - from).normalize() * 0.019;
            out.push(along(
                Shape::Cylinder,
                at - band,
                at + band,
                0.166,
                WHITE,
                Material::Plain,
            ));
        }
    }
    out.push(part(
        Shape::Capsule,
        Vec3::Y * 0.5,
        Vec3::new(0.36, 0.15, 0.13),
        COOKIE,
    ));
    let head = Vec3::Y * 0.81;
    let flat = Quat::from_rotation_x(PI / 2.0);
    out.push(turned(
        Shape::Cylinder,
        head,
        Vec3::new(0.34, 0.13, 0.34),
        flat,
        COOKIE,
    ));
    for side in [-1.0, 1.0] {
        out.push(turned(
            Shape::Ring,
            head + Vec3::Z * face * side,
            Vec3::new(0.29, 0.42, 0.29),
            flat,
            WHITE,
        ));
        out.push(ball(
            head + Vec3::new(0.099 * side, -0.013, face),
            0.044,
            RED,
        ));
        out.push(turned(
            Shape::Sphere,
            Vec3::new(0.058 * side, 0.62, -0.076),
            Vec3::new(0.15, 0.088, 0.055),
            Quat::from_rotation_z(side * 0.32),
            GREEN,
        ));
    }
    out.push(ball(Vec3::new(0.0, 0.62, -0.094), 0.067, RED));
    eyes(head + Vec3::new(0.0, 0.04, face), 0.11, 0.058, &mut out);
    let smile = |x: f32| head + Vec3::new(x, -0.074 + 8.0 * x * x, face);
    for i in -2..2 {
        out.push(along(
            Shape::Cylinder,
            smile(i as f32 * 0.036),
            smile((i + 1) as f32 * 0.036),
            0.026,
            WHITE,
            Material::Plain,
        ));
    }
    for (y, c) in [(0.555, RED), (0.44, GREEN)] {
        out.push(ball(Vec3::new(0.0, y, face), 0.086, c));
    }
    let rock = 0.14 * m * s;
    let lift = 0.17 * rock.abs().sin() + 0.045 * m * s.abs();
    let sway = Mat4::from_translation(Vec3::Y * lift) * Mat4::from_rotation_z(rock);
    placed(sway, out).collect()
}

/// A red and white cane with a hook on top and eyes on its stem. It hops
/// along, leaning into the way it goes.
fn candy_cane(pose: Pose) -> Vec<Instance> {
    const THICK: f32 = 0.17;
    const BANDS: usize = 8;
    const TOP: f32 = 0.74;
    let (m, _) = motion(pose);
    let band = TOP / BANDS as f32;
    let stripe = |k: usize| if k.is_multiple_of(2) { RED } else { WHITE };
    let mut out: Vec<Instance> = (0..BANDS)
        .map(|k| {
            let y = band * (k as f32 + 0.5);
            part(
                Shape::Cylinder,
                Vec3::Y * y,
                Vec3::new(THICK, band, THICK),
                stripe(k),
            )
        })
        .collect();
    out.push(part(
        Shape::Sphere,
        Vec3::Y * 0.02,
        Vec3::new(THICK, 0.04, THICK),
        RED,
    ));
    let (hub, r) = (Vec3::new(0.0, TOP, 0.14), 0.14);
    let arc = |t: f32| hub + r * Vec3::new(0.0, t.sin(), -t.cos());
    const HOOK: usize = 8;
    let end = 1.25 * PI;
    for k in 0..HOOK {
        let (a, b) = (
            arc(end * k as f32 / HOOK as f32),
            arc(end * (k + 1) as f32 / HOOK as f32),
        );
        let c = stripe(k + BANDS);
        out.push(along(Shape::Cylinder, a, b, THICK, c, Material::Plain));
        out.push(ball(b, THICK, c));
    }
    eyes(Vec3::new(0.0, 0.6, THICK / 2.0), 0.08, 0.055, &mut out);
    let hop = 0.16 * m * (PI * 2.0 * pose.phase).sin().abs();
    let lean = Mat4::from_rotation_x(0.12 * m);
    placed(Mat4::from_translation(Vec3::Y * hop) * lean, out).collect()
}

/// A glossy bauble with a gold cap and hanging loop, a face, and two
/// little legs in boots that march knees up.
fn ornament(color: [f32; 3], pose: Pose) -> Vec<Instance> {
    let (m, _) = motion(pose);
    let body = Vec3::Y * 0.56;
    let mut out = vec![
        ball(body, 0.62, color).with_material(Material::Metal),
        part(Shape::Torus, body, Vec3::new(0.625, 0.12, 0.625), GOLD)
            .with_material(Material::Metal),
        part(
            Shape::Cylinder,
            Vec3::Y * 0.885,
            Vec3::new(0.17, 0.08, 0.17),
            GOLD,
        ),
        turned(
            Shape::Torus,
            Vec3::Y * 0.94,
            Vec3::new(0.11, 0.4, 0.11),
            Quat::from_rotation_z(PI / 2.0),
            GOLD,
        )
        .with_material(Material::Metal),
    ];
    eyes(body + Vec3::new(0.0, 0.07, 0.29), 0.13, 0.065, &mut out);
    for (k, side) in [(0.0, 1.0f32), (0.5, -1.0)] {
        let lift = m * (TAU * (pose.phase + k)).sin().max(0.0);
        let hip = Vec3::new(0.1 * side, 0.3, 0.0);
        let ankle = Vec3::new(0.11 * side, 0.06 + 0.14 * lift, 0.04 * lift);
        let knee = (hip + ankle) / 2.0 + Vec3::Z * (0.03 + 0.12 * lift);
        out.push(along(
            Shape::Cylinder,
            hip,
            knee,
            0.045,
            DARK,
            Material::Plain,
        ));
        out.push(along(
            Shape::Cylinder,
            knee,
            ankle,
            0.045,
            DARK,
            Material::Plain,
        ));
        out.push(ball(knee, 0.05, DARK));
        out.push(part(
            Shape::Capsule,
            ankle + Vec3::new(0.0, -0.025, 0.03),
            Vec3::new(0.1, 0.035, 0.15),
            DARK,
        ));
        out.push(part(
            Shape::Cylinder,
            ankle + Vec3::Y * 0.03,
            Vec3::new(0.08, 0.035, 0.08),
            WHITE,
        ));
    }
    let bob = 0.02 * m * (2.0 * TAU * pose.phase).cos().abs();
    placed(Mat4::from_translation(Vec3::Y * bob), out).collect()
}

/// A brown bear with round ears, a pale muzzle and tummy, and a red bow at
/// its neck. It toddles, rocking and swinging its arms.
fn teddy_bear(pose: Pose) -> Vec<Instance> {
    let (m, s) = motion(pose);
    let fur = |i: Instance| i.with_material(Material::Fabric);
    let mut out = Vec::new();
    for k in [-1.0f32, 1.0] {
        let foot = Vec3::new(0.12 * k, 0.0, 0.03 + 0.05 * m * s * k);
        out.push(fur(limb(Vec3::new(0.11 * k, 0.28, 0.0), foot, 0.15, FUR)));
        out.push(fur(part(
            Shape::Sphere,
            foot + Vec3::new(0.0, 0.06, 0.06),
            Vec3::new(0.15, 0.12, 0.17),
            FUR,
        )));
        let paw = Vec3::new(0.27 * k, 0.36, 0.05 - 0.08 * m * s * k);
        out.push(fur(limb(Vec3::new(0.17 * k, 0.6, 0.0), paw, 0.13, FUR)));
        out.push(fur(ball(
            Vec3::new(0.15 * k, 0.93 + 0.012 * k * m * s, -0.01),
            0.16,
            FUR,
        )));
        out.push(fur(ball(
            Vec3::new(0.15 * k, 0.93 + 0.012 * k * m * s, 0.036),
            0.095,
            MUZZLE,
        )));
    }
    out.push(fur(part(
        Shape::Sphere,
        Vec3::Y * 0.42,
        Vec3::new(0.44, 0.48, 0.38),
        FUR,
    )));
    out.push(fur(part(
        Shape::Sphere,
        Vec3::new(0.0, 0.4, 0.1),
        Vec3::new(0.28, 0.32, 0.22),
        MUZZLE,
    )));
    let head = Vec3::Y * 0.78;
    out.push(fur(part(
        Shape::Sphere,
        head,
        Vec3::new(0.38, 0.34, 0.34),
        FUR,
    )));
    out.push(fur(part(
        Shape::Sphere,
        head + Vec3::new(0.0, -0.05, 0.14),
        Vec3::new(0.17, 0.12, 0.12),
        MUZZLE,
    )));
    out.push(part(
        Shape::Sphere,
        head + Vec3::new(0.0, -0.02, 0.2),
        Vec3::new(0.07, 0.05, 0.05),
        DARK,
    ));
    eyes(head + Vec3::new(0.0, 0.05, 0.15), 0.12, 0.045, &mut out);
    // Cross stitches follow the curve of the plush back.
    for y in [0.39_f32, 0.46, 0.53] {
        let z = -0.19 * (1.0 - ((y - 0.42) / 0.24).powi(2)).sqrt();
        for k in [-1.0, 1.0] {
            let stitch = Vec3::new(0.026, 0.022 * k, 0.0);
            let at = Vec3::new(0.0, y, z);
            out.push(fur(limb(at - stitch, at + stitch, 0.016, MUZZLE)));
        }
    }
    out.push(fur(ball(
        Vec3::new(0.018 * m * s, 0.285, -0.155),
        0.14,
        MUZZLE,
    )));
    let knot = Vec3::new(0.0, 0.61, 0.165);
    out.push(ball(knot, 0.083, GOLD));
    for k in [-1.0f32, 1.0] {
        out.push(turned(
            Shape::Cone,
            knot + Vec3::X * (0.078 * k),
            Vec3::new(0.15, 0.16, 0.095),
            Quat::from_rotation_z(PI / 2.0 * k),
            RED,
        ));
    }
    let rock = 0.1 * m * s;
    let lift = 0.12 * rock.abs().sin() + 0.02 * m * s.abs();
    placed(
        Mat4::from_translation(Vec3::Y * lift) * Mat4::from_rotation_z(rock),
        out,
    )
    .collect()
}

/// A red stocking with a fluffy white cuff, a holly sprig, and a face. It
/// hops on its heel, toe up.
fn stocking(pose: Pose) -> Vec<Instance> {
    let (m, _) = motion(pose);
    let knit = |i: Instance| i.with_material(Material::Fabric);
    let mut out = vec![
        knit(part(
            Shape::Cylinder,
            Vec3::Y * 0.47,
            Vec3::new(0.3, 0.64, 0.3),
            RED,
        )),
        knit(part(Shape::Sphere, Vec3::Y * 0.15, Vec3::splat(0.3), RED)),
        knit(limb(
            Vec3::new(0.0, 0.14, -0.1),
            Vec3::new(0.0, 0.14, 0.34),
            0.28,
            RED,
        )),
        knit(part(
            Shape::Sphere,
            Vec3::new(0.0, 0.14, 0.3),
            Vec3::new(0.27, 0.27, 0.11),
            WHITE,
        )),
        knit(part(
            Shape::Sphere,
            Vec3::new(0.0, 0.15, -0.02),
            Vec3::new(0.305, 0.27, 0.27),
            WHITE,
        )),
        knit(part(
            Shape::Cylinder,
            Vec3::Y * 0.88,
            Vec3::new(0.37, 0.2, 0.37),
            WHITE,
        )),
        knit(part(
            Shape::Torus,
            Vec3::Y * 0.98,
            Vec3::new(0.37, 0.25, 0.37),
            WHITE,
        )),
        knit(part(
            Shape::Torus,
            Vec3::Y * 0.78,
            Vec3::new(0.37, 0.25, 0.37),
            WHITE,
        )),
        knit(part(
            Shape::Cylinder,
            Vec3::Y * 0.36,
            Vec3::new(0.305, 0.06, 0.305),
            GREEN,
        )),
    ];
    let holly = Vec3::new(0.0, 0.88, 0.19);
    for k in [-1.0f32, 1.0] {
        out.push(turned(
            Shape::Sphere,
            holly + Vec3::new(0.05 * k, 0.0, 0.0),
            Vec3::new(0.11, 0.05, 0.02),
            Quat::from_rotation_z(0.4 * k),
            GREEN,
        ));
    }
    for (x, y) in [(-0.015, 0.02), (0.02, 0.025), (0.0, -0.01)] {
        out.push(ball(holly + Vec3::new(x, y, 0.02), 0.04, RED));
    }
    eyes(Vec3::new(0.0, 0.62, 0.15), 0.1, 0.055, &mut out);
    let hop = m * (TAU * pose.phase).sin().abs();
    let heel = Vec3::new(0.0, 0.0, -0.1);
    let tip = Mat4::from_translation(heel + Vec3::Y * (0.14 * hop))
        * Mat4::from_rotation_x(-0.2 * hop)
        * Mat4::from_translation(-heel);
    placed(tip, out).collect()
}

/// A marching band drummer in a red coat with gold frogging and white
/// cross belts, a tall black shako with a white plume, and a drum at the
/// waist. He marches knees up, beating the drum in time.
fn drummer(pose: Pose) -> Vec<Instance> {
    let (m, s) = motion(pose);
    let mut out = Vec::new();
    for (k, side) in [(0.0, 1.0f32), (0.5, -1.0)] {
        let lift = m * (TAU * (pose.phase + k)).sin().max(0.0);
        let hip = Vec3::new(0.08 * side, 0.36, 0.0);
        let ankle = Vec3::new(0.08 * side, 0.05 + 0.13 * lift, 0.03 * lift);
        let knee = (hip + ankle) / 2.0 + Vec3::Z * (0.02 + 0.12 * lift);
        out.push(limb(hip, knee, 0.09, NAVY));
        out.push(limb(knee, ankle, 0.085, NAVY));
        out.push(part(
            Shape::Capsule,
            ankle + Vec3::new(0.0, -0.02, 0.03),
            Vec3::new(0.09, 0.035, 0.14),
            DARK,
        ));
    }
    let coat = |i: Instance| i.with_material(Material::Fabric);
    out.push(coat(part(
        Shape::Capsule,
        Vec3::Y * 0.52,
        Vec3::new(0.3, 0.12, 0.22),
        RED,
    )));
    for y in [0.46, 0.53, 0.6] {
        out.push(rod(
            Vec3::new(-0.08, y, 0.11),
            Vec3::new(0.08, y, 0.11),
            [0.018, 0.018],
            GOLD,
            Material::Metal,
        ));
    }
    for k in [-1.0f32, 1.0] {
        out.push(rod(
            Vec3::new(0.12 * k, 0.66, 0.1),
            Vec3::new(-0.12 * k, 0.4, 0.1),
            [0.035, 0.012],
            WHITE,
            Material::Plain,
        ));
        out.push(ball(Vec3::new(0.15 * k, 0.66, 0.0), 0.07, GOLD).with_material(Material::Metal));
    }
    let head = Vec3::Y * 0.76;
    out.push(ball(head, 0.2, SKIN));
    eyes(head + Vec3::new(0.0, 0.01, 0.09), 0.07, 0.035, &mut out);
    out.push(part(
        Shape::Cylinder,
        Vec3::Y * 0.9,
        Vec3::new(0.19, 0.2, 0.19),
        DARK,
    ));
    out.push(
        part(Shape::Ring, Vec3::Y * 0.82, Vec3::new(0.2, 0.4, 0.2), GOLD)
            .with_material(Material::Metal),
    );
    out.push(ball(Vec3::new(0.0, 0.97, 0.06), 0.035, GOLD).with_material(Material::Metal));
    out.push(ball(Vec3::new(0.0, 1.02, 0.0), 0.08, WHITE).with_material(Material::Fabric));
    let drum = Vec3::new(0.0, 0.4, 0.2);
    let side_on = Quat::from_rotation_z(PI / 2.0);
    out.push(turned(
        Shape::Cylinder,
        drum,
        Vec3::new(0.24, 0.2, 0.24),
        side_on,
        WHITE,
    ));
    for x in [-0.1f32, 0.1] {
        out.push(turned(
            Shape::Torus,
            drum + Vec3::X * x,
            Vec3::new(0.25, 0.15, 0.25),
            side_on,
            RED,
        ));
    }
    let beat = (2.0 * TAU * pose.phase).sin();
    for k in [-1.0f32, 1.0] {
        let hand = Vec3::new(0.13 * k, 0.56 + 0.04 * m * beat * k, 0.2);
        out.push(limb(Vec3::new(0.16 * k, 0.64, 0.0), hand, 0.08, RED));
        out.push(rod(
            hand,
            drum + Vec3::new(0.05 * k, 0.12, 0.0),
            [0.015, 0.015],
            GOLD,
            Material::Wood,
        ));
    }
    let bob = 0.02 * m * s.abs();
    placed(Mat4::from_translation(Vec3::Y * bob), out).collect()
}

/// Three snowballs with coal buttons and eyes, a carrot nose, a red
/// scarf, stick arms, and a black top hat. It slides along, swaying.
fn snowman(pose: Pose) -> Vec<Instance> {
    let (m, s) = motion(pose);
    let snow = |i: Instance| i.with_material(Material::Plain);
    let mut out = vec![
        snow(ball(Vec3::Y * 0.21, 0.42, SNOWBALL)),
        snow(ball(Vec3::Y * 0.52, 0.32, SNOWBALL)),
        snow(ball(Vec3::Y * 0.76, 0.24, SNOWBALL)),
    ];
    for y in [0.46, 0.54, 0.62] {
        let z = (0.16f32.powi(2) - (y - 0.52f32).powi(2)).max(0.0).sqrt();
        out.push(ball(Vec3::new(0.0, y, z), 0.035, DARK));
    }
    let head = Vec3::Y * 0.76;
    eyes(head + Vec3::new(0.0, 0.03, 0.1), 0.08, 0.035, &mut out);
    out.push(along(
        Shape::Cone,
        head + Vec3::new(0.0, -0.01, 0.1),
        head + Vec3::new(0.0, -0.02, 0.24),
        0.05,
        CARROT,
        Material::Plain,
    ));
    let knit = |i: Instance| i.with_material(Material::Fabric);
    out.push(knit(part(
        Shape::Torus,
        Vec3::Y * 0.65,
        Vec3::new(0.24, 0.35, 0.24),
        RED,
    )));
    out.push(knit(rod(
        Vec3::new(0.07, 0.64, 0.1),
        Vec3::new(0.1, 0.46, 0.13),
        [0.06, 0.02],
        RED,
        Material::Fabric,
    )));
    let wave = 0.06 * m * s;
    for k in [-1.0f32, 1.0] {
        let shoulder = Vec3::new(0.14 * k, 0.56, 0.0);
        let hand = Vec3::new(0.36 * k, 0.66 + wave * k, 0.0);
        out.push(rod(shoulder, hand, [0.02, 0.02], TWIG, Material::Wood));
        out.push(rod(
            shoulder.lerp(hand, 0.75),
            hand + Vec3::new(-0.02 * k, 0.07, 0.0),
            [0.015, 0.015],
            TWIG,
            Material::Wood,
        ));
    }
    out.push(part(
        Shape::Cylinder,
        Vec3::Y * 0.875,
        Vec3::new(0.24, 0.02, 0.24),
        DARK,
    ));
    out.push(part(
        Shape::Cylinder,
        Vec3::Y * 0.95,
        Vec3::new(0.15, 0.13, 0.15),
        DARK,
    ));
    out.push(part(
        Shape::Cylinder,
        Vec3::Y * 0.9,
        Vec3::new(0.152, 0.025, 0.152),
        RED,
    ));
    let sway = Mat4::from_rotation_z(0.08 * m * s);
    placed(sway, out).collect()
}

/// A little white polar bear on all fours, with round ears, a black nose
/// and eyes, its legs walking in diagonal pairs.
fn polar_bear(pose: Pose) -> Vec<Instance> {
    let (m, _) = motion(pose);
    let fur = |i: Instance| i.with_material(Material::Fabric);
    let mut out = vec![fur(part(
        Shape::Sphere,
        Vec3::new(0.0, 0.34, -0.02),
        Vec3::new(0.34, 0.3, 0.56),
        POLAR,
    ))];
    for (x, z, k) in [
        (-1.0f32, 1.0f32, 0.0),
        (1.0, -1.0, 0.0),
        (1.0, 1.0, 0.5),
        (-1.0, -1.0, 0.5),
    ] {
        let swing = 0.07 * m * (TAU * (pose.phase + k)).sin();
        let hip = Vec3::new(0.1 * x, 0.3, 0.16 * z);
        let paw = Vec3::new(0.1 * x, 0.05, 0.16 * z + swing);
        out.push(fur(limb(hip, paw, 0.12, POLAR)));
        out.push(fur(part(
            Shape::Sphere,
            paw + Vec3::new(0.0, -0.01, 0.02),
            Vec3::new(0.12, 0.08, 0.15),
            POLAR,
        )));
    }
    let head = Vec3::new(0.0, 0.46, 0.3);
    out.push(fur(part(
        Shape::Sphere,
        head,
        Vec3::new(0.22, 0.2, 0.24),
        POLAR,
    )));
    out.push(fur(part(
        Shape::Sphere,
        head + Vec3::new(0.0, -0.04, 0.11),
        Vec3::new(0.11, 0.09, 0.12),
        POLAR,
    )));
    out.push(ball(head + Vec3::new(0.0, -0.02, 0.17), 0.045, DARK));
    eyes(head + Vec3::new(0.0, 0.04, 0.1), 0.09, 0.035, &mut out);
    for k in [-1.0f32, 1.0] {
        out.push(fur(ball(
            head + Vec3::new(0.08 * k, 0.09, -0.03),
            0.07,
            POLAR,
        )));
    }
    out.push(fur(ball(Vec3::new(0.0, 0.4, -0.3), 0.08, POLAR)));
    let bob = 0.015 * m * (2.0 * TAU * pose.phase).cos().abs();
    placed(Mat4::from_translation(Vec3::Y * bob), out).collect()
}

/// An angel in a white robe with a gold sash and a glowing halo, golden
/// hair, and two feathered wings that beat while it is aloft and fold
/// back on the ground.
fn angel(pose: Pose) -> Vec<Instance> {
    let (m, _) = motion(pose);
    let robe = |i: Instance| i.with_material(Material::Fabric);
    let mut out = vec![
        robe(along(
            Shape::Cone,
            Vec3::ZERO,
            Vec3::Y * 0.8,
            0.5,
            WHITE,
            Material::Fabric,
        )),
        robe(part(
            Shape::Torus,
            Vec3::Y * 0.5,
            Vec3::new(0.26, 0.15, 0.26),
            GOLD,
        )),
    ];
    for k in [-1.0f32, 1.0] {
        out.push(robe(limb(
            Vec3::new(0.08 * k, 0.62, 0.0),
            Vec3::new(0.03 * k, 0.48, 0.12),
            0.08,
            WHITE,
        )));
    }
    out.push(ball(Vec3::new(0.0, 0.47, 0.13), 0.06, SKIN));
    let head = Vec3::Y * 0.74;
    out.push(ball(head, 0.2, SKIN));
    out.push(part(
        Shape::Sphere,
        head + Vec3::new(0.0, 0.04, -0.06),
        Vec3::new(0.22, 0.2, 0.18),
        HAIR,
    ));
    eyes(head + Vec3::new(0.0, 0.0, 0.09), 0.07, 0.035, &mut out);
    out.push(
        part(
            Shape::Torus,
            Vec3::Y * 0.92,
            Vec3::new(0.23, 0.15, 0.23) * (1. + 0.055 * (TAU * pose.clock).sin()),
            GOLD,
        )
        .with_material(Material::Glow),
    );
    // Each primary trails the shoulder stroke a little more than the last.
    let air = pose.air;
    for side in [-1.0f32, 1.0] {
        let root = Vec3::new(0.065 * side, 0.62, -0.1);
        for index in 0..6 {
            let t = index as f32 / 5.;
            let phase = TAU * 2.2 * pose.clock - t * 0.65;
            let rest = 0.10 * (TAU * 0.85 * pose.clock - t * 0.4).sin();
            let angle = 0.55 - 0.95 * t + rest * (1. - air) + air * 0.58 * phase.sin();
            let spread = 0.4 + 0.12 * m + 0.95 * air;
            let dir = Vec3::new(
                side * spread.sin() * angle.cos(),
                angle.sin(),
                -spread.cos() * angle.cos(),
            );
            let length = 0.49 - 0.19 * t;
            let rot = Quat::from_rotation_arc(Vec3::X * side, dir);
            let color = if index == 0 {
                [1., 0.86, 0.58]
            } else if index % 2 == 0 {
                FEATHER
            } else {
                [0.88, 0.92, 1.]
            };
            out.push(robe(turned(
                Shape::Sphere,
                root + dir * length * 0.5,
                Vec3::new(length, 0.115, 0.052),
                rot,
                color,
            )));
            if index == 0 {
                let glow = (TAU * pose.clock * 1.1).sin().max(0.) * air;
                if glow > 0.01 {
                    out.push(
                        ball(root + dir * (length + 0.025), 0.045 * glow, GOLD)
                            .with_material(Material::Glow),
                    );
                }
            }
        }
    }
    let hover = 0.02 * (1.0 - pose.air) * (TAU * pose.clock * 0.5).sin().abs();
    placed(Mat4::from_translation(Vec3::Y * hover), out).collect()
}

/// Where `joint` of `figure` is, or its feet if its body has none.
fn joint_at(figure: &Figure, joint: Joint) -> Vec3 {
    figure::joint(figure, joint).map_or(figure.feet, |j| j.translation.into())
}

/// A cone hat on `figure`'s head, `color` with a `trim` brim and pompom,
/// its tip flopped back.
fn hat(figure: &Figure, color: [f32; 3], trim: [f32; 3], out: &mut Vec<Instance>) {
    let s = figure.scale * figure.paint.head;
    let head = joint_at(figure, Joint::Head);
    let ahead = facing(figure.yaw);
    let base = head + Vec3::Y * (0.09 * s) - ahead * (0.01 * s);
    let tip = base + (Vec3::Y * 0.24 - ahead * 0.1) * s;
    out.push(along(
        Shape::Cone,
        base,
        tip,
        0.2 * s,
        color,
        Material::Fabric,
    ));
    out.push(
        part(Shape::Torus, base, Vec3::new(0.21, 0.2, 0.21) * s, trim)
            .with_material(Material::Fabric),
    );
    out.push(ball(tip, 0.07 * s, WHITE).with_material(Material::Fabric));
}

/// A coat of `color` over `figure`'s body, `girth` across, with sleeves
/// reaching `sleeve` of the way to the hands and a black belt with a gold
/// buckle.
fn coat(figure: &Figure, color: [f32; 3], girth: f32, sleeve: f32, out: &mut Vec<Instance>) {
    let s = figure.scale;
    let at = |j: Joint| joint_at(figure, j);
    let (hips, chest) = (at(Joint::Hips), at(Joint::Chest));
    let up = (chest - hips).normalize_or(Vec3::Y);
    let ahead = facing(figure.yaw);
    let fabric = |i: Instance| i.with_material(Material::Fabric);
    out.push(fabric(limb(
        hips - up * (0.16 * s),
        chest + up * (0.06 * s),
        girth * s,
        color,
    )));
    let belt = hips + up * (0.03 * s);
    out.push(fabric(along(
        Shape::Cylinder,
        belt - up * (0.025 * s),
        belt + up * (0.025 * s),
        (girth + 0.015) * s,
        DARK,
        Material::Plain,
    )));
    out.push(
        Instance::new(
            Shape::Box,
            belt + ahead * ((girth / 2.0 + 0.005) * s),
            Vec3::new(0.07, 0.06, 0.02) * s,
            figure.yaw,
            GOLD,
        )
        .with_material(Material::Metal),
    );
    for (shoulder, hand) in [
        (Joint::LeftShoulder, Joint::LeftHand),
        (Joint::RightShoulder, Joint::RightHand),
    ] {
        let (a, b) = (at(shoulder), at(hand));
        out.push(fabric(limb(a, a.lerp(b, sleeve), 0.1 * s, color)));
    }
}

/// A bot's elf: a small person in a flared green tunic, red curled
/// shoes, and a red hat.
fn elf(id: PlayerId, feet: Vec3, yaw: f32, pose: Pose, d: &mut Dressed) {
    let figure = Figure {
        character: character(id),
        feet,
        yaw,
        paint: Paint {
            top: GREEN,
            bottom: GREEN,
            ..Paint::default()
        },
        pose,
        outfit: Outfit::Bare,
        scale: ELF_SCALE,
    };
    let s = ELF_SCALE;
    let out = &mut d.instances;
    hat(&figure, RED, WHITE, out);
    coat(&figure, GREEN, 0.24, 0.55, out);
    let (hips, chest) = (
        joint_at(&figure, Joint::Hips),
        joint_at(&figure, Joint::Chest),
    );
    let up = (chest - hips).normalize_or(Vec3::Y);
    out.push(along(
        Shape::Cone,
        hips - up * (0.18 * s),
        chest,
        0.36 * s,
        GREEN,
        Material::Fabric,
    ));
    let ahead = facing(yaw);
    for foot in [Joint::LeftFoot, Joint::RightFoot] {
        let ankle = joint_at(&figure, foot) - Vec3::Y * (0.03 * s);
        let toe = ankle + (ahead * 0.13 + Vec3::Y * 0.03) * s;
        out.push(limb(ankle - ahead * (0.04 * s), toe, 0.075 * s, RED));
        out.push(ball(
            toe + (ahead * 0.01 + Vec3::Y * 0.035) * s,
            0.04 * s,
            GOLD,
        ));
    }
    d.figures.push(figure);
}

/// Santa standing in his sleigh with a sack of presents, two reindeer
/// ahead on reins, the lead one's nose aglow.
fn santa(id: PlayerId, feet: Vec3, yaw: f32, pose: Pose, bank: f32, d: &mut Dressed) {
    let place = Mat4::from_translation(feet) * Mat4::from_rotation_y(yaw);
    d.instances.extend(placed(place, sleigh()));
    let at = |p: Vec3| place.transform_point3(p);
    let santa = Figure {
        character: character(id),
        feet: at(Vec3::new(0.0, FLOOR, -0.12)),
        yaw,
        paint: Paint {
            skin: SKIN,
            hair: WHITE,
            top: RED,
            bottom: RED,
            shoes: DARK,
            girth: [1.2, 1.1],
            head: SANTA_HEAD,
            ..Paint::default()
        },
        pose: Pose {
            clock: pose.clock,
            ..Pose::default()
        },
        outfit: Outfit::Bare,
        scale: 1.0,
    };
    hat(&santa, RED, WHITE, &mut d.instances);
    coat(&santa, RED, 0.3, 0.95, &mut d.instances);
    let head = joint_at(&santa, Joint::Head);
    let ahead = facing(yaw);
    for (at, size) in [
        (Vec3::new(0.0, -0.07, 0.07), Vec3::new(0.185, 0.19, 0.108)),
        (Vec3::new(0.0, -0.005, 0.1), Vec3::new(0.15, 0.045, 0.055)),
    ] {
        let at = head + (ahead * at.z + Vec3::Y * at.y) * SANTA_HEAD;
        d.instances.push(
            Instance::new(Shape::Sphere, at, size * SANTA_HEAD, yaw, WHITE)
                .with_material(Material::Fabric),
        );
    }
    let face = Mat4::from_scale_rotation_translation(
        Vec3::splat(SANTA_HEAD),
        Quat::from_rotation_y(yaw),
        head,
    );
    let mut features = vec![
        part(
            Shape::Sphere,
            Vec3::new(0.0, 0.022, 0.045),
            Vec3::new(0.176, 0.15, 0.123),
            SKIN,
        ),
        ball(Vec3::new(0.0, 0.012, 0.118), 0.052, [0.93, 0.33, 0.23]),
    ];
    eyes(Vec3::new(0.0, 0.038, 0.101), 0.072, 0.027, &mut features);
    d.instances.extend(placed(face, features));
    let brim = head + (Vec3::Y * 0.098 - ahead * 0.01) * SANTA_HEAD;
    for i in 0..12 {
        let offset = facing(yaw + TAU * i as f32 / 12.0) * (0.094 * SANTA_HEAD);
        d.instances
            .push(ball(brim + offset, 0.061 * SANTA_HEAD, WHITE).with_material(Material::Fabric));
    }
    // The skinned rig supplies animated anchors. Draw the exposed body
    // with the costume so every piece can roll about the runner centre.
    d.instances
        .push(ball(head, 0.19 * SANTA_HEAD, WHITE).with_material(Material::Fabric));
    let hips = joint_at(&santa, Joint::Hips);
    for (side, joint) in [(1., Joint::LeftFoot), (-1., Joint::RightFoot)] {
        let ankle = joint_at(&santa, joint);
        d.instances.push(
            limb(
                hips + Vec3::Y.cross(ahead) * (side * 0.065),
                ankle,
                0.12,
                RED,
            )
            .with_material(Material::Fabric),
        );
        d.instances.push(Instance::new(
            Shape::Sphere,
            ankle + ahead * 0.03,
            Vec3::new(0.13, 0.14, 0.21),
            yaw,
            DARK,
        ));
    }
    let lift = 0.33 * bank.sin().abs() * (1. - pose.air);
    let roll = Mat4::from_translation(feet + Vec3::Y * lift)
        * Mat4::from_axis_angle(ahead, bank)
        * Mat4::from_translation(-feet);
    for i in &mut d.instances {
        i.model = roll * i.model;
    }
    let at = |p| roll.transform_point3(place.transform_point3(p));
    let deer_pose = Pose {
        speed: pose.speed / REINDEER_SCALE,
        air: 0.0,
        ..pose
    };
    let brass = |p, size| ball(p, size, GOLD).with_material(Material::Metal);
    for (k, (side, hand)) in [(1.0, Joint::LeftHand), (-1.0, Joint::RightHand)]
        .into_iter()
        .enumerate()
    {
        let glove = roll.transform_point3(joint_at(&santa, hand));
        for j in 0..5 {
            let t = (pose.clock * 1.6 + j as f32 * 0.2 + side * 0.07).rem_euclid(1.);
            let size = 0.04 * pose.air * (PI * t).sin();
            if size > 0.002 {
                let p = at(Vec3::new(
                    side * (0.3 + 0.08 * t),
                    0.03 + 0.08 * (t * TAU).sin(),
                    -0.7 - t * 0.85,
                ));
                d.instances
                    .push(ball(p, size, [1., 0.78, 0.34]).with_material(Material::Glow));
            }
        }
        let guide = at(Vec3::new(0.29 * side, 0.64, 0.5));
        d.instances.push(ball(glove, 0.09, DARK));
        d.instances
            .push(rod(glove, guide, [0.024; 2], REIN, Material::Plain));
        let spot = Vec3::new(side * DEER_SIDE, 0.0, DEER_FORWARD);
        let deer = Figure {
            character: Character::Stag,
            feet: at(spot),
            yaw,
            paint: Paint::default(),
            pose: Pose {
                phase: (deer_pose.phase + 0.3 * k as f32).fract(),
                ..deer_pose
            },
            outfit: Outfit::Bare,
            scale: REINDEER_SCALE,
        };
        // The traces follow the animated neck. Each passes through a
        // brass guide on the rail and out to its own collar.
        let head = joint_at(&deer, Joint::Head);
        let neck = head - Vec3::Y * 0.09 - ahead * 0.055;
        let outward = Vec3::Y.cross(ahead) * side;
        let buckle = neck + outward * 0.092;
        d.instances
            .push(rod(guide, buckle, [0.032; 2], RED, Material::Fabric));
        d.instances.push(brass(buckle, 0.064));
        d.instances.push(
            Instance::new(Shape::Torus, neck, Vec3::new(0.21, 0.27, 0.21), yaw, RED)
                .with_material(Material::Fabric),
        );
        let bell = neck + ahead * 0.096 - Vec3::Y * 0.047;
        d.instances.push(brass(bell, 0.084));
        d.instances.push(ball(bell - Vec3::Y * 0.04, 0.032, DARK));
        if k == 1 {
            let nose = head + ahead * 0.16 - Vec3::Y * 0.04;
            d.instances
                .push(ball(nose, 0.076, [1.0, 0.1, 0.05]).with_material(Material::Glow));
        }
        d.figures.push(deer);
    }
}

/// How big Santa's head is next to a person's: a jolly face under his hat.
const SANTA_HEAD: f32 = 1.25;

/// The height of the sleigh's floor, which Santa stands on.
const FLOOR: f32 = 0.2;

/// A red sleigh on curled gold runners, about the origin facing +Z.
fn sleigh() -> Vec<Instance> {
    let gold = |i: Instance| i.with_material(Material::Metal);
    let mut out = Vec::new();
    for k in [-1.0f32, 1.0] {
        let x = 0.3 * k;
        let mut runner = vec![Vec3::new(x, 0.025, -0.7), Vec3::new(x, 0.025, 0.6)];
        let (hub, r) = (Vec3::new(x, 0.2, 0.6), 0.175);
        runner.extend((1..=9).map(|j| {
            let t = 1.4 * PI * j as f32 / 9.0;
            hub + r * Vec3::new(0.0, -t.cos(), t.sin())
        }));
        for w in runner.windows(2) {
            out.push(gold(along(
                Shape::Cylinder,
                w[0],
                w[1],
                0.05,
                GOLD,
                Material::Plain,
            )));
            out.push(gold(ball(w[1], 0.05, GOLD)));
        }
        out.push(gold(ball(Vec3::new(x, 0.025, -0.7), 0.05, GOLD)));
        for z in [-0.5, 0.35] {
            out.push(gold(along(
                Shape::Cylinder,
                Vec3::new(x, 0.025, z),
                Vec3::new(x * 0.9, FLOOR, z),
                0.04,
                GOLD,
                Material::Plain,
            )));
        }
        out.push(part(
            Shape::Box,
            Vec3::new(0.29 * k, 0.42, -0.1),
            Vec3::new(0.06, 0.44, 1.2),
            SLEIGH,
        ));
        out.push(gold(rod(
            Vec3::new(0.29 * k, 0.64, -0.7),
            Vec3::new(0.29 * k, 0.64, 0.5),
            [0.07, 0.035],
            GOLD,
            Material::Plain,
        )));
        // Two swags of evergreen with lit berries along each side.
        let garland = |i: usize| {
            let t = i as f32 / 12.0;
            Vec3::new(
                k * 0.326,
                0.56 - 0.15 * (t * TAU).sin().abs(),
                -0.68 + 1.16 * t,
            )
        };
        for i in 0..12 {
            out.push(rod(
                garland(i),
                garland(i + 1),
                [0.055; 2],
                BLANKET,
                Material::Foliage,
            ));
        }
        for i in (0..=12).step_by(3) {
            out.push(
                ball(garland(i) + Vec3::X * (k * 0.025), 0.07, GOLD).with_material(Material::Glow),
            );
        }
        out.push(gold(ball(Vec3::new(0.29 * k, 0.64, 0.5), 0.09, GOLD)));
    }
    out.push(part(
        Shape::Box,
        Vec3::new(0.0, FLOOR - 0.03, -0.1),
        Vec3::new(0.62, 0.06, 1.2),
        SLEIGH,
    ));
    out.push(part(
        Shape::Box,
        Vec3::new(0.0, 0.44, -0.68),
        Vec3::new(0.64, 0.48, 0.06),
        SLEIGH,
    ));
    // A brass snowflake set into the rear panel, below the sight line.
    let center = Vec3::new(0.0, 0.43, -0.719);
    for i in 0..3 {
        out.push(gold(turned(
            Shape::Box,
            center,
            Vec3::new(0.028, 0.31, 0.018),
            Quat::from_rotation_z(i as f32 * PI / 3.0),
            GOLD,
        )));
    }
    out.push(gold(ball(center, 0.085, GOLD)));
    for y in [0.22, 0.635] {
        out.push(gold(part(
            Shape::Box,
            Vec3::new(0.0, y, -0.715),
            Vec3::new(0.64, 0.03, 0.025),
            GOLD,
        )));
    }
    let roll = Quat::from_rotation_z(PI / 2.0);
    out.push(turned(
        Shape::Cylinder,
        Vec3::new(0.0, 0.7, -0.68),
        Vec3::new(0.12, 0.66, 0.12),
        roll,
        SLEIGH,
    ));
    for k in [-1.0f32, 1.0] {
        out.push(gold(ball(Vec3::new(0.34 * k, 0.7, -0.68), 0.14, GOLD)));
    }
    out.push(part(
        Shape::Box,
        Vec3::new(0.0, 0.36, 0.48),
        Vec3::new(0.58, 0.32, 0.06),
        SLEIGH,
    ));
    out.push(turned(
        Shape::Cylinder,
        Vec3::new(0.0, 0.54, 0.5),
        Vec3::new(0.1, 0.64, 0.1),
        roll,
        SLEIGH,
    ));
    out.push(
        part(
            Shape::Box,
            Vec3::new(0.0, 0.4, 0.18),
            Vec3::new(0.52, 0.36, 0.6),
            BLANKET,
        )
        .with_material(Material::Fabric),
    );
    out.push(
        part(
            Shape::Blob,
            Vec3::new(0.0, 0.5, -0.48),
            Vec3::new(0.38, 0.42, 0.26),
            SACK,
        )
        .with_material(Material::Fabric),
    );
    for (k, c) in PRESENTS.iter().enumerate() {
        let x = -0.12 + 0.12 * k as f32;
        let at = Vec3::new(x, 0.74 + 0.03 * (k % 2) as f32, -0.5);
        out.push(Instance::new(
            Shape::Box,
            at,
            Vec3::splat(0.12),
            0.4 * k as f32,
            *c,
        ));
        out.push(gold(Instance::new(
            Shape::Box,
            at,
            Vec3::new(0.125, 0.125, 0.03),
            0.4 * k as f32,
            GOLD,
        )));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far below and above its centre `i` reaches: the bounds of its
    /// unit shape, turned and scaled.
    fn reach_y(i: &Instance) -> (f32, f32) {
        let c = i.model.transform_point3(Vec3::ZERO).y;
        let row = i.model.row(1).truncate();
        let flat = row.x.hypot(row.z);
        let r = match i.shape {
            Shape::Sphere | Shape::Blob => 0.5 * row.length(),
            Shape::Capsule => 0.5 * row.y.abs() + 0.5 * row.length(),
            Shape::Cylinder | Shape::Cone => 0.5 * row.y.abs() + 0.5 * flat,
            Shape::Torus | Shape::Ring => 0.15 * row.y.abs() + 0.5 * flat,
            Shape::Box | Shape::Prism | Shape::Rounded => {
                0.5 * (row.x.abs() + row.y.abs() + row.z.abs())
            }
        };
        (c - r, c + r)
    }

    fn span(parts: &[Instance]) -> (f32, f32) {
        parts
            .iter()
            .map(reach_y)
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), (a, b)| {
                (lo.min(a), hi.max(b))
            })
    }

    fn avatar(role: Role, costume: game::Costume) -> AvatarView {
        AvatarView {
            id: PlayerId(1),
            body: game::Body::default(),
            role,
            status: Status::Active,
            control: game::Control::Human,
            costume,
        }
    }

    #[test]
    fn seekers_are_santa_and_hiders_wear_what_the_game_gave_them() {
        let angel = game::Costume::Angel;
        assert_eq!(Costume::of(&avatar(Role::Seeker, angel)), Costume::Santa);
        assert_eq!(
            Costume::of(&avatar(Role::Hider, angel)),
            Costume::Hider(angel)
        );
        for c in game::Costume::WARDROBE {
            let shaped = Costume::SHAPED.contains(&c);
            assert_eq!(shaped, c != game::Costume::Elf, "{c:?}");
        }
    }

    #[test]
    fn every_hider_costume_stands_on_the_ground_about_one_tall() {
        let moving = Pose {
            phase: 0.3,
            speed: 4.0,
            ..Pose::default()
        };
        for c in Costume::SHAPED {
            let (lo, hi) = span(&hider(c, PlayerId(1), Pose::default()));
            assert!(lo.abs() < 0.03, "{c:?} reaches down to {lo}");
            // The polar bear is small and on all fours.
            let tall = if c == game::Costume::PolarBear {
                0.5..0.8
            } else {
                0.9..1.1
            };
            assert!(tall.contains(&hi), "{c:?} is {hi} tall");
            let (lo, _) = span(&hider(c, PlayerId(1), moving));
            assert!(lo > -0.03, "{c:?} sinks to {lo} on the move");
        }
    }

    #[test]
    fn a_frozen_hider_is_tinted_icy_inside_a_shell() {
        let mut a = avatar(Role::Hider, game::Costume::Gingerbread);
        let warm = dress(&a, Vec3::ZERO, Pose::default());
        a.status = Status::Frozen;
        let cold = dress(&a, Vec3::ZERO, Pose::default());
        assert!(warm.veils.is_empty());
        assert!(!cold.veils.is_empty());
        let blue = |d: &Dressed| d.instances.iter().filter(|i| i.color[2] > 0.8).count();
        assert!(blue(&cold) > blue(&warm));
    }

    #[test]
    fn left_bank_drops_left_deer_and_leans_santa_left() {
        art::installed();
        let a = avatar(Role::Seeker, game::Costume::Angel);
        let d = dress_banked(
            &a,
            Vec3::Y,
            Pose {
                air: 1.,
                ..Pose::default()
            },
            -0.25,
        );
        assert!(d.figures[0].feet.y < d.figures[1].feet.y);
        let nose = d
            .instances
            .iter()
            .find(|i| i.color == [0.93, 0.33, 0.23])
            .unwrap();
        assert!(nose.model.w_axis.x > 0.2);
    }

    #[test]
    fn angel_wings_beat_until_frozen() {
        let mut a = avatar(Role::Hider, game::Costume::Angel);
        let feathers = |a: &AvatarView, clock| {
            dress(
                a,
                Vec3::ZERO,
                Pose {
                    air: 1.,
                    clock,
                    ..Pose::default()
                },
            )
            .instances
            .into_iter()
            .filter(|i| i.color == FEATHER)
            .map(|i| i.model)
            .collect::<Vec<_>>()
        };
        assert_ne!(feathers(&a, 0.1), feathers(&a, 0.3));
        a.status = Status::Frozen;
        let frozen = |clock| {
            dress(
                &a,
                Vec3::ZERO,
                Pose {
                    air: 1.,
                    clock,
                    ..Pose::default()
                },
            )
            .instances
            .into_iter()
            .map(|i| i.model)
            .collect::<Vec<_>>()
        };
        assert_eq!(frozen(0.1), frozen(0.3));
    }
}
