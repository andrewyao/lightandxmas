//! Renders the kitchen with a few avatars to PNGs, from above, from afar,
//! and through the seeker's follow camera, and a row of hiders up close,
//! one frozen.
//!
//! cargo run -p client --example scenes -- [out-dir]

use std::path::PathBuf;

use client::draw;
use client::gait::Gaits;
use game::geom::yaw_toward;
use game::{AvatarView, Body, Control, PlayerId, Role, Status, World};
use glam::Vec3;
use lightrender::figure::Pose;
use lightrender::{Offscreen, OrbitCamera, write_png};

const SIZE: [u32; 2] = [960, 600];
const SEED: u64 = 11;
/// Stride phase and speed in metres per second for each placed avatar in
/// turn: the seeker mid-run, then hiders running, walking, and standing.
const POSES: [(f32, f32); 4] = [(0.25, 4.0), (0.75, 4.0), (0.15, 1.4), (0.0, 0.0)];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let mut off = Offscreen::new(art::installed(), SIZE)?;
    let world = World::generate(SEED);
    let avatars = place(&world);
    let gaits: Gaits = avatars
        .iter()
        .zip(POSES)
        .map(|(a, (phase, speed))| {
            (
                a.id,
                Pose {
                    phase,
                    speed,
                    ..Pose::default()
                },
            )
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &gaits);

    // A world bigger than the square is seen from farther off.
    let span = world.bounds.max - world.bounds.min;
    let reach = (span.x.max(span.y) / 40.0).max(1.0);
    let middle = world.bounds.center();
    let mut top = OrbitCamera::new(Vec3::new(middle.x, 0.0, middle.y));
    top.pitch = 1.4;
    top.distance = 62.0 * reach;
    let seeker = avatars[0].body;
    let mut wide = OrbitCamera::new(Vec3::new(0.0, 2.0, 0.0));
    wide.yaw = 0.7;
    wide.pitch = 0.32;
    wide.distance = 46.0 * reach.sqrt();
    // Seen from that far off, the fog starts where the ground does.
    let mut aloft = scene.clone();
    aloft.env.fog = aloft.env.fog.map(|f| f + top.distance);
    for (name, view, scene) in [
        ("top", top.view(off.aspect()), &aloft),
        ("wide", wide.view(off.aspect()), &scene),
        (
            "follow",
            draw::clipped(&world, draw::follow(seeker, seeker.yaw), off.aspect()),
            &scene,
        ),
    ] {
        let path = dir.join(format!("scene-kitchen-{name}.png"));
        write_png(&path, SIZE, &off.render(&view, &scene.draw()))?;
        println!("wrote {}", path.display());
    }
    for (name, yaw) in [("side", 2.2), ("back", 3.6)] {
        let path = dir.join(format!("scene-people-{name}.png"));
        write_png(&path, SIZE, &people(&mut off, yaw))?;
        println!("wrote {}", path.display());
    }
    Ok(())
}

/// Six players in a row facing +Z, the seeker first and the last hider
/// frozen, walking, seen from `yaw`.
fn people(off: &mut Offscreen, yaw: f32) -> Vec<u8> {
    let world = World::open();
    let x = |i: usize| (i as f32 - 2.5) * 1.1;
    let avatars: Vec<AvatarView> = (0..6)
        .map(|i| AvatarView {
            id: PlayerId(i as u32 + 1),
            body: Body {
                pos: game::Vec2::new(x(i), 0.0),
                ..Body::default()
            },
            role: if i == 0 { Role::Seeker } else { Role::Hider },
            status: if i == 5 {
                Status::Frozen
            } else {
                Status::Active
            },
            control: Control::Human,
        })
        .collect();
    let gaits: Gaits = avatars
        .iter()
        .take(5)
        .map(|a| {
            (
                a.id,
                Pose {
                    phase: 0.3,
                    speed: 1.2,
                    ..Pose::default()
                },
            )
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &gaits);
    let mut cam = OrbitCamera::new(Vec3::new(0.0, 0.5, 0.0));
    cam.yaw = yaw;
    cam.pitch = 0.3;
    cam.distance = 8.0;
    off.render(&cam.view(off.aspect()), &scene.draw())
}

/// The seeker on spawn 0 facing the nearest hider, hiders on the next
/// three spawns, and a frozen one on the fifth.
fn place(world: &World) -> Vec<AvatarView> {
    let at = |i: usize, role, status, yaw| AvatarView {
        id: PlayerId(i as u32 + 1),
        body: Body {
            pos: world.spawns[i],
            yaw,
            ..Body::default()
        },
        role,
        status,
        control: Control::Human,
    };
    let seeker = world.spawns[0];
    let near = world.spawns[1..4]
        .iter()
        .copied()
        .min_by(|a, b| a.distance(seeker).total_cmp(&b.distance(seeker)))
        .expect("spawns");
    let mut out = vec![at(
        0,
        Role::Seeker,
        Status::Active,
        yaw_toward(near - seeker),
    )];
    for i in 1..4 {
        out.push(at(i, Role::Hider, Status::Active, i as f32));
    }
    out.push(at(4, Role::Hider, Status::Frozen, 0.0));
    out
}
