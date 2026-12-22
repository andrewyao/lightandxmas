//! Sydney Harbour, from the same OpenStreetMap snapshot as the streets.
//! Baking the ground lets even the garden paths show from the air without
//! spending a prop (and a shadow caster) on every bend in the road.

use game::streets::{Class, Ground, Streets, baked};
use game::{Landmark, Vec2};
use glam::Vec3;
use lightrender::Material;

use super::{LAYER, Layers, Model, Result, Rgba, Vertex, snorm};

// Metres across the snapshot. Each texture has a gutter so bilinear
// sampling and the first few mip levels agree at tile boundaries.
const SPAN: f32 = 2800.0;
const TILES: i32 = 3;
const GUTTER: i32 = 8;
const SIDE: i32 = LAYER as i32 - GUTTER * 2;
// Draw at twice the resolution so narrow paths retain partial coverage.
const SS: i32 = 2;
const N: i32 = SIDE * TILES * SS;
const SCALE: f32 = N as f32 / SPAN;
type Colour = [u8; 4];

struct Map(Vec<Colour>);

fn pixel(p: Vec2) -> Vec2 {
    p * SCALE + Vec2::new(N as f32, N as f32) * 0.5
}

impl Map {
    fn fill(&mut self, ring: &[Vec2], colour: Colour) {
        let points: Vec<_> = ring.iter().copied().map(pixel).collect();
        let rows = points.iter().map(|p| p.y.round() as i32);
        let mut xs = Vec::new();
        for y in rows.clone().min().unwrap_or(0).max(0)..rows.max().unwrap_or(0).min(N) {
            let at = y as f32 + 0.5;
            xs.clear();
            for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
                if (a.y > at) != (b.y > at) {
                    let x = a.x + (at - a.y) / (b.y - a.y) * (b.x - a.x);
                    xs.push((x.round() as i32).clamp(0, N));
                }
            }
            xs.sort_unstable();
            for pair in xs.as_chunks::<2>().0 {
                self.0[(y * N + pair[0]) as usize..(y * N + pair[1]) as usize].fill(colour);
            }
        }
    }

    fn stroke(&mut self, a: Vec2, b: Vec2, width: f32, colour: Colour) {
        let (a, b) = (pixel(a), pixel(b));
        let ab = b - a;
        let len2 = ab.dot(ab).max(0.001);
        let r = width * SCALE * 0.5;
        let span = |a: f32, b: f32| {
            ((a.min(b) - r).floor() as i32).max(0)..((a.max(b) + r).ceil() as i32).min(N)
        };
        for y in span(a.y, b.y) {
            for x in span(a.x, b.x) {
                let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - a;
                let d = p - ab * (p.dot(ab) / len2).clamp(0.0, 1.0);
                if d.dot(d) <= r * r {
                    self.0[(y * N + x) as usize] = colour;
                }
            }
        }
    }

    fn tile(&self, x: i32, y: i32) -> Rgba {
        let size = LAYER * SS as u32;
        let mut pixels = Vec::with_capacity((size * size * 4) as usize);
        let at = |tile: i32, offset: i32| ((tile * SIDE - GUTTER) * SS + offset).clamp(0, N - 1);
        for v in 0..size as i32 {
            for u in 0..size as i32 {
                pixels.extend(self.0[(at(y, v) * N + at(x, u)) as usize]);
            }
        }
        super::resample(
            &Rgba {
                width: size,
                height: size,
                pixels,
            },
            LAYER,
        )
    }
}

pub(super) fn land(layers: &mut Layers) -> Result<Model> {
    let streets = Streets::decode(baked(Landmark::Sydney)).map_err(|_| "bad Sydney map")?;
    let mut map = Map(vec![[145, 151, 155, 255]; (N * N) as usize]);
    for area in &streets.areas {
        let colour = match area.kind {
            Ground::Park => [78, 135, 109, 255],
            Ground::Plaza => [211, 191, 158, 255],
            Ground::Parking => [122, 127, 131, 255],
            Ground::Water => continue,
        };
        map.fill(&area.outline, colour);
    }
    // Larger lawns around clusters of trees in the Botanic Garden, where
    // the snapshot records individual plantings rather than park polygons.
    for &tree in &streets.trees {
        if tree.x > 390.0 && tree.y < 480.0 {
            map.stroke(tree, tree, 96.0, [88, 144, 107, 255]);
        }
    }
    // Garden walks, sandstone kerbs, then the carriageways over them.
    for kerb in [true, false] {
        for road in &streets.roads {
            let width = match road.class {
                Class::Major => 14.0,
                Class::Minor => 9.0,
                Class::Lane => 5.0,
                Class::Path if kerb => 3.0,
                Class::Path => continue,
            };
            let (w, c) = if road.class == Class::Path {
                (width, [199, 182, 153, 255])
            } else if kerb {
                (width + 4.0, [189, 180, 161, 255])
            } else {
                (width, [72, 81, 94, 255])
            };
            for pair in road.line.windows(2) {
                map.stroke(pair[0], pair[1], w, c);
            }
        }
    }
    for road in streets.roads.iter().filter(|r| r.class == Class::Major) {
        for pair in road.line.windows(2) {
            map.stroke(pair[0], pair[1], 0.75, [219, 194, 141, 255]);
        }
    }
    for &tree in &streets.trees {
        map.stroke(tree, tree, 13.0, [55, 96, 80, 255]);
    }
    // Cut the water last, including underneath the elevated bridge.
    for area in streets.areas.iter().filter(|a| a.kind == Ground::Water) {
        map.fill(&area.outline, [89, 125, 125, 0]);
    }
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    for y in 0..TILES {
        for x in 0..TILES {
            let layer = u8::try_from(layers.images.len())?;
            layers.images.push(map.tile(x, y));
            let base = u16::try_from(out.vertices.len())?;
            for (u, v) in [(0, 0), (0, 1), (1, 1), (1, 0)] {
                let pos = |i: i32| (i as f32 / TILES as f32 - 0.5) * SPAN;
                let uv = |i| (GUTTER + i * SIDE) as f32 / LAYER as f32;
                out.vertices.push(Vertex {
                    position: [pos(x + u), 0.0, pos(y + v)],
                    normal: snorm(Vec3::Y),
                    uv: [uv(u), uv(v)],
                    layer,
                    shade: 255,
                    material: Material::Concrete,
                });
            }
            out.indices.extend([0, 1, 2, 0, 2, 3].map(|i| base + i));
        }
    }
    super::skyline::build(&mut out, layers, &streets)?;
    Ok(out)
}

// A vault fans out from a narrow heel to a projecting lip. The opposite
// face is a raked curtain of bronze-framed glass under the same arch.
pub(super) fn shell(layers: &mut Layers) -> Result<Model> {
    let layer = layers.painted("shell", || {
        let mut pixels = Vec::new();
        for y in 0..LAYER {
            for x in 0..LAYER {
                let colour = if y >= LAYER / 2 {
                    if x % 32 < 4 || y % 64 < 3 {
                        [165, 121, 71, 255]
                    } else {
                        [39, 71, 88, 255]
                    }
                } else if y >= LAYER / 2 - 12 || x % 64 < 3 {
                    [255, 255, 250, 255]
                } else if (x + y) % 16 < 2 || (x + LAYER - y) % 16 < 2 {
                    [211, 207, 188, 255]
                } else {
                    [251, 247, 230, 255]
                };
                pixels.extend(colour);
            }
        }
        Rgba {
            width: LAYER,
            height: LAYER,
            pixels,
        }
    })?;
    let mut out = Model {
        vertices: Vec::new(),
        indices: Vec::new(),
    };
    const STEPS: u16 = 24;
    for glass in [false, true] {
        let surface = |u: f32, t: f32| {
            let arch = (1.0 - u * u).max(0.0);
            let lip = Vec3::new(u * 0.5, arch, 0.5 - 0.38 * u * u);
            if glass {
                return Vec3::new(u * 0.5, 0.0, 0.11).lerp(lip, t);
            }
            let angle = t * std::f32::consts::FRAC_PI_2;
            Vec3::new(
                lip.x * (0.1 + 0.9 * angle.sin()),
                arch * angle.sin(),
                -0.5 + (lip.z + 0.5) * (1.0 - angle.cos()),
            )
        };
        let base = u16::try_from(out.vertices.len())?;
        for row in 0..=STEPS {
            for col in 0..=STEPS {
                let t = f32::from(row) / f32::from(STEPS);
                let u = 2.0 * f32::from(col) / f32::from(STEPS) - 1.0;
                let p = surface(u, t);
                let du = p - surface(u - 0.001, t);
                let dt = p - surface(u, t - 0.001);
                let n = if glass { du.cross(dt) } else { dt.cross(du) };
                out.vertices.push(Vertex {
                    position: p.to_array(),
                    normal: snorm(n.normalize_or(Vec3::Y)),
                    uv: [
                        0.5 + 0.49 * u,
                        if glass {
                            0.51 + 0.48 * t
                        } else {
                            0.01 + 0.485 * t
                        },
                    ],
                    layer,
                    shade: 255,
                    material: Material::Plain,
                });
                if row > 0 && col > 0 {
                    let i = base + row * (STEPS + 1) + col;
                    let j = i - STEPS - 1;
                    let mut tris = [j - 1, i - 1, i, j - 1, i, j];
                    if glass {
                        tris.reverse();
                    }
                    out.indices.extend(tris);
                }
            }
        }
    }
    Ok(out)
}
