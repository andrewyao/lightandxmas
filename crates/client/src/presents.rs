//! The glowing gifts as drawn: a bright wrapped box with a ribbon and bow
//! on a pulsing halo where it lies, a gold ring filling round it as a
//! hider picks it up, bobbing over its carrier's head, and bursting open
//! at a Gingerbread House's door while it unwraps.

use std::f32::consts::{PI, TAU};

use game::rules::{TICK_HZ, UNWRAP_SECS};
use game::{AvatarView, Gift, GiftState, Tick, World};
use glam::{Mat4, Quat, Vec3};
use lightrender::scene::placed;
use lightrender::{Instance, Material, Shape, Wedge};

/// A glowing gift's side.
pub const SIZE: f32 = 0.55;
/// Its wrapping, by id.
const WRAPS: [[f32; 3]; 5] = [
    [1.0, 0.22, 0.3],
    [0.25, 0.95, 0.45],
    [0.3, 0.6, 1.0],
    [1.0, 0.8, 0.2],
    [0.85, 0.4, 1.0],
];
const RIBBON: [f32; 3] = [1.0, 0.92, 0.6];
const HALO: [f32; 3] = [1.0, 0.85, 0.4];
/// How high over its carrier's feet a carried gift rides.
const OVERHEAD: f32 = 1.25;

/// Everything the round's `gifts` add to the scene at server `tick`,
/// `now_ms` into the session for the glow's pulse.
pub fn dress(
    world: &World,
    gifts: &[Gift],
    tick: Tick,
    avatars: &[AvatarView],
    now_ms: f64,
    instances: &mut Vec<Instance>,
    wedges: &mut Vec<Wedge>,
) {
    let pulse = (0.5 + 0.5 * (now_ms / 1000.0 * TAU as f64 * 0.8).sin()) as f32;
    for g in gifts {
        let wrap = WRAPS[usize::from(g.id.0) % WRAPS.len()];
        match g.state {
            GiftState::Loose { at, picker } => {
                let foot = Vec3::new(at.x, at.y, at.z);
                let spin = (now_ms / 1000.0 * 0.6) as f32 + f32::from(g.id.0);
                let bob = 0.05 * pulse;
                let place =
                    Mat4::from_translation(foot + Vec3::Y * bob) * Mat4::from_rotation_y(spin);
                instances.extend(placed(place, gift(wrap, 0.0)));
                wedges.push(Wedge {
                    center: foot + Vec3::Y * 0.03,
                    yaw: 0.0,
                    half_angle: PI,
                    radius: 0.7 + 0.25 * pulse,
                    color: [HALO[0], HALO[1], HALO[2], 0.25 + 0.2 * pulse],
                });
                if let Some(p) = picker {
                    let whole = p.since.until(p.done).max(1) as f32;
                    let part = (p.since.until(tick) as f32 / whole).min(1.0);
                    wedges.push(Wedge {
                        center: foot + Vec3::Y * 0.05,
                        yaw: 0.0,
                        half_angle: PI * part,
                        radius: 1.0,
                        color: [1.0, 0.95, 0.5, 0.6],
                    });
                }
            }
            GiftState::Carried { by } => {
                let Some(a) = avatars.iter().find(|a| a.id == by) else {
                    continue;
                };
                let feet = Vec3::new(a.body.pos.x, a.body.y, a.body.pos.y);
                let bob = 0.06 * pulse;
                let place = Mat4::from_translation(feet + Vec3::Y * (OVERHEAD + bob))
                    * Mat4::from_rotation_y(a.body.yaw)
                    * Mat4::from_scale(Vec3::splat(0.8));
                instances.extend(placed(place, gift(wrap, 0.0)));
            }
            GiftState::Unwrapping { house, until } => {
                let Some(h) = world.houses.get(usize::from(house)) else {
                    continue;
                };
                let whole = (UNWRAP_SECS * TICK_HZ) as f32;
                let left = tick.until(until) as f32;
                let t = (1.0 - left / whole).clamp(0.0, 1.0);
                let foot = Vec3::new(h.door.x, 0.0, h.door.y);
                unwrapping(foot, wrap, t, now_ms, instances, wedges);
            }
        }
    }
}

/// A gift about its foot facing +Z, its lid `open` of the way off.
fn gift(wrap: [f32; 3], open: f32) -> Vec<Instance> {
    let s = SIZE;
    let glow = |i: Instance| i.with_material(Material::Glow);
    let lid = Vec3::Y * (s * 0.92 + open * s * 1.4);
    let tilt = Quat::from_rotation_x(-open * 1.2);
    let lid_at = |v: Vec3| lid + tilt * v;
    let mut out = vec![
        glow(Instance::new(
            Shape::Rounded,
            Vec3::Y * (s * 0.42),
            Vec3::new(s, s * 0.84, s),
            0.0,
            wrap,
        )),
        Instance::new(
            Shape::Box,
            Vec3::Y * (s * 0.42),
            Vec3::new(s * 1.02, s * 0.84, s * 0.18),
            0.0,
            RIBBON,
        ),
        Instance::new(
            Shape::Box,
            Vec3::Y * (s * 0.42),
            Vec3::new(s * 0.18, s * 0.84, s * 1.02),
            0.0,
            RIBBON,
        ),
    ];
    let lid_box = Instance {
        model: Mat4::from_scale_rotation_translation(
            Vec3::new(s * 1.08, s * 0.18, s * 1.08),
            tilt,
            lid_at(Vec3::ZERO),
        ),
        ..glow(Instance::new(
            Shape::Rounded,
            Vec3::ZERO,
            Vec3::ONE,
            0.0,
            wrap,
        ))
    };
    out.push(lid_box);
    for k in [-1.0f32, 1.0] {
        let loop_at = lid_at(Vec3::new(0.1 * s * k, 0.16 * s, 0.0));
        out.push(Instance {
            model: Mat4::from_scale_rotation_translation(
                Vec3::new(s * 0.3, s * 0.2, s * 0.12),
                tilt * Quat::from_rotation_z(0.5 * k),
                loop_at,
            ),
            ..Instance::new(Shape::Sphere, Vec3::ZERO, Vec3::ONE, 0.0, RIBBON)
        });
    }
    out
}

/// A gift `t` of the way through unwrapping at a door's `foot`: it grows
/// and shakes, the lid flies off, and sparks spiral up out of it.
fn unwrapping(
    foot: Vec3,
    wrap: [f32; 3],
    t: f32,
    now_ms: f64,
    instances: &mut Vec<Instance>,
    wedges: &mut Vec<Wedge>,
) {
    let grow = 1.0 + 0.8 * t;
    let shake = 0.15 * t * ((now_ms / 1000.0 * 30.0) as f32).sin();
    let open = ((t - 0.6) / 0.4).clamp(0.0, 1.0);
    let place = Mat4::from_translation(foot)
        * Mat4::from_rotation_z(shake)
        * Mat4::from_scale(Vec3::splat(grow));
    instances.extend(placed(place, gift(wrap, open)));
    let spin = (now_ms / 1000.0) as f32 * 3.0;
    for k in 0..8 {
        let a = spin + k as f32 / 8.0 * TAU;
        let r = 0.4 + 0.6 * t;
        let up = (k as f32 * 0.3 + t * 2.5) % 2.5;
        let at = foot + Vec3::new(a.cos() * r, 0.3 + up, a.sin() * r);
        let c = WRAPS[k % WRAPS.len()];
        instances.push(
            Instance::new(Shape::Sphere, at, Vec3::splat(0.08 + 0.06 * t), 0.0, c)
                .with_material(Material::Glow),
        );
    }
    wedges.push(Wedge {
        center: foot + Vec3::Y * 0.04,
        yaw: 0.0,
        half_angle: PI,
        radius: 1.0 + 0.8 * t,
        color: [HALO[0], HALO[1], HALO[2], 0.3 + 0.3 * t],
    });
}

#[cfg(test)]
mod tests {
    use game::{Body, Control, GiftId, Picker, PlayerId, Role, Status, Vec2, Vec3 as GVec3};

    use super::*;

    fn hider(id: u32, x: f32) -> AvatarView {
        AvatarView {
            id: PlayerId(id),
            body: Body {
                pos: Vec2::new(x, 0.0),
                ..Body::default()
            },
            role: Role::Hider,
            status: Status::Active,
            control: Control::Human,
            costume: game::Costume::Gingerbread,
        }
    }

    fn drawn(
        world: &World,
        gifts: &[Gift],
        tick: u32,
        avatars: &[AvatarView],
    ) -> (Vec<Instance>, Vec<Wedge>) {
        let (mut i, mut w) = (Vec::new(), Vec::new());
        dress(world, gifts, Tick(tick), avatars, 0.0, &mut i, &mut w);
        (i, w)
    }

    fn top(i: &[Instance]) -> f32 {
        i.iter()
            .map(|i| i.model.transform_point3(Vec3::ZERO).y)
            .fold(f32::MIN, f32::max)
    }

    #[test]
    fn a_loose_gift_glows_on_a_halo_and_a_pickup_fills_a_ring_round_it() {
        let world = World::open();
        let loose = |picker| Gift {
            id: GiftId(1),
            state: GiftState::Loose {
                at: GVec3::new(2.0, 0.0, 3.0),
                picker,
            },
        };
        let (parts, halo) = drawn(&world, &[loose(None)], 10, &[]);
        assert!(parts.iter().any(|i| i.material == Material::Glow));
        assert!(top(&parts) < SIZE * 1.3, "on the floor");
        assert_eq!(halo.len(), 1);
        let picker = Picker {
            by: PlayerId(1),
            since: Tick(0),
            done: Tick(40),
        };
        let (_, rings) = drawn(&world, &[loose(Some(picker))], 10, &[]);
        assert_eq!(rings.len(), 2);
        assert!(
            (rings[1].half_angle - PI / 4.0).abs() < 1e-4,
            "a quarter done"
        );
    }

    #[test]
    fn a_carried_gift_rides_over_its_carriers_head_and_an_unwrapping_one_sits_at_the_door() {
        let mut world = World::open();
        world.houses.push(game::House {
            center: Vec2::new(10.0, 10.0),
            door: Vec2::new(10.0, 6.0),
            facing: PI,
        });
        let carried = Gift {
            id: GiftId(0),
            state: GiftState::Carried { by: PlayerId(4) },
        };
        let (parts, _) = drawn(&world, &[carried], 0, &[hider(4, 5.0)]);
        assert!(top(&parts) > OVERHEAD, "over the head");
        let x = parts[0].model.transform_point3(Vec3::ZERO).x;
        assert!((x - 5.0).abs() < 0.3, "over its carrier: {x}");
        let (none, _) = drawn(&world, &[carried], 0, &[]);
        assert!(none.is_empty(), "a carrier out of view takes it along");

        let unwrapping = Gift {
            id: GiftId(0),
            state: GiftState::Unwrapping {
                house: 0,
                until: Tick(100),
            },
        };
        let (parts, _) = drawn(&world, &[unwrapping], 50, &[]);
        let at = parts[0].model.transform_point3(Vec3::ZERO);
        assert!(Vec2::new(at.x, at.z).distance(Vec2::new(10.0, 6.0)) < 1.0);
        let (late, _) = drawn(&world, &[unwrapping], 99, &[]);
        assert!(top(&late) > top(&parts), "the lid flies off");
    }
}
