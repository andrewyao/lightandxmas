//! How the world's props and pads look. The game describes a prop as a
//! box, cylinder, cone, or ball with a material, which is all physics needs; here each is
//! drawn as that shape in its material, and each pad as a sprung plate
//! with a glowing rim.

use game::Prop;
use glam::Vec3;
use lightrender::{Instance, Material, PointLight, Shape};

fn shape(shape: Shape, at: Vec3, size: Vec3, yaw: f32, color: [f32; 3], m: Material) -> Instance {
    Instance::new(shape, at, size, yaw, color).with_material(m)
}

/// The room's lamps: the tree's lights, and the fire, found as the
/// tallest glowing cone: candle flames are short.
pub fn lights(world: &game::World) -> Vec<PointLight> {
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
    std::iter::once(tree).chain(fire).collect()
}

/// Appends what `p` looks like to `out`.
pub fn prop(p: &Prop, out: &mut Vec<Instance>) {
    let s = match p.shape {
        game::Shape::Box => Shape::Box,
        game::Shape::Cylinder => Shape::Cylinder,
        game::Shape::Cone => Shape::Cone,
        game::Shape::Sphere => Shape::Sphere,
    };
    out.push(shape(
        s,
        Vec3::new(p.center.x, p.center.y, p.center.z),
        Vec3::new(p.size.x, p.size.y, p.size.z),
        0.0,
        p.color.map(|v| f32::from(v) / 255.0),
        crate::draw::material(p.material),
    ));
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
    fn a_prop_is_its_shape_in_its_material() {
        let leg = Prop {
            shape: game::Shape::Cylinder,
            center: game::Vec3::new(1.0, 0.9, -2.0),
            size: game::Vec3::new(0.6, 1.8, 0.6),
            color: [150, 100, 62],
            material: game::Material::Wood,
        };
        let mut out = Vec::new();
        prop(&leg, &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(
            (out[0].shape, out[0].material),
            (Shape::Cylinder, Material::Wood)
        );
        assert!(centre(&out[0]).abs_diff_eq(Vec3::new(1.0, 0.9, -2.0), 1e-5));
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
