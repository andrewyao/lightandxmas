//! How the world's props and pads look. The game describes a prop as a
//! box, cylinder, cone, or ball with a material, which is all physics needs; here each is
//! drawn as that shape in its material, and each pad as a sprung plate
//! with a glowing rim.

use game::Prop;
use game::streets::sights::{self, ArchPiece};
use glam::{Mat4, Quat, Vec3};
use lightrender::{Instance, Material, Placed, PointLight, Shape};

fn shape(shape: Shape, at: Vec3, size: Vec3, yaw: f32, color: [f32; 3], m: Material) -> Instance {
    Instance::new(shape, at, size, yaw, color).with_material(m)
}

/// The room's lamps: the tree's lights, and the fire, found as the
/// tallest glowing cone: candle flames are short. In the streets, the
/// tree's lights reach farther, and each house's door is lit.
pub fn lights(world: &game::World) -> Vec<PointLight> {
    if world.setting != game::Setting::Indoors {
        let tree = PointLight {
            pos: Vec3::new(0.0, 14.0, 0.0),
            radius: 60.0,
            color: [1.0, 0.8, 0.52],
            intensity: 2.6,
        };
        let doors = world.houses.iter().map(|h| PointLight {
            pos: Vec3::new(h.door.x, 1.5, h.door.y),
            radius: 10.0,
            color: [1.0, 0.72, 0.4],
            intensity: 2.4,
        });
        return std::iter::once(tree)
            .chain(doors)
            .take(lightrender::MAX_LIGHTS)
            .collect();
    }
    let tree = PointLight {
        pos: Vec3::new(0.0, 10.0, 0.0),
        radius: 34.0,
        color: [1.0, 0.78, 0.5],
        intensity: 2.2,
    };
    let fire = world
        .props
        .iter()
        .filter(|p| p.shape == game::Shape::Cone && p.material == game::Material::Glow)
        .max_by(|a, b| a.size.y.total_cmp(&b.size.y))
        .map(|p| PointLight {
            pos: Vec3::new(p.center.x, p.center.y + 1.5, p.center.z),
            radius: 30.0,
            color: [1.0, 0.55, 0.22],
            intensity: 3.0,
        });
    // The window changes walls with the seed. Move the light inside the frame.
    let window = world
        .props
        .iter()
        .find(|p| p.is_night_window())
        .map(|p| PointLight {
            pos: Vec3::new(p.center.x * 0.94, p.center.y, p.center.z * 0.94),
            radius: 43.0,
            color: [0.38, 0.63, 1.0],
            intensity: 3.5,
        });
    let back = PointLight {
        pos: Vec3::new(-6.0, 19.0, -9.0),
        radius: 29.0,
        color: [0.42, 0.68, 1.0],
        intensity: 1.65,
    };
    [tree, back].into_iter().chain(fire).chain(window).collect()
}

/// Appends what `p` looks like to `out`, or to `models` if it is a model.
pub fn prop(p: &Prop, out: &mut Vec<Instance>, models: &mut Vec<Placed>) {
    let s = match p.shape {
        game::Shape::Box => Shape::Box,
        game::Shape::Cylinder => Shape::Cylinder,
        game::Shape::Cone => Shape::Cone,
        game::Shape::Rounded => Shape::Rounded,
        game::Shape::Blob => Shape::Blob,
        game::Shape::Prism => Shape::Prism,
        game::Shape::Sphere if p.is_tree_topper() => {
            let height = p.size.y * 2.8;
            models.push(Placed::new(
                art::Model::Star,
                Vec3::Y * (p.center.y - height * 0.45),
                p.yaw,
                Vec3::splat(height),
            ));
            return;
        }
        game::Shape::Sphere => Shape::Sphere,
        game::Shape::Shell => {
            let foot = Vec3::new(p.center.x, p.center.y - p.size.y / 2.0, p.center.z);
            models.push(Placed::new(
                art::Model::Shell,
                foot,
                p.yaw,
                Vec3::new(p.size.x, p.size.y, p.size.z),
            ));
            return;
        }
        game::Shape::BridgeArch => {
            arch(p, out);
            return;
        }
        game::Shape::Fir => {
            models.push(fir(p));
            return;
        }
    };
    let drawn = shape(
        s,
        Vec3::new(p.center.x, p.center.y, p.center.z),
        Vec3::new(p.size.x, p.size.y, p.size.z),
        p.yaw,
        p.color.map(|v| f32::from(v) / 255.0),
        crate::draw::material(p.material),
    );
    // A building's wall: windows, bulbs, and wreaths over plaster.
    out.push(match p.material {
        game::Material::Festive => drawn.with_surface(art::FESTIVE),
        game::Material::Waterfront => drawn.with_surface(art::WATERFRONT),
        _ => drawn,
    });
}

/// Straight steel beams between the joints of two parabolic ribs.
/// All beams share the bridge's local frame, including the diagonals.
fn arch(p: &Prop, out: &mut Vec<Instance>) {
    let foot = Vec3::new(p.center.x, p.center.y - p.size.y / 2.0, p.center.z);
    let turn = Quat::from_rotation_y(p.yaw);
    let steel = p.color.map(|v| f32::from(v) / 255.0);
    let v = |v: game::Vec3| Vec3::new(v.x, v.y, v.z);
    for piece in sights::arch(p.size) {
        out.push(match piece {
            ArchPiece::Beam { a, b, width } => {
                let (a, b) = (v(a), v(b));
                let d = b - a;
                // Run a little long, so the joints close.
                let size = Vec3::new(width, width, d.length() + p.size.y / 134.0 * 0.4);
                let rotation = turn * Quat::from_rotation_arc(Vec3::Z, d.normalize_or(Vec3::Z));
                let at = foot + turn * ((a + b) * 0.5);
                Instance {
                    model: Mat4::from_scale_rotation_translation(size, rotation, at),
                    ..shape(
                        Shape::Box,
                        Vec3::ZERO,
                        Vec3::ONE,
                        0.0,
                        steel,
                        Material::Metal,
                    )
                }
            }
            ArchPiece::Lamp { at, across } => shape(
                Shape::Sphere,
                foot + turn * v(at),
                Vec3::splat(across),
                0.0,
                [1.0, 0.73, 0.36],
                Material::Glow,
            ),
        });
    }
}

/// The grown fir standing in `p`'s size: its foot at the bottom, as tall
/// as the size and as wide as its boughs reach, its needles `p`'s colour.
fn fir(p: &Prop) -> Placed {
    let tree = art::Model::Fir;
    let foot = Vec3::new(p.center.x, p.center.y - p.size.y / 2.0, p.center.z);
    let (lo, hi) = tree.crown();
    let wide = (hi.x - lo.x).max(hi.z - lo.z).max(f32::EPSILON);
    let scale = Vec3::new(
        p.size.x / wide,
        p.size.y / tree.height().max(f32::EPSILON),
        p.size.z / wide,
    );
    let mut fir = Placed::new(tree, foot, 0.0, scale);
    fir.tint = p.color.map(|v| f32::from(v) / 255.0);
    fir
}

const PAD_BASE: [f32; 3] = [0.2, 0.21, 0.23];
const PAD_COIL: [f32; 3] = [0.55, 0.57, 0.6];
const PAD_TOP: [f32; 3] = [0.34, 0.36, 0.4];

/// A jump pad `radius` across at `at`: a steel plate sprung on a coil over
/// a heavy base, its rim and a target at its heart lit `glow`.
pub fn pad(at: Vec3, radius: f32, glow: [f32; 3], out: &mut Vec<Instance>) {
    let d = 2.0 * radius;
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.12,
        Vec3::new(d * 0.98, 0.04, d * 0.98),
        0.0,
        PAD_TOP,
        Material::Metal,
    ));
    out.push(shape(
        Shape::Ring,
        at + Vec3::Y * 0.135,
        Vec3::new(d, 0.9, d),
        0.0,
        glow,
        Material::Glow,
    ));
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.142,
        Vec3::new(d * 0.32, 0.01, d * 0.32),
        0.0,
        glow,
        Material::Glow,
    ));
    out.push(shape(
        Shape::Cylinder,
        at + Vec3::Y * 0.025,
        Vec3::new(d * 1.04, 0.05, d * 1.04),
        0.0,
        PAD_BASE,
        Material::Metal,
    ));
    for k in 0..2 {
        out.push(shape(
            Shape::Ring,
            at + Vec3::Y * (0.055 + 0.025 * k as f32),
            Vec3::new(d * 0.7, 0.35, d * 0.7),
            0.0,
            PAD_COIL,
            Material::Metal,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(i: &Instance) -> Vec3 {
        i.model.transform_point3(Vec3::ZERO)
    }

    #[test]
    fn the_lobby_has_one_topper_and_a_window_light_inside_the_wall() {
        art::installed();
        for seed in [1, 11, 42] {
            let room = game::World::generate(seed);
            let lights = lights(&room);
            assert_eq!(lights.len(), lightrender::MAX_LIGHTS);
            let pane = room.props.iter().find(|p| p.is_night_window()).unwrap();
            let pos = Vec3::new(pane.center.x, pane.center.y, pane.center.z);
            assert!(
                lights
                    .iter()
                    .any(|l| l.pos.distance(pos) < 5.0 && l.pos.length() < pos.length())
            );
            let (mut parts, mut models) = (Vec::new(), Vec::new());
            for p in &room.props {
                prop(p, &mut parts, &mut models);
            }
            assert_eq!(
                models
                    .iter()
                    .filter(|m| m.model == art::Model::Star.into())
                    .count(),
                1
            );
        }
    }

    #[test]
    fn a_prop_is_its_shape_in_its_material() {
        let leg = Prop {
            shape: game::Shape::Cylinder,
            center: game::Vec3::new(1.0, 0.9, -2.0),
            size: game::Vec3::new(0.6, 1.8, 0.6),
            color: [150, 100, 62],
            material: game::Material::Wood,
            yaw: 0.0,
        };
        let (mut out, mut models) = (Vec::new(), Vec::new());
        prop(&leg, &mut out, &mut models);
        assert_eq!((out.len(), models.len()), (1, 0));
        assert_eq!(
            (out[0].shape, out[0].material),
            (Shape::Cylinder, Material::Wood)
        );
        assert!(centre(&out[0]).abs_diff_eq(Vec3::new(1.0, 0.9, -2.0), 1e-5));
    }

    /// The tree is the grown fir, its foot on the floor and its tip at
    /// the top of its size, not a shape.
    #[test]
    fn the_fir_is_the_grown_tree_filling_its_size() {
        art::installed();
        let tree = Prop {
            shape: game::Shape::Fir,
            center: game::Vec3::new(0.0, 15.0, 0.0),
            size: game::Vec3::new(16.0, 30.0, 16.0),
            color: [30, 92, 52],
            material: game::Material::Foliage,
            yaw: 0.0,
        };
        let (mut out, mut models) = (Vec::new(), Vec::new());
        prop(&tree, &mut out, &mut models);
        assert!(out.is_empty());
        let [fir] = models.as_slice() else {
            panic!("one model, not {}", models.len());
        };
        assert_eq!(fir.model, art::Model::Fir.into());
        assert!(fir.at.abs_diff_eq(Vec3::ZERO, 1e-5), "{}", fir.at);
        let tall = fir.scale.y * art::Model::Fir.height();
        assert!((tall - 30.0).abs() < 1e-3, "{tall}");
        let (lo, hi) = art::Model::Fir.crown();
        let wide = (hi.x - lo.x) * fir.scale.x;
        assert!((wide - 16.0).abs() < 1e-3, "{wide}");
    }

    #[test]
    fn a_pad_sits_on_its_surface_with_a_glowing_rim_and_heart() {
        let mut out = Vec::new();
        pad(Vec3::new(3.0, 1.5, -2.0), 0.7, [0.2, 0.9, 1.0], &mut out);
        let glows: Vec<&Instance> = out
            .iter()
            .filter(|i| i.material == Material::Glow)
            .collect();
        assert_eq!(glows.len(), 2, "rim and heart");
        for i in &out {
            let c = centre(i);
            assert!(
                Vec3::new(c.x - 3.0, 0.0, c.z + 2.0).length() < 1e-5,
                "{c} centred"
            );
            assert!(c.y >= 1.5 && c.y < 1.7, "{c} on the surface");
        }
    }
}
