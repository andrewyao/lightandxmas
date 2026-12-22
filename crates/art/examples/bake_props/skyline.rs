//! The Sydney skyline, in map metres. Use each surveyed wall as one
//! face, even where the game approximates it with many collision strips.

use game::Vec2;
use game::streets::{Building, Streets, in_sydney_model};
use glam::Vec3;
use lightrender::Material;

use super::{LAYER, Layers, Model, Result, Rgba, Vertex, snorm};

#[derive(Clone, Copy, PartialEq)]
enum Finish {
    Blue,
    Aqua,
    Limestone,
    Bronze,
    Ribs,
    Balcony,
    Braced,
    Gold,
    Pearl,
    Roof,
}

// A repeating curtain wall, 16 bays by 16 storeys.
fn paint(finish: Finish) -> Rgba {
    use Finish::*;
    let (frame, glass, jamb, sill) = match finish {
        Blue => ([150, 187, 208], [54, 85, 117], 0.05, 0.12),
        Aqua => ([176, 210, 210], [70, 123, 146], 0.05, 0.065),
        Limestone => ([240, 218, 181], [59, 72, 88], 0.19, 0.15),
        Bronze => ([226, 176, 118], [110, 93, 86], 0.12, 0.11),
        Ribs => ([216, 213, 201], [60, 81, 101], 0.14, 0.04),
        Balcony => ([247, 237, 211], [42, 58, 78], 0.04, 0.17),
        Braced => ([163, 185, 200], [22, 49, 90], 0.018, 0.1),
        Pearl => ([239, 225, 205], [90, 118, 143], 0.08, 0.11),
        Gold => ([255, 182, 55], [135, 79, 41], 0.05, 0.28),
        Roof => ([157, 161, 165], [182, 183, 177], 0.035, 0.035),
    };
    let mut pixels = Vec::with_capacity((LAYER * LAYER * 4) as usize);
    for y in 0..LAYER {
        for x in 0..LAYER {
            let u = (x as f32 + 0.5) / LAYER as f32;
            let v = (y as f32 + 0.5) / LAYER as f32;
            let col = u * 16.0;
            let row = v * 16.0;
            let dx = 0.5 - (col.fract() - 0.5).abs();
            let dy = 0.5 - (row.fract() - 0.5).abs();
            let bay = col as u32;
            let floor = row as u32;
            // Adjacent panes share reflected patches of sky, blinds and lights.
            let key = (floor * 16 + bay + 117 * finish as u32).wrapping_mul(0x9e3779b9);
            let room = (key ^ (key >> 16)).wrapping_mul(0x85ebca6b) % 97;
            let (colour, light) = if dx < jamb || dy < sill {
                (
                    frame,
                    if row.fract() < sill * 0.48 || col.fract() < jamb * 0.45 {
                        0.75
                    } else {
                        1.0
                    },
                )
            } else if finish == Roof {
                (glass, 1.0)
            } else if room < 4 && finish != Gold {
                ([255, 211, 151], 0.82)
            } else {
                let reflection = (bay * 31 % 11) as f32 * 0.025 + (room % 8) as f32 * 0.035;
                let shade = if row.fract() > 0.85 - sill { 0.66 } else { 1.0 };
                (glass, (0.78 + reflection) * shade)
            };
            pixels.extend(colour.map(|c| (c as f32 * light) as u8));
            pixels.push(255);
        }
    }
    Rgba {
        width: LAYER,
        height: LAYER,
        pixels,
    }
}

fn quad(out: &mut Model, layer: u8, normal: Vec3, points: [(Vec3, [f32; 2], u8); 4]) -> Result<()> {
    u16::try_from(out.vertices.len() + 3)?;
    let base = out.vertices.len() as u16;
    for (p, uv, shade) in points {
        out.vertices.push(Vertex {
            position: p.to_array(),
            normal: snorm(normal),
            uv,
            layer,
            shade,
            material: Material::Plain,
        });
    }
    out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
    Ok(())
}

fn edges(ps: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    ps.iter().copied().zip(ps.iter().copied().cycle().skip(1))
}

// Split a concave roof at each change in the outline. Between consecutive
// z values each pair of crossing edges encloses one trapezoid.
fn roof(out: &mut Model, layer: u8, ps: &[Vec2], top: impl Fn(Vec2) -> f32) -> Result<()> {
    let mut rows: Vec<_> = ps.iter().map(|p| p.y).collect();
    rows.sort_by(f32::total_cmp);
    rows.dedup();
    let mut spans = Vec::new();
    for pair in rows.windows(2) {
        let (z0, z1) = (pair[0], pair[1]);
        spans.clear();
        for (a, b) in edges(ps) {
            if (a.y > z0) != (b.y > z0) {
                let x = |z| a.x + (b.x - a.x) * ((z - a.y) / (b.y - a.y));
                spans.push([x(z0), x(z1)]);
            }
        }
        spans.sort_by(|a, b| (a[0] + a[1]).total_cmp(&(b[0] + b[1])));
        for span in spans.as_chunks::<2>().0 {
            let [[a, b], [c, d]] = [span[0], span[1]];
            quad(
                out,
                layer,
                Vec3::Y,
                [(a, z0), (b, z1), (d, z1), (c, z0)].map(|(x, z)| {
                    (
                        Vec3::new(x, top(Vec2::new(x, z)), z),
                        [x / 80.0, z / 80.0],
                        255,
                    )
                }),
            )?;
        }
    }
    Ok(())
}

fn tower(out: &mut Model, first: u8, b: &Building) -> Result<()> {
    use Finish::*;
    let ps = &b.outline;
    let centre = ps.iter().fold(Vec2::ZERO, |sum, &p| sum + p) * (1.0 / ps.len() as f32);
    let near = |x, y| centre.distance(Vec2::new(x, y)) < 24.0;
    let h = b.height;
    let seed = (centre.x * 17.0 + centre.y * 43.0).abs() as usize;
    let finish = if near(-125.0, 226.0) && h == 263.0 {
        Braced // Salesforce Tower
    } else if near(59.0, 1107.0) && h == 270.0 {
        Gold // Sydney Tower's observation deck
    } else if near(153.0, 361.0) && h == 227.0 {
        Limestone // Governor Phillip Tower
    } else if near(-155.0, 163.0) || near(-333.0, 138.0) {
        Pearl
    } else if near(-296.0, 177.0) || near(-238.0, 162.0) || near(144.0, 238.0) {
        Balcony
    } else if near(-33.0, 168.0) || near(220.0, 437.0) {
        Aqua
    } else if h > 100.0 {
        [Blue, Pearl, Ribs, Bronze, Balcony, Limestone][seed % 6]
    } else {
        [Limestone, Bronze, Ribs, Balcony, Blue][seed % 5]
    };
    let slope = if near(220.0, 437.0) && h == 160.0 {
        0.48
    } else if near(153.0, 361.0) && h == 227.0 {
        0.39
    } else {
        0.0
    };
    let east = ps.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    let top = |p: Vec2| h - (east - p.x) * slope;
    let area: f32 = edges(ps).map(|(a, b)| a.x * b.y - a.y * b.x).sum();
    let base = b.base();
    // Recessed mechanical penthouse and stone coping break up the rim.
    let cap = if h > 85.0 && base == 0.0 && slope == 0.0 && finish != Braced && !near(59.0, 1107.0)
    {
        4.0 + (seed % 6) as f32
    } else {
        0.0
    };
    let rim = |p: Vec2| p.lerp(centre, 0.19);
    let wall = |p: Vec2| top(p) - cap;
    for (a, b) in edges(ps) {
        let d = b - a;
        let normal = Vec3::new(d.y, 0.0, -d.x).normalize_or_zero() * area.signum();
        let braced = finish == Braced && d.length() > 24.0;
        let width = (d.length() / 2.25).round().max(1.0) / 16.0;
        let rows = if finish == Braced {
            55.0 / 16.0
        } else {
            ((h - base - cap) / 3.6).round().max(1.0) / 16.0
        };
        let edge = |p: Vec2, u, y| {
            let v = (y - base) / (h - base - cap);
            (
                Vec3::new(p.x, y, p.y),
                [u, rows * v],
                (165.0 + 90.0 * v) as u8,
            )
        };
        quad(
            out,
            first + finish as u8,
            normal,
            [
                edge(a, 0.0, base),
                edge(a, 0.0, wall(a)),
                edge(b, width, wall(b)),
                edge(b, width, base),
            ],
        )?;
        if braced {
            // Raised steel strips on Salesforce Tower's two wide faces.
            let point = |u: f32, y: f32| {
                let p = a.lerp(b, u);
                (Vec3::new(p.x, y, p.y) + normal * 0.25, [0.001, 0.5], 255)
            };
            for (lo, hi) in [(0.0, 0.0), (0.97, 0.97), (0.10, 0.82), (0.72, 0.58)] {
                quad(
                    out,
                    first + Balcony as u8,
                    normal,
                    [
                        point(lo, base),
                        point(hi, h),
                        point(hi + 0.03, h),
                        point(lo + 0.03, base),
                    ],
                )?;
            }
        }
        if cap > 0.0 {
            let slab = |p: Vec2, y| (Vec3::new(p.x, y, p.y), [p.x / 80.0, p.y / 80.0], 255);
            quad(
                out,
                first + Roof as u8,
                Vec3::Y,
                [
                    slab(a, h - cap),
                    slab(rim(a), h - cap),
                    slab(rim(b), h - cap),
                    slab(b, h - cap),
                ],
            )?;
            quad(
                out,
                first + Ribs as u8,
                normal,
                [
                    edge(rim(a), 0.0, h - cap),
                    edge(rim(a), 0.0, h),
                    edge(rim(b), width, h),
                    edge(rim(b), width, h - cap),
                ],
            )?;
        }
    }
    if cap > 0.0 {
        let inner: Vec<_> = ps.iter().copied().map(rim).collect();
        roof(out, first + Roof as u8, &inner, top)
    } else {
        roof(out, first + Roof as u8, ps, top)
    }
}

pub(super) fn build(out: &mut Model, layers: &mut Layers, streets: &Streets) -> Result<()> {
    use Finish::*;
    let first = u8::try_from(layers.images.len())?;
    for finish in [
        Blue, Aqua, Limestone, Bronze, Ribs, Balcony, Braced, Gold, Pearl, Roof,
    ] {
        layers.images.push(paint(finish));
    }
    for b in streets.buildings.iter().filter(|b| in_sydney_model(b)) {
        tower(out, first, b)?;
    }
    Ok(())
}
