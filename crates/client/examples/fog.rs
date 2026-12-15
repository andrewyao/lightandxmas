//! How much of the kitchen fog leaves out: with a player on every spawn,
//! what the renderer culls seen through the follow camera on the seeker's
//! spawn, and on average over every spawn.
//!
//! cargo run -p client --example fog

use client::draw;
use client::gait::Gaits;
use game::{AvatarView, Body, Control, PlayerId, Role, Status, World};
use glam::Vec3;
use lightrender::SceneDraw;

const SEED: u64 = 11;

fn main() {
    art::installed();
    println!("fog      instances  culled  mean   figures  culled  mean");
    let world = World::generate(SEED);
    let avatars: Vec<AvatarView> = world
        .spawns
        .iter()
        .enumerate()
        .map(|(i, &pos)| {
            let id = PlayerId(i as u32 + 1);
            let role = if i == 0 { Role::Seeker } else { Role::Hider };
            AvatarView {
                id,
                body: Body {
                    pos,
                    ..Body::default()
                },
                role,
                status: Status::Active,
                control: Control::Human,
                costume: game::Costume::of(id),
            }
        })
        .collect();
    let scene = draw::scene(&world, &avatars, None, &Gaits::default());
    let d = scene.draw();
    // Fog depends on distance alone, so neither the aspect nor the way
    // the camera faces matters.
    let eyes: Vec<Vec3> = avatars
        .iter()
        .map(|a| draw::clipped(&world, draw::follow(world.setting, a.body, 0.0), 1.6).eye)
        .collect();
    let culled: Vec<[usize; 2]> = eyes.iter().map(|&eye| culled(&d, eye)).collect();
    let mean = |k: usize| culled.iter().map(|c| c[k]).sum::<usize>() as f32 / culled.len() as f32;
    println!(
        "{:>2}-{:<5} {:>9} {:>7} {:>5.0} {:>9} {:>7} {:>5.1}",
        d.env.fog[0],
        d.env.fog[1],
        d.instances.len(),
        culled[0][0],
        mean(0),
        d.figures.len(),
        culled[0][1],
        mean(1),
    );
}

/// How many instances and figures fog hides from `eye`.
fn culled(d: &SceneDraw<'_>, eye: Vec3) -> [usize; 2] {
    let cut = d.env.fog_cut(eye);
    [
        d.instances.iter().filter(|i| i.hidden_by_fog(&cut)).count(),
        d.figures.iter().filter(|f| f.hidden_by_fog(&cut)).count(),
    ]
}
