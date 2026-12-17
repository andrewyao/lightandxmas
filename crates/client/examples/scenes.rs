//! Renders the living room with a few avatars to PNGs, from above, from
//! afar, and through Santa's follow camera on the ground and aloft; his
//! sleigh up close, landed and flying; and every hider costume in a row,
//! one frozen, up close and from behind one of them; and frozen hiders
//! hanging on the tree over its ring of pads; a Gingerbread House; and the
//! lobby's backdrop.
//!
//! cargo run -p client --example scenes -- [out-dir] [union-square|rockefeller|sydney]
//!
//! With a landmark, the streets round it stand in for the living room.

use std::path::{Path, PathBuf};

use client::draw;
use client::gait::Gaits;
use game::geom::yaw_toward;
use game::{AvatarView, Body, Control, PlayerId, Role, Status, World};
use glam::Vec3;
use lightrender::figure::Pose;
use lightrender::{Offscreen, OrbitCamera, View, write_png};

const SIZE: [u32; 2] = [960, 600];
const SEED: u64 = 11;
/// Stride phase and speed in metres per second for each placed avatar in
/// turn: the seeker mid-run, then hiders running, walking, and standing.
const POSES: [(f32, f32); 5] = [
    (0.25, 4.0),
    (0.75, 4.0),
    (0.15, 1.4),
    (0.0, 0.0),
    (0.0, 0.0),
];
/// How high Santa flies in the aloft shots.
const ALOFT: f32 = 6.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let mut off = Offscreen::new(art::installed(), SIZE)?;
    let map = std::env::args()
        .nth(2)
        .map(|slug| {
            game::Landmark::ALL
                .into_iter()
                .find(|l| l.slug() == slug)
                .ok_or(format!("no landmark {slug}"))
        })
        .transpose()?;
    let (world, place_name) = match map {
        Some(l) => (
            World::for_map(game::MapChoice::Streets(l), SEED, 3),
            l.slug(),
        ),
        None => (World::generate(SEED), "house"),
    };
    let mut avatars = place(&world);
    let gaits = posed(&avatars, &POSES);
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
    let aspect = off.aspect();
    let follow =
        |body: Body| draw::clipped(&world, draw::follow(world.setting, body, body.yaw), aspect);
    // Each famous sight, from off to one side.
    let sights = map
        .and_then(|l| game::streets::Streets::decode(game::streets::baked(l)).ok())
        .map(|s| s.icons)
        .unwrap_or_default();
    // The lobby's preview of this map, a few seconds into its circuit.
    let (backdrop_cam, backdrop_scene) = {
        let preview =
            draw::backdrop_world(map.map_or(game::MapChoice::Room, game::MapChoice::Streets));
        draw::backdrop(&preview, 4000.0, &mut Gaits::default())
    };
    let mut shots = vec![
        (
            "backdrop".to_string(),
            backdrop_cam.view(off.aspect()),
            backdrop_scene,
        ),
        ("top".to_string(), top.view(off.aspect()), aloft),
        ("wide".to_string(), wide.view(off.aspect()), scene.clone()),
    ];
    if world.setting == game::Setting::Harbour {
        // Look across the harbour to Circular Quay, with both landmarks in frame.
        let view = View::look(
            Vec3::new(116.0, 33.0, -119.0),
            Vec3::new(4.0, 4.0, -68.0),
            aspect,
        );
        shots.push(("harbour".to_string(), view, scene.clone()));
        let view = View::look(
            Vec3::new(24.0, 20.0, -103.0),
            Vec3::new(26.0, 6.0, -39.0),
            aspect,
        );
        shots.push(("quay".to_string(), view, scene.clone()));
        let view = View::look(
            Vec3::new(-22.0, 12.0, -48.0),
            Vec3::new(0.0, 10.0, 30.0),
            aspect,
        );
        shots.push(("skyline".to_string(), view, scene.clone()));
        let view = View::look(
            Vec3::new(-40.0, 14.0, -31.0),
            Vec3::new(-10.0, 11.0, 28.0),
            aspect,
        );
        shots.push(("rocks".to_string(), view, scene.clone()));
    }
    for (i, icon) in sights.iter().enumerate() {
        let (a, b) = (
            icon.a * game::streets::STREETS_SCALE,
            icon.b * game::streets::STREETS_SCALE,
        );
        let mid = a.lerp(b, 0.5);
        let mut cam = OrbitCamera::new(Vec3::new(mid.x, 4.0, mid.y));
        cam.yaw = game::geom::yaw_toward(b - a) + 1.1;
        cam.pitch = 0.18;
        cam.distance = a.distance(b) * 1.6;
        shots.push((format!("sight-{i}"), cam.view(off.aspect()), scene.clone()));
    }
    shots.push(("follow".to_string(), follow(seeker), scene));
    for (name, view, scene) in shots {
        save(
            &mut off,
            &dir,
            &format!("scene-{place_name}-{name}"),
            &view,
            &scene,
        )?;
    }
    if let Some(h) = world.houses.first() {
        // A house in the streets is a whole building: look at its door.
        let look = match world.setting {
            game::Setting::Indoors => h.center,
            game::Setting::Outdoors | game::Setting::Harbour => h.door,
        };
        let (lift, back) = match world.setting {
            game::Setting::Indoors => (2.5, 11.0),
            game::Setting::Outdoors | game::Setting::Harbour => (1.0, 5.0),
        };
        let mut cam = OrbitCamera::new(Vec3::new(look.x, lift, look.y));
        cam.yaw = h.facing + std::f32::consts::PI + 0.5;
        cam.pitch = 0.25;
        cam.distance = back;
        let mut houses = draw::scene(&world, &avatars, None, &gaits);
        // A gift unwrapping at its door, one lying loose before it, and
        // one carried by a hider beside it.
        let out = game::geom::facing(h.facing);
        let near = h.door + out * 2.5;
        let mut carrier = avatar(70, near.x + 1.5, near.y, Role::Hider, Control::Human);
        carrier.costume = game::Costume::Snowman;
        let gifts = [
            game::Gift {
                id: game::GiftId(0),
                state: game::GiftState::Unwrapping {
                    house: 0,
                    since: game::Tick(0),
                    until: game::Tick(40),
                },
            },
            game::Gift {
                id: game::GiftId(1),
                state: game::GiftState::Loose {
                    at: game::Vec3::new(near.x - 1.5, 0.0, near.y),
                    picker: None,
                },
            },
            game::Gift {
                id: game::GiftId(2),
                state: game::GiftState::Carried { by: carrier.id },
            },
        ];
        let d = client::costume::dress(&carrier, draw::feet(carrier.body), Pose::default());
        houses.instances.extend(d.instances);
        client::presents::dress(
            &world,
            &gifts,
            game::Tick(0),
            &[carrier],
            0.0,
            &mut houses.instances,
            &mut houses.wedges,
        );
        save(
            &mut off,
            &dir,
            "scene-gingerbread",
            &cam.view(aspect),
            &houses,
        )?;
    }
    avatars[0].body.y = ALOFT;
    let flying = draw::scene(&world, &avatars, None, &gaits);
    let view = follow(avatars[0].body);
    save(
        &mut off,
        &dir,
        &format!("scene-{place_name}-flying-follow"),
        &view,
        &flying,
    )?;

    let mut hung: Vec<AvatarView> = (0..20)
        .map(|i| {
            let mut a = avatar(10 + i, 0.0, 0.0, Role::Hider, Control::Bot);
            a.body = game::rules::hung_on_tree(game::tree_slot(i as usize));
            a.status = Status::Frozen;
            a
        })
        .collect();
    hung.push(avatars[0]);
    let gaits = posed(&hung, &[]);
    let scene = draw::scene(&world, &hung, None, &gaits);
    for (name, yaw, pitch) in [("low", 0.4, 0.15), ("high", 2.0, 0.45)] {
        let mut cam = OrbitCamera::new(Vec3::new(0.0, 6.0, 0.0));
        cam.yaw = yaw;
        cam.pitch = pitch;
        cam.distance = 22.0;
        let view = cam.view(off.aspect());
        save(&mut off, &dir, &format!("scene-tree-{name}"), &view, &scene)?;
    }

    for (name, yaw, close) in [
        ("side", 2.2, false),
        ("front", 0.5, false),
        ("close", 3.5, true),
    ] {
        let (view, scene) = sleighs(off.aspect(), yaw, close);
        save(
            &mut off,
            &dir,
            &format!("scene-sleigh-{name}"),
            &view,
            &scene,
        )?;
    }
    for (name, yaw, at) in [
        ("front", 3.4, 0.0),
        ("side", 1.9, 0.0),
        ("cookie", 3.4, -5.175),
        ("teddy", 3.4, -1.725),
        ("teddy-back", 0.3, -1.725),
        ("elf", 3.5, 0.6),
        ("band", 3.5, 1.7),
        ("snowman", 3.3, 2.9),
        ("bear", 3.8, 4.0),
        ("angel", 3.3, 5.2),
    ] {
        let (view, scene) = hiders(off.aspect(), yaw, at, false);
        save(
            &mut off,
            &dir,
            &format!("scene-hiders-{name}"),
            &view,
            &scene,
        )?;
    }
    let (view, scene) = hiders(off.aspect(), 0.0, 0.0, true);
    save(&mut off, &dir, "scene-hiders-follow", &view, &scene)?;
    Ok(())
}

fn save(
    off: &mut Offscreen,
    dir: &Path,
    name: &str,
    view: &View,
    scene: &draw::Scene,
) -> Result<(), Box<dyn std::error::Error>> {
    let path = dir.join(format!("{name}.png"));
    write_png(&path, SIZE, &off.render(view, &scene.draw()))?;
    println!("wrote {}", path.display());
    Ok(())
}

/// `avatars` held at the stride phase and speed `poses` gives each in turn.
fn posed(avatars: &[AvatarView], poses: &[(f32, f32)]) -> Gaits {
    avatars
        .iter()
        .zip(poses)
        .map(|(a, &(phase, speed))| {
            let pose = Pose {
                phase,
                speed,
                ..Pose::default()
            };
            (a.id, pose)
        })
        .collect()
}

fn avatar(id: u32, x: f32, z: f32, role: Role, control: Control) -> AvatarView {
    AvatarView {
        id: PlayerId(id),
        body: Body {
            pos: game::Vec2::new(x, z),
            ..Body::default()
        },
        role,
        status: Status::Active,
        control,
        costume: game::Costume::of(PlayerId(id)),
    }
}

/// Santa's sleigh landed and, beside it, flying at a gallop, seen from
/// `yaw`, or close up on the landed one.
fn sleighs(aspect: f32, yaw: f32, close: bool) -> (View, draw::Scene) {
    let world = World::open();
    let landed = avatar(1, -1.2, -1.0, Role::Seeker, Control::Human);
    let mut flying = avatar(2, 1.2, -1.0, Role::Seeker, Control::Human);
    flying.body.y = 1.5;
    let avatars = [landed, flying];
    let gaits = posed(&avatars, &[(0.0, 0.0), (0.3, 4.4)]);
    let mut cam = OrbitCamera::new(if close {
        Vec3::new(-1.2, 0.9, -1.0)
    } else {
        Vec3::new(0.0, 0.8, 0.2)
    });
    cam.yaw = yaw;
    cam.pitch = 0.3;
    cam.distance = if close { 2.2 } else { 7.5 };
    (
        cam.view(aspect),
        draw::scene(&world, &avatars, None, &gaits),
    )
}

/// Every hider costume in a row facing +Z, the elf a bot's and the teddy
/// bear frozen, the rest walking and the angel aloft, seen from `yaw`, or
/// from the follow camera behind the candy cane.
fn hiders(aspect: f32, yaw: f32, at: f32, follow: bool) -> (View, draw::Scene) {
    let world = World::open();
    let n = game::Costume::WARDROBE.len() as u32;
    let x = |i: u32| (i as f32 - (n as f32 - 1.0) / 2.0) * 1.15;
    let mut avatars: Vec<AvatarView> = (0..n)
        .map(|i| avatar(i, x(i), 0.0, Role::Hider, Control::Human))
        .collect();
    avatars[5].control = Control::Bot;
    if at == 0.0 {
        avatars[3].status = Status::Frozen;
    }
    let angel = avatars
        .iter()
        .position(|a| a.costume == game::Costume::Angel)
        .expect("the wardrobe has an angel");
    avatars[angel].body.y = 0.5;
    let gaits: Gaits = avatars
        .iter()
        .map(|a| {
            let aloft = a.body.y > 0.0;
            let pose = Pose {
                phase: 0.3,
                speed: 1.6,
                air: if aloft { 1.0 } else { 0.0 },
                clock: 0.1,
                ..Pose::default()
            };
            (a.id, pose)
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &gaits);
    if follow {
        let mut me = avatars[1].body;
        me.pos.y -= 2.0;
        me.yaw = yaw_toward(game::Vec2::new(0.0, 0.0) - me.pos);
        return (
            draw::clipped(&world, draw::follow(world.setting, me, me.yaw), aspect),
            scene,
        );
    }
    let mut cam = OrbitCamera::new(Vec3::new(at, 0.5, 0.0));
    cam.yaw = yaw;
    cam.pitch = 0.2;
    cam.distance = if at == 0.0 { 8.0 } else { 2.0 };
    (cam.view(aspect), scene)
}

/// The seeker on spawn 0 facing the nearest hider, hiders on the next
/// three spawns, a bot's elf among them, and a frozen one on the fifth.
fn place(world: &World) -> Vec<AvatarView> {
    let at = |i: usize, role, status, yaw, control| AvatarView {
        id: PlayerId(i as u32),
        body: Body {
            pos: world.spawns[i],
            yaw,
            ..Body::default()
        },
        role,
        status,
        control,
        costume: game::Costume::of(PlayerId(i as u32)),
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
        Control::Human,
    )];
    for i in 1..4 {
        let control = if i == 3 { Control::Bot } else { Control::Human };
        out.push(at(i, Role::Hider, Status::Active, i as f32, control));
    }
    out.push(at(4, Role::Hider, Status::Frozen, 0.0, Control::Human));
    out
}
